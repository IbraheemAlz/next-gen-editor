import { describe, expect, it } from 'vitest';
import {
    MAX_SIDE_PT,
    changeOf,
    draftOf,
    longestSide,
    withCrop,
    withSide,
} from './pictureSizeForm';
import { DEGREE, UNFRAMED } from './pictureModel';
import type { ToolPicture } from './pictureToolsState';

/* Issue #853 - a floating picture of 2 x 1 in, half an inch from the column. */
const picture = (part: Partial<ToolPicture> = {}): ToolPicture => ({
    key: 'p',
    path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    at: 0,
    hasFile: true,
    canTurn: true,
    canReplace: true,
    textBox: false,
    look: undefined,
    chart: false,
    line: false,
    floating: true,
    canFloat: true,
    wrap: 'square',
    framing: UNFRAMED,
    size: { width_emu: 1_828_800, height_emu: 914_400 },
    offset: { h_emu: 457_200, v_emu: 0 },
    alignedH: false,
    alignedV: false,
    ...part,
});

describe('the size', () => {
    it('keeps the proportions until the user unlocks them', () => {
        const d = draftOf(picture());
        expect([d.width, d.height, d.horizontal]).toEqual([144, 72, 36]);
        const wide = withSide(d, 'width', 216);
        expect([wide.width, wide.height]).toEqual([216, 108]);
        const free = withSide({ ...d, lockAspect: false }, 'height', 36);
        expect([free.width, free.height]).toEqual([144, 36]);
    });

    it('stops where the other side reaches 22 inches', () => {
        const d = draftOf(picture());
        expect(longestSide(d, 'width')).toBe(MAX_SIDE_PT);
        expect(longestSide(d, 'height')).toBe(MAX_SIDE_PT / 2);
        expect(longestSide({ ...d, lockAspect: false }, 'height')).toBe(MAX_SIDE_PT);
    });
});

describe('the crop', () => {
    it('keeps the scale of the picture', () => {
        const d = withCrop(draftOf(picture()), 'left', 25)!;
        expect([d.width, d.height]).toEqual([108, 72]);
        const back = withCrop(d, 'left', 0)!;
        expect(back.width).toBeCloseTo(144);
        /* A margin makes the frame larger. */
        expect(withCrop(draftOf(picture()), 'bottom', -50)!.height).toBeCloseTo(108);
    });

    it('leaves some of the picture', () => {
        const d = withCrop(draftOf(picture()), 'top', 60)!;
        expect(withCrop(d, 'bottom', 40)).toBeUndefined();
        expect(withCrop(d, 'bottom', 39)?.height).toBeCloseTo(0.72);
        expect(withCrop(d, 'left', -99_999)).toBeUndefined();
    });
});

describe('an OK', () => {
    it('without an edit changes nothing, however odd the numbers are', () => {
        const odd = picture({
            framing: { ...UNFRAMED, crop_left: 33_333, crop_top: 7, rotation: 1_234_567 },
            size: { width_emu: 1_234_567, height_emu: 7_654_321 },
            offset: { h_emu: 101, v_emu: -7 },
        });
        expect(changeOf(odd, draftOf(odd))).toEqual({ framing: odd.framing, size: odd.size });
    });

    it('sends what was edited, in the document’s units', () => {
        const p = picture();
        const d = withCrop(withSide(draftOf(p), 'width', 288), 'right', 12.5)!;
        expect(changeOf(p, { ...d, degrees: -45, vertical: 36 })).toEqual({
            framing: { ...UNFRAMED, crop_right: 12_500, rotation: 315 * DEGREE },
            size: { width_emu: 3_200_400, height_emu: 1_828_800 },
            offset: { v_emu: 457_200 },
        });
    });

    it('turns a shape, which has nothing to crop', () => {
        const size = { width_emu: 914_400, height_emu: 0 };
        const line = picture({ hasFile: false, size });
        const framing = { ...UNFRAMED, rotation: 30 * DEGREE };
        expect(changeOf(line, { ...draftOf(line), degrees: 30 })).toEqual({ framing, size });
        /* A flat line made longer: the engine takes no side of 0. */
        expect(changeOf(line, withSide(draftOf(line), 'width', 144)).size).toEqual({
            width_emu: 1_828_800,
            height_emu: 1,
        });
    });

    it('never frames what stays upright, nor places a picture in line', () => {
        const shape = picture({ hasFile: false, canTurn: false, floating: false });
        const d = withSide(draftOf(shape), 'height', 36);
        expect(changeOf(shape, { ...d, horizontal: 99, degrees: 30 })).toEqual({
            size: { width_emu: 914_400, height_emu: 457_200 },
        });
    });
});
