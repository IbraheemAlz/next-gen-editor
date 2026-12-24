/* Issue #191 - a picture's frame on the page: the UNROTATED rect the engine
 * reports (`ImageRect.rect`) turned clockwise by `ImageRect.rotation_deg` about
 * its centre. Pure geometry for the hit test, the selection outline and the
 * resize handles; no DOM, unit-tested. */

import type { PictureOffset } from '../engine/types';

export interface FrameRect {
    x: number;
    y: number;
    w: number;
    h: number;
}

/** `(dx, dy)` seen from axes turned clockwise by `degrees` (y down): what a
 *  pointer move means along the turned frame's own width and height. */
export function alongFrame(dx: number, dy: number, degrees: number): { dx: number; dy: number } {
    if (degrees === 0) return { dx, dy };
    const a = (degrees * Math.PI) / 180;
    const [sin, cos] = [Math.sin(a), Math.cos(a)];
    return { dx: dx * cos + dy * sin, dy: dy * cos - dx * sin };
}

/** A frame thinner than this (CSS px) takes a press beside it: a horizontal
 *  line (issue #860) is 2 px high. */
const MIN_HIT = 8;

/** `true` when the point lies on the turned picture - not merely in the
 *  bounding box around it. */
export function onFrame(r: FrameRect, degrees: number, x: number, y: number): boolean {
    const [px, py] = [Math.max(0, MIN_HIT - r.w) / 2, Math.max(0, MIN_HIT - r.h) / 2];
    const p = alongFrame(x - (r.x + r.w / 2), y - (r.y + r.h / 2), degrees);
    /* An upright frame keeps the plain comparison (no centre round trip). */
    if (degrees === 0) {
        return (
            x >= r.x - px && x <= r.x + r.w + px && y >= r.y - py && y <= r.y + r.h + py
        );
    }
    return Math.abs(p.dx) <= r.w / 2 + px && Math.abs(p.dy) <= r.h / 2 + py;
}

/** How far from a text box's edge a press still takes hold of its border, CSS
 *  px on either side. */
export const BORDER_REACH = 4;

/** Issue #167 — which part of a text box is under the point: the border, which
 *  takes hold of the box, or the inside, which is its text's. A small box keeps
 *  half of its width and height for the text. */
export function boxPart(r: FrameRect, x: number, y: number): 'border' | 'inside' | undefined {
    const within = (outX: number, outY: number): boolean =>
        x >= r.x - outX && x <= r.x + r.w + outX && y >= r.y - outY && y <= r.y + r.h + outY;
    if (!within(BORDER_REACH, BORDER_REACH)) return undefined;
    const [inX, inY] = [Math.min(BORDER_REACH, r.w / 4), Math.min(BORDER_REACH, r.h / 4)];
    return within(-inX, -inY) ? 'inside' : 'border';
}

/** The turned frame's bounding box - what the layout reserves and what the
 *  picture's toolbar sits on. */
export function frameBounds(r: FrameRect, degrees: number): FrameRect {
    if (degrees === 0) return r;
    const a = (degrees * Math.PI) / 180;
    const [sin, cos] = [Math.abs(Math.sin(a)), Math.abs(Math.cos(a))];
    const w = r.w * cos + r.h * sin;
    const h = r.w * sin + r.h * cos;
    return { x: r.x + (r.w - w) / 2, y: r.y + (r.h - h) / 2, w, h };
}

type Size = Pick<FrameRect, 'w' | 'h'>;

/** The size of a frame whose handle is pulled by `by`, along the frame's own
 *  axes. `handle` says how each side follows; it stops at `min` and at `max`,
 *  the largest a document takes (issue #459). A corner keeps the proportions:
 *  the side that comes to its end first stops both. */
export function pulledSize(
    { w, h }: Size,
    handle: { dw: number; dh: number; corner: boolean },
    by: { dx: number; dy: number },
    min: Size,
    max: Size,
): Size {
    const within = (side: number, least: number, most: number): number =>
        Math.max(least, Math.min(most, side));
    const wide = w + handle.dw * by.dx;
    if (handle.corner) {
        const aspect = h / Math.max(1, w);
        const nw = within(wide, min.w, Math.min(max.w, max.h / aspect));
        return { w: nw, h: Math.max(min.h, nw * aspect) };
    }
    return {
        w: handle.dw === 0 ? w : within(wide, min.w, max.w),
        h: handle.dh === 0 ? h : within(h + handle.dh * by.dy, min.h, max.h),
    };
}

/** Where the frame `r` stands once it is `w x h`, until the engine has laid
 *  it out again. A floating picture is placed by its frame's top-left; an
 *  inline one's BOUNDING box keeps its place in the line. */
export function resizedFrame(
    r: FrameRect,
    degrees: number,
    w: number,
    h: number,
    floating: boolean,
): FrameRect {
    const sized = { x: r.x, y: r.y, w, h };
    if (floating || degrees === 0) return sized;
    const [was, now] = [frameBounds(r, degrees), frameBounds(sized, degrees)];
    return { x: r.x + was.x - now.x, y: r.y + was.y - now.y, w, h };
}

/** The frame `r`, turned by `degrees`, made `w x h` while the point at
 *  fraction `(fx, fy)` of it keeps its place on the page: what pulling the
 *  handle opposite that point does to a floating picture (issue #853). */
export function resizedAbout(
    r: FrameRect,
    degrees: number,
    w: number,
    h: number,
    fx: number,
    fy: number,
): FrameRect {
    /* The centre moves by what the point would have moved, the other way; along
       the frame first, then on the page. */
    const c = alongFrame((fx - 0.5) * (r.w - w), (fy - 0.5) * (r.h - h), -degrees);
    return {
        x: r.x + (r.w - w) / 2 + c.dx,
        y: r.y + (r.h - h) / 2 + c.dy,
        w,
        h,
    };
}

/** The distances of a floating picture whose frame goes from `was` to `now`;
 *  `undefined` when it stays where it is. An axis it does not move along is
 *  left out, and so is an aligned one: a picture centred on the page stays
 *  centred on it (issue #853). */
export function offsetAfter(
    placed: {
        offset: { readonly h_emu: number; readonly v_emu: number };
        alignedH: boolean;
        alignedV: boolean;
    },
    emuPerPx: number,
    was: FrameRect,
    now: FrameRect,
): PictureOffset | undefined {
    const h = placed.alignedH ? 0 : Math.round((now.x - was.x) * emuPerPx);
    const v = placed.alignedV ? 0 : Math.round((now.y - was.y) * emuPerPx);
    if (h === 0 && v === 0) return undefined;
    return {
        ...(h === 0 ? {} : { h_emu: placed.offset.h_emu + h }),
        ...(v === 0 ? {} : { v_emu: placed.offset.v_emu + v }),
    };
}

/** How far above the frame the rotation handle stands, and how much room it
 *  takes there (CSS px; `.image-rotate` in `editor.css`). */
export const KNOB_REACH = 24;
const KNOB_ROOM = 8;

/** `frameBounds`, taller by what the rotation handle of the turned frame
 *  reaches above or below it: what the picture's toolbar keeps clear of. */
export function boundsWithKnob(r: FrameRect, degrees: number): FrameRect {
    const b = frameBounds(r, degrees);
    const knob = r.y + r.h / 2 - (r.h / 2 + KNOB_REACH) * Math.cos((degrees * Math.PI) / 180);
    const top = Math.min(b.y, knob - KNOB_ROOM);
    const bottom = Math.max(b.y + b.h, knob + KNOB_ROOM);
    return { ...b, y: top, h: bottom - top };
}

/** The angle a frame has once its rotation handle, grabbed with the pointer
 *  `from`, is dragged to `to` (both relative to the frame's centre), in
 *  degrees within one turn, to a tenth. `snap`: the nearest multiple of 15
 *  (Shift, as in Word). */
export function turnedTo(
    degrees: number,
    from: { dx: number; dy: number },
    to: { dx: number; dy: number },
    snap: boolean,
): number {
    const angle = (p: { dx: number; dy: number }): number =>
        (Math.atan2(p.dy, p.dx) * 180) / Math.PI;
    const turned = degrees + angle(to) - angle(from);
    const [step, per] = snap ? [15, 1] : [1, 10];
    /* Whole steps first: the remainder of a tenth is no tenth. */
    const steps = Math.round((turned * per) / step);
    const turn = (360 * per) / step;
    return ((((steps % turn) + turn) % turn) * step) / per;
}

/** The resize cursors by the direction they point in, clockwise from north;
 *  opposite directions share one. */
const CURSORS = ['ns-resize', 'nesw-resize', 'ew-resize', 'nwse-resize'] as const;

/** The cursor of the handle at fraction `(fx, fy)` of a frame turned by
 *  `degrees`: the one that points the way the handle now pulls. */
export function handleCursor(fx: number, fy: number, degrees: number): string {
    /* 0 = north, clockwise, in eighths of a turn. */
    const eighth = Math.atan2(fx - 0.5, 0.5 - fy) / (Math.PI / 4) + degrees / 45;
    return CURSORS[((Math.round(eighth) % 4) + 4) % 4]!;
}
