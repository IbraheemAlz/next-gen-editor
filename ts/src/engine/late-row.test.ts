/* Issue #1290 - two sessions number their commands from 1, and the worker of a page
 * that is loaded anew runs on for a while. Its row and one of the next session may
 * have the same number: whoever opened a long file, lost patience and pressed F5 has
 * a row 1 in both. */
import 'fake-indexeddb/auto';
import { IDBFactory } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

type Log = typeof import('./event-log');

const insertText = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;

/** The log as a page or worker of its own sees it. */
async function another(): Promise<Log> {
    vi.resetModules();
    return import('./event-log');
}

const texts = async (log: Log): Promise<unknown[]> =>
    (await log.loadRecoveryLog()).commands.map((c) => (c.cmd as { text?: string }).text);

/** A worker that was stopped before its row 1, and the session behind it. */
async function reloaded(): Promise<{ stopped: Log; next: Log }> {
    const stopped = await another();
    await stopped.startLog('doc', { session: 'first', unread: false });
    const next = await another();
    await next.startLog('doc', { session: 'next', unread: false });
    return { stopped, next };
}

describe('two rows with one number', () => {
    beforeEach(() => vi.stubGlobal('indexedDB', new IDBFactory()));
    afterEach(() => {
        vi.unstubAllGlobals();
        vi.restoreAllMocks();
    });

    it('the late one does not take the place of the new session’s', async () => {
        const { stopped, next } = await reloaded();
        await next.appendCommand(1, insertText('new'));
        await expect(stopped.appendCommand(1, insertText('late'))).rejects.toThrow(
            'another session',
        );
        await next.appendCommand(2, insertText('er'));
        expect(await texts(next)).toEqual(['new', 'er']);
        expect((await next.loadRecoveryLog()).logComplete).toBe(true);
    });

    it('the late one gives its place to the new session’s', async () => {
        const { stopped, next } = await reloaded();
        await stopped.appendCommand(1, insertText('late'));
        await next.appendCommand(1, insertText('new'));
        expect(await texts(next)).toEqual(['new']);
    });

    it('a row that is stored a second time stands there once', async () => {
        const { next } = await reloaded();
        await next.appendCommand(1, insertText('new'));
        /* The page stores what it knows once its worker is gone (`storeTail`). */
        const page = await another();
        page.continueLog('next');
        await page.appendCommand(1, insertText('new'));
        await page.appendCommand(2, insertText('er'));
        expect(await texts(next)).toEqual(['new', 'er']);
    });

    it('nobody asks anything as long as no number is taken', async () => {
        const { next } = await reloaded();
        const db = await next.appendCommand(1, insertText('a')).then(async () => {
            const { IDBDatabase } = await import('fake-indexeddb');
            return vi.spyOn(IDBDatabase.prototype, 'transaction');
        });
        for (let seq = 2; seq <= 6; seq++) await next.appendCommand(seq, insertText('b'));
        expect(db.mock.calls.map(([stores]) => stores)).toEqual(Array(5).fill('commands'));
    });

    it('a store that takes nothing is still a failed write', async () => {
        const { next } = await reloaded();
        const { IDBObjectStore } = await import('fake-indexeddb');
        vi.spyOn(IDBObjectStore.prototype, 'add').mockImplementation(() => {
            throw new DOMException('no room left', 'QuotaExceededError');
        });
        await expect(next.appendCommand(1, insertText('x'))).rejects.toThrow('no room left');
    });
});
