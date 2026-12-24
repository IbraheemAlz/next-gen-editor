/* Issue #44 — interactive image resize handles.
 * Issue #69 — body-drag repositioning of FLOATING images.
 * Issue #82 — the image toolbar (`@nge/ui` `ImageWrapPicker`) floats just
 * above the selected picture; it reads the engine-reported wrap mode from
 * `ImageRectCss.wrap` and dispatches `SET_IMAGE_WRAP`.
 *
 * When an inline image is selected (`store.selectedImage()`, the engine's
 * object selection, issue #1024), this overlay draws a bounding outline
 * plus 8 resize handles positioned in the page's LOCAL coordinate space
 * (same per-page overlay pattern as PageSelectionOverlay). Dragging a
 * handle resizes the image live:
 *
 *   - The overlay optimistically restyles itself each pointermove for
 *     smooth feedback, anchored at the image's top-left (matching how the
 *     engine re-lays-out an inline image — the anchor byte is fixed, the
 *     box grows right/down).
 *   - New EMU is a pure CSS-px ratio of the current extent
 *     (`newEmu = emu × newPx / oldPx`) — zoom / DPR independent, using the
 *     `width_emu`/`height_emu` the engine ships in each `ImageRect`.
 *   - Engine dispatches are coalesced to one per animation frame; the
 *     final size is flushed synchronously on pointerup.
 *
 * Corner handles keep aspect ratio; edge handles stretch a single axis.
 *
 * Floating images (`ImageRectCss.floating`, a `<wp:anchor>` picture) also
 * get a body-drag layer: pressing inside the outline and dragging moves
 * the outline optimistically, and pointerup commits ONE `MOVE_IMAGE` with
 * the new frame-relative offsets in EMU — `(newOrigin - frameOrigin) ×
 * widthEmu / rect.w`, the same zoom / DPR-free ratio the resize path
 * uses, so the shell never reconstructs the layout scale chain. Inline
 * images have no body layer (their sentinel flows with the text; a press
 * on the body still reaches the canvas and keeps the image selected).
 *
 * Issue #206 — pictures inside text-box stories (and inside a box nested
 * in one) are listed by the same query with their `story` chain; every
 * command below hands that chain back, so selection, drag, resize and
 * the wrap picker work on them exactly as on body pictures.
 *
 * Issue #191 — a turned picture: `rect` is its UNROTATED frame, so the
 * outline, the handles and the body layer turn with it (one CSS rotation
 * about the centre, `ImageRectCss.rotationDeg`), a handle's drag is read
 * along the frame's own axes, and the toolbar stays upright above the
 * bounding box. The commands keep their meaning: a resize sets the
 * unrotated extent, a move the frame's offset — crop and rotation are not
 * touched. */
import { For, Show, createSignal } from 'solid-js';
import { createEditorState } from '@nge/core';
import { ImageWrapPicker } from '@nge/ui';
import type { EngineClient } from '../engine/engine-client';
import {
    alongFrame,
    frameBounds,
    handleCursor,
    resizedFrame,
    type FrameRect,
} from '../input/picture-frame';
import { sameImageAddr, type EngineStore, type ImageRectCss } from '../state/engine-store';

interface HandleDef {
    id: string;
    /** Fractional position within the rect (0..1). */
    fx: number;
    fy: number;
    /** How a pointer delta maps onto width/height change. */
    dw: number;
    dh: number;
    corner: boolean;
}

const HANDLES: HandleDef[] = [
    { id: 'nw', fx: 0, fy: 0, dw: -1, dh: -1, corner: true },
    { id: 'n', fx: 0.5, fy: 0, dw: 0, dh: -1, corner: false },
    { id: 'ne', fx: 1, fy: 0, dw: 1, dh: -1, corner: true },
    { id: 'e', fx: 1, fy: 0.5, dw: 1, dh: 0, corner: false },
    { id: 'se', fx: 1, fy: 1, dw: 1, dh: 1, corner: true },
    { id: 's', fx: 0.5, fy: 1, dw: 0, dh: 1, corner: false },
    { id: 'sw', fx: 0, fy: 1, dw: -1, dh: 1, corner: true },
    { id: 'w', fx: 0, fy: 0.5, dw: -1, dh: 0, corner: false },
];

const MIN_PX = 12;

const boxStyle = (r: FrameRect): Record<'left' | 'top' | 'width' | 'height', string> => ({
    left: `${r.x}px`,
    top: `${r.y}px`,
    width: `${r.w}px`,
    height: `${r.h}px`,
});

export function ImageHandlesOverlay(props: {
    store: EngineStore;
    client: EngineClient;
    pageIdx: number;
}) {
    /* Issue #449 - a protected document refuses RESIZE_IMAGE / MOVE_IMAGE
       (every mode): the handles stay as the selection's outline but stop
       answering the pointer and say why, instead of ending a drag in a
       refusal toast. */
    const editorState = createEditorState();
    const refusal = () => editorState.protectionRefusal('resizeImage', 'moveImage');
    /* Optimistic size during a drag, in CSS px — null when not dragging. */
    const [liveSize, setLiveSize] = createSignal<{ w: number; h: number } | null>(null);
    /* Issue #69 — optimistic translation during a body drag (CSS px). */
    const [liveOffset, setLiveOffset] = createSignal<{ dx: number; dy: number } | null>(null);

    /** The selected image's rect, if it exists and sits on THIS page. */
    const selected = (): ImageRectCss | undefined => {
        const sel = props.store.selectedImage();
        if (!sel) return undefined;
        const top = props.store.pageTopCss(props.pageIdx);
        const bottom = top + props.store.pageHeightCss(props.pageIdx);
        return props.store
            .imageRects()
            .find(
                (im) =>
                    sameImageAddr(im, sel) &&
                    im.rect.y + im.rect.h > top &&
                    im.rect.y < bottom,
            );
    };

    /** Local-page CSS box for the outline + handles (optimistic during
     *  drag): the picture's unrotated frame and its clockwise rotation. */
    const box = (): { frame: FrameRect; deg: number } | undefined => {
        const im = selected();
        if (!im) return undefined;
        const live = liveSize();
        const off = liveOffset();
        const at = live
            ? resizedFrame(im.rect, im.rotationDeg, live.w, live.h, im.floating)
            : im.rect;
        return {
            frame: {
                x: at.x + (off ? off.dx : 0),
                y: at.y - props.store.pageTopCss(props.pageIdx) + (off ? off.dy : 0),
                w: at.w,
                h: at.h,
            },
            deg: im.rotationDeg,
        };
    };

    /** Issue #69 — body drag of a floating image: move, then commit ONE
     *  `MOVE_IMAGE` on release (one undo entry, like the resize path). */
    const startMove = (e: PointerEvent): void => {
        const im = selected();
        if (!im || !im.floating || refusal() !== undefined) return;
        e.preventDefault();
        e.stopPropagation();
        const addr = { path: im.path, at: im.at, story: im.story };
        const startX = e.clientX;
        const startY = e.clientY;
        /* px → EMU: the image's own extent gives the exact ratio. */
        const emuPerPx = im.widthEmu / Math.max(1, im.rect.w);
        let dx = 0;
        let dy = 0;
        const target = e.currentTarget as HTMLElement;
        try {
            target.setPointerCapture(e.pointerId);
        } catch {
            /* non-fatal — the window listeners below still fire */
        }
        const onMove = (ev: PointerEvent): void => {
            dx = ev.clientX - startX;
            dy = ev.clientY - startY;
            setLiveOffset({ dx, dy });
        };
        const onUp = (ev: PointerEvent): void => {
            try {
                target.releasePointerCapture?.(ev.pointerId);
            } catch {
                /* capture may never have been granted — ignore */
            }
            window.removeEventListener('pointermove', onMove);
            window.removeEventListener('pointerup', onUp);
            setLiveOffset(null);
            if (dx === 0 && dy === 0) return; // a plain click keeps the selection
            /* New top-left, frame-relative, in CSS px → EMU. */
            const offXPx = im.rect.x + dx - im.frameX;
            const offYPx = im.rect.y + dy - im.frameY;
            void props.client
                .dispatch({
                    type: 'MOVE_IMAGE',
                    path: addr.path,
                    at: addr.at,
                    offset_h_emu: Math.round(offXPx * emuPerPx),
                    offset_v_emu: Math.round(offYPx * emuPerPx),
                    story: addr.story,
                })
                .catch((err: unknown) => console.error('moveImage failed', err));
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
    };

    const startDrag = (handle: HandleDef, e: PointerEvent): void => {
        e.preventDefault();
        e.stopPropagation();
        const im = selected();
        if (!im || refusal() !== undefined) return;
        /* Capture the resize address up front — a mid-drag refresh must
           not repoint the commit at a different image. */
        const addr = { path: im.path, at: im.at, story: im.story };
        const startX = e.clientX;
        const startY = e.clientY;
        const startW = im.rect.w;
        const startH = im.rect.h;
        const emuW = im.widthEmu;
        const emuH = im.heightEmu;
        const degrees = im.rotationDeg;
        const aspect = startH / Math.max(1, startW);
        /* Issue #860 - a horizontal line is thinner than the smallest picture:
           a corner drag must not make it thicker. */
        const minW = Math.min(MIN_PX, startW);
        const minH = Math.min(MIN_PX, startH);
        /* Last computed target extent (EMU). The engine is dispatched
           ONCE, on pointerup — every animation frame would otherwise push
           its own UndoStack snapshot (~60/s), flooding the bounded (100)
           undo history and destroying pre-drag edits. The overlay's
           `liveSize` gives smooth feedback during the drag; the canvas
           image commits on release. */
        let targetEmuW = emuW;
        let targetEmuH = emuH;
        const target = e.currentTarget as HTMLElement;
        /* Pointer capture keeps move/up events flowing to the handle even
           when the cursor leaves it mid-drag. Guarded — a synthetic event
           (or a browser that rejects the id) must not abort the drag
           wiring below. */
        try {
            target.setPointerCapture(e.pointerId);
        } catch {
            /* non-fatal — the window listeners below still fire */
        }

        const onMove = (ev: PointerEvent): void => {
            /* Issue #191 — along the picture's own width and height. */
            const { dx, dy } = alongFrame(ev.clientX - startX, ev.clientY - startY, degrees);
            let newW = Math.max(minW, startW + handle.dw * dx);
            let newH = Math.max(minH, startH + handle.dh * dy);
            if (handle.corner) {
                /* Aspect-locked: width drives height. */
                newH = Math.max(minH, newW * aspect);
            } else if (handle.dw === 0) {
                newW = startW; // pure vertical handle
            } else if (handle.dh === 0) {
                newH = startH; // pure horizontal handle
            }
            setLiveSize({ w: newW, h: newH });
            targetEmuW = Math.max(1, Math.round((emuW * newW) / Math.max(1, startW)));
            targetEmuH = Math.max(1, Math.round((emuH * newH) / Math.max(1, startH)));
        };
        const onUp = (ev: PointerEvent): void => {
            try {
                target.releasePointerCapture?.(ev.pointerId);
            } catch {
                /* capture may never have been granted — ignore */
            }
            window.removeEventListener('pointermove', onMove);
            window.removeEventListener('pointerup', onUp);
            setLiveSize(null);
            /* Commit the drag as ONE resize (one undo entry). Skip the
               no-op case where the size never changed. */
            if (targetEmuW !== emuW || targetEmuH !== emuH) {
                void props.client
                    .dispatch({
                        type: 'RESIZE_IMAGE',
                        path: addr.path,
                        at: addr.at,
                        width_emu: targetEmuW,
                        height_emu: targetEmuH,
                        story: addr.story,
                    })
                    .catch((err: unknown) => console.error('resizeImage failed', err));
            }
        };
        /* Listen on window so the drag survives the cursor leaving the
           handle, independent of whether pointer capture was granted. */
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
    };

    return (
        <Show when={box()}>
            {(b) => (
                <>
                    {/* Issue #82 — the image toolbar: the wrap picker rides
                        just above the selected picture (hidden mid-drag).
                        Issue #191 — above its bounding box, never turned. */}
                    <Show when={!liveSize() && !liveOffset()}>
                        <div
                            class="image-toolbar-anchor"
                            style={boxStyle(frameBounds(b().frame, b().deg))}
                        >
                            <div class="image-toolbar">
                                <ImageWrapPicker
                                    image={() => {
                                        const im = selected();
                                        return im && {
                                            path: im.path,
                                            at: im.at,
                                            floating: im.floating,
                                            wrap: im.wrap,
                                            story: im.story,
                                        };
                                    }}
                                />
                            </div>
                        </div>
                    </Show>
                    <div
                        class="image-handles"
                        data-locked={refusal() !== undefined ? 'true' : 'false'}
                        style={{
                            ...boxStyle(b().frame),
                            transform: b().deg === 0 ? undefined : `rotate(${b().deg}deg)`,
                        }}
                    >
                        <Show when={selected()?.floating}>
                            <div
                                class="image-body-drag"
                                title={
                                    refusal()?.title ?? 'Drag to reposition the floating image'
                                }
                                onPointerDown={startMove}
                            />
                        </Show>
                        <For each={HANDLES}>
                            {(handle) => (
                                <div
                                    class={`image-handle image-handle--${handle.id}`}
                                    title={refusal()?.title}
                                    style={{
                                        left: `${handle.fx * 100}%`,
                                        top: `${handle.fy * 100}%`,
                                        cursor:
                                            refusal() !== undefined
                                                ? 'not-allowed'
                                                : handleCursor(handle.fx, handle.fy, b().deg),
                                    }}
                                    onPointerDown={(e) => startDrag(handle, e)}
                                />
                            )}
                        </For>
                    </div>
                </>
            )}
        </Show>
    );
}
