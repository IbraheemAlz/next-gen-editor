/**
 * LinkCard — the card under a link that was clicked (issue #846): where it
 * leads, and Copy / Edit / Remove. Mount it once: it is drawn inside the
 * positioned page element the click fell in (`data-page-index`), so it
 * scrolls and zooms with the text. What the document says about the link (its
 * ScreenTip) stands in it too: no tip comes up over a link, as in Word for the
 * web and Google Docs (measured 2026-12-24, issue #1092). A screen reader has
 * it in the mirror (`A11yLink.tip`).
 *
 * A cross-reference has the card too (issue #1035), without the tools: its
 * field decides what it says and where it leads. So has a picture with a link
 * (issue #894), at its frame.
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
    onUiRequest,
    openExternalLink,
    shownAddress,
    useEngine,
    type LinkInfo,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { t } from './language';
import { linkDialogFor } from './linkDialogState';
import { PICTURE_ROOM, deadLink, linkBox, onBox, pageOf, placeBy } from './linkPlace';
import { protectionGate } from './protectionGate';
import './LinkCard.css';

/** Pointer travel (CSS px) past which a press-release is a drag. */
const CLICK_SLOP_PX = 4;

const shortAddress = (url: string): string => url.replace(/^(?:https?:\/\/|mailto:|tel:)/i, '');

export const LinkCard: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const engine = useEngine();
    const dialog = linkDialogFor(engine);
    const editGate = protectionGate(state, 'setLink');
    const removeGate = protectionGate(state, 'removeLink');
    /** The page whose link was clicked, until the card is dismissed. */
    const [page, setPage] = createSignal<HTMLElement>();
    const [copied, setCopied] = createSignal(false);
    let cardEl: HTMLDivElement | undefined;

    const shown = createMemo(() => {
        const on = page();
        const link = on && state.linkAtCaret();
        const box = on && linkBox(state, on, link);
        return link && box ? { on, link, box } : undefined;
    });

    const [at, setAt] = createSignal({ x: 0, y: 0 });
    createEffect(() => {
        const now = shown();
        const room = state.selectionKind()?.kind === 'OBJECT' ? PICTURE_ROOM : undefined;
        if (now && cardEl) setAt(placeBy(now.on, now.box, cardEl, room));
    });

    const hide = (): void => {
        setPage(undefined);
        setCopied(false);
    };

    onMount(() => {
        /* Counts what the user did, so a reply cannot bring back the card of
           a link they have already left. */
        let acts = 0;
        /* The press, and where on its page it was: a bar above the page that
           comes or goes moves the page away before the click. */
        let down: { x: number; y: number; sheet: DOMRect | undefined } | undefined;
        const inCard = (e: Event): boolean =>
            e.target instanceof Node && cardEl?.contains(e.target) === true;
        const onDown = (e: PointerEvent): void => {
            if (inCard(e)) return;
            acts += 1;
            const sheet = pageOf(e.target)?.getBoundingClientRect();
            down = { x: e.clientX, y: e.clientY, sheet };
            hide();
        };
        const onClick = (e: MouseEvent): void => {
            const from = down;
            down = undefined;
            const on = pageOf(e.target);
            if (!from?.sheet || on === undefined || e.button !== 0 || e.detail > 1) return;
            if (e.shiftKey || e.ctrlKey || e.metaKey) return;
            if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > CLICK_SLOP_PX) return;
            const act = acts;
            const x = from.x - from.sheet.left;
            const y = from.y - from.sheet.top;
            /* The query is queued behind the click's caret placement: once it
               answers, the caret or the picture the state shows is the
               clicked one. A press that placed none (outside the story being
               edited) misses the link's box. */
            void cmd.getLinkContext().then(() => {
                const box = act === acts ? linkBox(state, on, state.linkAtCaret()) : undefined;
                if (box && onBox(box, x, y)) setPage(on);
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
        /* Alt+Enter on a link that leads nowhere: the card says why. */
        const show = (): void => {
            const link = state.linkAtCaret();
            const pages = document.querySelectorAll<HTMLElement>('[data-page-index]');
            setPage([...pages].find((on) => linkBox(state, on, link) !== undefined));
        };
        onCleanup(onUiRequest(engine, 'link-card', show));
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
                <Show when={deadLink(to())}>
                    {(why) => <span class="nge-linkcard__dead">{why()}</span>}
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
                        aria-label={now().link.reference ? t('Cross-reference') : t('Link')}
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        <span class="nge-linkcard__icon" aria-hidden="true">
                            {now().link.destination.type === 'URL' ? '🌐' : '🔖'}
                        </span>
                        <div class="nge-linkcard__text">
                            <Title link={now().link} />
                            <Show when={now().link.tooltip?.trim()}>
                                {(tip) => (
                                    <span class="nge-linkcard__tip" dir="auto">
                                        {tip()}
                                    </span>
                                )}
                            </Show>
                            <span class="nge-linkcard__address" dir="ltr">
                                {now().link.reference
                                    ? t('Cross-reference')
                                    : shownAddress(now().link.address)}
                            </span>
                        </div>
                        <Show when={!now().link.reference}>
                            <button
                                type="button"
                                class="nge-btn nge-btn--icon"
                                aria-label={t('Copy link')}
                                title={t(copied() ? 'Copied' : 'Copy link')}
                                onClick={() => void copy(now().link)}
                            >
                                <span aria-hidden="true">{copied() ? '✓' : '⧉'}</span>
                            </button>
                            <button
                                type="button"
                                class="nge-btn nge-btn--icon"
                                aria-label={t('Edit link')}
                                title={editGate.title(t('Edit link'))}
                                disabled={editGate.locked()}
                                onClick={edit}
                            >
                                <span aria-hidden="true">✎</span>
                            </button>
                            <button
                                type="button"
                                class="nge-btn nge-btn--icon"
                                aria-label={t('Remove link')}
                                title={removeGate.title(t('Remove link'))}
                                disabled={removeGate.locked()}
                                onClick={() => void remove()}
                            >
                                <span aria-hidden="true">✕</span>
                            </button>
                        </Show>
                    </div>
                </Portal>
            )}
        </Show>
    );
};
