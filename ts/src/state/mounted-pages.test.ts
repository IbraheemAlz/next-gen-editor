import { describe, expect, it } from 'vitest';
import { KEEP_ALL_UP_TO, mountedPages, type PageStack } from './mounted-pages';

/* Issue #922 - a canvas and overlays only for the pages around the view. */

const HEIGHT = 1000;
const GAP = 20;
const VIEW = 800;

const stack = (n: number): PageStack => ({
    tops: Array.from({ length: n }, (_, i) => i * (HEIGHT + GAP)),
    heights: Array.from({ length: n }, () => HEIGHT),
});

const topOf = (page: number) => page * (HEIGHT + GAP);

describe('mountedPages', () => {
    it('keeps every page of a short document', () => {
        for (const n of [1, 2, KEEP_ALL_UP_TO]) {
            expect(mountedPages(stack(n), 0, VIEW)).toEqual({ first: 0, last: n - 1 });
        }
        expect(mountedPages(stack(KEEP_ALL_UP_TO + 1), 0, VIEW).last).toBeLessThan(KEEP_ALL_UP_TO);
    });

    it('is the pages a view and a half away, however long the document is', () => {
        const at = mountedPages(stack(500), topOf(400), VIEW);
        expect(at).toEqual({ first: 398, last: 401 });
        expect(mountedPages(stack(5000), topOf(400), VIEW)).toEqual(at);
        expect(mountedPages(stack(500), 0, VIEW).first).toBe(0);
    });

    it('covers what the view shows at any scroll position', () => {
        const pages = stack(40);
        let now = mountedPages(pages, 0, VIEW);
        for (let top = 0; top < topOf(40); top += 137) {
            now = mountedPages(pages, top, VIEW, now);
            const shown = pages.tops.flatMap((t, i) =>
                t < top + VIEW && t + HEIGHT > top ? [i] : [],
            );
            for (const i of shown) expect(i >= now.first && i <= now.last, `${i} at ${top}`).toBe(true);
            expect(now.last - now.first).toBeLessThan(9);
        }
    });

    it('does not take a page out and in again while the view goes to and fro', () => {
        const pages = stack(500);
        const before = mountedPages(pages, topOf(100), VIEW);
        const down = mountedPages(pages, topOf(100) + 600, VIEW, before);
        expect(down.first).toBeLessThanOrEqual(before.first);
        expect(mountedPages(pages, topOf(100), VIEW, down)).toEqual(down);
    });

    it('leaves the old pages behind on a jump', () => {
        const pages = stack(500);
        const before = mountedPages(pages, 0, VIEW);
        const after = mountedPages(pages, topOf(300), VIEW, before);
        expect(after).toEqual(mountedPages(pages, topOf(300), VIEW));
    });

    it('stays at the last page when the view is past what is laid out', () => {
        expect(mountedPages(stack(12), topOf(40), VIEW)).toEqual({ first: 11, last: 11 });
        expect(mountedPages({ tops: [], heights: [] }, 0, VIEW)).toEqual({ first: 0, last: 0 });
    });
});
