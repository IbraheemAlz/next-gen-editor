import { describe, expect, it } from 'vitest';
import { pageAt } from './page-in-view';

/* Issue #850 - the status bar's page is the page the user is at. */

/** `n` pages of `height` px, 20 px apart, from y = 40. */
const stack = (n: number, height: number) =>
    Array.from({ length: n }, (_, i) => ({ top: 40 + i * (height + 20), height }));

/** The caret's line on page `page` of `pages`, `down` px below its top. */
const line = (pages: ReturnType<typeof stack>, page: number, down: number) => ({
    page,
    top: pages[page]!.top + down,
    height: 20,
});

describe('pageAt', () => {
    it("is the caret's page while its line can be seen", () => {
        const pages = stack(4, 1000);
        /* 500 px of page 0 above 180 px of page 1, and the caret on that. */
        expect(pageAt(pages, 540, 700, line(pages, 1, 96))).toBe(1);
        /* A part of the line is enough, above and below. */
        expect(pageAt(pages, 540, 700, line(pages, 1, 175))).toBe(1);
        expect(pageAt(pages, 640, 700, line(pages, 0, 590))).toBe(0);
        /* A small zoom: three whole pages, the caret on the last of them. */
        const small = stack(12, 250);
        expect(pageAt(small, 40 + 9 * 270, 820, line(small, 11, 20))).toBe(11);
    });

    it('is the page that shows the most of itself when the view left the caret', () => {
        const pages = stack(4, 1000);
        expect(pageAt(pages, 0, 700)).toBe(0);
        /* 340 px of page 0, 340 px of page 1: the first of two equals. */
        expect(pageAt(pages, 700, 700)).toBe(0);
        expect(pageAt(pages, 760, 700)).toBe(1);
        expect(pageAt(pages, 3 * 1020 + 40, 700)).toBe(3);
        /* The caret's page peeks in, the caret does not. */
        expect(pageAt(pages, 760, 700, line(pages, 0, 96))).toBe(1);
        expect(pageAt(pages, 760, 700, line(pages, 3, 96))).toBe(1);
    });

    it('is nothing when no page is in view', () => {
        expect(pageAt([], 0, 700)).toBeUndefined();
        const pages = stack(2, 100);
        expect(pageAt(pages, 5000, 700)).toBeUndefined();
        expect(pageAt(pages, 5000, 700, line(pages, 1, 20))).toBeUndefined();
    });
});
