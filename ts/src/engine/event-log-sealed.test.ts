/* Issue #446 - the event log of a document with a password: nothing in it can
 * be read but by the tab that wrote it, and that one gets all of it back. */
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

type Log = typeof import('./event-log');
type Rows = typeof import('./sealed-rows');

const SECRET = 'Zebra';
const bytes = (s: string): Uint8Array => new TextEncoder().encode(s);
const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;
const sealed = { sealed: true } as const;

let log: Log;
let rows: Rows;

/** This page is another tab from here on (or, given its key, the first again). */
async function asTab(key?: Awaited<ReturnType<Rows['tabRowKey']>>) {
    vi.stubGlobal('sessionStorage', undefined);
    const own = key ?? (await rows.tabRowKey());
    rows.setRowKey(own);
    return own;
}

beforeEach(async () => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    vi.resetModules();
    log = await import('./event-log');
    rows = await import('./sealed-rows');
    await asTab();
    await log.openEventLog('doc-1');
});
afterEach(() => vi.unstubAllGlobals());

/** The stores in which `needle` can be read. */
async function readableIn(needle: string): Promise<string[]> {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const open = indexedDB.open('engine-log');
        open.onsuccess = () => resolve(open.result);
        open.onerror = () => reject(open.error);
    });
    const found: string[] = [];
    for (const name of db.objectStoreNames) {
        const all = await new Promise<unknown[]>((resolve, reject) => {
            const get = db.transaction(name).objectStore(name).getAll();
            get.onsuccess = () => resolve(get.result);
            get.onerror = () => reject(get.error);
        });
        if (shows(all, needle)) found.push(name);
    }
    db.close();
    return found;
}

function shows(value: unknown, needle: string): boolean {
    if (typeof value === 'string') return value.includes(needle);
    if (value instanceof ArrayBuffer) return Buffer.from(value).includes(needle);
    if (ArrayBuffer.isView(value))
        return Buffer.from(value.buffer, value.byteOffset, value.byteLength).includes(needle);
    return (
        typeof value === 'object' &&
        value !== null &&
        Object.values(value).some((v) => shows(v, needle))
    );
}

/** Three commands, the snapshot after the second, its package, and what the
 *  recovery bar names it by. */
async function session(keeping: { sealed?: true }): Promise<void> {
    await log.writeFirstWords(`${SECRET} 1`, keeping);
    await log.writeDocumentName(`${SECRET}.docx`, keeping);
    await log.appendCommand(1, insert(`${SECRET} 1`), keeping);
    await log.appendCommand(2, insert(`${SECRET} 2`), { ...keeping, passwordId: 'p1' });
    await log.persistSnapshot(
        2,
        bytes(`${SECRET} shot`),
        { hash: 'h', bytes: bytes(`${SECRET} package`) },
        { ...keeping, pin: true },
    );
    await log.appendCommand(3, insert(`${SECRET} 3`), keeping);
    await log.writeCleanMarker(false);
}

describe('the log of a document with a password', () => {
    it('shows nothing of the document, where that of another document shows all', async () => {
        await session({});
        expect(await readableIn(SECRET)).toEqual(['commands', 'meta', 'packages', 'snapshots']);
        await log.openEventLog('doc-2');
        await session(sealed);
        expect(await readableIn(SECRET)).toEqual([]);
    });

    it('comes back whole in its own tab', async () => {
        await session(sealed);
        const r = await log.loadRecoveryLog();
        expect(r.commands).toEqual([
            { seq: 1, cmd: insert(`${SECRET} 1`), sealed: true },
            { seq: 2, cmd: insert(`${SECRET} 2`), passwordId: 'p1', sealed: true },
            { seq: 3, cmd: insert(`${SECRET} 3`), sealed: true },
        ]);
        expect(r.candidates).toMatchObject([
            {
                seq: 2,
                snapshot: bytes(`${SECRET} shot`),
                package: bytes(`${SECRET} package`),
                tailComplete: true,
                pinned: true,
                sealed: true,
            },
            { seq: 0, tailComplete: true },
        ]);
        expect(r).toMatchObject({ lastSeq: 3, logComplete: true });
    });

    it('is no base for another tab, and says so', async () => {
        await session(sealed);
        await asTab();
        const r = await log.loadRecoveryLog();
        expect(r.commands).toEqual([]);
        expect(r.candidates).toMatchObject([{ seq: 0, tailComplete: false }]);
        /* What is written next still stands behind what is there. */
        expect(r).toMatchObject({ lastSeq: 3, logComplete: false });
    });

    it('a command that does not open costs only the bases in front of it their tail', async () => {
        const own = await asTab();
        await log.persistSnapshot(1, bytes('one'));
        await asTab();
        await log.appendCommand(2, insert('another tab wrote this'), sealed);
        await asTab(own);
        await log.persistSnapshot(3, bytes('three'));
        await log.appendCommand(4, insert('four'));
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => [c.seq, c.tailComplete])).toEqual([
            [3, true],
            [1, false],
            [0, false],
        ]);
        expect(r.commands.map((c) => c.seq)).toEqual([4]);
        expect(r.logComplete).toBe(false);
    });
});

describe('what no snapshot takes out', () => {
    it('is encrypted where it is, and comes back whole', async () => {
        await session({});
        await log.writeFirstWords(`${SECRET} 1`, sealed);
        await log.writeDocumentName(`${SECRET}.docx`, sealed);
        await log.appendCommand(4, insert(`${SECRET} 4`), sealed);
        await log.sealStored();
        expect(await readableIn(SECRET)).toEqual([]);
        const r = await log.loadRecoveryLog();
        expect(r.commands).toEqual([
            { seq: 1, cmd: insert(`${SECRET} 1`), sealed: true },
            { seq: 2, cmd: insert(`${SECRET} 2`), passwordId: 'p1', sealed: true },
            { seq: 3, cmd: insert(`${SECRET} 3`), sealed: true },
            { seq: 4, cmd: insert(`${SECRET} 4`), sealed: true },
        ]);
        expect(r.candidates[0]).toMatchObject({
            seq: 2,
            snapshot: bytes(`${SECRET} shot`),
            package: bytes(`${SECRET} package`),
            tailComplete: true,
            sealed: true,
        });
        await asTab();
        expect(await log.isLogReadable()).toBe(false);
    });

    it('does not come back when one does take it out meanwhile', async () => {
        await session({});
        const sealing = log.sealStored();
        await log.persistSnapshot(3, bytes('all of it'), undefined, { ...sealed, alone: true });
        await sealing;
        const r = await log.loadRecoveryLog();
        expect(r.commands).toEqual([]);
        expect(r.candidates.map((c) => c.seq)).toEqual([3, 0]);
        expect(await readableIn(SECRET), 'the first words are written apart').toEqual(['meta']);
    });
});

describe('a snapshot that is alone', () => {
    it.each([
        ['got a password', {}, sealed],
        ['lost its password', sealed, {}],
    ])('leaves nothing from before the document %s', async (_what, before, after) => {
        await session(before);
        await log.persistSnapshot(
            3,
            bytes('all of it'),
            { hash: 'h', bytes: bytes('its package') },
            { ...after, pin: true, alone: true },
        );
        await log.writeFirstWords('all of it', after);
        await log.writeDocumentName('all of it', after);
        await log.appendCommand(4, insert('four'), after);
        expect(await readableIn(SECRET)).toEqual([]);
        const r = await log.loadRecoveryLog();
        expect(r.candidates).toMatchObject([
            { seq: 3, package: bytes('its package'), tailComplete: true, pinned: true, ...after },
            { seq: 0, tailComplete: false },
        ]);
        expect(r.commands).toEqual([{ seq: 4, cmd: insert('four'), ...after }]);
    });

    it('lands in its turn, however long the ones in front take to encrypt', async () => {
        const big = new Uint8Array(4_000_000);
        const writes = [
            log.persistSnapshot(1, big, undefined, sealed),
            log.persistSnapshot(2, bytes('plain now'), undefined, { alone: true }),
        ];
        await Promise.all(writes);
        const r = await log.loadRecoveryLog();
        expect(r.candidates.map((c) => c.seq)).toEqual([2, 0]);
    });

    it('that fails takes nothing out, and does not hold up the next', async () => {
        await session({});
        await expect(
            log.persistSnapshot(3, bytes('x'), { hash: 'gone' }, { ...sealed, alone: true }),
        ).rejects.toBeInstanceOf(log.PackageMissingError);
        expect((await log.loadRecoveryLog()).candidates.map((c) => c.seq)).toEqual([2, 0]);
        await log.persistSnapshot(4, bytes('y'), undefined, { ...sealed, alone: true });
        expect((await log.loadRecoveryLog()).candidates.map((c) => c.seq)).toEqual([4, 0]);
    });
});

describe('the session set aside', () => {
    it('is offered in the tab it was open in, and in no other', async () => {
        const own = await asTab();
        await session(sealed);
        const id = await log.archiveLog();
        await log.openEventLog('doc-2');
        expect(await readableIn(SECRET)).toEqual([]);

        await asTab();
        expect(await log.listArchive()).toEqual([]);

        await asTab(own);
        expect(await log.listArchive()).toMatchObject([
            { id, firstWords: `${SECRET} 1`, documentName: `${SECRET}.docx` },
        ]);
        await log.restoreArchive(id);
        const r = await log.loadRecoveryLog();
        expect(r.commands.map((c) => c.seq)).toEqual([1, 2, 3]);
        expect(r.candidates[0]).toMatchObject({ seq: 2, tailComplete: true });
    });

    it('is not offered elsewhere either when only its snapshot is left', async () => {
        await log.persistSnapshot(1, bytes(SECRET), undefined, { ...sealed, alone: true });
        await log.archiveLog();
        expect(await log.listArchive()).toHaveLength(1);
        await asTab();
        expect(await log.listArchive()).toEqual([]);
    });

    /** Fills the ring with sessions everybody can read. */
    async function threeOthers(): Promise<string[]> {
        const kept: string[] = [];
        for (const name of ['a', 'b', 'c']) {
            await log.openEventLog(name);
            await log.appendCommand(1, insert(name));
            kept.push(await log.archiveLog());
        }
        return kept.toSorted();
    }
    const offered = async () => (await log.listArchive()).map((a) => a.id).toSorted();

    it('makes room for one this tab can read', async () => {
        await session(sealed);
        await log.archiveLog();
        await asTab();
        expect(await threeOthers()).toEqual(await offered());
    });

    it('is told apart before it is set aside', async () => {
        expect(await log.isLogReadable(), 'an empty log').toBe(true);
        await log.appendCommand(1, insert(SECRET), sealed);
        expect(await log.isLogReadable()).toBe(true);
        await asTab();
        expect(await log.isLogReadable()).toBe(false);
        await log.persistSnapshot(2, bytes('of this tab'), undefined, { alone: true });
        expect(await log.isLogReadable()).toBe(true);
    });

    it('takes the place of none this tab can read', async () => {
        const others = await threeOthers();
        await log.openEventLog('doc-2');
        await session(sealed);
        /* Its tab is gone, and the next one finds the log. */
        await asTab();
        await log.archiveLog();
        expect(await offered()).toEqual(others);
    });
});
