import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, PdfConformance } from '@nge/core';
import { createPdfMaker, SLOW_FONT_MS } from './pdfMaker';

/* Issue #1025 - a PDF that waits for a font says so, and can be had without
 * it. */

/** An editor with `loads` fonts on their way. `arrive` brings (or fails) one. */
function rig(over: { duringExport?: boolean } = {}) {
    let load: { settled: Promise<boolean>; settle(brought: boolean): void } | undefined;
    const start = () => {
        let settle!: (brought: boolean) => void;
        const settled = new Promise<boolean>((resolve) => (settle = resolve));
        load = { settled, settle };
    };
    const made: string[] = [];
    let fonts = 'boxes';
    const says: boolean[] = [];
    let first = true;
    const maker = createPdfMaker({
        exportPdf: vi.fn(async (conformance: PdfConformance) => {
            made.push(`${conformance} with ${fonts}`);
            if (over.duringExport && first) start();
            first = false;
            return { type: 'PDF_EXPORTED', pages: made.length } as unknown as Event;
        }),
        fonts: {
            loading: () => load !== undefined,
            settled: async () => (load ? load.settled : false),
        },
        onWait: (w) => says.push(w),
    });
    return {
        maker,
        made,
        says,
        start,
        arrive: async (brought = true) => {
            const mine = load!;
            load = undefined;
            if (brought) fonts = 'every font';
            mine.settle(brought);
            await vi.advanceTimersByTimeAsync(0);
        },
    };
}

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe('createPdfMaker', () => {
    it('with no font on its way asks the engine in the same task, and says nothing', async () => {
        const r = rig();
        const pdf = r.maker.make('Plain');
        expect(r.made, 'what is typed next is not in it').toEqual(['Plain with boxes']);
        expect(await pdf).toMatchObject({ type: 'PDF_EXPORTED' });
        expect(r.says).toEqual([]);
    });

    it('waits for a font, and says so once it takes a while', async () => {
        const r = rig();
        r.start();
        const pdf = r.maker.make('A1b');
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS - 1);
        expect(r.says).toEqual([]);
        await vi.advanceTimersByTimeAsync(1);
        expect(r.says).toEqual([true]);
        expect(r.made).toEqual([]);
        await r.arrive();
        await pdf;
        expect(r.made).toEqual(['A1b with every font']);
        expect(r.says).toEqual([true, false]);
    });

    it('a quick font is not mentioned', async () => {
        const r = rig();
        r.start();
        const pdf = r.maker.make('A1b');
        await r.arrive();
        await pdf;
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS * 2);
        expect(r.says).not.toContain(true);
    });

    it('"now" makes it with what is there', async () => {
        const r = rig();
        r.start();
        const pdf = r.maker.make('A1b');
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS);
        r.maker.now();
        expect(await pdf).toMatchObject({ type: 'PDF_EXPORTED' });
        expect(r.made).toEqual(['A1b with boxes']);
        expect(r.says).toEqual([true, false]);
    });

    it('"cancel" makes none', async () => {
        const r = rig();
        r.start();
        const pdf = r.maker.make('A1b');
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS);
        r.maker.cancel();
        expect(await pdf).toBeUndefined();
        await r.arrive();
        expect(r.made).toEqual([]);
    });

    it('a font the export itself asked for: it is made again with it', async () => {
        const r = rig({ duringExport: true });
        const pdf = r.maker.make('Plain');
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS);
        expect(r.says).toEqual([true]);
        await r.arrive();
        expect(await pdf).toMatchObject({ pages: 2 });
        expect(r.made).toEqual(['Plain with boxes', 'Plain with every font']);
    });

    it('a font that could not be fetched: the file it has is the answer, "now" too', async () => {
        for (const end of [(r: ReturnType<typeof rig>) => r.arrive(false), (r: ReturnType<typeof rig>) => r.maker.now()]) {
            const r = rig({ duringExport: true });
            const pdf = r.maker.make('Plain');
            await vi.advanceTimersByTimeAsync(SLOW_FONT_MS);
            await end(r);
            expect(await pdf).toMatchObject({ pages: 1 });
            expect(r.made).toHaveLength(1);
        }
    });

    it('two PDFs that wait share one message and one answer', async () => {
        const r = rig();
        r.start();
        const both = [r.maker.make('A1b'), r.maker.make('X3')];
        await vi.advanceTimersByTimeAsync(SLOW_FONT_MS);
        r.maker.now();
        await Promise.all(both);
        expect(r.made).toEqual(['A1b with boxes', 'X3 with boxes']);
        expect(r.says).toEqual([true, false]);
    });
});
