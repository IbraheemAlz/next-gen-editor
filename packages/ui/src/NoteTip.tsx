/**
 * NoteTip — the text of the footnote or endnote whose number the pointer rests
 * on, as in Word (issue #133). Mount it once.
 *
 * A link has no tip, as in Word for the web and Google Docs (measured
 * 2026-12-24, issue #1092): a click shows its card, which says where it leads
 * and what the document says about it ({@link LinkCard}).
 *
 * The engine is asked once per rest (`RESOLVE_LINK_AT_POINT` reads, it moves
 * no caret). Any key, press or scroll takes the tip away, and it never stands
 * in the way of the pointer. A screen reader has the note itself in the
 * mirror.
 */
import { Show, createEffect, createSignal, onCleanup, onMount, type Component } from 'solid-js';
import { Portal } from 'solid-js/web';
import { createEditorCommands, createEditorState, deviceRatioFor } from '@nge/core';
import { linkBox, onBox, pageOf, placeBy, type LinkBox } from './linkPlace';
import './NoteTip.css';

/** How long the pointer rests before the tip comes (ms). */
const REST_MS = 500;

export const NoteTip: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [tip, setTip] = createSignal<{ on: HTMLElement; box: LinkBox; note: string }>();
    const [at, setAt] = createSignal({ x: 0, y: 0 });
    let tipEl: HTMLDivElement | undefined;

    createEffect(() => {
        const now = tip();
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
            const note = evt.type === 'LINK_TARGET' ? evt.note : undefined;
            const box = act === acts ? linkBox(state, on, note) : undefined;
            if (box && note?.text) setTip({ on, box, note: note.text });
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
                ask(on, x, y).catch((err: unknown) => console.error('note tip failed', err));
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
        <Show when={tip()}>
            {(now) => (
                <Portal mount={now().on}>
                    <div
                        ref={tipEl}
                        class="nge-notetip"
                        role="tooltip"
                        dir="auto"
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        {now().note}
                    </div>
                </Portal>
            )}
        </Show>
    );
};
