/* The selected picture's outline and handles, in the page's own coordinates
 * (one overlay per page, like `PageSelectionOverlay`).
 *
 * Every drag restyles this overlay only and commits ONE command on release,
 * one undo step: the engine's history is bounded, a command per frame would
 * push everything else out of it. New sizes and distances are ratios of the
 * EMU the engine reports with each picture, so zoom and device pixels never
 * come in.
 *
 *   - A corner handle keeps the proportions, an edge handle stretches one
 *     side. The opposite edge stays where it is (issue #853); a picture in
 *     the line of text has no choice, it grows from its place in the line.
 *   - The round handle above the frame turns the picture, in steps of 15
 *     degrees with Shift; a shape, a line and a group too (issue #1099).
 *   - A floating picture (issue #69) is moved by its body, a floating text box
 *     (issue #167) by its border: a press inside it is for its text. The press
 *     that selects one of them moves it too (`object-grab.ts`). An inline one
 *     has no body layer: a press on it reaches the canvas and keeps it
 *     selected.
 *   - One small button, "Layout options", stands outside its upper right
 *     corner, as in Word; every other tool is on the ribbon's Picture tab. It
 *     goes while something is dragged or cropped.
 *   - With the formatting marks shown (issue #1261), a floating object has a
 *     small anchor beside the paragraph it belongs to.
 *
 * Issue #191 — `rect` is the picture's UNROTATED frame: outline, handles and
 * body layer turn with it (one CSS rotation about the centre), and a drag is
 * read along the frame's own axes.
 *
 * Issue #206 — a picture inside a text box carries its `story` chain; every
 * command hands it back. */
import { For, Show, createSignal, onCleanup } from 'solid-js';
import { createEditorState, t } from '@nge/core';
import { formattingMarksShown, Icon, LayoutOptionsButton } from '@nge/ui';
import { DEGREE, inOneTurn } from '@nge/ui/picture-model';
import { pictureToolsFor } from '@nge/ui/picture-tools';
import type { EngineClient } from '../engine/engine-client';
import {
    alongFrame,
    boundsWithKnob,
    frameBounds,
    handleCursor,
    offsetAfter,
    resizedAbout,
    resizedFrame,
    turnedTo,
    type FrameRect,
} from '../input/picture-frame';
import { holdBeside } from '../input/text-over';
import { sameImageAddr, type EngineStore, type ImageRectCss } from '../state/engine-store';
import { ANCHOR, anchorPlace } from '../state/object-anchor';
import type { CropMode } from '../state/picture-crop-mode';
import { onGrab } from '../state/object-grab';
import { emuPerPx, pictureKey } from '../state/picture-desk';
import { CropOverlay } from './CropOverlay';
import { boxStyle, onPage } from './overlay-box';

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

/** Travel (CSS px) up to which the press that selects an object is a click. */
const CLICK_SLOP_PX = 4;

/** The side of the button "Layout options" and its distance from the picture,
 *  CSS px. */
const OPTIONS = 32;
const OPTIONS_GAP = 8;

/** A press on the overlay is the overlay's alone. */
function own(e: PointerEvent): void {
    e.preventDefault();
    e.stopPropagation();
}

/** Follows the pointer until it is released, wherever it goes. `onEnd` hears
 *  whether it was let go of or taken away by the browser. */
function follow(
    e: PointerEvent,
    onMove: (ev: PointerEvent) => void,
    onEnd: (released: boolean) => void,
): void {
    const target = e.currentTarget as HTMLElement;
    try {
        /* Guarded: a synthetic event, or a browser that rejects the id, must
           not stop the drag; the window listeners below hear it either way. */
        target.setPointerCapture(e.pointerId);
    } catch {
        /* non-fatal */
    }
    const end = (ev: PointerEvent): void => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', end);
        window.removeEventListener('pointercancel', end);
        onEnd(ev.type === 'pointerup');
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
}

export function ImageHandlesOverlay(props: {
    store: EngineStore;
    client: EngineClient;
    crop: CropMode;
    pageIdx: number;
}) {
    const tools = pictureToolsFor(props.client);
    /* Issue #449 - a protected document refuses these commands (every mode):
       the handles stay as the selection's outline but stop answering the
       pointer and say why, instead of ending a drag in a refusal toast. */
    const editorState = createEditorState();
    const refusal = () =>
        editorState.protectionRefusal('resizeImage', 'moveImage', 'setImageFraming');
    /* What a drag shows until its command is answered: the frame it has come
       to (document CSS px) and the turn. */
    const [live, setLive] = createSignal<{ frame: FrameRect; deg: number } | null>(null);
    const [turning, setTurning] = createSignal(false);

    /** The selected image's rect, if it exists and sits on THIS page. */
    const selected = (): ImageRectCss | undefined => {
        const sel = props.store.selectedImage();
        return sel
            ? props.store
                  .imageRects()
                  .find((im) => sameImageAddr(im, sel) && onPage(props.store, props.pageIdx, im.rect))
            : undefined;
    };

    const onThisPage = (r: FrameRect): FrameRect => ({
        ...r,
        y: r.y - props.store.pageTopCss(props.pageIdx),
    });

    /** The picture's unrotated frame and its clockwise rotation, as dragged. */
    const box = (): { frame: FrameRect; deg: number } | undefined => {
        const im = selected();
        if (!im || props.crop.session()) return undefined;
        const at = live() ?? { frame: im.rect, deg: im.rotationDeg };
        return { frame: onThisPage(at.frame), deg: at.deg };
    };

    /** Where "Layout options" stands: right of the picture as it is seen; one
     *  that reaches the page's edge has it above its corner. */
    const optionsAt = (): { x: number; y: number } | undefined => {
        const im = selected();
        if (!im || live() || props.crop.session()) return undefined;
        const seen = frameBounds(onThisPage(im.rect), im.rotationDeg);
        const beside = seen.x + seen.w + OPTIONS_GAP;
        const last = props.store.pageCardCss(props.pageIdx).w - OPTIONS;
        return beside <= last
            ? { x: beside, y: seen.y }
            : { x: last, y: seen.y - OPTIONS - OPTIONS_GAP };
    };

    /** Issue #123 — the letters over an object behind the text stay the
     *  text's while it is selected. A text box has its border's own shape. */
    const hold = (): string | undefined => {
        const im = selected();
        return im && !im.textBox ? holdBeside(im.rect, im.rotationDeg, im.textOver) : undefined;
    };

    /** Where the anchor stands: the caret of an object that is selected is in
     *  the paragraph the object belongs to. */
    const anchorAt = (): { x: number; y: number } | undefined => {
        if (!formattingMarksShown() || !selected()?.floating || props.crop.session()) return undefined;
        const line = props.store.caret();
        const area = editorState.sectionGeometry();
        if (!line || !area || !onPage(props.store, props.pageIdx, line)) return undefined;
        const rtl = editorState.paragraphDirection() === 'Rtl';
        return anchorPlace(area, onThisPage(line), rtl, props.store.pageCardCss(props.pageIdx).w);
    };

    /* Only the main button drags. On Linux and Mac the page's menu is there
       while the right one is still down, and the pointer moves on to it. */
    /** `slop`: the travel that is still no drag. */
    const startMove = (e: PointerEvent, slop = 0): void => {
        const im = selected();
        if (e.button !== 0 || !im || !im.floating || refusal() !== undefined) return;
        const per = emuPerPx(im);
        const offset = (ev: PointerEvent) => ({
            dx: ev.clientX - e.clientX,
            dy: ev.clientY - e.clientY,
        });
        let moved = { dx: 0, dy: 0 };
        let dragged = slop === 0;
        follow(
            e,
            (ev) => {
                const to = offset(ev);
                dragged ||= Math.hypot(to.dx, to.dy) > slop;
                if (!dragged) return;
                moved = to;
                setLive({
                    frame: { ...im.rect, x: im.rect.x + moved.dx, y: im.rect.y + moved.dy },
                    deg: im.rotationDeg,
                });
            },
            () => {
                setLive(null);
                if (moved.dx === 0 && moved.dy === 0) return; // a plain click keeps the selection
                void props.client
                    .dispatch({
                        type: 'MOVE_IMAGE',
                        path: im.path,
                        at: im.at,
                        offset_h_emu: Math.round((im.rect.x + moved.dx - im.frameX) * per),
                        offset_v_emu: Math.round((im.rect.y + moved.dy - im.frameY) * per),
                        story: im.story,
                    })
                    .catch((err: unknown) => console.error('moveImage failed', err));
            },
        );
    };

    onCleanup(onGrab(props.pageIdx, (press) => startMove(press, CLICK_SLOP_PX)));

    const startResize = (handle: HandleDef, e: PointerEvent): void => {
        own(e);
        const im = selected();
        if (e.button !== 0 || !im || refusal() !== undefined) return;
        const { w, h } = im.rect;
        const degrees = im.rotationDeg;
        const aspect = h / Math.max(1, w);
        /* Issue #860 - a horizontal line is thinner than the smallest picture:
           a corner drag must not make it thicker. */
        const minW = Math.min(MIN_PX, w);
        const minH = Math.min(MIN_PX, h);
        const place = (nw: number, nh: number): FrameRect =>
            im.floating
                ? resizedAbout(im.rect, degrees, nw, nh, 1 - handle.fx, 1 - handle.fy)
                : resizedFrame(im.rect, degrees, nw, nh, false);
        let now: FrameRect = im.rect;
        follow(
            e,
            (ev) => {
                /* Issue #191 — along the picture's own width and height. */
                const { dx, dy } = alongFrame(
                    ev.clientX - e.clientX,
                    ev.clientY - e.clientY,
                    degrees,
                );
                const nw = handle.dw === 0 ? w : Math.max(minW, w + handle.dw * dx);
                /* Aspect-locked: width drives height. */
                const nh = handle.corner
                    ? Math.max(minH, nw * aspect)
                    : handle.dh === 0
                      ? h
                      : Math.max(minH, h + handle.dh * dy);
                now = place(nw, nh);
                setLive({ frame: now, deg: degrees });
            },
            () => {
                setLive(null);
                const size = {
                    width_emu: Math.max(1, Math.round((im.widthEmu * now.w) / Math.max(1, w))),
                    height_emu: Math.max(1, Math.round((im.heightEmu * now.h) / Math.max(1, h))),
                };
                if (size.width_emu === im.widthEmu && size.height_emu === im.heightEmu) return;
                const picture = tools.picture();
                const offset =
                    im.floating && picture?.key === pictureKey(im)
                        ? offsetAfter(picture, emuPerPx(im), im.rect, now)
                        : undefined;
                if (offset) {
                    void tools.change({ size, offset });
                    return;
                }
                void props.client
                    .dispatch({
                        type: 'RESIZE_IMAGE',
                        path: im.path,
                        at: im.at,
                        ...size,
                        story: im.story,
                    })
                    .catch((err: unknown) => console.error('resizeImage failed', err));
            },
        );
    };

    const startTurn = (e: PointerEvent): void => {
        const im = selected();
        const frame = (e.currentTarget as HTMLElement).parentElement?.getBoundingClientRect();
        if (e.button !== 0 || !im || !frame || refusal() !== undefined) return;
        own(e);
        const centre = { x: frame.left + frame.width / 2, y: frame.top + frame.height / 2 };
        const seen = (ev: PointerEvent) => ({
            dx: ev.clientX - centre.x,
            dy: ev.clientY - centre.y,
        });
        const from = seen(e);
        let degrees = im.rotationDeg;
        setTurning(true);
        follow(
            e,
            (ev) => {
                degrees = turnedTo(im.rotationDeg, from, seen(ev), ev.shiftKey);
                setLive({ frame: im.rect, deg: degrees });
            },
            () => {
                setLive(null);
                setTurning(false);
                const picture = tools.picture();
                if (degrees === im.rotationDeg || picture?.key !== pictureKey(im)) return;
                void tools.change({
                    framing: { ...picture.framing, rotation: inOneTurn(degrees * DEGREE) },
                });
            },
        );
    };

    return (
        <>
            <CropOverlay mode={props.crop} store={props.store} pageIdx={props.pageIdx} />
            <Show when={anchorAt()}>
                {(at) => (
                    <div
                        class="object-anchor"
                        aria-hidden="true"
                        style={boxStyle({ ...at(), w: ANCHOR, h: ANCHOR })}
                    >
                        <Icon name="anchor" />
                    </div>
                )}
            </Show>
            <Show when={optionsAt()}>
                {(at) => (
                    <div
                        class="image-options"
                        style={{ left: `${at().x}px`, top: `${at().y}px` }}
                    >
                        <LayoutOptionsButton />
                    </div>
                )}
            </Show>
            <Show when={box()}>
                {(b) => (
                    <>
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
                                    classList={{ 'image-body-drag--border': selected()?.textBox }}
                                    title={
                                        refusal()?.title ??
                                        t(
                                            selected()?.textBox
                                                ? 'Drag to move the text box'
                                                : 'Drag to reposition the floating image',
                                        )
                                    }
                                    style={{ 'clip-path': hold() }}
                                    onPointerDown={(e) => {
                                        own(e);
                                        startMove(e);
                                    }}
                                />
                            </Show>
                            <Show when={selected()?.canTurn && refusal() === undefined}>
                                <div
                                    class="image-rotate"
                                    title={t('Drag to rotate. Hold Shift for steps of 15°.')}
                                    onPointerDown={startTurn}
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
                                                    : handleCursor(
                                                          handle.fx,
                                                          handle.fy,
                                                          b().deg,
                                                      ),
                                        }}
                                        onPointerDown={(e) => startResize(handle, e)}
                                    />
                                )}
                            </For>
                        </div>
                        <Show when={turning()}>
                            <div
                                class="image-angle-anchor"
                                style={boxStyle(boundsWithKnob(b().frame, b().deg))}
                            >
                                <div class="image-angle">{`${b().deg}°`}</div>
                            </div>
                        </Show>
                    </>
                )}
            </Show>
        </>
    );
}
