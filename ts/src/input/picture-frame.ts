/* Issue #191 - a picture's frame on the page: the UNROTATED rect the engine
 * reports (`ImageRect.rect`) turned clockwise by `ImageRect.rotation_deg` about
 * its centre. Pure geometry for the hit test, the selection outline and the
 * resize handles; no DOM, unit-tested. */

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
