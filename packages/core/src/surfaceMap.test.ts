import { describe, expect, it } from 'vitest';
import { deviceRatioFor, SCREEN_DPI_SCALE } from './caretReveal';
import { surfaceCaretBox, surfacePages } from './surfaceMap';
import type { Rect } from './types';
import { anchoredScrollTop, captureAnchor, chooseAnchorPoint } from './zoomAnchor';

/* Issue #622 - a host with one `EditorSurface` in a scrolling box. The engine
 * tells the caret in device px, at the scale it paints with. */

const ORIGIN = { top: 40, left: 12 };
const HEIGHT_PT = 40 * 842;
const VIEW = 700;

/** The caret `pt` below the document's top, as the engine reports it. */
function caretAt(pt: number, zoom: number, dpr: number): Rect {
    const scale = deviceRatioFor(zoom, dpr) * SCREEN_DPI_SCALE * zoom;
    return { x: 72 * scale, y: pt * scale, w: scale, h: 14 * scale };
}
const css = (pt: number, zoom: number): number => pt * SCREEN_DPI_SCALE * zoom;

describe('the zoom of a one-canvas surface', () => {
    for (const dpr of [1, 1.5, 2]) {
        it(`keeps the caret where it is, 100 -> 150 -> 75 % at ${dpr} device px`, () => {
            const pt = 12_345;
            const box = (zoom: number) => surfaceCaretBox(ORIGIN, caretAt(pt, zoom, dpr), zoom, dpr);
            expect(box(1.5).top).toBeCloseTo(ORIGIN.top + css(pt, 1.5), 6);
            let zoom = 1;
            let scrollTop = box(zoom).top - 250;
            for (const next of [1.5, 0.75]) {
                const view = { scrollTop, clientHeight: VIEW };
                const at = chooseAnchorPoint(view, box(zoom));
                expect(at.kind).toBe('caret');
                const pages = (z: number) => surfacePages(ORIGIN, css(HEIGHT_PT, z));
                const anchor = captureAnchor(at.y, at.kind, view, pages(zoom), zoom)!;
                scrollTop = anchoredScrollTop(anchor, pages(next), next, {
                    scrollHeight: ORIGIN.top + css(HEIGHT_PT, next),
                    clientHeight: VIEW,
                })!;
                zoom = next;
                expect(Math.abs(box(zoom).top - scrollTop - 250)).toBeLessThan(2);
            }
        });
    }
});
