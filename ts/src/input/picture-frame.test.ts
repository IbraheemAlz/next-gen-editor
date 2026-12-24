import { describe, expect, it } from 'vitest';
import {
    BORDER_REACH,
    alongFrame,
    boundsWithKnob,
    boxPart,
    frameBounds,
    handleCursor,
    offsetAfter,
    onFrame,
    pulledSize,
    resizedAbout,
    resizedFrame,
    turnedTo,
    type FrameRect,
} from './picture-frame';

/* Issue #191 - a 200 x 100 frame at (100, 100): centre (200, 150). */
const FRAME = { x: 100, y: 100, w: 200, h: 100 };

describe('onFrame', () => {
    it('is the plain rect for an upright picture, edges included', () => {
        expect(onFrame(FRAME, 0, 100, 100)).toBe(true);
        expect(onFrame(FRAME, 0, 300, 200)).toBe(true);
        expect(onFrame(FRAME, 0, 301, 150)).toBe(false);
        expect(onFrame(FRAME, 0, 200, 99)).toBe(false);
    });

    it('takes a press just beside a frame too thin to hit (#860)', () => {
        const line = { x: 100, y: 100, w: 400, h: 2 };
        expect(onFrame(line, 0, 300, 97)).toBe(true);
        expect(onFrame(line, 0, 300, 105)).toBe(true);
        expect(onFrame(line, 0, 300, 96)).toBe(false);
        expect(onFrame(line, 0, 99, 101)).toBe(false);
    });

    it('is the upright box a quarter turn covers, not the unrotated frame', () => {
        /* 100 wide, 200 tall about the same centre: x 150..250, y 50..250. */
        expect(onFrame(FRAME, 90, 200, 60)).toBe(true);
        expect(onFrame(FRAME, 90, 200, 240)).toBe(true);
        /* Inside the unrotated frame, beside the turned picture. */
        expect(onFrame(FRAME, 90, 120, 150)).toBe(false);
        expect(onFrame(FRAME, 90, 280, 150)).toBe(false);
    });

    it('leaves the corners of a tilted picture’s bounding box free', () => {
        const box = frameBounds(FRAME, 30);
        expect(onFrame(FRAME, 30, 200, 150)).toBe(true);
        for (const x of [box.x + 3, box.x + box.w - 3]) {
            for (const y of [box.y + 3, box.y + box.h - 3]) {
                expect(onFrame(FRAME, 30, x, y)).toBe(false);
            }
        }
        /* The frame's own top-left corner, a pixel inside. */
        const [sin, cos] = [0.5, Math.sqrt(3) / 2];
        const corner = { x: 200 - 99 * cos + 49 * sin, y: 150 - 99 * sin - 49 * cos };
        expect(onFrame(FRAME, 30, corner.x, corner.y)).toBe(true);
    });
});

describe('boxPart', () => {
    it('is the border on either side of the edge and the text further in', () => {
        for (const x of [100 - BORDER_REACH, 100, 103, 297, 300 + BORDER_REACH]) {
            expect(boxPart(FRAME, x, 150)).toBe('border');
        }
        expect(boxPart(FRAME, 200, 100)).toBe('border');
        expect(boxPart(FRAME, 100 + BORDER_REACH, 150)).toBe('inside');
        expect(boxPart(FRAME, 200, 150)).toBe('inside');
        expect(boxPart(FRAME, 100 - BORDER_REACH - 1, 150)).toBeUndefined();
        expect(boxPart(FRAME, 200, 205)).toBeUndefined();
    });

    it('leaves half of a small box to its text', () => {
        const small = { x: 0, y: 0, w: 8, h: 8 };
        expect(boxPart(small, 4, 4)).toBe('inside');
        expect(boxPart(small, 2, 4)).toBe('inside');
        expect(boxPart(small, 1, 4)).toBe('border');
    });
});

describe('alongFrame', () => {
    it('maps a pointer move onto the turned axes', () => {
        expect(alongFrame(7, -3, 0)).toEqual({ dx: 7, dy: -3 });
        /* On its side (+90): the frame's width runs DOWN the page, its height
           runs to the LEFT. */
        const down = alongFrame(0, 10, 90);
        expect(down.dx).toBeCloseTo(10);
        expect(down.dy).toBeCloseTo(0);
        const right = alongFrame(10, 0, 90);
        expect(right.dx).toBeCloseTo(0);
        expect(right.dy).toBeCloseTo(-10);
    });
});

describe('frameBounds', () => {
    it('is the frame itself upright and swaps its sides on a quarter turn', () => {
        expect(frameBounds(FRAME, 0)).toBe(FRAME);
        const b = frameBounds(FRAME, 90);
        expect(b.x).toBeCloseTo(150);
        expect(b.y).toBeCloseTo(50);
        expect(b.w).toBeCloseTo(100);
        expect(b.h).toBeCloseTo(200);
    });
});

describe('resizedFrame', () => {
    it('keeps the top-left of an upright and of a floating picture', () => {
        expect(resizedFrame(FRAME, 0, 50, 25, false)).toEqual({ x: 100, y: 100, w: 50, h: 25 });
        expect(resizedFrame(FRAME, 90, 50, 25, true)).toEqual({ x: 100, y: 100, w: 50, h: 25 });
    });

    it('keeps the bounding box of a turned inline picture in its place', () => {
        const r = resizedFrame(FRAME, 90, 100, 50, false);
        const [was, now] = [frameBounds(FRAME, 90), frameBounds(r, 90)];
        expect(now.x).toBeCloseTo(was.x);
        expect(now.y).toBeCloseTo(was.y);
        expect(now.w).toBeCloseTo(50);
        expect(now.h).toBeCloseTo(100);
    });
});

/* Issue #853 */
describe('resizedAbout', () => {
    /** The page point at a fraction of the turned frame. */
    const at = (r: FrameRect, deg: number, fx: number, fy: number): { x: number; y: number } => {
        const c = alongFrame((fx - 0.5) * r.w, (fy - 0.5) * r.h, -deg);
        return { x: r.x + r.w / 2 + c.dx, y: r.y + r.h / 2 + c.dy };
    };

    it('grows an upright picture away from the opposite edge', () => {
        /* The left handle: the right edge (1, 0.5) stays. */
        expect(resizedAbout(FRAME, 0, 250, 100, 1, 0.5)).toEqual({ x: 50, y: 100, w: 250, h: 100 });
        /* The bottom-right one: the top-left corner stays. */
        expect(resizedAbout(FRAME, 0, 50, 25, 0, 0)).toEqual({ x: 100, y: 100, w: 50, h: 25 });
    });

    it('keeps the opposite corner of a turned picture on its spot', () => {
        for (const deg of [30, 90, 200, 315]) {
            for (const [fx, fy] of [[0, 0], [1, 0], [0.5, 1], [1, 1]] as const) {
                const was = at(FRAME, deg, fx, fy);
                const r = resizedAbout(FRAME, deg, 260, 170, fx, fy);
                const now = at(r, deg, fx, fy);
                expect(now.x, `${deg} ${fx} ${fy}`).toBeCloseTo(was.x);
                expect(now.y, `${deg} ${fx} ${fy}`).toBeCloseTo(was.y);
                expect([r.w, r.h]).toEqual([260, 170]);
            }
        }
    });
});

/* Issue #853 */
describe('turnedTo', () => {
    const up = { dx: 0, dy: -80 };

    it('follows the pointer round the centre', () => {
        expect(turnedTo(0, up, { dx: 80, dy: 0 }, false)).toBe(90);
        expect(turnedTo(0, up, { dx: 0, dy: 50 }, false)).toBe(180);
        expect(turnedTo(0, up, { dx: -30, dy: 0 }, false)).toBe(270);
        /* From where it was, not from where the handle is. */
        expect(turnedTo(30, { dx: 40, dy: -69.282 }, { dx: 69.282, dy: 40 }, false)).toBe(120);
    });

    it('goes past a full turn to the same angle within one', () => {
        expect(turnedTo(300, { dx: -80, dy: -40 }, { dx: 80, dy: 40 }, false)).toBe(120);
        expect(turnedTo(0, up, { dx: -0.01, dy: -80 }, false)).toBe(0);
    });

    it('stops at every 15 degrees with Shift, whatever it started from', () => {
        const to = (deg: number): { dx: number; dy: number } => {
            const a = ((deg - 90) * Math.PI) / 180;
            return { dx: 100 * Math.cos(a), dy: 100 * Math.sin(a) };
        };
        expect(turnedTo(0, up, to(41), true)).toBe(45);
        expect(turnedTo(0, up, to(37), true)).toBe(30);
        expect(turnedTo(8, to(8), to(20), true)).toBe(15);
        expect(turnedTo(0, up, to(355), true)).toBe(0);
        expect(turnedTo(0, up, to(33.33), false)).toBe(33.3);
    });
});

describe('offsetAfter', () => {
    const placed = { offset: { h_emu: 1_000, v_emu: -500 }, alignedH: false, alignedV: false };
    const moved = { ...FRAME, x: 110.5, y: 95 };

    it('moves the distances by what the frame moved', () => {
        expect(offsetAfter(placed, 100, FRAME, moved)).toEqual({ h_emu: 2_050, v_emu: -1_000 });
        expect(offsetAfter(placed, 100, FRAME, { ...moved, y: 100.001 })).toEqual({ h_emu: 2_050 });
        expect(offsetAfter(placed, 100, FRAME, { ...FRAME, w: 5 })).toBeUndefined();
    });

    it('leaves an aligned axis alone', () => {
        const centred = { ...placed, alignedH: true };
        expect(offsetAfter(centred, 100, FRAME, moved)).toEqual({ v_emu: -1_000 });
        expect(offsetAfter({ ...centred, alignedV: true }, 100, FRAME, moved)).toBeUndefined();
    });
});

describe('boundsWithKnob', () => {
    it('adds the rotation handle where it points to', () => {
        /* 24 px above the frame and 8 px of its own. */
        expect(boundsWithKnob(FRAME, 0)).toEqual({ x: 100, y: 68, w: 200, h: 132 });
        const down = boundsWithKnob(FRAME, 180);
        expect([down.y, down.h].map(Math.round)).toEqual([100, 132]);
        const right = boundsWithKnob(FRAME, 90);
        const plain = frameBounds(FRAME, 90);
        expect([right.y, right.h]).toEqual([plain.y, plain.h]);
    });
});

describe('handleCursor', () => {
    it('is the usual cursor of every handle of an upright picture', () => {
        const at = (fx: number, fy: number): string => handleCursor(fx, fy, 0);
        expect([at(0, 0), at(0.5, 0), at(1, 0), at(1, 0.5)]).toEqual([
            'nwse-resize',
            'ns-resize',
            'nesw-resize',
            'ew-resize',
        ]);
        expect([at(1, 1), at(0.5, 1), at(0, 1), at(0, 0.5)]).toEqual([
            'nwse-resize',
            'ns-resize',
            'nesw-resize',
            'ew-resize',
        ]);
    });

    it('turns with the picture', () => {
        /* The right edge's handle points down after a quarter turn. */
        expect(handleCursor(1, 0.5, 90)).toBe('ns-resize');
        expect(handleCursor(1, 1, 90)).toBe('nesw-resize');
        expect(handleCursor(0.5, 0, 180)).toBe('ns-resize');
        expect(handleCursor(1, 0.5, 45)).toBe('nwse-resize');
        expect(handleCursor(1, 0.5, 350)).toBe('ew-resize');
    });
});

describe('pulledSize', () => {
    const min = { w: 12, h: 12 };
    const max = { w: 2000, h: 600 };
    const east = { dw: 1, dh: 0, corner: false };
    const north = { dw: 0, dh: -1, corner: false };
    const corner = { dw: 1, dh: 1, corner: true };
    const pull = (handle: typeof east, dx: number, dy = 0) =>
        pulledSize(FRAME, handle, { dx, dy }, min, max);

    it('moves the side its handle stands on', () => {
        expect(pull(east, 30, 99)).toEqual({ w: 230, h: 100 });
        expect(pull(north, 99, -30)).toEqual({ w: 200, h: 130 });
        expect(pull(corner, 50)).toEqual({ w: 250, h: 125 });
    });

    it('stops at the largest size a document takes, and at the smallest (#459)', () => {
        expect(pull(east, 9000)).toEqual({ w: 2000, h: 100 });
        expect(pull(north, 0, -9000)).toEqual({ w: 200, h: 600 });
        expect(pull(east, -9000)).toEqual({ w: 12, h: 100 });
    });

    it('keeps the proportions where one side of a corner comes to its end', () => {
        expect(pull(corner, 9000)).toEqual({ w: 1200, h: 600 });
        const tall = { ...FRAME, w: 100, h: 400 };
        expect(pulledSize(tall, corner, { dx: 9000, dy: 0 }, min, max)).toEqual({ w: 150, h: 600 });
    });

    it('keeps a line a line (#860)', () => {
        const line = { ...FRAME, h: 2 };
        const thin = { w: 12, h: 2 };
        expect(pulledSize(line, corner, { dx: 40, dy: 0 }, thin, max)).toEqual({ w: 240, h: 2.4 });
        expect(pulledSize(line, corner, { dx: -100, dy: 0 }, thin, max)).toEqual({ w: 100, h: 2 });
    });
});
