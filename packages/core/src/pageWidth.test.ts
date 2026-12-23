/* Issue #737 - the page width at 100 % comes from the engine's device-px
 * page width and the zoom OF THAT PAINT, so a card that lags the zoom (or
 * the zoom lagging the card) cannot change it. */
import { describe, expect, it } from 'vitest';
import { MAX_PAINT_SCALE, SCREEN_DPI_SCALE } from './caretReveal';
import { pageWidthAt100Css } from './pageWidth';

const A4_PT = 595.3;
const A4_CSS = Math.round(A4_PT * SCREEN_DPI_SCALE * 100) / 100; // 793.73

/** What the engine reports for an A4 page painted at `zoom` on `dpr`. */
function engineDeviceWidth(zoom: number, dpr: number): number {
    const base = dpr * SCREEN_DPI_SCALE;
    const scale = Math.min(base * zoom, Math.max(MAX_PAINT_SCALE, base));
    return A4_PT * scale;
}

describe('pageWidthAt100Css (#737)', () => {
    it('is A4 at 100 % on a 1x display', () => {
        expect(pageWidthAt100Css(engineDeviceWidth(1, 1), 1, 1)).toBe(A4_CSS);
    });

    it('does not depend on the zoom the page was painted at', () => {
        for (const zoom of [0.25, 0.5, 0.75, 1, 1.28, 1.5, 2, 3, 4]) {
            expect(pageWidthAt100Css(engineDeviceWidth(zoom, 1), zoom, 1)).toBe(A4_CSS);
        }
    });

    it('does not depend on the display density', () => {
        for (const dpr of [1, 1.25, 1.5, 2, 3]) {
            expect(pageWidthAt100Css(engineDeviceWidth(1, dpr), 1, dpr)).toBe(A4_CSS);
        }
    });

    it('survives the paint-scale cap (a zoom past MAX_PAINT_SCALE stretches the bitmap)', () => {
        /* dpr 2 x 4/3 x 2 = 5.33 > 4 device px per pt: the cap bites at 200 %. */
        expect(pageWidthAt100Css(engineDeviceWidth(2, 2), 2, 2)).toBe(A4_CSS);
        expect(pageWidthAt100Css(engineDeviceWidth(4, 1), 4, 1)).toBe(A4_CSS);
    });

    it('is the section\'s own width, so a landscape page 0 fits as landscape', () => {
        const landscapeCss = Math.round(841.9 * SCREEN_DPI_SCALE * 100) / 100;
        const deviceWidth = 841.9 * SCREEN_DPI_SCALE * 1.5; // dpr 1, zoom 150 %
        expect(pageWidthAt100Css(deviceWidth, 1.5, 1)).toBe(landscapeCss);
    });

    it('absorbs f32 noise in the reported width (no spurious page-size change)', () => {
        const w = engineDeviceWidth(1.28, 1);
        expect(pageWidthAt100Css(w * (1 + 1e-7), 1.28, 1)).toBe(
            pageWidthAt100Css(w * (1 - 1e-7), 1.28, 1),
        );
    });

    it('answers undefined without a usable width or zoom', () => {
        expect(pageWidthAt100Css(undefined, 1, 1)).toBeUndefined();
        expect(pageWidthAt100Css(0, 1, 1)).toBeUndefined();
        expect(pageWidthAt100Css(-5, 1, 1)).toBeUndefined();
        expect(pageWidthAt100Css(Number.NaN, 1, 1)).toBeUndefined();
        expect(pageWidthAt100Css(800, 0, 1)).toBeUndefined();
    });
});

/* ---- createEditorState().pageWidthAt100 ------------------------------- */

import { createRoot } from 'solid-js';
import { afterEach, beforeEach, vi } from 'vitest';
import type { Event } from './types';

interface FakeEngine {
    renderer: string;
    listeners: Array<(e: Event) => void>;
    subscribe(fn: (e: Event) => void): () => void;
}
const current: { engine: FakeEngine } = { engine: undefined as unknown as FakeEngine };
vi.mock('./EngineProvider', () => ({
    useEngine: () => current.engine,
    useDocumentDefaults: () => undefined,
}));
const emit = (e: unknown): void => {
    for (const l of current.engine.listeners) l(e as Event);
};

const POS = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const zoomReply = (zoom: number) => ({
    type: 'SELECTION_CHANGED',
    range: { start: POS, end: POS },
    caret: { x: 0, y: 0, w: 1, h: 16 },
    rects: [],
    tab_stops: [],
    can_undo: false,
    can_redo: false,
    is_tracking_changes: false,
    field_code_view: false,
    document_revision: 1,
    zoom,
});
const painted = (widths: number[]) => ({
    type: 'PAINTED',
    version: 1,
    paint_ms: 1,
    page_tops: widths.map((_, i) => i * 2000),
    page_heights: widths.map(() => 1500),
    page_widths: widths,
    estimated_document_height: 0,
});

beforeEach(() => {
    const engine: FakeEngine = {
        renderer: 'canvas2d',
        listeners: [],
        subscribe(fn) {
            engine.listeners.push(fn);
            return () => {};
        },
    };
    current.engine = engine;
});
afterEach(() => {
    vi.unstubAllGlobals();
});

describe('createEditorState().pageWidthAt100 (#737)', () => {
    it('is the same page width whichever zoom the paint was made at, and ignores a lagging card', async () => {
        const { createEditorState } = await import('./createEditorState');
        const dispose = createRoot((d) => {
            const state = createEditorState();
            expect(state.pageWidthAt100()).toBeUndefined();

            /* The boot paint at 100 %. */
            emit(painted([engineDeviceWidth(1, 1)]));
            expect(state.pageWidthAt100()).toBe(A4_CSS);

            /* A zoom to 128 %: the reply (new zoom) lands first, the repaint's
               PAINTED after it. The value never moves - in particular it does
               not pass through card-width ÷ new-zoom while the DOM card is
               still the 100 % one. */
            const seen: Array<number | undefined> = [];
            emit(zoomReply(1.28));
            seen.push(state.pageWidthAt100());
            emit(painted([engineDeviceWidth(1.28, 1)]));
            seen.push(state.pageWidthAt100());
            expect(seen).toEqual([A4_CSS, A4_CSS]);

            /* ... and again through the paint-scale cap. */
            emit(zoomReply(4));
            emit(painted([engineDeviceWidth(4, 1)]));
            expect(state.pageWidthAt100()).toBe(A4_CSS);
            return d;
        });
        dispose();
    });

    it('follows the page size (a landscape first section) and keeps the last on a width-less paint', async () => {
        const { createEditorState } = await import('./createEditorState');
        vi.stubGlobal('window', { devicePixelRatio: 2 });
        const dispose = createRoot((d) => {
            const state = createEditorState();
            emit(painted([engineDeviceWidth(1, 2)]));
            expect(state.pageWidthAt100()).toBe(A4_CSS);

            const landscapePt = 841.9;
            emit(painted([landscapePt * SCREEN_DPI_SCALE * 2]));
            expect(state.pageWidthAt100()).toBe(Math.round(landscapePt * SCREEN_DPI_SCALE * 100) / 100);

            /* A paint that reports no widths (a pre-#280 producer / a harness
               path) cannot say anything: the last answer stands. */
            const before = state.pageWidthAt100();
            emit({ ...painted([]), page_tops: [0], page_heights: [1500] });
            expect(state.pageWidthAt100()).toBe(before);
            return d;
        });
        dispose();
    });
});
