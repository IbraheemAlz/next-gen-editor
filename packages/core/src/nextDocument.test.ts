/* Issue #259 - a document is on its way until everybody who brings one has said
 * that it is there. */
import { createEffect, createRoot } from 'solid-js';
import { describe, expect, it } from 'vitest';
import type { EngineHandle } from './EngineProvider';
import { createNextDocument, nextDocumentFor } from './nextDocument';

describe('createNextDocument', () => {
    it('is coming from the announcement until it is over, however often that is said', () => {
        const next = createNextDocument();
        expect(next.coming()).toBe(false);
        const over = next.announce();
        expect(next.coming()).toBe(true);
        over();
        over();
        expect(next.coming()).toBe(false);
    });

    it('two at once: the first to arrive does not end the wait for the other', () => {
        const next = createNextDocument();
        const first = next.announce();
        const second = next.announce();
        first();
        first();
        expect(next.coming()).toBe(true);
        second();
        expect(next.coming()).toBe(false);
    });

    it('whoever listens hears of it in the same task', () => {
        const next = createNextDocument();
        const heard: boolean[] = [];
        createRoot((dispose) => {
            createEffect(() => heard.push(next.coming()));
            queueMicrotask(dispose);
        });
        const over = next.announce();
        expect(heard).toEqual([false, true]);
        over();
        expect(heard).toEqual([false, true, false]);
    });

    it('there is one for each engine', () => {
        const engine = {} as EngineHandle;
        expect(nextDocumentFor(engine)).toBe(nextDocumentFor(engine));
        expect(nextDocumentFor(engine)).not.toBe(nextDocumentFor({} as EngineHandle));
    });
});
