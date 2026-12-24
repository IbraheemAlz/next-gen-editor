import { describe, expect, it } from 'vitest';
import { MAX_SIDE_EMU, UNFRAMED, type Framing } from '@nge/ui/picture-model';
import {
    CROP_HANDLES,
    around,
    cropLimits,
    cropOf,
    cropResult,
    dragWindow,
    movePicture,
    percentOf,
    windowFrame,
    type Crop,
    type CropHandle,
} from './picture-crop';

/* Issue #853 - a picture of 200 x 100 px, 2 000 000 x 1 000 000 EMU. */
const SIZE = { width_emu: 2_000_000, height_emu: 1_000_000 };
const LIMITS = cropLimits({ w: 200, h: 100 }, SIZE);
const framing = (part: Partial<Framing>): Framing => ({ ...UNFRAMED, ...part });
const handle = (id: string): CropHandle => CROP_HANDLES.find((h) => h.id === id)!;
const drag = (c: Crop, id: string, dx: number, dy: number, both = false): Crop =>
    dragWindow(c, handle(id), dx, dy, both, LIMITS);

/** The crop edges and the size a crop of `f` comes to. */
const outcome = (c: Crop, f: Framing = UNFRAMED) => {
    const r = cropResult(c, f, SIZE);
    const { crop_left, crop_top, crop_right, crop_bottom } = r.framing;
    return {
        cut: [crop_left, crop_top, crop_right, crop_bottom],
        size: [r.size.width_emu, r.size.height_emu],
    };
};

describe('cropOf', () => {
    it('is the frame itself for a whole picture', () => {
        const box = { l: 0, t: 0, r: 1, b: 1 };
        expect(cropOf(UNFRAMED)).toEqual({ window: box, picture: box });
    });

    it('shows the parts cut away around the window', () => {
        const c = cropOf(framing({ crop_left: 25_000, crop_right: 25_000, crop_top: 50_000 }));
        expect(c.window).toEqual({ l: 0, t: 0, r: 1, b: 1 });
        expect(c.picture).toEqual({ l: -0.5, t: -1, r: 1.5, b: 1 });
    });

    it('puts a mirrored picture’s left part on the right', () => {
        const c = cropOf(framing({ crop_left: 50_000, crop_top: 50_000, flip_h: true, flip_v: true }));
        expect(c.picture).toEqual({ l: 0, t: 0, r: 2, b: 2 });
    });

    it('lies inside its margins', () => {
        const c = cropOf(framing({ crop_left: -50_000, crop_right: -50_000 }));
        expect(c.picture).toEqual({ l: 0.25, t: 0, r: 0.75, b: 1 });
    });

    it('comes back unchanged from every crop, mirrored or not', () => {
        for (const f of [
            framing({ crop_left: 12_345, crop_top: 1, crop_right: 33_333, crop_bottom: 66_666 }),
            framing({ crop_left: -25_000, crop_right: 77_777, flip_h: true }),
            framing({ crop_top: 8, crop_bottom: 91_919, flip_v: true, rotation: 5_400_000 }),
        ]) {
            expect(cropResult(cropOf(f), f, SIZE)).toEqual({ framing: f, size: SIZE });
        }
    });

    it('shows a picture that is cut away whole beside its frame', () => {
        expect(cropOf(framing({ crop_left: 100_000 })).picture).toEqual({ l: -1, t: 0, r: 0, b: 1 });
    });
});

describe('dragWindow', () => {
    const whole = cropOf(UNFRAMED);

    it('moves one side with a side handle', () => {
        expect(outcome(drag(whole, 'w', 0.25, 0.5))).toEqual({
            cut: [25_000, 0, 0, 0],
            size: [1_500_000, 1_000_000],
        });
        expect(outcome(drag(whole, 's', 0.5, -0.1))).toEqual({
            cut: [0, 0, 0, 10_000],
            size: [2_000_000, 900_000],
        });
    });

    it('moves two sides with a corner handle', () => {
        expect(outcome(drag(whole, 'ne', -0.2, 0.3))).toEqual({
            cut: [0, 30_000, 20_000, 0],
            size: [1_600_000, 700_000],
        });
    });

    it('moves the opposite sides equally with Ctrl', () => {
        expect(outcome(drag(whole, 'e', -0.2, 0, true))).toEqual({
            cut: [20_000, 0, 20_000, 0],
            size: [1_200_000, 1_000_000],
        });
        expect(outcome(drag(whole, 'se', -0.1, -0.2, true))).toEqual({
            cut: [10_000, 20_000, 10_000, 20_000],
            size: [1_600_000, 600_000],
        });
    });

    it('leaves a margin when a side is pulled past the picture', () => {
        expect(outcome(drag(whole, 'e', 0.5, 0))).toEqual({
            cut: [0, 0, -50_000, 0],
            size: [3_000_000, 1_000_000],
        });
    });

    it('brings back what was cut away', () => {
        const f = framing({ crop_left: 50_000 });
        /* The half that is left is 200 px wide: the other half is one frame. */
        expect(outcome(drag(cropOf(f), 'w', -1, 0), f)).toEqual({
            cut: [0, 0, 0, 0],
            size: [4_000_000, 1_000_000],
        });
    });

    it('cuts what is seen on that side of a mirrored picture', () => {
        const f = framing({ flip_h: true, flip_v: true });
        expect(outcome(drag(cropOf(f), 'nw', 0.25, 0.4), f).cut).toEqual([0, 0, 25_000, 40_000]);
    });

    it('stops before the window or the picture in it is gone', () => {
        const least = 12 / 200;
        expect(drag(whole, 'w', 5, 0).window.l).toBeCloseTo(1 - least);
        expect(drag(whole, 'e', -5, 0).window.r).toBeCloseTo(least);
        const both = drag(whole, 'w', 5, 0, true).window;
        expect(both.r - both.l).toBeCloseTo(least);
        /* A margin on the right: the left side stops at the picture's end. */
        const margin = cropOf(framing({ crop_right: -100_000 }));
        expect(drag(margin, 'w', 5, 0).window.l).toBeCloseTo(0.5 - least);
    });

    it('stops at the largest side a picture can have', () => {
        const wide = outcome(drag(whole, 'e', 1_000, 0));
        expect(wide.size[0]).toBe(MAX_SIDE_EMU);
        expect(outcome(drag(whole, 'n', 0, -1_000, true)).size[1]).toBe(MAX_SIDE_EMU);
    });

    it('can always stay where it is', () => {
        /* 4 px wide already, less than a handle can be dragged to. */
        const tiny = cropOf(UNFRAMED);
        const limits = cropLimits({ w: 4, h: 4 }, SIZE);
        expect(dragWindow(tiny, handle('w'), 0.5, 0, false, limits)).toEqual(tiny);
        expect(dragWindow(tiny, handle('w'), -0.5, 0, false, limits).window.l).toBe(-0.5);
    });
});

describe('movePicture', () => {
    it('moves what the window shows, and the crop follows', () => {
        const f = framing({ crop_left: 25_000, crop_right: 25_000 });
        /* Half the picture fills the frame: a quarter of it is half a frame. */
        expect(outcome(movePicture(cropOf(f), 0.5, 0, LIMITS), f)).toEqual({
            cut: [0, 0, 50_000, 0],
            size: [2_000_000, 1_000_000],
        });
    });

    it('never moves the picture out of the window', () => {
        const least = 12 / 200;
        const c = movePicture(cropOf(UNFRAMED), 9, -9, LIMITS);
        expect(c.picture.l).toBeCloseTo(1 - least);
        expect(c.picture.b).toBeCloseTo(12 / 100);
        expect(c.window).toEqual({ l: 0, t: 0, r: 1, b: 1 });
    });
});

describe('windowFrame', () => {
    const FRAME = { x: 100, y: 100, w: 200, h: 100 };

    it('is the window itself on an upright picture', () => {
        expect(windowFrame(FRAME, 0, { l: 0.25, t: 0, r: 1, b: 0.5 })).toEqual({
            x: 150,
            y: 100,
            w: 150,
            h: 50,
        });
    });

    it('keeps the picture still under a turned window', () => {
        /* On its side: the frame's right half is the lower half on the page.
           Its centre is 50 px below the old one. */
        const r = windowFrame(FRAME, 90, { l: 0.5, t: 0, r: 1, b: 1 });
        expect([r.w, r.h]).toEqual([100, 100]);
        expect(r.x + r.w / 2).toBeCloseTo(200);
        expect(r.y + r.h / 2).toBeCloseTo(200);
    });
});

describe('percentOf', () => {
    it('places a box in the start frame or in another box', () => {
        const box = { l: -0.5, t: 0, r: 1.5, b: 1 };
        expect(percentOf(box)).toEqual({ left: '-50%', top: '0%', width: '200%', height: '100%' });
        expect(percentOf({ l: 0, t: 0.5, r: 0.5, b: 1 }, box)).toEqual({
            left: '25%',
            top: '50%',
            width: '25%',
            height: '50%',
        });
        expect(around({ window: { l: 0, t: 0, r: 1, b: 1 }, picture: box })).toEqual(box);
    });
});
