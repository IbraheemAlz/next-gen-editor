import { describe, expect, it } from 'vitest';
import { alongFrame, frameBounds, handleCursor, onFrame, resizedFrame } from './picture-frame';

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
