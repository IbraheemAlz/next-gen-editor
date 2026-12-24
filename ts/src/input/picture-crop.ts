/* Issue #853 - the geometry of a crop: a window over the whole picture. Pure,
 * no DOM, unit-tested.
 *
 * Everything is in fractions of the frame the picture had when the crop
 * began, along that frame's own (turned) axes: (0, 0) its top-left corner,
 * (1, 1) its bottom-right. So neither the zoom nor a new layout touches a
 * crop under way. The picture's box is the whole picture AS IT IS SEEN: a
 * mirrored picture's left crop is on the right.
 *
 * Word's rules: a side handle moves one side, a corner handle two; with Ctrl
 * the opposite sides follow equally; a side pulled past the picture leaves an
 * empty margin; the picture can be moved under the window. */
import {
    MAX_SIDE_EMU,
    WHOLE,
    heldSide,
    shareLeft,
    type Framing,
} from '@nge/ui/picture-model';
import type { PictureSize } from '../engine/types';
import { alongFrame, type FrameRect } from './picture-frame';

/** A box along the start frame's axes, in fractions of that frame. */
export interface CropBox {
    l: number;
    t: number;
    r: number;
    b: number;
}

/** What a crop has come to: the part that stays, over the whole picture. */
export interface Crop {
    window: CropBox;
    picture: CropBox;
}

/** Which sides a handle moves: -1 the left / top one, 1 the right / bottom
 *  one, 0 none on that axis. */
export interface CropHandle {
    id: string;
    x: -1 | 0 | 1;
    y: -1 | 0 | 1;
}

export const CROP_HANDLES: readonly CropHandle[] = [
    { id: 'nw', x: -1, y: -1 },
    { id: 'n', x: 0, y: -1 },
    { id: 'ne', x: 1, y: -1 },
    { id: 'e', x: 1, y: 0 },
    { id: 'se', x: 1, y: 1 },
    { id: 's', x: 0, y: 1 },
    { id: 'sw', x: -1, y: 1 },
    { id: 'w', x: -1, y: 0 },
];

/** How far a crop may go, per axis, in the same fractions. */
export interface CropLimits {
    /** The narrowest window, and the least of the picture that stays in it. */
    minX: number;
    minY: number;
    /** The widest window. */
    maxX: number;
    maxY: number;
}

/** The largest margin a side can have, in pictures (the engine's bound). */
const MAX_MARGIN = 100;

/** The narrowest window a handle can be dragged to, CSS px. */
const MIN_WINDOW_PX = 12;

/** The limits for a picture of `size` shown as `frame`. */
export function cropLimits(frame: { w: number; h: number }, size: PictureSize): CropLimits {
    const least = (px: number): number => Math.min(1, MIN_WINDOW_PX / Math.max(1, px));
    return {
        minX: least(frame.w),
        minY: least(frame.h),
        maxX: Math.max(1, MAX_SIDE_EMU / Math.max(1, size.width_emu)),
        maxY: Math.max(1, MAX_SIDE_EMU / Math.max(1, size.height_emu)),
    };
}

/** The crop a picture has now: the window is its whole frame. */
export function cropOf(f: Framing): Crop {
    const [left, right] = f.flip_h ? [f.crop_right, f.crop_left] : [f.crop_left, f.crop_right];
    const [top, bottom] = f.flip_v ? [f.crop_bottom, f.crop_top] : [f.crop_top, f.crop_bottom];
    const w = 1 / shareLeft(left, right);
    const h = 1 / shareLeft(top, bottom);
    const l = ((0 - left) / WHOLE) * w;
    const t = ((0 - top) / WHOLE) * h;
    return { window: { l: 0, t: 0, r: 1, b: 1 }, picture: { l, t, r: l + w, b: t + h } };
}

/** One axis of a drag of the window's side `side` by `d`: the new
 *  `[low, high]` of the window over the picture `[pLow, pHigh]`. */
function draggedAxis(
    side: -1 | 0 | 1,
    d: number,
    both: boolean,
    [low, high]: readonly [number, number],
    [pLow, pHigh]: readonly [number, number],
    min: number,
    max: number,
): [number, number] {
    if (side === 0) return [low, high];
    const lowMoves = side < 0 || both;
    const highMoves = side > 0 || both;
    const sides = both ? 2 : 1;
    const margin = MAX_MARGIN * (pHigh - pLow);
    /* How far each moving side may go in and out; staying is always allowed. */
    const most = Math.max(
        0,
        Math.min(
            (high - low - min) / sides,
            lowMoves ? pHigh - min - low : Infinity,
            highMoves ? high - min - pLow : Infinity,
        ),
    );
    const least = Math.min(
        0,
        Math.max(
            (high - low - max) / sides,
            lowMoves ? pLow - margin - low : -Infinity,
            highMoves ? high - margin - pHigh : -Infinity,
        ),
    );
    const inward = Math.min(most, Math.max(least, side < 0 ? d : -d));
    return [lowMoves ? low + inward : low, highMoves ? high - inward : high];
}

/** `start` with `handle` dragged by `(dx, dy)` (fractions, along the frame);
 *  `both`: the opposite side follows equally (Ctrl). */
export function dragWindow(
    start: Crop,
    handle: Pick<CropHandle, 'x' | 'y'>,
    dx: number,
    dy: number,
    both: boolean,
    limits: CropLimits,
): Crop {
    const { window: w, picture: p } = start;
    const [l, r] = draggedAxis(
        handle.x, dx, both, [w.l, w.r], [p.l, p.r], limits.minX, limits.maxX,
    );
    const [t, b] = draggedAxis(
        handle.y, dy, both, [w.t, w.b], [p.t, p.b], limits.minY, limits.maxY,
    );
    return { window: { l, t, r, b }, picture: p };
}

/** `start` with the picture moved by `(dx, dy)` under its window, held so
 *  that some of it stays in there. */
export function movePicture(start: Crop, dx: number, dy: number, limits: CropLimits): Crop {
    const { window: w, picture: p } = start;
    const held = (
        d: number,
        [low, high]: readonly [number, number],
        [pLow, pHigh]: readonly [number, number],
        min: number,
    ): number => {
        const least = Math.min(0, low + min - pHigh);
        const most = Math.max(0, high - min - pLow);
        return Math.min(most, Math.max(least, d));
    };
    const x = held(dx, [w.l, w.r], [p.l, p.r], limits.minX);
    const y = held(dy, [w.t, w.b], [p.t, p.b], limits.minY);
    return {
        window: w,
        picture: { l: p.l + x, t: p.t + y, r: p.r + x, b: p.b + y },
    };
}

/** The crop as the document says it, and the size of the frame it leaves. */
export function cropResult(
    crop: Crop,
    f: Framing,
    size: PictureSize,
): { framing: Framing; size: PictureSize } {
    const { window: w, picture: p } = crop;
    const edge = (cut: number, whole: number): number => {
        const v = Math.round((cut / whole) * WHOLE);
        /* `+ 0`: no minus zero. */
        return Math.min(WHOLE, Math.max(-MAX_MARGIN * WHOLE, v)) + 0;
    };
    const left = edge(w.l - p.l, p.r - p.l);
    const right = edge(p.r - w.r, p.r - p.l);
    const top = edge(w.t - p.t, p.b - p.t);
    const bottom = edge(p.b - w.b, p.b - p.t);
    return {
        framing: {
            ...f,
            crop_left: f.flip_h ? right : left,
            crop_right: f.flip_h ? left : right,
            crop_top: f.flip_v ? bottom : top,
            crop_bottom: f.flip_v ? top : bottom,
        },
        size: {
            width_emu: heldSide(size.width_emu * (w.r - w.l)),
            height_emu: heldSide(size.height_emu * (w.b - w.t)),
        },
    };
}

/** Where the window stands on the page: the frame `r`, turned by `degrees`,
 *  once it is cropped to `window`. */
export function windowFrame(r: FrameRect, degrees: number, window: CropBox): FrameRect {
    const w = r.w * (window.r - window.l);
    const h = r.h * (window.b - window.t);
    /* The new centre from the old one, along the frame, then on the page. */
    const c = alongFrame(
        ((window.l + window.r) / 2 - 0.5) * r.w,
        ((window.t + window.b) / 2 - 0.5) * r.h,
        -degrees,
    );
    return {
        x: r.x + r.w / 2 + c.dx - w / 2,
        y: r.y + r.h / 2 + c.dy - h / 2,
        w,
        h,
    };
}

/** The box around both - what the crop covers of the page. */
export const around = (c: Crop): CropBox => ({
    l: Math.min(c.window.l, c.picture.l),
    t: Math.min(c.window.t, c.picture.t),
    r: Math.max(c.window.r, c.picture.r),
    b: Math.max(c.window.b, c.picture.b),
});

/** `box` as CSS percentages of `of` (the start frame when left out). */
export function percentOf(
    box: CropBox,
    of: CropBox = { l: 0, t: 0, r: 1, b: 1 },
): Record<'left' | 'top' | 'width' | 'height', string> {
    const [w, h] = [of.r - of.l, of.b - of.t];
    return {
        left: `${((box.l - of.l) / w) * 100}%`,
        top: `${((box.t - of.t) / h) * 100}%`,
        width: `${((box.r - box.l) / w) * 100}%`,
        height: `${((box.b - box.t) / h) * 100}%`,
    };
}
