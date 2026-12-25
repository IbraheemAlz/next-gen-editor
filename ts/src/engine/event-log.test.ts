/* Issue #332 - unit tests for the IndexedDB event log, run against
 * `fake-indexeddb` (no browser, no worker). Covers what the Playwright
 * `event-log-replay` spec used to prove through mocked rows: the #268
 * recovery-candidate shape (order, tail completeness, pinned base,
 * package attachment), pruning (#241) and package GC (#212), the #314
 * write-confirm contract, the #388 clean marker + archive, and the #390
 * journal-gap record. */
import { IDBFactory, IDBKeyRange, IDBObjectStore } from 'fake-indexeddb';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

type Log = typeof import('./event-log');

/** A pristine database AND a pristine module (the connection is cached at
 *  module scope). */
async function freshLog(): Promise<Log> {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    vi.resetModules();
    return import('./event-log');
}

const bytes = (...n: number[]): Uint8Array => new Uint8Array(n);
const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;

let log: Log;
beforeEach(async () => {
    log = await freshLog();
    await log.openEventLog('doc-1');
});

describe('recovery candidates (#268 / #241)', () => {
    it('an empty log yields only the snapshot-less base', async () => {
        const r = await log.loadRecoveryLog();
        expect(r.candidates).toEqual([{ seq: 0, snapshot: new Uint8Array(0), tailComplete: true }]);
        expect(r.commands).toEqual([]);
        expect(r.lastSeq).toBe(0);
        expect(r.logComplete).toBe(true);
        expect(r.journalGapSeqs).toEqual([]);
    });

    it('lists snapshots newest first, then the base; lastSeq spans commands and snapshots', async () => {
        for (let s = 1; s <= 5; s++) await log.appendCommand(s, insert(`c${s}`));
        await log.persistSnapshot(2, bytes(2));
        await log.persistSnapshot(4, bytes(4));
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([4, 2, 0]);
        expect(r.candidates.every((c) => c.tailComplete)).toBe(true);
        expect(r.commands.map((c) => c.seq)).toEqual([1, 2, 3, 4, 5]);
        expect(r.lastSeq).toBe(5);
        expect(r.logComplete).toBe(true);
        expect(r.candidates[0]?.takenAt).toBeTypeOf('number');
    });

    it('lastSeq never restarts below a snapshot taken past the last command row', async () => {
        await log.appendCommand(1, insert('a'));
        await log.persistSnapshot(9, bytes(9));
        expect((await log.loadRecoveryLog()).lastSeq).toBe(9);
    });

    it('keeps only the newest 3 snapshots and prunes commands strictly before the oldest retained (#241)', async () => {
        for (let s = 1; s <= 8; s++) await log.appendCommand(s, insert(`c${s}`));
        for (const s of [1, 2, 3, 4]) await log.persistSnapshot(s, bytes(s));
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([4, 3, 2, 0]);
        // snapshot 1 pruned -> commands <= 1 gone; every retained snapshot keeps its tail
        expect(r.commands.map((c) => c.seq)).toEqual([2, 3, 4, 5, 6, 7, 8]);
        expect(r.logComplete).toBe(false);
        // the snapshot-less base can no longer rebuild the document
        expect(r.candidates.at(-1)).toMatchObject({ seq: 0, tailComplete: false });
        expect(r.candidates.slice(0, 3).every((c) => c.tailComplete === true)).toBe(true);
    });

    it('never prunes commands while no snapshot exists', async () => {
        for (let s = 1; s <= 50; s++) await log.appendCommand(s, insert('x'));
        const r = await log.loadRecoveryLog();
        expect(r.commands).toHaveLength(50);
        expect(r.logComplete).toBe(true);
    });

    it('the pinned base survives pruning, is flagged, and loses its tail (#268)', async () => {
        for (let s = 1; s <= 10; s++) await log.appendCommand(s, insert(`c${s}`));
        await log.persistSnapshot(1, bytes(1), undefined, { pin: true });
        for (const s of [3, 5, 7, 9]) await log.persistSnapshot(s, bytes(s));
        const r = await log.loadRecoveryLog();
        // pinned (1) + the 3 newest ordinary ones
        expect(r.candidates.map((c) => c.seq)).toEqual([9, 7, 5, 1, 0]);
        const pinned = r.candidates.find((c) => c.seq === 1);
        expect(pinned?.pinned).toBe(true);
        // pruning passed the pinned base: it restores ALONE
        expect(pinned?.tailComplete).toBe(false);
        expect(r.candidates.filter((c) => c.pinned)).toHaveLength(1);
        expect(r.candidates.find((c) => c.seq === 5)?.tailComplete).toBe(true);
    });

    it('re-pinning hands the old pinned row back to ordinary pruning', async () => {
        await log.persistSnapshot(1, bytes(1), undefined, { pin: true });
        await log.persistSnapshot(2, bytes(2), undefined, { pin: true });
        for (const s of [3, 4, 5, 6]) await log.persistSnapshot(s, bytes(s));
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([6, 5, 4, 2, 0]);
        expect(r.candidates.find((c) => c.seq === 2)?.pinned).toBe(true);
    });

    it('openEventLog clears a previous session entirely, pin and journal gap included', async () => {
        await log.appendCommand(1, insert('a'));
        await log.persistSnapshot(1, bytes(1), { hash: 'h', bytes: bytes(7) }, { pin: true });
        await log.writeJournalGap([2, 3]);
        await log.openEventLog('doc-2');
        const r = await log.loadRecoveryLog();
        expect(r.candidates).toHaveLength(1);
        expect(r.commands).toEqual([]);
        expect(r.journalGapSeqs).toEqual([]);
    });
});

describe('detached source package (#212 / #314)', () => {
    it('attaches package bytes to the candidate that names them', async () => {
        await log.persistSnapshot(1, bytes(1), { hash: 'sha256-a', bytes: bytes(9, 9) });
        const [c] = (await log.loadRecoveryLog()).candidates;
        expect(c?.packageHash).toBe('sha256-a');
        expect(c?.package).toEqual(bytes(9, 9));
    });

    it('a later snapshot may name the stored package without re-shipping its bytes', async () => {
        await log.persistSnapshot(1, bytes(1), { hash: 'sha256-a', bytes: bytes(9) });
        await log.persistSnapshot(2, bytes(2), { hash: 'sha256-a' });
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.package?.[0])).toEqual([9, 9, undefined]);
    });

    it('does not rewrite a package the store already holds', async () => {
        await log.persistSnapshot(1, bytes(1), { hash: 'sha256-a', bytes: bytes(1) });
        // different bytes under the same content key: the stored ones win
        await log.persistSnapshot(2, bytes(2), { hash: 'sha256-a', bytes: bytes(2) });
        const [c] = (await log.loadRecoveryLog()).candidates;
        expect(c?.package).toEqual(bytes(1));
    });

    it('#314: a bytes-less package reference that the store lacks aborts and writes NOTHING', async () => {
        await log.appendCommand(1, insert('a'));
        const err = await log
            .persistSnapshot(1, bytes(1), { hash: 'sha256-missing' })
            .catch((e: unknown) => e);
        expect(err).toBeInstanceOf(log.PackageMissingError);
        expect((err as InstanceType<Log['PackageMissingError']>).hash).toBe('sha256-missing');
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([0]);
        expect(r.commands.map((c) => c.seq)).toEqual([1]);
    });

    it('#314: after PackageMissingError, re-sending the bytes lands the row with its package', async () => {
        await expect(
            log.persistSnapshot(1, bytes(1), { hash: 'sha256-a' }),
        ).rejects.toBeInstanceOf(log.PackageMissingError);
        await log.persistSnapshot(1, bytes(1), { hash: 'sha256-a', bytes: bytes(5) });
        const [c] = (await log.loadRecoveryLog()).candidates;
        expect(c).toMatchObject({ seq: 1, packageHash: 'sha256-a', package: bytes(5) });
    });

    it('#314: a missing-package abort does not disturb earlier snapshots or pruning bookkeeping', async () => {
        for (const s of [1, 2, 3]) await log.persistSnapshot(s, bytes(s));
        await expect(log.persistSnapshot(4, bytes(4), { hash: 'nope' })).rejects.toBeTruthy();
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([3, 2, 1, 0]);
        expect(r.logComplete).toBe(true);
    });

    it('GC: a package no retained snapshot names is dropped with the pruning', async () => {
        await log.persistSnapshot(1, bytes(1), { hash: 'old', bytes: bytes(1) });
        await log.persistSnapshot(2, bytes(2), { hash: 'new', bytes: bytes(2) });
        for (const s of [3, 4, 5]) await log.persistSnapshot(s, bytes(s), { hash: 'new' });
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([5, 4, 3, 0]);
        expect(r.candidates[0]?.package).toEqual(bytes(2));
        // 'old' is unreferenced after the pruning -> collected: naming it
        // without bytes is now a missing-package abort
        await expect(
            log.persistSnapshot(6, bytes(6), { hash: 'old' }),
        ).rejects.toBeInstanceOf(log.PackageMissingError);
    });

    it('GC keeps a package a pinned snapshot still names', async () => {
        await log.persistSnapshot(1, bytes(1), { hash: 'base', bytes: bytes(1) }, { pin: true });
        for (const s of [2, 3, 4, 5]) await log.persistSnapshot(s, bytes(s));
        const r = await log.loadRecoveryLog();
        const pinned = r.candidates.find((c) => c.pinned);
        expect(pinned?.package).toEqual(bytes(1));
    });

    it('a snapshot whose package row is gone reports the hash without bytes', async () => {
        // simulate pre-#314 loss: delete the packages row behind the log's back
        await log.persistSnapshot(1, bytes(1), { hash: 'h', bytes: bytes(1) });
        await new Promise<void>((resolve, reject) => {
            const open = indexedDB.open('engine-log');
            open.onsuccess = () => {
                const db = open.result;
                const tx = db.transaction('packages', 'readwrite');
                tx.objectStore('packages').delete('h');
                tx.oncomplete = () => {
                    db.close();
                    resolve();
                };
                tx.onerror = () => reject(tx.error);
            };
        });
        const [c] = (await log.loadRecoveryLog()).candidates;
        expect(c?.packageHash).toBe('h');
        expect(c?.package).toBeUndefined();
    });
});

describe('clean marker and archived session (#388)', () => {
    it('a freshly opened log is clean; the marker round-trips', async () => {
        expect(await log.loadCleanMarker()).toBe(true);
        await log.writeCleanMarker(false);
        expect(await log.loadCleanMarker()).toBe(false);
        await log.writeCleanMarker(true);
        expect(await log.loadCleanMarker()).toBe(true);
    });

    it('inspectActiveLog reports marker, content and time without touching the log', async () => {
        let s = await log.inspectActiveLog();
        expect(s).toMatchObject({ clean: true, hasContent: false });
        expect(s.at).toBeTypeOf('number');
        await log.appendCommand(1, insert('a'));
        await log.writeCleanMarker(false);
        s = await log.inspectActiveLog();
        expect(s).toMatchObject({ clean: false, hasContent: true });
        expect((await log.loadRecoveryLog()).commands).toHaveLength(1);
    });

    it('a snapshot alone counts as content', async () => {
        await log.persistSnapshot(1, bytes(1));
        expect((await log.inspectActiveLog()).hasContent).toBe(true);
    });

    it('no marker and no log reads as unknown (nothing to offer)', async () => {
        const fresh = await freshLog();
        expect(await fresh.loadCleanMarker()).toBeUndefined();
        expect(await fresh.inspectActiveLog()).toEqual({
            clean: undefined,
            hasContent: false,
            at: undefined,
        });
        expect(await fresh.listArchive()).toEqual([]);
    });

    async function dirtySession(): Promise<void> {
        await log.appendCommand(1, insert('one'));
        await log.appendCommand(2, insert('two'));
        await log.persistSnapshot(1, bytes(1), { hash: 'pkg', bytes: bytes(4) }, { pin: true });
        await log.writeCleanMarker(false);
    }

    it('archive survives the next openEventLog, which then starts clean and empty', async () => {
        await dirtySession();
        await log.archiveLog();
        await log.openEventLog('doc-2');
        expect(await log.loadCleanMarker()).toBe(true);
        expect((await log.loadRecoveryLog()).commands).toEqual([]);
        const info = (await log.listArchive())[0];
        expect(info?.commandCount).toBe(2);
        expect(info?.archivedAt).toBeTypeOf('number');
        expect(info?.lastEditAt).toBeTypeOf('number');
    });

    it('restoreArchive swaps the session back (commands, snapshots, package, pin), marks it unclean and consumes the archive', async () => {
        await dirtySession();
        await log.archiveLog();
        await log.openEventLog('doc-2');
        await log.appendCommand(1, insert('other session'));
        expect(await log.restoreArchive()).toBe(true);
        const r = await log.loadRecoveryLog();
        expect(r.commands.map((c) => c.cmd)).toEqual([insert('one'), insert('two')]);
        expect(r.candidates[0]).toMatchObject({ seq: 1, pinned: true, package: bytes(4) });
        expect(await log.loadCleanMarker()).toBe(false);
        expect(await log.listArchive()).toEqual([]);
        expect(await log.restoreArchive()).toBe(false);
    });

    /* Issue #1128 - the worker opens a log the page could not look into. */
    it('startLog names the session, and sets unsaved edits nobody has seen aside before it clears them', async () => {
        await dirtySession();
        await log.startLog('doc-2', { session: 'second', unread: true });
        const { session, commands } = await log.loadRecoveryLog();
        expect({ session, commands }).toEqual({ session: 'second', commands: [] });
        expect((await log.listArchive()).map((e) => e.commandCount)).toEqual([2]);

        /* One the page has dealt with is not set aside a second time. */
        await dirtySession();
        await log.startLog('doc-3', { session: 'third', unread: false });
        expect(await log.listArchive()).toHaveLength(1);
        /* Nor one that lost nothing. */
        await log.appendCommand(1, insert('saved'));
        await log.startLog('doc-4', { session: 'fourth', unread: true });
        expect(await log.listArchive()).toHaveLength(1);
    });

    it('discardArchive removes an entry; a second archive adds one (ring, #426)', async () => {
        await dirtySession();
        await log.archiveLog();
        await log.openEventLog('doc-2');
        await log.appendCommand(1, insert('x'));
        await new Promise((r) => setTimeout(r, 2)); // distinct archivedAt
        await log.archiveLog();
        const entries = await log.listArchive();
        expect(entries.map((e) => e.commandCount)).toEqual([1, 2]); // newest first
        await log.discardArchive(entries[1]!.id);
        expect((await log.listArchive()).map((e) => e.commandCount)).toEqual([1]);
        await log.discardArchive();
        expect(await log.listArchive()).toEqual([]);
    });

    it('a session set aside twice is ONE entry (#1098: a failed start leaves its log in place)', async () => {
        await dirtySession();
        await log.archiveLog();
        const again = await log.archiveLog();
        expect((await log.listArchive()).map((e) => e.id)).toEqual([again]);
    });

    it('the ring keeps the newest 3; a seen entry is evicted before an undecided one (#426)', async () => {
        for (let n = 1; n <= 3; n++) {
            await log.openEventLog(`doc-${n}`);
            for (let i = 1; i <= n; i++) await log.appendCommand(i, insert(`c${n}.${i}`));
            await log.writeCleanMarker(false);
            await log.archiveLog();
            await new Promise((r) => setTimeout(r, 2)); // distinct archivedAt
        }
        let entries = await log.listArchive();
        expect(entries.map((e) => e.commandCount)).toEqual([3, 2, 1]);
        /* Mark the NEWEST seen: it is the one evicted by the next archive. */
        await log.markArchiveSeen([entries[0]!.id]);
        await log.openEventLog('doc-4');
        await log.appendCommand(1, insert('c4'));
        await log.writeCleanMarker(false);
        await log.archiveLog();
        entries = await log.listArchive();
        expect(entries.map((e) => e.commandCount)).toEqual([1, 2, 1]);
        expect(entries.every((e) => e.decision === 'undecided')).toBe(true);
    });

    it('#653: the entry that pushes an undecided session out says so', async () => {
        const gaveWay = async () => (await log.listArchive()).map((e) => e.gaveWay);
        const another = async (n: number) => {
            await log.openEventLog(`doc-${n}`);
            await log.appendCommand(1, insert(`c${n}`));
            await log.writeCleanMarker(false);
            await log.archiveLog();
            await new Promise((r) => setTimeout(r, 2)); // distinct archivedAt
        };
        for (let n = 1; n <= 3; n++) await another(n);
        expect(await gaveWay()).toEqual([undefined, undefined, undefined]);
        await another(4);
        expect(await gaveWay()).toEqual([1, undefined, undefined]);
        /* One the user has seen and left is no loss to report. */
        await log.markArchiveSeen([(await log.listArchive()).at(-1)!.id]);
        await another(5);
        expect(await gaveWay()).toEqual([undefined, 1, undefined]);
    });

    it('#649: archiveLog answers the new entry id; the entry a restore is about to take out is neither evicted nor counted', async () => {
        const ids: string[] = [];
        for (let n = 1; n <= 3; n++) {
            await log.openEventLog(`doc-${n}`);
            await log.appendCommand(1, insert(`s${n}`));
            await log.writeCleanMarker(false);
            ids.push(await log.archiveLog());
            await new Promise((r) => setTimeout(r, 2)); // distinct archivedAt
        }
        expect(new Set(ids).size).toBe(3);
        expect((await log.listArchive()).map((e) => e.id)).toEqual([...ids].reverse());
        /* The current session is set aside while the OLDEST entry is being
           recovered: a full ring, but that entry is about to leave it. */
        await log.openEventLog('doc-current');
        await log.appendCommand(1, insert('current'));
        await log.writeCleanMarker(false);
        const current = await log.archiveLog(undefined, { leaving: ids[0]! });
        expect((await log.listArchive()).map((e) => e.id).sort()).toEqual([...ids, current].sort());
        expect(await log.restoreArchive(ids[0]!)).toBe(true);
        expect((await log.listArchive()).map((e) => e.id).sort()).toEqual(
            [ids[1]!, ids[2]!, current].sort(),
        );
        /* Without the option the same archive evicts the oldest entry. */
        await log.openEventLog('doc-next');
        await log.appendCommand(1, insert('next'));
        await log.writeCleanMarker(false);
        await log.archiveLog();
        expect((await log.listArchive()).map((e) => e.id)).not.toContain(ids[1]!);
    });

    it('restoreArchive(id) restores that entry and leaves the others (#426)', async () => {
        await dirtySession();
        await log.archiveLog();
        await log.openEventLog('doc-2');
        await log.appendCommand(1, insert('only one'));
        await log.writeCleanMarker(false);
        await new Promise((r) => setTimeout(r, 2)); // distinct archivedAt
        await log.archiveLog();
        const [newest, older] = await log.listArchive();
        expect(await log.restoreArchive(older!.id)).toBe(true);
        expect((await log.loadRecoveryLog()).commands.map((c) => c.cmd)).toEqual([
            insert('one'),
            insert('two'),
        ]);
        expect((await log.listArchive()).map((e) => e.id)).toEqual([newest!.id]);
    });

    /** The archive as it lies in the database. */
    async function inArchive<T>(ask: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
        const db = await new Promise<IDBDatabase>((resolve) => {
            const open = indexedDB.open(log.PRIMARY_DB);
            open.onsuccess = () => resolve(open.result);
        });
        const tx = db.transaction('archive', 'readwrite');
        const answer = ask(tx.objectStore('archive'));
        await new Promise((resolve) => (tx.oncomplete = resolve));
        db.close();
        return answer.result;
    }

    it('nothing stays of an entry that goes (#1404)', async () => {
        const rows = (): Promise<number> => inArchive((store) => store.count());
        await dirtySession();
        await log.discardArchive(await log.archiveLog());
        expect(await rows()).toBe(0);
        for (let n = 1; n <= 4; n++) {
            await log.openEventLog(`doc-${n}`);
            await dirtySession();
            await log.archiveLog();
        }
        /* Each with two commands, a snapshot and a package. */
        expect(await rows()).toBe(3 * (1 + 4));
        await log.restoreArchive();
        expect(await rows()).toBe(2 * (1 + 4));
    });

    it('an entry of the version before, its log in one value, is as good as any (#1404)', async () => {
        const commands = [insert('one'), insert('two')];
        const before = {
            id: 'a-before',
            archivedAt: 5,
            lastEditAt: 4,
            decision: 'undecided',
            commands: commands.map((cmd, i) => ({ seq: i + 1, cmd, at: i + 3 })),
            snapshots: [{ seq: 1, bytes: bytes(1), at: 3, packageHash: 'pkg' }],
            packages: [{ hash: 'pkg', bytes: bytes(4) }],
            meta: [{ id: 'document', documentId: 'doc-0', session: 'before' }],
        };
        await inArchive((store) => store.put(before));
        expect(await log.listArchive()).toMatchObject([{ id: 'a-before', commandCount: 2 }]);
        /* Both write the entry again. */
        await log.markArchiveSeen(['a-before']);
        await log.noteGaveWay();
        expect(await log.listArchive()).toMatchObject([{ decision: 'seen', gaveWay: 1 }]);

        expect(await log.restoreArchive('a-before')).toBe(true);
        const r = await log.loadRecoveryLog();
        expect(r.commands.map((c) => c.cmd)).toEqual(commands);
        expect(r.candidates[0]).toMatchObject({ seq: 1, package: bytes(4) });
        expect(await log.listArchive()).toEqual([]);
        /* Set aside again it takes its own place. */
        await inArchive((store) => store.put(before));
        const again = await log.archiveLog();
        expect((await log.listArchive()).map((e) => e.id)).toEqual([again]);
    });

    it('the browser has no memory for a copy: the log is not emptied for it (#1404)', async () => {
        await dirtySession();
        const native = IDBObjectStore.prototype.put;
        const put = vi.spyOn(IDBObjectStore.prototype, 'put').mockImplementation(function (
            this: IDBObjectStore,
            ...args
        ) {
            if (!['archive', 'snapshots'].includes(this.name)) return native.apply(this, args);
            throw new DOMException('Data cannot be cloned, out of memory.', 'DataCloneError');
        });
        const alone = log.persistSnapshot(2, bytes(2), undefined, { alone: true });
        await expect(alone).rejects.toThrow('out of memory');
        const moved = log.archiveLog(log.PRIMARY_DB, { empty: true });
        await expect(moved).rejects.toThrow('out of memory');
        put.mockRestore();
        const { commands, candidates } = await log.loadRecoveryLog();
        expect(commands).toHaveLength(2);
        expect(candidates.map((c) => c.seq)).toEqual([1, 0]);
    });

    it('an entry has the first words of its document (#1156)', async () => {
        await log.appendCommand(1, insert('a'));
        await log.writeFirstWords('Minutes');
        await log.writeFirstWords('Minutes of the meeting…');
        const minutes = await log.archiveLog();
        /* Another document in the same log has none yet, nor had an older version. */
        await log.openEventLog('doc-2');
        await log.appendCommand(1, insert('b'));
        const none = await log.archiveLog();
        const words = async (id: string): Promise<unknown> =>
            (await log.listArchive()).find((e) => e.id === id);
        expect(await words(minutes)).toHaveProperty('firstWords', 'Minutes of the meeting…');
        expect(await words(none)).not.toHaveProperty('firstWords');

        /* What is recovered can be kept again. */
        await log.restoreArchive(minutes);
        expect(await words(await log.archiveLog())).toHaveProperty(
            'firstWords',
            'Minutes of the meeting…',
        );
    });

    it('a log has the name of its document, and an entry with it (#1258)', async () => {
        const inLog = async (): Promise<string | undefined> =>
            (await log.loadRecoveryLog()).documentName;
        await log.appendCommand(1, insert('a'));
        await log.writeDocumentName('Draft.docx');
        await log.writeDocumentName('Report.docx');
        expect(await inLog()).toBe('Report.docx');
        const report = await log.archiveLog();

        await log.openEventLog('doc-2');
        expect(await inLog()).toBeUndefined();
        await log.appendCommand(1, insert('b'));
        const none = await log.archiveLog();
        const entries = await log.listArchive();
        const entry = (id: string): unknown => entries.find((e) => e.id === id);
        expect(entry(report)).toHaveProperty('documentName', 'Report.docx');
        expect(entry(none)).not.toHaveProperty('documentName');

        await log.restoreArchive(report);
        log.continueLog(await log.loadLogSession());
        expect(await inLog()).toBe('Report.docx');
        /* Another document took its place in the same session. */
        await log.writeDocumentName(undefined);
        expect(await inLog()).toBeUndefined();
    });

    it('restoreArchive with no archive leaves the active log alone', async () => {
        await log.appendCommand(1, insert('keep'));
        expect(await log.restoreArchive()).toBe(false);
        expect((await log.loadRecoveryLog()).commands).toHaveLength(1);
        expect(await log.loadCleanMarker()).toBe(true);
    });
});

describe('journal gap record (#390)', () => {
    it('is reported by the recovery log and cleared once the rows landed', async () => {
        await log.writeJournalGap([4, 5, 6]);
        expect((await log.loadRecoveryLog()).journalGapSeqs).toEqual([4, 5, 6]);
        await log.clearJournalGap();
        expect((await log.loadRecoveryLog()).journalGapSeqs).toEqual([]);
    });

    it('a rewrite replaces the previous gap', async () => {
        await log.writeJournalGap([1]);
        await log.writeJournalGap([1, 2]);
        expect((await log.loadRecoveryLog()).journalGapSeqs).toEqual([1, 2]);
    });
});

describe('renderer streak (#240)', () => {
    it('round-trips and survives openEventLog until cleared', async () => {
        expect(await log.loadRendererStreak()).toBeUndefined();
        await log.saveRendererStreak({ renderer: 'vello', count: 2, at: 5, live: true, token: 't' });
        await log.openEventLog('doc-2');
        expect(await log.loadRendererStreak()).toEqual({
            renderer: 'vello',
            count: 2,
            at: 5,
            live: true,
            token: 't',
        });
        await log.clearRendererStreak();
        expect(await log.loadRendererStreak()).toBeUndefined();
    });
});
