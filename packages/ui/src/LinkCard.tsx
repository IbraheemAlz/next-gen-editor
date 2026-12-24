/**
 * LinkCard — the card under a link that was clicked (issue #846): where it
 * leads, and Copy / Edit / Remove. Mount it once: it is drawn inside the
 * positioned page element the click fell in (`data-page-index`), so it
 * scrolls and zooms with the text.
 *
 * The full stored address is always shown (`shownAddress`): a link's text can
 * say anything.
 * Nothing is fetched for it, not even a page title. An external link is a real
 * `<a>` that opens beside the editor, never in its tab.
 */
import { Show, createEffect, createMemo, createSignal, onCleanup, onMount, type Component } from 'solid-js';
import { Portal } from 'solid-js/web';
import {
    createEditorCommands,
    createEditorState,
    deviceRatioFor,
    openExternalLink,
    shownAddress,
    useEngine,
    type LinkInfo,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { linkDialogFor } from './linkDialogState';
import { protectionGate } from './protectionGate';
import './LinkCard.css';

/** Pointer travel (CSS px) past which a press-release is a drag. */
const CLICK_SLOP_PX = 4;

/** Where the visible part of `el` ends (client px). */
function visibleBottom(el: HTMLElement): number {
    let bottom = window.innerHeight;
    for (let up = el.parentElement; up; up = up.parentElement) {
        if (getComputedStyle(up).overflowY === 'visible') continue;
        bottom = Math.min(bottom, up.getBoundingClientRect().bottom);
    }
    return bottom;
}

const shortAddress = (url: string): string => url.replace(/^(?:https?:\/\/|mailto:|tel:)/i, '');

/** The page card an event fell in. */
const pageOf = (target: EventTarget | null): HTMLElement | undefined =>
    (target instanceof Element && target.closest<HTMLElement>('[data-page-index]')) || undefined;

export const LinkCard: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const dialog = linkDialogFor(useEngine());
    const editGate = protectionGate(state, 'setLink');
    const removeGate = protectionGate(state, 'removeLink');
    /** The page whose link was clicked, until the card is dismissed. */
    const [page, setPage] = createSignal<HTMLElement>();
    const [copied, setCopied] = createSignal(false);
    let cardEl: HTMLDivElement | undefined;

    /* The part of the caret's link on the caret's line, in CSS px of `on`;
       `undefined` when it is on another page. */
    const boxIn = (on: HTMLElement, link: LinkInfo | undefined) => {
        if (link?.rect === undefined) return undefined;
        const idx = Number(on.dataset['pageIndex']);
        const geo = state.pageGeometry();
        const top = geo.tops[idx] ?? (idx === 0 ? 0 : undefined);
        const height = geo.heights[idx] ?? Number.POSITIVE_INFINITY;
        const { x, y, w, h } = link.rect;
        if (top === undefined || y < top || y >= top + height) return undefined;
        const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
        return { x: x / ratio, y: (y - top) / ratio, w: w / ratio, h: h / ratio };
    };
    const shown = createMemo(() => {
        const on = page();
        const link = on && state.linkAtCaret();
        const box = on && boxIn(on, link);
        return link && box ? { on, link, box } : undefined;
    });

    /* Under the link; above it when the view ends there, and never past the
       page's right edge (in a right-to-left text most links start there). */
    const [at, setAt] = createSignal({ x: 0, y: 0 });
    createEffect(() => {
        const now = shown();
        if (!now || !cardEl) return;
        const below = now.box.y + now.box.h;
        const end = now.on.getBoundingClientRect().top + below + cardEl.offsetHeight;
        setAt({
            x: Math.max(0, Math.min(now.box.x, now.on.clientWidth - cardEl.offsetWidth)),
            y: end > visibleBottom(now.on) ? now.box.y - cardEl.offsetHeight : below,
        });
    });

    const hide = (): void => {
        setPage(undefined);
        setCopied(false);
    };

    onMount(() => {
        /* Counts what the user did, so a reply cannot bring back the card of
           a link they have already left. */
        let acts = 0;
        let down: { x: number; y: number } | undefined;
        const inCard = (e: Event): boolean =>
            e.target instanceof Node && cardEl?.contains(e.target) === true;
        const onDown = (e: PointerEvent): void => {
            if (inCard(e)) return;
            acts += 1;
            down = { x: e.clientX, y: e.clientY };
            hide();
        };
        const onClick = (e: MouseEvent): void => {
            const from = down;
            down = undefined;
            const on = pageOf(e.target);
            if (from === undefined || on === undefined || e.button !== 0 || e.detail > 1) return;
            if (e.shiftKey || e.ctrlKey || e.metaKey) return;
            if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > CLICK_SLOP_PX) return;
            const act = acts;
            const origin = on.getBoundingClientRect();
            const x = e.clientX - origin.left;
            const y = e.clientY - origin.top;
            /* The query is queued behind the click's caret placement: once it
               answers, the caret the state shows is the clicked one. A press
               that placed none (a picture, another story) misses the link's
               box. */
            void cmd.getLinkContext().then(() => {
                const box = act === acts ? boxIn(on, state.linkAtCaret()) : undefined;
                if (!box || x < box.x || x > box.x + box.w) return;
                if (y >= box.y && y <= box.y + box.h) setPage(on);
            });
        };
        const onKey = (e: KeyboardEvent): void => {
            if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return;
            if (e.key === 'Escape' && shown()) {
                /* This Escape is the card's: it does not leave a header too. */
                e.preventDefault();
                e.stopPropagation();
                focusEditorInput();
            } else if (inCard(e)) {
                return;
            }
            acts += 1;
            hide();
        };
        window.addEventListener('pointerdown', onDown, true);
        window.addEventListener('click', onClick);
        window.addEventListener('keydown', onKey, true);
        onCleanup(() => {
            window.removeEventListener('pointerdown', onDown, true);
            window.removeEventListener('click', onClick);
            window.removeEventListener('keydown', onKey, true);
        });
    });

    const copy = async (link: LinkInfo): Promise<void> => {
        try {
            await navigator.clipboard.writeText(link.address);
            setCopied(true);
            /* The card stays until the next key, and that key is typed. */
            focusEditorInput();
        } catch (e) {
            console.error('copy link failed', e);
        }
    };
    const edit = (): void => {
        hide();
        dialog.show();
    };
    const remove = async (): Promise<void> => {
        hide();
        await cmd.removeLink();
        focusEditorInput();
    };

    const Title = (p: { link: LinkInfo }) => {
        const to = () => p.link.destination;
        return (
            <>
                <Show when={to().type === 'URL' ? (to() as { url: string }).url : undefined}>
                    {(url) => (
                        <a
                            class="nge-linkcard__title"
                            href={url()}
                            target="_blank"
                            rel="noopener noreferrer"
                            dir="ltr"
                            onClick={(e) => {
                                e.preventDefault();
                                openExternalLink(url());
                            }}
                        >
                            {shortAddress(shownAddress(url()))}
                        </a>
                    )}
                </Show>
                <Show when={to().type === 'PLACE' ? (to() as { name: string; title?: string }) : undefined}>
                    {(place) => (
                        <button
                            type="button"
                            class="nge-linkcard__title"
                            dir="auto"
                            onClick={() => {
                                hide();
                                void cmd.goToPlace({ type: 'BOOKMARK', name: place().name });
                                focusEditorInput();
                            }}
                        >
                            {place().title ?? place().name}
                        </button>
                    )}
                </Show>
                <Show when={to().type === 'MISSING'}>
                    <span class="nge-linkcard__dead">This place is not in the document</span>
                </Show>
                <Show when={to().type === 'BLOCKED'}>
                    <span class="nge-linkcard__dead">This address cannot be opened from here</span>
                </Show>
            </>
        );
    };

    return (
        <Show when={shown()}>
            {(now) => (
                <Portal mount={now().on}>
                    <div
                        ref={cardEl}
                        class="nge-linkcard"
                        role="dialog"
                        aria-label="Link"
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        <span class="nge-linkcard__icon" aria-hidden="true">
                            {now().link.destination.type === 'URL' ? '🌐' : '🔖'}
                        </span>
                        <div class="nge-linkcard__text">
                            <Title link={now().link} />
                            <span class="nge-linkcard__address" dir="ltr">
                                {shownAddress(now().link.address)}
                            </span>
                        </div>
                        <button
                            type="button"
                            class="nge-btn nge-btn--icon"
                            aria-label="Copy link"
                            title={copied() ? 'Copied' : 'Copy link'}
                            onClick={() => void copy(now().link)}
                        >
                            <span aria-hidden="true">{copied() ? '✓' : '⧉'}</span>
                        </button>
                        <button
                            type="button"
                            class="nge-btn nge-btn--icon"
                            aria-label="Edit link"
                            title={editGate.title('Edit link')}
                            disabled={editGate.locked()}
                            onClick={edit}
                        >
                            <span aria-hidden="true">✎</span>
                        </button>
                        <button
                            type="button"
                            class="nge-btn nge-btn--icon"
                            aria-label="Remove link"
                            title={removeGate.title('Remove link')}
                            disabled={removeGate.locked()}
                            onClick={() => void remove()}
                        >
                            <span aria-hidden="true">✕</span>
                        </button>
                    </div>
                </Portal>
            )}
        </Show>
    );
};
