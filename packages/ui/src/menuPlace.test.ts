import { describe, expect, it } from 'vitest';
import { beside, under, type Anchor } from './menuPlace';

const view = { width: 1000, height: 700 };
const list = { width: 200, height: 300 };
const point = (x: number, y: number): Anchor => ({ left: x, right: x, top: y, bottom: y });

describe('under', () => {
    it('opens at the pointer, down and towards the end of the line', () => {
        expect(under(point(400, 100), list, view, false)).toEqual({ left: 400, top: 100 });
        expect(under(point(400, 100), list, view, true)).toEqual({ left: 200, top: 100 });
    });

    it('turns to the other side where the window ends', () => {
        expect(under(point(900, 600), list, view, false)).toEqual({ left: 700, top: 300 });
        expect(under(point(100, 600), list, view, true)).toEqual({ left: 100, top: 300 });
    });

    it('stays in the window where neither side has the room', () => {
        const narrow = { width: 300, height: 320 };
        expect(under(point(150, 200), list, narrow, false)).toEqual({ left: 92, top: 12 });
        /* Taller than the window: from its top, and it scrolls. */
        expect(under(point(10, 50), { width: 200, height: 400 }, narrow, false).top).toBe(8);
    });

    it('stands under the line of the caret, or above that line', () => {
        const caret = (top: number): Anchor => ({ left: 50, right: 51, top, bottom: top + 20 });
        expect(under(caret(100), list, view, false).top).toBe(120);
        expect(under(caret(600), list, view, false).top).toBe(300);
    });
});

describe('beside', () => {
    const row = (left: number, top: number): Anchor => ({
        left,
        right: left + 200,
        top,
        bottom: top + 28,
    });

    it('opens at the end of the row, from its top', () => {
        expect(beside(row(300, 100), list, view, false)).toEqual({ left: 500, top: 100 });
        expect(beside(row(300, 100), list, view, true)).toEqual({ left: 100, top: 100 });
    });

    it('turns round and moves up at the edges of the window', () => {
        expect(beside(row(700, 600), list, view, false)).toEqual({ left: 500, top: 392 });
    });
});
