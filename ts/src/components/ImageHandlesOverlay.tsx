/* The selected picture's outline, handles and toolbar, in the page's own
 * coordinates (one overlay per page, like `PageSelectionOverlay`).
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
 *     degrees with Shift. Only a picture that has a file can be turned.
 *   - A floating picture (issue #69) is moved by its body. An inline one has
 *     no body layer: a press on it reaches the canvas and keeps it selected.
 *   - The toolbar (issue #82, issue #853) stands above the picture's bounding
 *     box, never turned, and goes while something is dragged. While the
 *     picture is cropped (`CropOverlay`) the handles go and the toolbar stays.
 *     It never moves from under the pointer: every tool changes the box it
 *     stands above, and the second click on "Rotate right" must hit too.
 *
 * Issue #191 — `rect` is the picture's UNROTATED frame: outline, handles and
 * body layer turn with it (one CSS rotation about the centre), and a drag is
 * read along the frame's own axes.
 *
 * Issue #206 — a picture inside a text box carries its `story` chain; every
 * command hands it back. */
import {
    For,
    Show,
    createEffect,
    createSignal,
    on,
    onCleanup,
    onMount,
    type JSX,
} from 'solid-js';
import { createEditorState } from '@nge/core';
import { ImageWrapPicker, PictureTools } from '@nge/ui';
import { DEGREE, inOneTurn } from '@nge/ui/picture-model';
import { pictureToolsFor } from '@nge/ui/picture-tools';
import type { EngineClient } from '../engine/engine-client';
import { around, windowFrame } from '../input/picture-crop';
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
import { sameImageAddr, type EngineStore, type ImageRectCss } from '../state/engine-store';
import type { CropMode } from '../state/picture-crop-mode';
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

/** What the toolbar needs above the picture, CSS px; with less on the first
 *  page it hangs below. `.editor-viewport` has 40 px above that page. */
const TOOLBAR_ROOM = 88;
const ABOVE_FIRST_PAGE = 40;

/** Follows the pointer until it is released, wherever it goes. `onEnd` hears
 *  whether it was let go of or taken away by the browser. */
function follow(
    e: PointerEvent,
    onMove: (ev: PointerEvent) => void,
    onEnd: (released: boolean) => void,
): void {
    e.preventDefault();
    e.stopPropagation();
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

/** The bars above (or below) `box`, held on the page: beside a picture at the
 *  right edge they move left. */
function PictureToolbar(props: {
    box: FrameRect;
    pageWidth: number;
    below: boolean;
    onPointer: (over: boolean) => void;
    children: JSX.Element;
}) {
    let bars: HTMLDivElement | undefined;
    const [width, setWidth] = createSignal(0);
    onMount(() => {
        const seen = new ResizeObserver(() => setWidth(bars?.offsetWidth ?? 0));
        if (bars) seen.observe(bars);
        onCleanup(() => seen.disconnect());
    });
    const left = (): number =>
        Math.max(0, Math.min(props.box.x, props.pageWidth - width())) - props.box.x;
    return (
        <div
            ref={bars}
            class="image-toolbar"
            data-below={props.below ? 'true' : undefined}
            style={{ left: `${left()}px` }}
            onPointerEnter={() => props.onPointer(true)}
            onPointerLeave={() => props.onPointer(false)}
        >
            {props.children}
        </div>
    );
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

    /** What the toolbar stands above, unless something is dragged. */
    const toolbarBox = (): FrameRect | undefined => {
        const s = props.crop.session();
        if (s) {
            const frame = s.place()?.frame;
            if (!frame || s.dragging() || !selected()) return undefined;
            return onThisPage(
                frameBounds(windowFrame(frame, s.degrees, around(s.crop())), s.degrees),
            );
        }
        const im = selected();
        if (!im || live()) return undefined;
        const frame = onThisPage(im.rect);
        return im.mediaKey === ''
            ? frameBounds(frame, im.rotationDeg)
            : boundsWithKnob(frame, im.rotationDeg);
    };

    const startMove = (e: PointerEvent): void => {
        const im = selected();
        if (!im || !im.floating || refusal() !== undefined) return;
        const per = emuPerPx(im);
        const offset = (ev: PointerEvent) => ({
            dx: ev.clientX - e.clientX,
            dy: ev.clientY - e.clientY,
        });
        let moved = { dx: 0, dy: 0 };
        follow(
            e,
            (ev) => {
                moved = offset(ev);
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

    const startResize = (handle: HandleDef, e: PointerEvent): void => {
        e.preventDefault();
        e.stopPropagation();
        const im = selected();
        if (!im || refusal() !== undefined) return;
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
        if (!im || !frame || refusal() !== undefined) return;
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

    /* Where the toolbar was when the pointer came over it. */
    const [held, setHeld] = createSignal<{ key: string; box: FrameRect } | undefined>();
    const toolbarAt = (): FrameRect | undefined => {
        const box = toolbarBox();
        const im = selected();
        const h = held();
        return box && im && h?.key === pictureKey(im) ? h.box : box;
    };
    createEffect(
        on(toolbarBox, (box) => {
            if (!box) setHeld(undefined);
        }),
    );

    return (
        <>
            <CropOverlay mode={props.crop} store={props.store} pageIdx={props.pageIdx} />
            <Show when={toolbarAt()}>
                {(b) => (
                    <div class="image-toolbar-anchor" style={boxStyle(b())}>
                        <PictureToolbar
                            box={b()}
                            pageWidth={props.store.pageCardCss(props.pageIdx).w}
                            below={
                                props.pageIdx === 0 && b().y + ABOVE_FIRST_PAGE < TOOLBAR_ROOM
                            }
                            onPointer={(over) => {
                                const im = selected();
                                setHeld(over && im ? { key: pictureKey(im), box: b() } : undefined);
                            }}
                        >
                            <PictureTools />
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
                        </PictureToolbar>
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
                                    title={
                                        refusal()?.title ??
                                        'Drag to reposition the floating image'
                                    }
                                    onPointerDown={startMove}
                                />
                            </Show>
                            <Show when={selected()?.mediaKey !== '' && refusal() === undefined}>
                                <div
                                    class="image-rotate"
                                    title="Drag to rotate. Hold Shift for steps of 15°."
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
                                class="image-toolbar-anchor"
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
