import { describe, expect, it } from 'vitest';
import { cardAt } from './cardFocus';

describe('cardAt', () => {
    it('goes one card on and one back, and stays at the ends', () => {
        expect(cardAt('ArrowDown', 0, 3)).toBe(1);
        expect(cardAt('ArrowDown', 2, 3)).toBe(2);
        expect(cardAt('ArrowUp', 1, 3)).toBe(0);
        expect(cardAt('ArrowUp', 0, 3)).toBe(0);
    });

    it('comes from the head of the column to the first card', () => {
        expect(cardAt('ArrowDown', -1, 3)).toBe(0);
        expect(cardAt('ArrowUp', -1, 3)).toBe(0);
        expect(cardAt('End', -1, 3)).toBe(2);
    });

    it('leaves every other key alone, and all of them without a card', () => {
        expect(cardAt('Enter', 0, 3)).toBeUndefined();
        expect(cardAt('a', 0, 3)).toBeUndefined();
        expect(cardAt('ArrowDown', -1, 0)).toBeUndefined();
    });
});
