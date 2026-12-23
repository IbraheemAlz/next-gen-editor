/**
 * LinkCard — the card under a link that was clicked (issue #846): where it
 * leads, and Copy / Edit / Remove. One per page, inside the positioned page
 * element, like `CommentHighlights`.
 *
 * The full stored address is always shown: a link's text can say anything.
 * Nothing is fetched for it, not even a page title. An external link is a real
 * `<a>` that opens beside the editor, never in its tab.
 */
import { Show, createMemo, createSignal, onCleanup, onMount, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    deviceRatioFor,
    useEngine,
    useOpenLink,
    type LinkInfo,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { linkDialogFor } from './linkDialogState';
import { protectionGate } from './protectionGate';
import './LinkCard.css';

export interface LinkCardProps {
    /** 0-based index of the page this card belongs to. */
    pageIdx: number;
}

/** Pointer travel (CSS px) past which a press-release is a drag. */
const CLICK_SLOP_PX = 4;

const shortAddress = (url: string): string => url.replace(/^(?:https?:\/\/|mailto:|tel:)/i, '');

export const LinkCard: Component<LinkCardProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const dialog = linkDialogFor(useEngine());
    const openLink = useOpenLink();
    const editGate = protectionGate(state, 'setLink');
    const removeGate = protectionGate(state, 'removeLink');
    const [clicked, setClicked] = createSignal(false);
    const [copied, setCopied] = createSignal(false);
    let anchorEl: HTMLSpanElement | undefined;
    let cardEl: HTMLDivElement | undefined;

    /* The link and its place on this page, in page-local CSS px. */
    const shown = createMemo(() => {
        const link: LinkInfo | undefined = clicked() ? state.linkAtCaret() : undefined;
        if (link?.rect === undefined) return undefined;
        const geo = state.pageGeometry();
        const top = geo.tops[props.pageIdx] ?? (props.pageIdx === 0 ? 0 : undefined);
        const height = geo.heights[props.pageIdx] ?? Number.POSITIVE_INFINITY;
        const { x, y, h } = link.rect;
        if (top === undefined || y < top || y >= top + height) return undefined;
        const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
        return { link, x: x / ratio, y: (y + h - top) / ratio };
    });

    const hide = (): void => {
        setClicked(false);
        setCopied(false);
    };

    onMount(() => {
        const page = anchorEl?.parentElement;
        if (!page) return;
        /* Counts what the user did, so a reply cannot bring back the card of
           a link they have already left. */
        let acts = 0;
        let down: { x: number; y: number } | undefined;
        const onDown = (e: PointerEvent): void => {
            if (e.target instanceof Node && cardEl?.contains(e.target)) return;
            acts += 1;
            down = page.contains(e.target as Node) ? { x: e.clientX, y: e.clientY } : undefined;
            hide();
        };
        const onClick = (e: MouseEvent): void => {
            const from = down;
            down = undefined;
            if (from === undefined || e.button !== 0 || e.detail > 1) return;
            if (e.shiftKey || e.ctrlKey || e.metaKey) return;
            if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > CLICK_SLOP_PX) return;
            const act = acts;
            /* The query is queued behind the click's caret placement: once it
               answers, the caret the state shows is the clicked one. */
            void cmd.getLinkContext().then((evt) => {
                if (act === acts && evt.type === 'LINK_CONTEXT' && evt.link) setClicked(true);
            });
        };
        const onKey = (e: KeyboardEvent): void => {
            if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return;
            if (cardEl?.contains(e.target as Node) && e.key !== 'Escape') return;
            acts += 1;
            if (clicked() && e.key === 'Escape') focusEditorInput();
            hide();
        };
        window.addEventListener('pointerdown', onDown, true);
        page.addEventListener('click', onClick);
        window.addEventListener('keydown', onKey, true);
        onCleanup(() => {
            window.removeEventListener('pointerdown', onDown, true);
            page.removeEventListener('click', onClick);
            window.removeEventListener('keydown', onKey, true);
        });
    });

    const copy = async (link: LinkInfo): Promise<void> => {
        try {
            await navigator.clipboard.writeText(link.address);
            setCopied(true);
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
                                openLink(url());
                            }}
                        >
                            {shortAddress(url())}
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
        <>
            <span ref={anchorEl} hidden />
            <Show when={shown()}>
                {(at) => (
                    <div
                        ref={cardEl}
                        class="nge-linkcard"
                        role="dialog"
                        aria-label="Link"
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        <span class="nge-linkcard__icon" aria-hidden="true">
                            {at().link.destination.type === 'URL' ? '🌐' : '🔖'}
                        </span>
                        <div class="nge-linkcard__text">
                            <Title link={at().link} />
                            <span class="nge-linkcard__address" dir="ltr">
                                {at().link.address}
                            </span>
                        </div>
                        <button
                            type="button"
                            class="nge-btn nge-btn--icon"
                            aria-label="Copy link"
                            title={copied() ? 'Copied' : 'Copy link'}
                            onClick={() => void copy(at().link)}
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
                )}
            </Show>
        </>
    );
};
