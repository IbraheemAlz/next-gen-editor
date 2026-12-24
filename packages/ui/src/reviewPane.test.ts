/* Issue #863 — when the review column is there, and what the session keeps. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineHandle } from '@nge/core';
import { paneOpen, reviewPaneFor } from './reviewPane';

const engine = () => ({}) as EngineHandle;

describe('the review column', () => {
    const kept = new Map<string, string>();
    beforeEach(() => {
        kept.clear();
        vi.stubGlobal('sessionStorage', {
            getItem: (key: string) => kept.get(key) ?? null,
            setItem: (key: string, value: string) => void kept.set(key, value),
            removeItem: (key: string) => void kept.delete(key),
        });
        vi.stubGlobal('matchMedia', undefined);
    });

    it('comes by itself only with something in it and room for it', () => {
        expect(paneOpen('auto', false, true)).toBe(false);
        expect(paneOpen('auto', true, true)).toBe(true);
        expect(paneOpen('auto', true, false)).toBe(false);
        for (const holds of [true, false]) {
            for (const room of [true, false]) {
                expect(paneOpen('open', holds, room)).toBe(true);
                expect(paneOpen('closed', holds, room)).toBe(false);
            }
        }
    });

    it('opens with the first comment and closes with the last change', () => {
        const pane = reviewPaneFor(engine());
        expect(pane.open()).toBe(false);
        pane.report('comments', 1);
        pane.report('changes', 2);
        expect(pane.open()).toBe(true);
        pane.report('comments', 0);
        expect(pane.open()).toBe(true);
        pane.report('changes', 0);
        expect(pane.open()).toBe(false);
    });

    it('keeps what the user chose, also after a reload', () => {
        const pane = reviewPaneFor(engine());
        pane.report('comments', 3);
        pane.toggle();
        expect(pane.open()).toBe(false);
        pane.report('comments', 4);
        expect(pane.open()).toBe(false);
        const reloaded = reviewPaneFor(engine());
        reloaded.report('comments', 4);
        expect(reloaded.open()).toBe(false);
        reloaded.toggle();
        reloaded.report('comments', 0);
        expect(reloaded.open()).toBe(true);
    });

    it('shows a comment just written, whatever was chosen', () => {
        const pane = reviewPaneFor(engine());
        pane.toggle();
        pane.toggle();
        expect(pane.open()).toBe(false);
        pane.showNew();
        pane.report('comments', 1);
        expect(pane.open()).toBe(true);
    });

    it('works where the page may keep nothing', () => {
        vi.stubGlobal('sessionStorage', {
            getItem: () => {
                throw new Error('denied');
            },
            setItem: () => {
                throw new Error('denied');
            },
        });
        const pane = reviewPaneFor(engine());
        pane.toggle();
        expect(pane.open()).toBe(true);
    });
});
