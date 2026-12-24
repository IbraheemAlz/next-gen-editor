/**
 * pictureSizeForm — the "Size and Position" dialog's numbers (issue #853):
 * how its boxes move each other, and which of it an OK sends. Pure and
 * DOM-free.
 *
 * Lengths are points and crops percent of the whole picture, exactly as they
 * are, not as the boxes show them (`measure.ts`). The height and width are the
 * frame's before it is turned, as in Word.
 */
import type { PictureSize } from '@nge/core';
import { DEGREE, MAX_SIDE_EMU, WHOLE, heldSide, inOneTurn } from './pictureModel';
import type { PictureChange, ToolPicture } from './pictureToolsState';

const EMU_PER_PT = 12_700;
const PERCENT = WHOLE / 100;

/** The smallest and the largest side the dialog takes, points. */
export const MIN_SIDE_PT = 0.72;
export const MAX_SIDE_PT = MAX_SIDE_EMU / EMU_PER_PT;
/** The furthest a floating picture is placed, points: Word's 22 in. */
export const MAX_DISTANCE_PT = MAX_SIDE_PT;

export type CropSide = 'left' | 'right' | 'top' | 'bottom';

export interface PictureSizeDraft {
    width: number;
    height: number;
    lockAspect: boolean;
    degrees: number;
    crop: Record<CropSide, number>;
    /** A floating picture's distances. */
    horizontal: number;
    vertical: number;
}

const pt = (emu: number): number => emu / EMU_PER_PT;

export const draftOf = (p: ToolPicture): PictureSizeDraft => ({
    width: pt(p.size.width_emu),
    height: pt(p.size.height_emu),
    lockAspect: true,
    degrees: p.framing.rotation / DEGREE,
    crop: {
        left: p.framing.crop_left / PERCENT,
        right: p.framing.crop_right / PERCENT,
        top: p.framing.crop_top / PERCENT,
        bottom: p.framing.crop_bottom / PERCENT,
    },
    horizontal: pt(p.offset.h_emu),
    vertical: pt(p.offset.v_emu),
});

/** The largest width (or height) the draft can be given: with the aspect
 *  ratio locked the other side must fit as well. */
export function longestSide(d: PictureSizeDraft, side: 'width' | 'height'): number {
    if (!d.lockAspect) return MAX_SIDE_PT;
    const other = side === 'width' ? d.height : d.width;
    return other <= 0 ? MAX_SIDE_PT : Math.min(MAX_SIDE_PT, (MAX_SIDE_PT * d[side]) / other);
}

export function withSide(
    d: PictureSizeDraft,
    side: 'width' | 'height',
    value: number,
): PictureSizeDraft {
    const other = side === 'width' ? 'height' : 'width';
    const scale = d[side] > 0 ? value / d[side] : 1;
    return { ...d, [side]: value, [other]: d.lockAspect ? d[other] * scale : d[other] };
}

const OPPOSITE: Record<CropSide, CropSide> = {
    left: 'right',
    right: 'left',
    top: 'bottom',
    bottom: 'top',
};

/** `side` cropped by `value` percent. The picture keeps its scale, so the
 *  frame shrinks or grows; `undefined` when nothing of the picture would be
 *  left, or the frame would be too large. */
export function withCrop(
    d: PictureSizeDraft,
    side: CropSide,
    value: number,
): PictureSizeDraft | undefined {
    const across = side === 'left' || side === 'right' ? 'width' : 'height';
    const was = 100 - d.crop[side] - d.crop[OPPOSITE[side]];
    const left = 100 - value - d.crop[OPPOSITE[side]];
    if (left <= 0) return undefined;
    /* A crop that leaves nothing has no scale to keep. */
    const length = was > 0 ? (d[across] * left) / was : d[across];
    if (length > MAX_SIDE_PT) return undefined;
    return { ...d, [across]: length, crop: { ...d.crop, [side]: value } };
}

/** What the draft changes about `p`; empty for an OK without an edit. */
export function changeOf(p: ToolPicture, d: PictureSizeDraft): PictureChange {
    const was = draftOf(p);
    const change: PictureChange = {};
    const crop = (side: CropSide): number =>
        d.crop[side] === was.crop[side]
            ? p.framing[`crop_${side}`]
            : Math.round(d.crop[side] * PERCENT) + 0;
    if (p.canTurn) {
        change.framing = {
            ...p.framing,
            crop_left: crop('left'),
            crop_right: crop('right'),
            crop_top: crop('top'),
            crop_bottom: crop('bottom'),
            rotation:
                d.degrees === was.degrees ? p.framing.rotation : inOneTurn(d.degrees * DEGREE),
        };
    }
    const sized = d.width !== was.width || d.height !== was.height;
    /* A flat line has no height; a size that is set has one. */
    const side = (emu: number, now: number, before: number): number =>
        heldSide(now === before ? emu : now * EMU_PER_PT);
    const size: PictureSize = {
        width_emu: side(p.size.width_emu, d.width, was.width),
        height_emu: side(p.size.height_emu, d.height, was.height),
    };
    change.size = sized ? size : p.size;
    if (p.floating) {
        const h = d.horizontal === was.horizontal ? undefined : Math.round(d.horizontal * EMU_PER_PT);
        const v = d.vertical === was.vertical ? undefined : Math.round(d.vertical * EMU_PER_PT);
        if (h !== undefined || v !== undefined) {
            change.offset = {
                ...(h === undefined ? {} : { h_emu: h + 0 }),
                ...(v === undefined ? {} : { v_emu: v + 0 }),
            };
        }
    }
    return change;
}
