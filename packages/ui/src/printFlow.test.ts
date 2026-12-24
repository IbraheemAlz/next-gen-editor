import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event } from '@nge/core';
import { createPrintFlow, SLOW_PRINT_MS, type PrintState, type PrintSurface } from './printFlow';

/* Issue #849 - the print flow's state machine, without an engine or a
 * browser. */

const PDF_REPLY = {
    type: 'PDF_EXPORTED',
    bytes: new TextEncoder().encode('%PDF-1.7 two pages'),
    pages: 2,
} as Event;

interface Rig {
    flow: ReturnType<typeof createPrintFlow>;
    seen: PrintState['phase'][];
    states: PrintState[];
    surface: { [K in keyof PrintSurface]: ReturnType<typeof vi.fn> };
    exportPdf: ReturnType<typeof vi.fn>;
    /** Let the export answer. */
    answer(reply: Event | undefined): void;
    fail(error: Error): void;
}

function rig(over: Partial<Record<keyof PrintSurface, unknown>> = {}): Rig {
    const waiting: { resolve(e: Event | undefined): void; reject(e: Error): void }[] = [];
    const exportPdf = vi.fn(
        () =>
            new Promise<Event | undefined>((resolve, reject) => waiting.push({ resolve, reject })),
    );
    const surface = {
        showsPdf: vi.fn(() => true),
        printInFrame: vi.fn(() => Promise.resolve()),
        openInTab: vi.fn(() => true),
        download: vi.fn(),
        dispose: vi.fn(),
        ...over,
    } as Rig['surface'];
    const states: PrintState[] = [];
    const flow = createPrintFlow({
        exportPdf,
        surface: surface as unknown as PrintSurface,
        onState: (s) => states.push(s),
    });
    return {
        flow,
        states,
        get seen() {
            return states.map((s) => s.phase);
        },
        surface,
        exportPdf,
        answer: (reply) => waiting.shift()?.resolve(reply),
        fail: (error) => waiting.shift()?.reject(error),
    };
}

beforeEach(() => {
    vi.useFakeTimers();
});
afterEach(() => {
    vi.useRealTimers();
});

describe('createPrintFlow', () => {
    it('exports the document and opens the print dialog on that PDF', async () => {
        const r = rig();
        const done = r.flow.request();
        expect(r.flow.state()).toEqual({ phase: 'preparing', slow: false });
        r.answer(PDF_REPLY);
        await done;
        expect(r.seen).toEqual(['preparing', 'opening', 'idle']);
        const pdf = r.surface.printInFrame.mock.calls[0]?.[0] as Blob;
        expect(pdf.type).toBe('application/pdf');
        expect(await pdf.text()).toBe('%PDF-1.7 two pages');
        expect(r.surface.openInTab).not.toHaveBeenCalled();
        expect(r.surface.download).not.toHaveBeenCalled();
    });

    it('ignores a second request while one is under way', async () => {
        let framed: () => void = () => {};
        const r = rig({
            printInFrame: vi.fn(() => new Promise<void>((resolve) => (framed = resolve))),
        });
        const done = r.flow.request();
        await r.flow.request();
        expect(r.exportPdf).toHaveBeenCalledTimes(1);
        r.answer(PDF_REPLY);
        await vi.waitFor(() => expect(r.flow.state().phase).toBe('opening'));
        await r.flow.request();
        expect(r.exportPdf).toHaveBeenCalledTimes(1);
        framed();
        await done;
        /* Finished: the next one is a print of its own. */
        void r.flow.request();
        expect(r.exportPdf).toHaveBeenCalledTimes(2);
    });

    it('says that a long document is being prepared, and only a long one', async () => {
        const quick = rig();
        const quickDone = quick.flow.request();
        quick.answer(PDF_REPLY);
        await quickDone;
        await vi.advanceTimersByTimeAsync(SLOW_PRINT_MS * 2);
        expect(quick.states.some((s) => s.phase === 'preparing' && s.slow)).toBe(false);

        const long = rig();
        const longDone = long.flow.request();
        await vi.advanceTimersByTimeAsync(SLOW_PRINT_MS);
        expect(long.flow.state()).toEqual({ phase: 'preparing', slow: true });
        long.answer(PDF_REPLY);
        await longDone;
        expect(long.flow.state().phase).toBe('idle');
    });

    it('shows why the export was refused, and prints nothing', async () => {
        const r = rig();
        const done = r.flow.request();
        r.answer({ type: 'ERROR', message: 'ExportPdf: no font is loaded' } as Event);
        await done;
        expect(r.flow.state()).toEqual({
            phase: 'failed',
            message: 'The document could not be printed: no font is loaded',
        });
        expect(r.surface.printInFrame).not.toHaveBeenCalled();
        expect(r.surface.openInTab).not.toHaveBeenCalled();
        /* A failure does not block the next try. */
        const again = r.flow.request();
        r.answer(PDF_REPLY);
        await again;
        expect(r.flow.state().phase).toBe('idle');
    });

    it('is over without a word when the user cancels the export (#1025)', async () => {
        const r = rig();
        const done = r.flow.request();
        r.answer(undefined);
        await done;
        expect(r.seen).toEqual(['preparing', 'idle']);
        expect(r.surface.printInFrame).not.toHaveBeenCalled();
        await vi.advanceTimersByTimeAsync(SLOW_PRINT_MS * 2);
        expect(r.flow.state().phase).toBe('idle');
    });

    it('survives the worker going away under the export', async () => {
        const r = rig();
        const done = r.flow.request();
        r.fail(new Error('worker trapped'));
        await done;
        const state = r.flow.state();
        expect(state.phase).toBe('failed');
        expect(state.phase === 'failed' && state.message).toContain('the editor restarted');
        /* The slow notice of a print that is over never appears. */
        await vi.advanceTimersByTimeAsync(SLOW_PRINT_MS * 2);
        expect(r.flow.state().phase).toBe('failed');
    });

    it('opens the PDF in a tab when the frame is refused', async () => {
        const r = rig({ printInFrame: vi.fn(() => Promise.reject(new Error('refused'))) });
        const done = r.flow.request();
        r.answer(PDF_REPLY);
        await done;
        expect(r.surface.openInTab).toHaveBeenCalledTimes(1);
        expect(r.flow.state().phase).toBe('idle');
    });

    it('asks for one click when the tab is blocked too, without a new export', async () => {
        let allowed = false;
        const r = rig({
            printInFrame: vi.fn(() => Promise.reject(new Error('refused'))),
            openInTab: vi.fn(() => allowed),
        });
        const done = r.flow.request();
        r.answer(PDF_REPLY);
        await done;
        expect(r.flow.state().phase).toBe('blocked');
        r.flow.openBlocked();
        expect(r.flow.state().phase).toBe('blocked');
        allowed = true;
        r.flow.openBlocked();
        expect(r.flow.state().phase).toBe('idle');
        const pdf = r.surface.openInTab.mock.calls[2]?.[0] as Blob;
        expect(await pdf.text()).toBe('%PDF-1.7 two pages');
        expect(r.exportPdf).toHaveBeenCalledTimes(1);
        /* Nothing is kept for a click that comes later still. */
        r.flow.openBlocked();
        expect(r.surface.openInTab).toHaveBeenCalledTimes(3);
    });

    it('hands the file over in a browser that shows no PDF', async () => {
        const r = rig({ showsPdf: vi.fn(() => false) });
        const done = r.flow.request();
        r.answer(PDF_REPLY);
        await done;
        expect(r.surface.download).toHaveBeenCalledTimes(1);
        expect(r.surface.printInFrame).not.toHaveBeenCalled();
        expect(r.flow.state().phase).toBe('downloaded');
        r.flow.dismiss();
        expect(r.flow.state().phase).toBe('idle');
    });

    it('is not dismissed while it works', async () => {
        const r = rig();
        void r.flow.request();
        r.flow.dismiss();
        expect(r.flow.state().phase).toBe('preparing');
    });

    it('does nothing after its component is gone', async () => {
        const r = rig();
        const done = r.flow.request();
        r.flow.dispose();
        r.answer(PDF_REPLY);
        await done;
        expect(r.surface.printInFrame).not.toHaveBeenCalled();
        expect(r.surface.dispose).toHaveBeenCalledTimes(1);
        expect(r.seen).toEqual(['preparing']);
        await r.flow.request();
        expect(r.exportPdf).toHaveBeenCalledTimes(1);
    });
});
