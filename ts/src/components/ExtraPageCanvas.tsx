/* Phase 6c — multi-canvas DOM page card.
 *
 * One `<canvas>` per paginated page beyond the first. Mounts a fresh
 * `OffscreenCanvas` (~595 × 842 layout pt → 794 × 1123 CSS px = well
 * inside Safari's 4096 px and Chrome's 32 k canvas size limits) and
 * transfers it to the worker via `EngineClient.registerPageCanvas`.
 * The engine paints page `idx` into THIS canvas at the next render.
 *
 * Issue #922 — the card is always there; its canvas and overlays only while
 * the page is `mounted` (`state/mounted-pages.ts`). Taking them out gives the
 * surface back to the worker, which frees its pixels.
 *
 * Page 0's canvas is the boot canvas (handled by `EditorCanvas` so the
 * one-time `client.init()` flow stays linear). Pages 1+ instantiate
 * this component. DevTools picks each one out as a distinct DOM
 * element — clicking a page in the inspector highlights only that
 * page, never the full document. */
import { Show, createSignal, onCleanup, onMount } from 'solid-js';
import type { EngineClient } from '../engine/engine-client';
import { deviceRatio, type EngineStore } from '../state/engine-store';
import type { CropMode } from '../state/picture-crop-mode';
import { attachPointer } from '../input/pointer';
import { PageSelectionOverlay } from './PageSelectionOverlay';
import { CaretOverlay } from './CaretOverlay';
import { DropCaretOverlay } from './DropCaretOverlay';
import { ImageHandlesOverlay } from './ImageHandlesOverlay';
import { StoryModeOverlay } from './StoryModeOverlay';
import { TableLinesOverlay } from './TableLinesOverlay';
import {
    ChangeBars,
    CommentHighlights,
    ContentControls,
    EquationFrame,
    FindHighlights,
} from '@nge/ui';

export interface ExtraPageCanvasProps {
    client: EngineClient;
    store: EngineStore;
    crop: CropMode;
    pageIdx: number;
}

export function ExtraPageCanvas(props: ExtraPageCanvasProps & { mounted: boolean }) {
    /* A press keeps its page: the pointer is captured by the canvas (or a
       picture's handle) while the drag scrolls the page out of view. */
    const [pressed, setPressed] = createSignal(false);
    const press = (): void => {
        const release = (): void => {
            window.removeEventListener('pointerup', release);
            window.removeEventListener('pointercancel', release);
            setPressed(false);
        };
        window.addEventListener('pointerup', release);
        window.addEventListener('pointercancel', release);
        setPressed(true);
    };
    return (
        <div
            class="editor-page"
            data-page-index={props.pageIdx}
            ref={(card) => card.addEventListener('pointerdown', press, true)}
            style={{
                /* Issue #280 — sized from the engine's page geometry, so
                   zoom (and a landscape section) resizes the card. */
                width: `${props.store.pageCardCss(props.pageIdx).w}px`,
                height: `${props.store.pageCardCss(props.pageIdx).h}px`,
            }}
        >
            <Show when={props.mounted || pressed()}>
                <PageContent
                    client={props.client}
                    store={props.store}
                    crop={props.crop}
                    pageIdx={props.pageIdx}
                />
            </Show>
        </div>
    );
}

function PageContent(props: ExtraPageCanvasProps) {
    let canvasRef: HTMLCanvasElement | undefined;
    let detach: (() => void) | undefined;

    onMount(async () => {
        const canvas = canvasRef!;
        /* Pre-sized to the card (already at the engine's page geometry +
           zoom, issue #280) so the transferred backing store matches the
           engine's first paint. The worker resizes per-page if the
           section's geometry differs (Phase 6 section support). */
        const dpr = deviceRatio();
        canvas.width = Math.max(1, Math.round(canvas.clientWidth * dpr));
        canvas.height = Math.max(1, Math.round(canvas.clientHeight * dpr));
        const offscreen = canvas.transferControlToOffscreen();
        detach = attachPointer(canvas, props.client, props.pageIdx);
        /* Issue #96 — this element is one-shot: a trap unmounts it (App's
           `booting` boundary) and recovery mounts a FRESH one that
           registers with the respawned worker. A registration that loses
           a race with a trap is therefore not retried here — the
           remount after recovery is the retry. */
        try {
            await props.client.registerPageCanvas(props.pageIdx, offscreen);
        } catch (e: unknown) {
            console.warn(`[page ${props.pageIdx}] canvas registration failed`, e);
        }
    });

    onCleanup(() => {
        detach?.();
        props.client.releasePageCanvas(props.pageIdx);
    });

    return (
        <>
            <canvas ref={canvasRef} class="editor-canvas" />
            {/* Issue #387 — commented text, tinted. */}
            <CommentHighlights pageIdx={props.pageIdx} />
            <FindHighlights pageIdx={props.pageIdx} />
            <ChangeBars pageIdx={props.pageIdx} />
            {/* Issue #862 — the frame, list and calendar of the control the
                caret is in. */}
            <ContentControls pageIdx={props.pageIdx} />
            <EquationFrame pageIdx={props.pageIdx} />
            <PageSelectionOverlay store={props.store} pageIdx={props.pageIdx} />
            <CaretOverlay store={props.store} pageIdx={props.pageIdx} />
            <DropCaretOverlay store={props.store} pageIdx={props.pageIdx} />
            <ImageHandlesOverlay
                store={props.store}
                client={props.client}
                crop={props.crop}
                pageIdx={props.pageIdx}
            />
            <StoryModeOverlay store={props.store} pageIdx={props.pageIdx} />
            <TableLinesOverlay pageIdx={props.pageIdx} />
        </>
    );
}
