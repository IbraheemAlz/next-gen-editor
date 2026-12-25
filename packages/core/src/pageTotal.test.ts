/* Issue #1475 - `pageCount()` says how many pages the document has, also when a
 * zoom has laid out fewer of them anew. */
import { createRoot } from 'solid-js';
import { expect, it, vi } from 'vitest';
import type { Event } from './types';

const listeners: Array<(e: Event) => void> = [];
const engine = {
    renderer: 'canvas2d',
    subscribe(fn: (e: Event) => void) {
        listeners.push(fn);
        return () => {};
    },
    dispatch: async () => ({ type: 'PONG' }),
};
vi.mock('./EngineProvider', () => ({
    useEngine: () => engine,
    useDocumentDefaults: () => undefined,
}));

/** What the engine says when it has painted `laid` pages. */
const paint = (laid: number, complete: boolean, total?: number): void => {
    const evt = {
        type: 'PAINTED',
        version: 1,
        paint_ms: 1,
        page_tops: Array.from({ length: laid }, (_, i) => i * 1060),
        page_heights: Array.from({ length: laid }, () => 1000),
        page_widths: Array.from({ length: laid }, () => 800),
        estimated_document_height: 0,
        is_full_layout: complete,
        ...(total === undefined ? {} : { total_pages: total }),
    } as unknown as Event;
    for (const l of [...listeners]) l(evt);
};

it('keeps the total through a zoom and drops it with the text', async () => {
    const { createEditorState } = await import('./createEditorState');
    createRoot((dispose) => {
        const state = createEditorState();
        paint(4, false);
        expect(state.pageCount()).toEqual({ laid: 4, complete: false });
        paint(12, true, 12);
        expect(state.pageCount()).toEqual({ laid: 12, complete: true, total: 12 });
        paint(4, false, 12);
        const known = state.pageCount();
        expect(known).toEqual({ laid: 4, complete: false, total: 12 });
        paint(4, false, 12);
        expect(state.pageCount(), 'an equal count is no change').toBe(known);
        paint(4, false);
        expect(state.pageCount()).toEqual({ laid: 4, complete: false });
        dispose();
    });
});
