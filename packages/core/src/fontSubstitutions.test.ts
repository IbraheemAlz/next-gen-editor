/* Issue #474 - what stands in for the fonts of the document is said as it is
 * now: when it opens, when an edit brings a font, and not after it is closed.
 * `useEngine` is mocked: `EngineProvider.tsx` is JSX the node-side vitest does
 * not compile. */
import { createRoot } from 'solid-js';
import { expect, it, vi } from 'vitest';
import type { Event, FontSubstitution } from './types';

const listeners: Array<(e: Event) => void> = [];
const engine = {
    renderer: 'canvas2d',
    subscribe: (fn: (e: Event) => void) => {
        listeners.push(fn);
        return () => undefined;
    },
};
vi.mock('./EngineProvider', () => ({ useEngine: () => engine }));
const emit = (e: unknown): void => listeners.forEach((listener) => listener(e as Event));

const row = (family: string, substitute: string): FontSubstitution => ({
    family,
    slot: 'Latin',
    substitute,
    substitute_id: substitute.toLowerCase(),
    metric_compatible: true,
});

it('follows the document, its edits and its end', async () => {
    const { createEditorState } = await import('./createEditorState');
    createRoot((dispose) => {
        const state = createEditorState();
        const [calibri, georgia] = [row('Calibri', 'Carlito'), row('Georgia', 'Gelasio')];
        emit({ type: 'DOCUMENT_LOADED', paragraph_count: 1, substituted: [calibri] });
        expect(state.fontSubstitutions()).toEqual([calibri]);

        const missing = { type: 'MISSING_GLYPHS', text: '', emoji: '', families: ['georgia'] };
        emit({ ...missing, substituted: [calibri, georgia] });
        expect(state.fontSubstitutions()).toEqual([calibri, georgia]);
        /* A report of something else says nothing about them. */
        emit({ ...missing, text: '中', families: [] });
        expect(state.fontSubstitutions()).toEqual([calibri, georgia]);

        emit({ type: 'DOCUMENT_CLOSED' });
        expect(state.fontSubstitutions()).toEqual([]);
        dispose();
    });
});
