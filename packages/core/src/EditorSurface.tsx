/**
 * EditorSurface — the Locked Surface.
 *
 * Owns the <canvas> + hidden <textarea>, hands the OffscreenCanvas to the
 * worker exactly once (transferControlToOffscreen() is one-shot per
 * element), and re-mounts a fresh <canvas> on crash, on which the engine
 * recovers the document (`surfaceStart.ts`). The hidden textarea
 * is the only legitimate text-input source: pointer events live on the
 * canvas; keyboard + IME events live on the textarea.
 *
 * Downstream UI cannot draw on this surface — that's the point of the
 * "Locked" half of "Locked Surface with Headless Controls".
 *
 * Pointer / IME / a11y / overlay wiring is delegated to side modules
 * (see attachPointerHandlers / attachInputHandlers / attachA11y).
 * Those modules currently live in `ts/src/input/`; the migration into
 * @nge/core is queued as a follow-up sprint.
 */
import { For, onCleanup, type Component, type JSX } from 'solid-js';
import { useEngine } from './EngineProvider';
import { createCaretReveal } from './createCaretReveal';
import { createEditorState } from './createEditorState';
import { createZoomAnchor } from './createZoomAnchor';
import { offsetInViewport, type ViewBox } from './caretReveal';
import { t } from './i18n';
import { surfaceCaretBox, surfacePages } from './surfaceMap';
import { createSurfaceStart } from './surfaceStart';
import type { Rect } from './types';

export interface EditorSurfaceProps {
    /** Logical canvas size in CSS pixels. Backing store sizes itself
     *  using devicePixelRatio. */
    width: number;
    height: number;
    /** Tested in the harness; default is `nge-editor-surface`. */
    className?: string;
    /** Forwarded to the hidden textarea — used by tests to assert focus. */
    textareaId?: string;
    /** Render-prop slot for DOM overlays (caret, selection, a11y mirror)
     *  that need to compose with the surface but never draw on the
     *  canvas itself. */
    overlays?: JSX.Element;
    /**
     * Issue #239 — a starting user-zoom fraction, dispatched as `SET_ZOOM`
     * right after `engine.init()`. The engine now queues a `SetZoom` sent
     * before its first `RenderPage` instead of dropping it (composing it
     * into the layout config the first paint builds), so this is safe
     * regardless of when the host's own boot sequence calls `RenderPage`
     * / `OpenDocument` relative to `init()`. Omit to boot at the engine's
     * default (100 %). Like the zoom a document opens with, and like a raw
     * `SET_ZOOM`, it keeps no place in the view: there is none yet.
     */
    initialZoom?: number;
    /**
     * Issue #387 — the scrolling element the surface keeps the caret
     * visible in after keyboard navigation and typing (never after a
     * pointer click), and in its place through a zoom (issue #622).
     * Defaults to the nearest `.editor-viewport` ancestor;
     * a host without one (and without this prop) gets no auto-scroll.
     */
    viewport?: () => HTMLElement | undefined;
    /** Issue #387 — set `false` to opt out of the caret auto-scroll. */
    revealCaret?: boolean;
    /** Issue #622 — `cmd.setZoom` keeps the caret, or the middle of the view,
     *  where it is; `false` for a host with a `createZoomAnchor` of its own
     *  (an engine has one, the last one mounted). Read once. */
    anchorZoom?: boolean;
    /**
     * Issue #1272 — the engine is there and has the canvas: after the first
     * start, and, `recovered`, after a crash, with the document, the selection
     * and the undo steps back (`EngineClientLike.lastRecovery` says how much of
     * it). No engine has the fonts of the one before it: a host loads them here,
     * every time (`FontRegistry.reset()`, `loadDefaults()`), and says once more
     * how large a pixel is (`SET_DEVICE_SCALE`), which paints the pages.
     */
    onStarted?: (recovered: boolean) => void;
    /**
     * Issue #1272 — there is no engine: its file did not come (offline, a
     * blocked request), or it stops in every start. After a crash the document
     * is kept, and comes back with the start that succeeds. Say so, and offer
     * `retry`, which begins again on a fresh canvas.
     */
    onStartFailed?: (error: unknown, retry: () => void) => void;
}

export const EditorSurface: Component<EditorSurfaceProps> = (props) => {
    const engine = useEngine();
    const state = createEditorState();
    let rootEl: HTMLDivElement | undefined;
    let canvasEl: HTMLCanvasElement | undefined;
    let textareaEl: HTMLTextAreaElement | undefined;

    /* Issues #387, #622 — keep the caret inside the scrolling viewport after
       keyboard navigation and typing, and where it is through a zoom. */
    const viewport = (): HTMLElement | undefined =>
        props.viewport?.() ?? rootEl?.closest<HTMLElement>('.editor-viewport') ?? undefined;
    const caretBox = (caret: Rect, view: HTMLElement): ViewBox | undefined =>
        rootEl &&
        surfaceCaretBox(
            offsetInViewport(rootEl, view),
            caret,
            state.zoom(),
            window.devicePixelRatio || 1,
        );
    createCaretReveal({ enabled: () => props.revealCaret !== false, viewport, caretBox });
    if (props.anchorZoom !== false) {
        createZoomAnchor({
            viewport,
            caretBox,
            pages: (view) =>
                rootEl ? surfacePages(offsetInViewport(rootEl, view), rootEl.offsetHeight) : [],
        });
    }

    const surface = createSurfaceStart(engine, {
        onStarted: (recovered) => {
            /* A recovered engine has the zoom it had. */
            if (!recovered && props.initialZoom !== undefined) {
                const zoom = engine.dispatch({ type: 'SET_ZOOM', scale: props.initialZoom });
                zoom.catch(() => undefined);
            }
            props.onStarted?.(recovered);
        },
        get onStartFailed() {
            return props.onStartFailed;
        },
    });

    const mount = (el: HTMLCanvasElement) => {
        canvasEl = el;
        const dpr = window.devicePixelRatio || 1;
        el.width = Math.round(props.width * dpr);
        el.height = Math.round(props.height * dpr);
        el.style.width = `${props.width}px`;
        el.style.height = `${props.height}px`;
        void surface.start(el.transferControlToOffscreen());
    };

    onCleanup(() => {
        /* No explicit teardown — the worker survives component unmount
         * until the page unloads. Components that want hard shutdown
         * call cmd.closeDocument() + dispose. */
    });

    return (
        <div
            ref={(el) => (rootEl = el)}
            class={props.className ?? 'nge-editor-surface'}
            style={{ position: 'relative' }}
        >
            {/* A new number is a new element: a canvas that was transferred
                once cannot be transferred again. */}
            <For each={[surface.generation()]}>
                {(generation) => (
                    <canvas ref={mount} data-canvas-gen={generation} style={{ display: 'block' }} />
                )}
            </For>
            <textarea
                id={props.textareaId ?? 'nge-hidden-input'}
                ref={(el) => (textareaEl = el)}
                style={{
                    position: 'absolute',
                    inset: '0',
                    opacity: '0.01',
                    /* Safari skips events on opacity:0 — keep at 0.01. */
                    'pointer-events': 'auto',
                    background: 'transparent',
                    border: 'none',
                    outline: 'none',
                    resize: 'none',
                    color: 'transparent',
                    'caret-color': 'transparent',
                }}
                spellcheck={false}
                autocomplete="off"
                aria-label={t('Editor input')}
            />
            {props.overlays}
        </div>
    );
};

/**
 * Imperative handle returned by the surface for tests + integrations
 * that need direct DOM refs. Not part of the public consumption path —
 * production code uses `useEngine()` + `createEditorCommands()`.
 */
export interface EditorSurfaceHandle {
    canvas: HTMLCanvasElement | undefined;
    textarea: HTMLTextAreaElement | undefined;
}
