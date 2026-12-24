import { describe, expect, it } from 'vitest';
import { ANCHOR, anchorPlace } from './object-anchor';

const area = {
    width_pt: 600,
    margin_left_pt: 72,
    margin_right_pt: 72,
    text_left_pt: 72,
    text_width_pt: 456,
    cols: [{ width_pt: 456, space_pt: 0 }],
    direction: 'Ltr' as const,
    mirror_margins: false,
};
/* The page is 1200 CSS px wide: two to a point. */
const place = (over: Partial<typeof area> | object, x: number, rtl = false) =>
    anchorPlace({ ...area, ...over }, { x, y: 100, h: 20 }, rtl, 1200);

describe('the anchor of a selected floating object', () => {
    it('stands in the margin where the line begins, in the middle of its height', () => {
        expect(place({}, 500)).toEqual({ x: 144 - 6 - ANCHOR, y: 100 + 10 - ANCHOR / 2 });
        expect(place({}, 500, true).x).toBe(1056 + 6);
    });

    it('stands beside the column of the paragraph', () => {
        const cols = [
            { width_pt: 200, space_pt: 56 },
            { width_pt: 200, space_pt: 0 },
        ];
        expect(place({ cols }, 300).x).toBe(144 - 6 - ANCHOR);
        /* The second begins at 72 + 256 points. */
        expect(place({ cols }, 700).x).toBe(656 - 6 - ANCHOR);
        expect(place({ cols }, 700, true).x).toBe(1056 + 6);
        expect(place({ cols }, 300, true).x).toBe(144 + 400 + 6);
        /* Columns that are counted from the right. */
        const wide = [
            { width_pt: 100, space_pt: 56 },
            { width_pt: 300, space_pt: 0 },
        ];
        expect(place({ cols: wide, direction: 'Rtl' }, 1000).x).toBe(2 * 428 - 6 - ANCHOR);
        expect(place({ cols: wide, direction: 'Rtl' }, 300).x).toBe(144 - 6 - ANCHOR);
    });

    it('stays on the page', () => {
        expect(place({ text_left_pt: 2 }, 10).x).toBe(0);
        expect(place({ text_left_pt: 143 }, 10, true).x).toBe(1200 - ANCHOR);
    });

    it('stands at the edge of a page that may be mirrored', () => {
        expect(place({ mirror_margins: true }, 500).x).toBe(0);
        expect(place({ mirror_margins: true }, 500, true).x).toBe(1200 - ANCHOR);
    });
});
