import { describe, expect, it } from 'vitest';
import {
    PAGE_TOP_GAP_PX,
    caretMoved,
    deviceRatioFor,
    pageTopScroll,
    revealScroll,
    selectionBox,
    type CaretPlacement,
    type ScrollView,
    type ViewBox,
} from './caretReveal';

const view = (scrollTop = 0, scrollLeft = 0): ScrollView => ({
    scrollTop,
    scrollLeft,
    clientWidth: 800,
    clientHeight: 600,
});

describe('selectionBox (issue #1451)', () => {
    const line = (top: number, left = 50, width = 400): ViewBox => ({ top, left, width, height: 20 });
    /** Where the view goes, `null` when it stays. */
    const goes = (v: ScrollView, first: ViewBox, last: ViewBox) => {
        const box = selectionBox(v, first, last, 32);
        return box ? revealScroll(v, box, 32) : null;
    };

    it('stays while a line of a long selection shows, wherever its ends are', () => {
        expect(goes(view(3000), line(100), line(9000))).toBeNull();
        /* One line at the lower edge, one at the upper. */
        expect(goes(view(0), line(580), line(9000))).toBeNull();
        expect(goes(view(3000), line(100), line(3000))).toBeNull();
    });

    it('goes to where a long selection begins when nothing of it shows', () => {
        const down = goes(view(0), line(4000), line(9000));
        expect(down).toEqual({ top: 4000 + 20 + 32 - 600, left: 0 });
        expect(goes(view(9500), line(4000), line(9000))).toEqual({ top: 4000 - 32, left: 0 });
        /* Half a line is none. */
        expect(goes(view(0), line(590), line(9000))?.top).toBe(590 + 20 + 32 - 600);
    });

    it('shows all of a selection that fits', () => {
        expect(goes(view(0), line(500), line(700))).toEqual({ top: 700 + 20 + 32 - 600, left: 0 });
        expect(goes(view(600), line(500), line(700))).toEqual({ top: 500 - 32, left: 0 });
        expect(goes(view(300), line(500), line(700))).toBeNull();
    });

    it('sideways stays on a line that is wider than the view, and goes to its nearer end', () => {
        const wide = { ...line(100, 0, 3000) };
        expect(goes(view(0, 1200), wide, wide)).toBeNull();
        expect(goes(view(0, 0), line(100, 1500), line(100, 1500))?.left).toBe(1500 + 32 - 800);
        expect(goes(view(0, 2500), line(100), line(100))?.left).toBe(450 - 32);
    });
});

describe('revealScroll (issue #387)', () => {
    it('leaves a caret that is already visible alone', () => {
        expect(revealScroll(view(0), { top: 100, left: 50, width: 2, height: 20 }, 32)).toBeNull();
    });

    it('scrolls down just enough to bring a caret below the view in, with the margin', () => {
        const next = revealScroll(view(0), { top: 700, left: 50, width: 2, height: 20 }, 32);
        expect(next).toEqual({ top: 700 + 20 + 32 - 600, left: 0 });
    });

    it('scrolls up to a caret above the view, keeping the margin', () => {
        const next = revealScroll(view(1000), { top: 900, left: 50, width: 2, height: 20 }, 32);
        expect(next).toEqual({ top: 900 - 32, left: 0 });
    });

    it('treats the margin band as outside the view', () => {
        /* 10 px from the bottom edge: inside the view, inside the margin. */
        const next = revealScroll(view(0), { top: 570, left: 50, width: 2, height: 20 }, 32);
        expect(next?.top).toBe(570 + 20 + 32 - 600);
    });

    it('reveals horizontally when the zoomed page is wider than the view', () => {
        const next = revealScroll(view(0, 0), { top: 100, left: 1200, width: 2, height: 20 }, 32);
        expect(next).toEqual({ top: 0, left: 1200 + 2 + 32 - 800 });
    });

    it('never scrolls to a negative offset', () => {
        const next = revealScroll(view(50), { top: 10, left: 0, width: 2, height: 20 }, 32);
        expect(next).toEqual({ top: 0, left: 0 });
    });

    it('aligns the top of a box taller than the view', () => {
        const next = revealScroll(view(0), { top: 2000, left: 0, width: 2, height: 900 }, 32);
        expect(next?.top).toBe(2000);
    });

    it('goes no further than the content does, and is at rest there (#674)', () => {
        const end = (scrollTop: number) => ({ ...view(scrollTop), scrollHeight: 2000, scrollWidth: 800 });
        const last = { top: 1970, left: 50, width: 2, height: 20 };
        expect(revealScroll(end(0), last, 32)).toEqual({ top: 1400, left: 0 });
        expect(revealScroll(end(1400), last, 32)).toBeNull();
    });

    it('reveals to the left in a right-to-left view, whose offsets are negative (#674)', () => {
        const rtl = (scrollLeft: number) => ({ ...view(0, scrollLeft), scrollWidth: 1300, scrollHeight: 600 });
        const at = (left: number) => ({ top: 100, left, width: 2, height: 20 });
        expect(revealScroll(rtl(0), at(-200), 32)).toEqual({ top: 0, left: -232 });
        expect(revealScroll(rtl(0), at(-490), 32)).toEqual({ top: 0, left: -500 });
        expect(revealScroll(rtl(-500), at(-490), 32)).toBeNull();
        expect(revealScroll(rtl(-500), at(780), 32)).toEqual({ top: 0, left: 0 });
    });

    it('does nothing for an unlaid-out (zero-size) viewport', () => {
        expect(
            revealScroll(
                { scrollTop: 0, scrollLeft: 0, clientWidth: 0, clientHeight: 0 },
                { top: 900, left: 0, width: 2, height: 20 },
            ),
        ).toBeNull();
    });
});

describe('pageTopScroll (issue #850: Go to page shows the page from its top)', () => {
    /* Engine px = 2 x CSS px; the page stack starts 40 CSS px down the
       scroll content. Pages of 1000 CSS px, 60 apart. */
    const pages = { tops: [0, 2120, 4240], heights: [2000, 2000, 2000] };
    const boxOf = (caretY: number, caretH = 40) => ({
        top: 40 + caretY / 2,
        left: 100,
        width: 1,
        height: caretH / 2,
    });

    it('puts the top edge of the caret`s page just below the top of the view', () => {
        const y = 4240 + 192; // the first line, one inch below the top of page 3
        const to = pageTopScroll(view(0), { y, h: 40 }, boxOf(y), pages, 32);
        expect(to).toEqual({ top: 40 + 4240 / 2 - PAGE_TOP_GAP_PX, left: 0 });
    });

    it('scrolls up as well as down', () => {
        const to = pageTopScroll(view(5000), { y: 192, h: 40 }, boxOf(192), pages, 32);
        expect(to?.top).toBe(40 - PAGE_TOP_GAP_PX);
    });

    it('shows the caret rather than the page edge when the first line is far down', () => {
        const y = 2120 + 1700; // 850 CSS px below the page's top, in a 600 px view
        const to = pageTopScroll(view(0), { y, h: 40 }, boxOf(y), pages, 32);
        const box = boxOf(y);
        expect(to?.top).toBe(box.top + box.height + 32 - 600);
    });

    it('waits for the geometry of a page that is laid out but not painted', () => {
        const y = 6360 + 192; // page 4: not among the pages
        expect(pageTopScroll(view(0), { y, h: 40 }, boxOf(y), pages, 32)).toBeUndefined();
        expect(
            pageTopScroll(view(0), { y: 10, h: 40 }, boxOf(10), { tops: [], heights: [] }, 32),
        ).toBeUndefined();
    });

    it('reveals sideways only when the caret is out of view there', () => {
        const wide = { ...boxOf(192), left: 1200 };
        expect(pageTopScroll(view(0, 0), { y: 192, h: 40 }, wide, pages, 32)?.left).toBe(
            1200 + 1 + 32 - 800,
        );
        expect(pageTopScroll(view(0, 7), { y: 192, h: 40 }, boxOf(192), pages, 32)?.left).toBe(7);
    });
});

describe('deviceRatioFor (issue #387, mirrors the engine paint-scale cap)', () => {
    it('is the device pixel ratio below the cap', () => {
        expect(deviceRatioFor(1, 1)).toBeCloseTo(1);
        expect(deviceRatioFor(2, 1)).toBeCloseTo(1);
        expect(deviceRatioFor(1, 2)).toBeCloseTo(2);
    });

    it('drops once the zoomed scale passes MAX_PAINT_SCALE', () => {
        /* dpr 2 × 4/3 × 3 = 8 device px per pt > 4: capped. */
        expect(deviceRatioFor(3, 2)).toBeCloseTo(4 / ((96 / 72) * 3));
    });
});

describe('caretMoved (issue #557: reveal only a caret that moved)', () => {
    const at = (over: Partial<CaretPlacement> = {}): CaretPlacement => ({
        x: 120,
        y: 400,
        h: 36,
        story: '',
        revision: 7,
        ...over,
    });

    it('counts the first placement as a move', () => {
        expect(caretMoved(undefined, at())).toBe(true);
    });

    it('keeps the view for a reply that left the caret where it was', () => {
        expect(caretMoved(at(), at())).toBe(false);
        /* Sub-pixel jitter is not a move. */
        expect(caretMoved(at(), at({ x: 120.2, y: 400.1 }))).toBe(false);
    });

    it('moves on another rect, another story or an edit', () => {
        expect(caretMoved(at(), at({ x: 140 }))).toBe(true);
        expect(caretMoved(at(), at({ y: 436 }))).toBe(true);
        expect(caretMoved(at(), at({ h: 48 }))).toBe(true);
        expect(caretMoved(at(), at({ story: '{"area":"Footer","page":0}' }))).toBe(true);
        expect(caretMoved(at(), at({ revision: 8 }))).toBe(true);
    });

    it('compares rects alone when the engine reports no revision', () => {
        expect(caretMoved(at({ revision: undefined }), at({ revision: undefined }))).toBe(false);
    });
});
