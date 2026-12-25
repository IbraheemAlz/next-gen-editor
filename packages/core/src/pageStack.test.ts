import { describe, expect, it } from 'vitest';
import { documentPages, isOnPage, pageIndexAt, type PageStack } from './pageStack';

/** Three pages, 100 px apart by a 20 px gap; the middle one is landscape. */
const pages: PageStack = { tops: [0, 120, 200], heights: [100, 60, 100] };

describe('pageIndexAt (#850)', () => {
    it('finds the page a point is on, in documents of mixed page sizes', () => {
        expect(pageIndexAt(pages, 0)).toBe(0);
        expect(pageIndexAt(pages, 99)).toBe(0);
        expect(pageIndexAt(pages, 120)).toBe(1);
        expect(pageIndexAt(pages, 179)).toBe(1);
        expect(pageIndexAt(pages, 250)).toBe(2);
    });

    it('gives the gap to the page above it, and clamps at both ends', () => {
        expect(pageIndexAt(pages, 110)).toBe(0);
        expect(pageIndexAt(pages, -30)).toBe(0);
        expect(pageIndexAt(pages, 9999)).toBe(2);
    });

    it('absorbs f32 noise at a page edge', () => {
        expect(pageIndexAt(pages, 119.98)).toBe(1);
    });

    it('knows nothing before the first layout', () => {
        expect(pageIndexAt({ tops: [], heights: [] }, 5)).toBeUndefined();
        expect(pageIndexAt(pages, Number.NaN)).toBeUndefined();
    });

    it('finds the right one of many pages', () => {
        const tops = Array.from({ length: 500 }, (_, i) => i * 1186.5);
        const many: PageStack = { tops, heights: tops.map(() => 1122.5) };
        for (const i of [0, 1, 39, 250, 499]) {
            expect(pageIndexAt(many, tops[i]! + 96)).toBe(i);
        }
    });
});

describe('isOnPage (#850)', () => {
    it('tells a point on the page from one past every page known so far', () => {
        expect(isOnPage(pages, 2, 250)).toBe(true);
        expect(isOnPage(pages, 2, 420)).toBe(false);
        expect(isOnPage(pages, 0, 110)).toBe(false);
        expect(isOnPage(pages, 7, 0)).toBe(false);
    });
});

describe('documentPages (#1475)', () => {
    it('tells all pages once they are known, though fewer are laid out now', () => {
        expect(documentPages(undefined)).toBeUndefined();
        const soFar = { laid: 4, complete: false };
        expect(documentPages(soFar)).toEqual(soFar);
        const all = { laid: 12, complete: true };
        expect(documentPages({ ...soFar, total: 12 })).toEqual(all);
        expect(documentPages({ ...all, total: 12 })).toEqual(all);
        expect(documentPages(all)).toEqual(all);
    });
});
