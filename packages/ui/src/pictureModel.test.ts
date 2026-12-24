import { describe, expect, it } from 'vitest';
import {
    DEGREE,
    MAX_SIDE_EMU,
    UNFRAMED,
    framingOf,
    inOneTurn,
    mirrored,
    nudgedOffset,
    resetSize,
    sameFraming,
    shareLeft,
    turnedBy,
    wholeSize,
    type Framing,
} from './pictureModel';

const framing = (part: Partial<Framing>): Framing => ({ ...UNFRAMED, ...part });

describe('framingOf', () => {
    it('spells out what the engine leaves out', () => {
        expect(framingOf(undefined)).toEqual(UNFRAMED);
        expect(framingOf({ crop_left: 25_000, flip_v: true })).toEqual(
            framing({ crop_left: 25_000, flip_v: true }),
        );
    });
});

describe('sameFraming', () => {
    it('compares every part', () => {
        expect(sameFraming(framing({ rotation: 5 }), framing({ rotation: 5 }))).toBe(true);
        for (const other of [
            framing({ crop_left: 1 }),
            framing({ crop_top: 1 }),
            framing({ crop_right: 1 }),
            framing({ crop_bottom: 1 }),
            framing({ rotation: 1 }),
            framing({ flip_h: true }),
            framing({ flip_v: true }),
        ]) {
            expect(sameFraming(UNFRAMED, other), JSON.stringify(other)).toBe(false);
        }
    });
});

describe('turnedBy', () => {
    it('adds up to one turn, both ways', () => {
        const right = turnedBy(UNFRAMED, 90);
        expect(right.rotation).toBe(90 * DEGREE);
        expect(turnedBy(right, 270).rotation).toBe(0);
        expect(turnedBy(UNFRAMED, -90).rotation).toBe(270 * DEGREE);
        expect(turnedBy(framing({ rotation: 350 * DEGREE }), 20).rotation).toBe(10 * DEGREE);
    });

    it('never answers minus zero', () => {
        expect(Object.is(inOneTurn(-0), 0)).toBe(true);
        expect(Object.is(inOneTurn(-360 * DEGREE), 0)).toBe(true);
    });
});

describe('mirrored', () => {
    it('is the mirror alone on an upright picture', () => {
        expect(mirrored(UNFRAMED, 'horizontal')).toEqual(framing({ flip_h: true }));
        expect(mirrored(UNFRAMED, 'vertical')).toEqual(framing({ flip_v: true }));
    });

    it('turns a turned picture the other way', () => {
        const turned = framing({ rotation: 30 * DEGREE });
        expect(mirrored(turned, 'horizontal')).toEqual(
            framing({ rotation: 330 * DEGREE, flip_h: true }),
        );
    });

    it('is its own way back', () => {
        const start = framing({ rotation: 47 * DEGREE, flip_v: true, crop_left: 5_000 });
        for (const axis of ['horizontal', 'vertical'] as const) {
            expect(mirrored(mirrored(start, axis), axis)).toEqual(start);
        }
    });
});

describe('nudgedOffset', () => {
    it('is one step of the drawing grid, a pixel with Ctrl, on one axis', () => {
        const from = { h_emu: 1_000, v_emu: 2_000 };
        expect(nudgedOffset(from, 1, 0, false)).toEqual({ h_emu: 115_300 });
        expect(nudgedOffset(from, 0, -1, false)).toEqual({ v_emu: -112_300 });
        expect(nudgedOffset(from, -1, 0, true)).toEqual({ h_emu: -8_525 });
    });
});

describe('resetSize', () => {
    const size = { width_emu: 600_000, height_emu: 300_000 };

    it('is the natural size when it is known', () => {
        const natural = { width_emu: 952_500, height_emu: 476_250 };
        expect(resetSize(framing({ crop_left: 50_000 }), size, natural)).toEqual(natural);
    });

    it('is the whole picture at its present scale when it is not', () => {
        const cropped = framing({ crop_left: 25_000, crop_right: 25_000, crop_bottom: 40_000 });
        expect(wholeSize(cropped, size)).toEqual({ width_emu: 1_200_000, height_emu: 500_000 });
        expect(resetSize(cropped, size, undefined)).toEqual({
            width_emu: 1_200_000,
            height_emu: 500_000,
        });
    });

    it('stays inside what the engine takes', () => {
        const almostAll = framing({ crop_left: 99_999 });
        expect(resetSize(almostAll, size, undefined).width_emu).toBe(MAX_SIDE_EMU);
        /* A crop that leaves nothing has no scale to read. */
        expect(shareLeft(60_000, 40_000)).toBe(1);
        expect(resetSize(framing({ crop_top: 100_000 }), size, undefined)).toEqual(size);
    });
});
