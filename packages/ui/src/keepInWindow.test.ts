import { describe, expect, it } from 'vitest';
import { shiftInto } from './keepInWindow';

describe('shiftInto (issue #863)', () => {
    it('leaves a box alone that stands inside', () => {
        expect(shiftInto(100, 300, 800, false)).toBe(0);
        expect(shiftInto(8, 792, 800, false)).toBe(0);
    });

    it('moves it back from either edge', () => {
        expect(shiftInto(700, 900, 800, false)).toBe(-108);
        expect(shiftInto(-20, 180, 800, false)).toBe(28);
    });

    it('a box larger than the window starts at its leading edge', () => {
        expect(shiftInto(50, 550, 390, false)).toBe(-42);
        expect(shiftInto(-150, 350, 390, true)).toBe(32);
    });

    it('a list that ends under the window moves up (issue #1184)', () => {
        expect(shiftInto(85, 509, 485, false)).toBe(-32);
        expect(shiftInto(85, 459, 390, false)).toBe(-77);
    });
});
