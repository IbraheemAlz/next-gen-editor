/**
 * LinkTip — where the link or cross-reference under a resting pointer leads
 * (issues #891 / #1035), before anyone follows it: the document's own tip for
 * it, the address in full (`shownAddress`) and the way to follow it. On the
 * reference of a footnote or an endnote it is the note's text, as in Word
 * (issue #133).
 *
 * The engine is asked once per rest (`RESOLVE_LINK_AT_POINT` reads, it moves
 * no caret). Any key, press or scroll takes the tip away, and it never stands
 * in the way of the pointer. A screen reader has the link itself in the
 * mirror.
 */
import { Show, createEffect, createSignal, onCleanup, onMount, type Component } from 'solid-js';
import { Portal } from 'solid-js/web';
import {
    createEditorCommands,
    createEditorState,
    deviceRatioFor,
    onApple,
    shownAddress,
    type LinkInfo,
} from '@nge/core';
import { t } from './language';
import { deadLink, linkBox, onBox, pageOf, placeBy, type LinkBox } from './linkPlace';
import './LinkTip.css';

/** How long the pointer rests before the tip comes (ms). */
const REST_MS = 500;

/** What the tip calls the link's goal: a place by the text it is at. */
const goal = (link: LinkInfo): string => {
    const to = link.destination;
    return shownAddress(to.type === 'PLACE' ? (to.title ?? to.name) : link.address);
};

/** `quiet` while the link's card says the same. */
export const LinkTip: Component<{ quiet: boolean }> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [tip, setTip] = createSignal<{
        on: HTMLElement;
        box: LinkBox;
        link: LinkInfo | undefined;
        note: string;
    }>();
    const [at, setAt] = createSignal({ x: 0, y: 0 });
    let tipEl: HTMLDivElement | undefined;
    const shown = () => (props.quiet && !tip()?.note ? undefined : tip());

    createEffect(() => {
        const now = shown();
        if (now && tipEl) setAt(placeBy(now.on, now.box, tipEl));
    });

    onMount(() => {
        /* Counts what the pointer did, so a late answer shows nothing. */
        let acts = 0;
        let rest: ReturnType<typeof setTimeout> | undefined;
        const hide = (): void => {
            acts += 1;
            clearTimeout(rest);
            setTip(undefined);
        };
        const ask = async (on: HTMLElement, x: number, y: number): Promise<void> => {
            const act = acts;
            const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
            const page = Number(on.dataset['pageIndex']);
            const evt = await cmd.resolveLinkAtPoint(page, { x: x * ratio, y: y * ratio });
            const under = evt.type === 'LINK_TARGET' ? evt : undefined;
            const { link, note } = { link: under?.link, note: under?.note };
            const box = act === acts ? linkBox(state, on, note ?? link) : undefined;
            if (box && (link || note?.text)) setTip({ on, box, link, note: note?.text ?? '' });
        };
        const onMove = (e: PointerEvent): void => {
            const on = e.target instanceof HTMLCanvasElement ? pageOf(e.target) : undefined;
            const origin = on?.getBoundingClientRect();
            const x = e.clientX - (origin?.left ?? 0);
            const y = e.clientY - (origin?.top ?? 0);
            const now = tip();
            if (now && now.on === on && onBox(now.box, x, y)) return;
            hide();
            if (!on || e.buttons !== 0 || e.pointerType === 'touch') return;
            rest = setTimeout(() => {
                ask(on, x, y).catch((err: unknown) => console.error('link tip failed', err));
            }, REST_MS);
        };
        const ways = ['pointerdown', 'keydown', 'wheel', 'scroll', 'blur'] as const;
        window.addEventListener('pointermove', onMove);
        document.documentElement.addEventListener('pointerleave', hide);
        for (const way of ways) window.addEventListener(way, hide, { capture: true, passive: true });
        onCleanup(() => {
            clearTimeout(rest);
            window.removeEventListener('pointermove', onMove);
            document.documentElement.removeEventListener('pointerleave', hide);
            for (const way of ways) window.removeEventListener(way, hide, { capture: true });
        });
    });

    return (
        <Show when={shown()}>
            {(now) => (
                <Portal mount={now().on}>
                    <div
                        ref={tipEl}
                        class="nge-linktip"
                        role="tooltip"
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        <Show when={now().note}>
                            {(words) => (
                                <span class="nge-linktip__note" dir="auto">
                                    {words()}
                                </span>
                            )}
                        </Show>
                        <Show when={now().link}>
                            {(link) => (
                                <>
                                    <Show
                                        when={
                                            link().reference
                                                ? t('Cross-reference')
                                                : link().tooltip
                                        }
                                    >
                                        {(words) => <span dir="auto">{words()}</span>}
                                    </Show>
                                    <span
                                        class="nge-linktip__goal"
                                        dir={link().destination.type === 'PLACE' ? 'auto' : 'ltr'}
                                    >
                                        {goal(link())}
                                    </span>
                                    <span class="nge-linktip__how">
                                        {deadLink(link().destination) ??
                                            t('{keys}+click to follow', {
                                                keys: onApple() ? '⌘' : 'Ctrl',
                                            })}
                                    </span>
                                </>
                            )}
                        </Show>
                    </div>
                </Portal>
            )}
        </Show>
    );
};
