/* Issue #445 - `createEditorState().filePassword()` against a scripted engine
 * handle (`useEngine` mocked: `EngineProvider.tsx` is JSX the node-side vitest
 * does not compile). */
import { createRoot } from 'solid-js';
import { expect, it, vi } from 'vitest';
import type { Event, FilePasswordState } from './types';

const listeners: ((e: Event) => void)[] = [];
const engine = {
    renderer: 'canvas2d',
    /* Said before anybody listened. */
    filePassword: 'Set' as FilePasswordState,
    subscribe(fn: (e: Event) => void): () => void {
        listeners.push(fn);
        return () => {};
    },
};
vi.mock('./EngineProvider', () => ({ useEngine: () => engine }));

it('starts from what the client knows and follows the engine', async () => {
    const { createEditorState } = await import('./createEditorState');
    createRoot((dispose) => {
        const state = createEditorState();
        expect(state.filePassword()).toBe('Set');
        for (const told of ['Forgotten', 'None'] as const) {
            for (const tell of listeners) tell({ type: 'DOCUMENT_PASSWORD', state: told });
            expect(state.filePassword()).toBe(told);
        }
        dispose();
    });
});
