import { describe, expect, it } from 'vitest';
import { gridMove } from './gridKeys';

describe('the arrows in a grid inside a menu', () => {
    /* 17 cells in rows of six: the last row has five. */
    const move = (key: string, at: number, rtl = false) => gridMove(key, at, 17, 6, rtl);

    it('moves by row and column', () => {
        expect(move('ArrowRight', 0)).toBe(1);
        expect(move('ArrowLeft', 7)).toBe(6);
        expect(move('ArrowDown', 1)).toBe(7);
        expect(move('ArrowUp', 13)).toBe(7);
        expect(move('ArrowLeft', 0, true)).toBe(1);
        expect(move('ArrowRight', 1, true)).toBe(0);
        expect(move('Home', 3)).toBeUndefined();
    });

    it('leaves at the first and the last row', () => {
        expect(move('ArrowDown', 11)).toBe(16);
        expect(move('ArrowDown', 12)).toBe('behind');
        expect(move('ArrowDown', 16)).toBe('behind');
        expect(move('ArrowUp', 3)).toBe('before');
        expect(move('ArrowRight', 16)).toBeUndefined();
        expect(move('ArrowLeft', 0)).toBeUndefined();
        expect(gridMove('ArrowDown', 1, 3, 5, false)).toBe('behind');
    });
});
