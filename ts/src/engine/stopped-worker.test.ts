/* A worker that is stopped in the middle of its work goes on with it for a
 * while (Chrome: two seconds). What it writes then belongs to its own session,
 * and the log may be another one's by now: an unsaved document that is brought
 * back, or the one after a reload. */
import 'fake-indexeddb/auto';
import { IDBFactory } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

type Log = typeof import('./event-log');

const insertText = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;
const bytes = (n: number): Uint8Array => new Uint8Array([n]);

/** The log as a page or worker of its own sees it. */
async function another(): Promise<Log> {
    vi.resetModules();
    return import('./event-log');
}

afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('a snapshot of a session whose log is another one’s by now', () => {
    it('is not taken, whether the session before it began or went on', async () => {
        const first = await another();
        await first.startLog('doc', { session: 'first', unread: false });
        await first.persistSnapshot(1, bytes(1));

        const recovered = await another();
        recovered.continueLog('first');
        await recovered.persistSnapshot(2, bytes(2));

        const next = await another();
        await next.startLog('doc', { session: 'next', unread: false });
        await next.persistSnapshot(1, bytes(9));
        await expect(first.persistSnapshot(3, bytes(3))).rejects.toThrow('another session');
        await expect(recovered.persistSnapshot(4, bytes(4))).rejects.toThrow('another session');

        /* The base without a snapshot is empty. */
        const { candidates } = await next.loadRecoveryLog();
        expect(candidates.map((c) => [...(c.snapshot ?? [])])).toEqual([[9], []]);
    });
});

describe('what a stopped worker still writes into the log of the next session (issue #1387)', () => {
    const texts = ({ commands }: Awaited<ReturnType<Log['loadRecoveryLog']>>) =>
        commands.map((c) => (c.cmd as { text?: string }).text);

    beforeEach(() => vi.stubGlobal('indexedDB', new IDBFactory()));

    async function reloaded(): Promise<{ stopped: Log; next: Log }> {
        const stopped = await another();
        const rows = await import('./sealed-rows');
        rows.setRowKey(await rows.tabRowKey());
        await stopped.startLog('doc', { session: 'first', unread: false });
        await stopped.appendCommand(1, insertText('old'));
        const next = await another();
        await next.startLog('doc', { session: 'next', unread: false });
        return { stopped, next };
    }

    it('is no change of its document, not in the archive either', async () => {
        const { stopped, next } = await reloaded();
        await next.appendCommand(1, insertText('new'));
        await stopped.appendCommand(2, insertText('late'));

        const log = await next.loadRecoveryLog();
        expect(texts(log)).toEqual(['new']);
        expect(log.commands[0], 'a mark of the row, not of the command').toEqual({
            seq: 1,
            cmd: insertText('new'),
        });
        expect(log.lastSeq, 'its number is free').toBe(1);

        const id = await next.archiveLog();
        expect((await next.listArchive())[0]).toMatchObject({ id, commandCount: 1 });
        await next.restoreArchive(id);
        expect(texts(await next.loadRecoveryLog())).toEqual(['new']);

        /* The session that is brought back goes on under its name. */
        const recovered = await another();
        recovered.continueLog('next');
        await recovered.appendCommand(2, insertText('er'));
        expect(texts(await recovered.loadRecoveryLog())).toEqual(['new', 'er']);
    });

    it('alone is nothing to bring back, and hides nothing', async () => {
        const { stopped, next } = await reloaded();
        /* Of a document with a password: only its own tab can read it. */
        await stopped.appendCommand(3, insertText('late'), { sealed: true });
        expect(await next.inspectActiveLog()).toMatchObject({ clean: true, hasContent: false });
        await next.appendCommand(1, insertText('new'));
        expect(await next.inspectActiveLog()).toMatchObject({ hasContent: true });
        const elsewhere = await another();
        expect(await elsewhere.isLogReadable()).toBe(true);
    });

    it('marks nothing: not the edits, the first words, the name, nor a gap', async () => {
        const { stopped, next } = await reloaded();
        await next.writeCleanMarker(false);
        await next.writeFirstWords('new');
        await next.writeDocumentName('New.docx');
        await next.writeJournalGap([3]);
        for (const late of [
            () => stopped.writeCleanMarker(true),
            () => stopped.writeFirstWords('old'),
            () => stopped.writeDocumentName(undefined),
            () => stopped.writeJournalGap([7, 8]),
            () => stopped.clearJournalGap(),
        ]) {
            await expect(late()).rejects.toThrow('another session');
        }
        await next.appendCommand(1, insertText('new'));
        expect(await next.loadCleanMarker()).toBe(false);
        expect(await next.loadRecoveryLog()).toMatchObject({
            documentName: 'New.docx',
            journalGapSeqs: [3],
        });
        await next.archiveLog();
        expect((await next.listArchive())[0]).toMatchObject({ firstWords: 'new' });
    });
});

describe('Recover while the engine does not answer', () => {
    /** Takes everything and says nothing but that it has begun. */
    class SilentWorker {
        static all: SilentWorker[] = [];
        onmessage: ((ev: { data: unknown }) => void) | null = null;
        onerror: unknown = null;
        sent: { id: number; type?: string }[] = [];
        stopped = (): void => undefined;
        constructor() {
            SilentWorker.all.push(this);
        }
        postMessage(msg: { id: number; type?: string }): void {
            this.sent.push(msg);
            if (msg.type !== 'INIT') return;
            queueMicrotask(() => {
                this.onmessage?.({ data: { up: true } });
                this.onmessage?.({ data: { id: msg.id, ok: true, renderer: 'canvas2d' } });
            });
        }
        terminate(): void {
            this.stopped();
        }
    }

    beforeEach(() => {
        SilentWorker.all = [];
        vi.stubGlobal('Worker', SilentWorker);
        vi.stubGlobal('location', { search: '', href: 'http://localhost/' });
        vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    });

    it('what it still writes while it is stopped does not get into the document brought back', async () => {
        vi.resetModules();
        const log = await import('./event-log');
        const { EngineClient } = await import('./engine-client');
        await log.openEventLog('doc');
        await log.appendCommand(1, insertText('p'));
        await log.appendCommand(2, insertText('recious'));
        await log.writeCleanMarker(false);
        const kept = await log.archiveLog();
        await log.openEventLog('doc');

        const crashed = vi.fn();
        const client = new EngineClient('doc', crashed);
        await client.init({} as OffscreenCanvas);
        expect(client.previousSessions.map((s) => s.id)).toEqual([kept]);

        const [worker] = SilentWorker.all;
        let late: Promise<void> | undefined;
        worker!.stopped = () => {
            setTimeout(() => (late = log.appendCommand(1, { type: 'SELECT_ALL' } as Command)), 1500);
        };
        void client.recoverPreviousSession(kept);
        await vi.waitFor(() => expect(crashed).toHaveBeenCalled(), { timeout: 9000 });
        await vi.waitFor(() => expect(late).toBeDefined(), { timeout: 3000 });
        await late;
        const { commands } = await log.loadRecoveryLog();
        expect(commands.map((c) => (c.cmd as { text?: string }).text)).toEqual(['p', 'recious']);
    }, 15_000);
});
