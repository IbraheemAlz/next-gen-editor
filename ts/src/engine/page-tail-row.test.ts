/* Issue #1370 - the note of a page that went, in the log it belongs to. */
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;
const left = { newest: 1, rows: [], unrun: [{ cmd: insert('b') }], lost: 0, tries: 0 };

let log: typeof import('./event-log');
let notes: typeof import('./page-note');

beforeEach(async () => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    const map = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (k: string) => map.get(k) ?? null,
        setItem: (k: string, v: string) => void map.set(k, v),
        removeItem: (k: string) => void map.delete(k),
    });
    vi.resetModules();
    log = await import('./event-log');
    notes = await import('./page-note');
    await log.openEventLog('doc', 'mine');
    await log.appendCommand(1, insert('a'));
    await log.writeCleanMarker(true);
});

const leave = (session = 'mine', db = log.PRIMARY_DB): void =>
    notes.leavePageNote(db, session, left, false);
const tail = async () => (await log.loadRecoveryLog()).pageTail;

describe('the row of a page’s tail', () => {
    it('is the note, read with the log, which is unsaved with it', async () => {
        expect(await tail()).toBeUndefined();
        leave();
        expect(await log.inspectActiveLog()).toMatchObject({ clean: false });
        expect(await tail()).toEqual(left);
        expect(await tail(), 'a look takes nothing away').toEqual(left);
        await log.dropPageTail();
        expect(await tail()).toBeUndefined();
        expect(await log.inspectActiveLog()).toMatchObject({ clean: true });
    });

    it('is never another session’s', async () => {
        leave('of last week');
        expect(await log.inspectActiveLog()).toMatchObject({ clean: true });
        expect(await tail()).toBeUndefined();
        expect(notes.readPageNote(log.PRIMARY_DB)).toBeUndefined();
    });

    it('stays where it is while the log does not answer', async () => {
        leave('mine', 'engine-log-2');
        const refused = vi.spyOn(IDBFactory.prototype, 'open').mockImplementation(() => {
            throw new DOMException('blocked', 'SecurityError');
        });
        await expect(log.inspectActiveLog('engine-log-2')).rejects.toThrow();
        await expect(log.archiveLog('engine-log-2')).rejects.toThrow();
        refused.mockRestore();
        expect(notes.readPageNote('engine-log-2')).toBeDefined();
    });

    it('goes into the archive and back with its document, and ends with it', async () => {
        leave();
        const id = await log.archiveLog();
        expect(notes.readPageNote(log.PRIMARY_DB), 'moved').toBeUndefined();
        await log.openEventLog('doc', 'next');
        expect(await tail(), 'a new session has none').toBeUndefined();
        expect(await log.restoreArchive(id)).toBe(true);
        expect(await tail()).toEqual(left);

        /* The page that brings it back goes, too: what it leaves is the newer one. */
        const newer = { ...left, tries: 1 };
        const { session } = await log.loadRecoveryLog();
        notes.leavePageNote(log.PRIMARY_DB, session!, newer, false);
        expect(await tail()).toEqual(newer);
        const again = await log.archiveLog();
        await log.openEventLog('doc', 'next');
        expect(await log.restoreArchive(again)).toBe(true);
        expect(await tail()).toEqual(newer);
    });

    it('is content: a log that holds nothing else is worth an offer', async () => {
        await log.openEventLog('doc', 'mine');
        expect(await log.inspectActiveLog()).toMatchObject({ clean: true, hasContent: false });
        leave();
        expect(await log.inspectActiveLog()).toMatchObject({ clean: false, hasContent: true });
    });

    it('names a document the engine had read nothing of, and says that words are missing', async () => {
        const offer = async (unrun: { cmd: Command; moved?: boolean }[], words?: string) => {
            await log.openEventLog('doc', 'mine');
            if (words !== undefined) await log.writeFirstWords(words);
            notes.leavePageNote(log.PRIMARY_DB, 'mine', { ...left, unrun }, false);
            const id = await log.archiveLog();
            const entry = (await log.listArchive()).find((e) => e.id === id)!;
            await log.discardArchive(id);
            return { words: entry.firstWords, missing: entry.lastWordsMissing };
        };
        const typed = [insert('Dear'), { type: 'SPLIT_PARAGRAPH' } as Command, insert('all')];
        const unrun = typed.map((cmd) => ({ cmd }));
        expect(await offer(unrun)).toEqual({ words: 'Dear all', missing: undefined });
        expect(await offer(unrun, '')).toEqual({ words: 'Dear all', missing: undefined });
        expect(await offer(unrun, 'Minutes')).toEqual({ words: 'Minutes', missing: undefined });
        const gone = { cmd: { type: 'INSERT_IMAGE' } as unknown as Command, moved: true };
        expect(await offer([gone, ...unrun])).toEqual({ words: 'Dear all', missing: true });
    });

    it('comes from the worker where the page could not open the log', async () => {
        await log.writeCleanMarker(true);
        leave();
        const note = notes.readPageNote(log.PRIMARY_DB)!;
        await log.startLog('doc', { session: 'next', unread: true, note });
        expect(await log.listArchive()).toMatchObject([{ decision: 'undecided' }]);
        await log.restoreArchive();
        expect(await tail()).toEqual(left);
    });
});
