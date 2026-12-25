/* Phase 4 §5 — EditorCanvas: the canvas mount.
 *
 * Owns the single <canvas>, transfers its control to the engine worker once
 * (`transferControlToOffscreen()` is one-shot per element), and forwards
 * viewport resizes. The engine never touches this element again — it draws
 * into the transferred OffscreenCanvas from the worker.
 *
 * Phase 6b — the engine reports a paginated `document_height` on every
 * `Painted` event. The mount reads it from `store.documentHeight` and
 * sets the element's CSS height so the browser scrollbar exposes every
 * page. The OffscreenCanvas backing store is resized worker-side. */
import { createEffect, onCleanup, onMount } from 'solid-js';
import { attachPointer } from '../input/pointer';
import type { EngineClient } from '../engine/engine-client';
import { untilShown } from '../engine/page-shown';
import { onDocumentSwap } from '../state/document-swap';
import type { EngineStore } from '../state/engine-store';
import { PAGE_H_PT, deviceRatio, paintScale } from '../state/engine-store';

export interface EditorCanvasProps {
    client: EngineClient;
    store: EngineStore;
    /**
     * `0` on first boot; bumped by App on every crash so Solid remounts a
     * fresh <canvas> — a consumed OffscreenCanvas cannot be re-transferred.
     * `0` → `client.init()`, any other value → `client.recover()`.
     */
    generation: number;
    /** Run once the engine holds the surface; receives the init/recover ms.
     *  `false`: this generation is over, a crash has begun the next one. */
    onReady: (generation: number, initMs: number) => Promise<boolean>;
    /** Issues #1098 / #1135 - the engine did not start (its file could not be
     *  fetched), the first one or the one after a crash. */
    onStartFailed: (generation: number, error: unknown) => void;
}

/** Whether the browser has something to show on `canvas`: the paper under a painted
 *  page is opaque. */
function showsPaper(canvas: HTMLCanvasElement, scratch: CanvasRenderingContext2D): boolean {
    scratch.clearRect(0, 0, 1, 1);
    scratch.drawImage(canvas, 0, 0, 1, 1, 0, 0, 1, 1);
    return scratch.getImageData(0, 0, 1, 1).data[3] !== 0;
}

const windowInView = (): Promise<void> =>
    new Promise((seen) => {
        if (document.visibilityState === 'visible') seen();
        else document.addEventListener('visibilitychange', () => seen(), { once: true });
    });

export function EditorCanvas(props: EditorCanvasProps) {
    let canvasRef: HTMLCanvasElement | undefined;
    let gone = false;
    let resizeObserver: ResizeObserver | undefined;
    let detachPointer: (() => void) | undefined;
    let detachViewport: (() => void) | undefined;

    /* Issue #1458 - the first page is painted: is it to be seen? The other pages of
       a session that was brought back are painted in the same moment. */
    const lookAtThePages = async (canvas: HTMLCanvasElement): Promise<void> => {
        const pages = canvas.closest('.editor-pages') ?? canvas.parentElement!;
        const scratch = document.createElement('canvas');
        scratch.width = 1;
        scratch.height = 1;
        const ctx = scratch.getContext('2d', { willReadFrequently: true });
        if (!ctx) return;
        const shown = await untilShown({
            shows: () =>
                [...pages.querySelectorAll<HTMLCanvasElement>('canvas.editor-canvas')].every(
                    (page) => showsPaper(page, ctx),
                ),
            repaint: () => props.client.reshowPages(),
            inView: windowInView,
            gone: () => gone,
        }).catch(() => 0); /* A crash: the next generation looks for itself. */
        if (shown === undefined) console.error('[boot] the browser does not show the pages');
        else if (shown > 0) console.info(`[boot] the pages were painted ${shown + 1} times`);
    };

    onMount(async () => {
        const canvas = canvasRef!;

        /* Size the backing store in device pixels so text stays crisp on
           high-DPI displays; CSS holds the element at the page card's
           size. Issue #280 — the card is already at the engine's zoom
           (a recovery at 150 % mounts a 150 % card), and `deviceRatio`
           is the device-px-per-CSS-px ratio the engine paints at. */
        const dpr = deviceRatio();
        canvas.width = Math.max(1, Math.round(canvas.clientWidth * dpr));
        canvas.height = Math.max(1, Math.round(canvas.clientHeight * dpr));

        const offscreen = canvas.transferControlToOffscreen();

        const t0 = performance.now();
        try {
            if (props.generation === 0) await props.client.init(offscreen);
            else await props.client.recover(offscreen);
            const initMs = performance.now() - t0;
            if (!(await props.onReady(props.generation, initMs))) return;
        } catch (e: unknown) {
            props.onStartFailed(props.generation, e);
            return;
        }
        void lookAtThePages(canvas);

        /* Audit gap C.H1 — feed the engine's lazy-layout band. Scroll +
           viewport-resize ticks are rAF-coalesced into a `SET_VIEWPORT`
           carrying the visible rect in document-relative device px
           (origin = this page-0 canvas's top-left). When the visible
           bottom nears the laid-out tail, `EXPAND_LAYOUT` forces a paint
           that extends the band — its `target_y` is layout pt at
           scale = 1 (the engine multiplies by its own scale). */
        const scroller = canvas.closest('.editor-viewport');
        let rafId = 0;
        let expandedToPt = 0;
        const pushViewport = (): void => {
            rafId = 0;
            if (!scroller) return;
            /* Issue #280 — engine device px per CSS px at the current
               zoom (`devicePixelRatio` until the paint-scale cap). */
            const dpr = deviceRatio();
            const r = canvas.getBoundingClientRect();
            const v = scroller.getBoundingClientRect();
            const rect = {
                x: (v.left - r.left) * dpr,
                y: (v.top - r.top) * dpr,
                w: scroller.clientWidth * dpr,
                h: scroller.clientHeight * dpr,
            };
            void props.client.dispatch({ type: 'SET_VIEWPORT', rect });
            /* Issue #280 — the engine's EFFECTIVE scale includes the zoom;
               `dpr × 4/3` alone mis-sized the expand band at any zoom ≠ 1. */
            const scale = paintScale();
            const laidOutPt = props.store.documentHeight() / scale;
            const bottomPt = (rect.y + rect.h) / scale;
            const targetPt = bottomPt + 2 * PAGE_H_PT;
            /* Skip when the paginator already exhausted every block, laid
               out past the buffered target, or an equal-or-deeper expand
               is in flight — a redundant EXPAND_LAYOUT still repaints. */
            if (
                !props.store.isFullLayout() &&
                bottomPt + PAGE_H_PT > laidOutPt &&
                targetPt > laidOutPt &&
                targetPt > expandedToPt
            ) {
                expandedToPt = targetPt;
                void props.client.dispatch({ type: 'EXPAND_LAYOUT', target_y: targetPt });
            }
        };
        const schedule = (): void => {
            if (rafId === 0) rafId = requestAnimationFrame(pushViewport);
        };
        /* Issue #51 — the engine restarts its lazy band at the cold-open
           target on a document swap, so this monotone high-water mark
           must restart too. Left stale (doc A scrolled deep, then doc B
           opened), the `targetPt > expandedToPt` guard above would
           suppress every scroll-driven EXPAND_LAYOUT for doc B in a
           browse-only session, truncating it at the cold-open band.
           Issue #399 — File > New / Close swap it too. */
        const unsubDocSwap = onDocumentSwap(props.client, () => {
            expandedToPt = 0;
            schedule();
        });
        scroller?.addEventListener('scroll', schedule, { passive: true });
        resizeObserver = new ResizeObserver(schedule);
        resizeObserver.observe(scroller ?? canvas);
        /* Issue #280 — a zoom resizes the page column (not the scroller):
           75 % brings more pages into view, which must extend the band. */
        const pagesEl = canvas.closest('.editor-pages');
        if (pagesEl) resizeObserver.observe(pagesEl);
        schedule();
        detachViewport = () => {
            if (rafId !== 0) cancelAnimationFrame(rafId);
            scroller?.removeEventListener('scroll', schedule);
            unsubDocSwap();
        };

        /* §7 — pointer → engine hit-testing. Pointer events still fire on a
           canvas whose drawing surface has been transferred to the worker.
           Phase 6c — page 0; clicks dispatch
           `HIT_TEST_IN_PAGE { page: 0, at: local }`. */
        detachPointer = attachPointer(canvas, props.client, 0);
    });

    /* Phase 6c — multi-canvas DOM: each `.editor-page` element is sized
       from the engine's page geometry (issue #280 — zoom-aware), and the
       canvas inside fills it. No more growing `min-height`
       per paginated page — multi-page documents grow by mounting
       more `<canvas>` elements (see `ExtraPageCanvas`), not by
       stretching one. The `documentHeight` signal is now informational
       only (telemetry, scroll bookkeeping). */
    createEffect(() => {
        /* read-only subscription so the canvas mounts react to layout
           reconfigurations triggered by section changes. No-op body. */
        void props.store.documentHeight();
    });

    onCleanup(() => {
        gone = true;
        resizeObserver?.disconnect();
        detachViewport?.();
        detachPointer?.();
    });

    /* No `tabindex` — a focusable canvas would steal focus from the hidden
       textarea on click, killing keyboard input. The textarea owns focus. */
    return <canvas ref={canvasRef} class="editor-canvas" />;
}
