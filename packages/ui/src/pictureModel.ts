/**
 * pictureModel — what the picture tools make of a picture's frame (issue
 * #853): the crop, the turn, the mirror and the size. Pure and DOM-free; the
 * toolbar, the "Size and Position" dialog and the shell's crop mode and
 * rotation handle all use it (`@nge/ui/picture-model`).
 *
 * The units are the document's (ECMA-376 `a:srcRect`, `a:xfrm`): a crop edge
 * in 1000ths of a percent of the whole picture, negative for an empty margin;
 * a turn in 60 000ths of a degree, clockwise and after the mirror; a size in
 * EMU, of the frame before it is turned.
 */
import type { PictureFraming, PictureOffset, PictureSize } from '@nge/core';

/** One degree, in the document's unit. */
export const DEGREE = 60_000;
const FULL_TURN = 360 * DEGREE;

/** The whole picture on one axis, in the unit of a crop edge. */
export const WHOLE = 100_000;

/** Word's largest side, 22 in (the engine refuses more). */
export const MAX_SIDE_EMU = 20_116_800;

/** How far an arrow key moves a floating picture: Word's drawing grid, 0.125
 *  in (ECMA-376 `drawingGridHorizontalSpacing`); with Ctrl one pixel. */
const GRID_EMU = 114_300;
const PIXEL_EMU = 9_525;

/** A framing with every part spelled out. */
export type Framing = Required<PictureFraming>;

/** The whole picture, upright. */
export const UNFRAMED: Framing = {
    crop_left: 0,
    crop_top: 0,
    crop_right: 0,
    crop_bottom: 0,
    rotation: 0,
    flip_h: false,
    flip_v: false,
};

/** What the engine reports, with the parts it leaves out. */
export const framingOf = (f: PictureFraming | undefined): Framing => ({ ...UNFRAMED, ...f });

export const sameFraming = (a: Framing, b: Framing): boolean =>
    (Object.keys(UNFRAMED) as (keyof Framing)[]).every((k) => a[k] === b[k]);

/** Any angle as the equal one in one turn, whole units. */
export const inOneTurn = (units: number): number =>
    ((Math.round(units) % FULL_TURN) + FULL_TURN) % FULL_TURN;

/** Turned further by `degrees`, clockwise. */
export const turnedBy = (f: Framing, degrees: number): Framing => ({
    ...f,
    rotation: inOneTurn(f.rotation + degrees * DEGREE),
});

/** Mirrored as it is seen: left and right (or top and bottom) change places
 *  on the page. A mirror of a turned picture is the picture mirrored in its
 *  own frame and turned the other way. */
export const mirrored = (f: Framing, axis: 'horizontal' | 'vertical'): Framing => ({
    ...f,
    rotation: inOneTurn(-f.rotation),
    flip_h: axis === 'horizontal' ? !f.flip_h : f.flip_h,
    flip_v: axis === 'vertical' ? !f.flip_v : f.flip_v,
});

/** The distances of a floating picture after an arrow key: `dx` / `dy` steps
 *  from where it stands, one axis at a time (the other may be aligned). */
export const nudgedOffset = (
    from: { readonly h_emu: number; readonly v_emu: number },
    dx: number,
    dy: number,
    fine: boolean,
): PictureOffset => {
    const step = fine ? PIXEL_EMU : GRID_EMU;
    return dx !== 0 ? { h_emu: from.h_emu + dx * step } : { v_emu: from.v_emu + dy * step };
};

/** `emu` as a side the engine takes. */
export const heldSide = (emu: number): number =>
    Math.min(MAX_SIDE_EMU, Math.max(1, Math.round(emu)));

/** The share of the picture a crop leaves on one axis (more than 1 with
 *  margins). A crop that leaves nothing counts as none: there is no scale to
 *  read from it. */
export const shareLeft = (from: number, to: number): number => {
    const left = 1 - (from + to) / WHOLE;
    return left > 0 ? left : 1;
};

/** How large the whole picture is at the scale it has in a frame of `size`. */
export const wholeSize = (f: Framing, size: PictureSize): PictureSize => ({
    width_emu: size.width_emu / shareLeft(f.crop_left, f.crop_right),
    height_emu: size.height_emu / shareLeft(f.crop_top, f.crop_bottom),
});

/** The frame "Reset picture" gives back: the whole picture, upright, in its
 *  natural size; at its present scale when that is not known. */
export const resetSize = (
    f: Framing,
    size: PictureSize,
    natural: PictureSize | undefined,
): PictureSize => {
    const whole = natural ?? wholeSize(f, size);
    return { width_emu: heldSide(whole.width_emu), height_emu: heldSide(whole.height_emu) };
};
