import { describe, expect, it } from 'vitest';
import { pageShownMost } from './page-in-view';

/* Issue #850 - the status bar's page is the page the user is looking at. */

/** `n` pages of `height` px, 20 px apart, from y = 40. */
const stack = (n: number, height: number) =>
    Array.from({ length: n }, (_, i) => ({ top: 40 + i * (height + 20), height }));

describe('pageShownMost', () => {
    it('is the page that shows the most of itself', () => {
        const pages = stack(4, 1000);
        expect(pageShownMost(pages, 0, 700)).toBe(0);
        /* 340 px of page 0, 340 px of page 1: the first of two equals. */
        expect(pageShownMost(pages, 700, 700)).toBe(0);
        expect(pageShownMost(pages, 760, 700)).toBe(1);
        expect(pageShownMost(pages, 3 * 1020 + 40, 700)).toBe(3);
    });

    it('gives the caret\'s page a tie, and only a tie', () => {
        const pages = stack(12, 250);
        /* Three whole pages fit: 9, 10 and 11 (0-based). */
        const top = 40 + 9 * 270;
        expect(pageShownMost(pages, top, 820)).toBe(9);
        expect(pageShownMost(pages, top, 820, 11)).toBe(11);
        expect(pageShownMost(pages, top, 820, 2)).toBe(9);
        /* The caret's page peeks in: it does not win. */
        expect(pageShownMost(pages, top + 200, 600, 9)).toBe(10);
    });

    it('is nothing when no page is in view', () => {
        expect(pageShownMost([], 0, 700)).toBeUndefined();
        expect(pageShownMost(stack(2, 100), 5000, 700)).toBeUndefined();
        expect(pageShownMost(stack(2, 100), 5000, 700, 1)).toBeUndefined();
    });
});
