import { describe, expect, it } from 'vitest';
import { isEvenPage, textLeftOn } from './pageSide';

describe('the sides of a leaf (issue #611)', () => {
    it('take turns from the number of the first page', () => {
        const sides = (first: number) => [1, 2, 3, 4].map((sheet) => isEvenPage(sheet, first));
        expect(sides(1)).toEqual([false, true, false, true]);
        expect(sides(2)).toEqual([true, false, true, false]);
        expect(sides(0)).toEqual(sides(2));
        expect(sides(7)).toEqual(sides(1));
    });

    it('swap the margins, the gutter with them, and leave the text its width', () => {
        /* Inside 144 + 18 for the binding, outside 36, on 595.3. */
        const text = 595.3 - 162 - 36;
        expect(textLeftOn(false, 595.3, 162, text)).toBe(162);
        expect(textLeftOn(true, 595.3, 162, text)).toBeCloseTo(36, 6);
    });
});
