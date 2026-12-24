/* Issue #1186 — "Not saved" follows the client's own answer. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event } from './types';
import { unsavedChangesOf } from './unsavedChanges';

function client() {
    const heard: ((evt: Event) => void)[] = [];
    return {
        hasUnsavedChanges: false,
        subscribe(fn: (evt: Event) => void) {
            heard.push(fn);
            return () => undefined;
        },
        answers(times = 1) {
            for (let i = 0; i < times; i++) heard.forEach((fn) => fn({ type: 'PONG' }));
        },
        listeners: heard,
    };
}

describe('unsavedChangesOf', () => {
    beforeEach(() => vi.useFakeTimers());
    afterEach(() => vi.useRealTimers());

    it('asks behind the answer, when the client has folded it in', () => {
        const engine = client();
        const { unsaved } = unsavedChangesOf(engine);
        engine.answers();
        engine.hasUnsavedChanges = true;
        expect(unsaved()).toBe(false);
        vi.runAllTimers();
        expect(unsaved()).toBe(true);
    });

    it('looks once for a burst, and is one per client', () => {
        const engine = client();
        const first = unsavedChangesOf(engine);
        expect(unsavedChangesOf(engine)).toBe(first);
        expect(engine.listeners).toHaveLength(1);
        engine.answers(50);
        expect(vi.getTimerCount()).toBe(1);
    });

    it('hears of a written file from whoever wrote it', () => {
        const engine = client();
        engine.hasUnsavedChanges = true;
        const { unsaved, recheck } = unsavedChangesOf(engine);
        expect(unsaved()).toBe(true);
        engine.hasUnsavedChanges = false;
        recheck();
        vi.runAllTimers();
        expect(unsaved()).toBe(false);
    });
});
