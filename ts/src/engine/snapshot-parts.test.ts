/* Issue #1150 - the pictures of a document stand in the event log once, beside
 * the snapshots that name them: shipped once, there as long as a snapshot needs
 * them, back with a recovery, and unreadable while the document has a password. */
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

type Log = typeof import('./event-log');
type Flow = typeof import('./snapshot-flow');
type Rows = typeof import('./sealed-rows');

let log: Log;
let flow: Flow;
let rows: Rows;

const bytes = (s: string): Uint8Array => new TextEncoder().encode(s);
const part = (hash: string) => ({ hash, bytes: bytes(`photo ${hash}`) });

beforeEach(async () => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    vi.resetModules();
    log = await import('./event-log');
    flow = await import('./snapshot-flow');
    rows = await import('./sealed-rows');
    await log.openEventLog('doc-1');
});
afterEach(() => vi.unstubAllGlobals());

async function stored(): Promise<Map<string, unknown>> {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const open = indexedDB.open('engine-log');
        open.onsuccess = () => resolve(open.result);
        open.onerror = () => reject(open.error);
    });
    const all = await new Promise<{ hash: string; bytes: unknown }[]>((resolve, reject) => {
        const get = db.transaction('packages').objectStore('packages').getAll();
        get.onsuccess = () => resolve(get.result);
        get.onerror = () => reject(get.error);
    });
    db.close();
    return new Map(all.map((row) => [row.hash, row.bytes]));
}

/** An engine whose document has the pictures `has.names`, and its snapshots. */
function session(has: { names: string[] }) {
    const state = flow.newSnapshotState();
    const copied: string[] = [];
    const failures: unknown[] = [];
    let refuse: Error | undefined;
    const writes: Promise<void>[] = [];
    const take = async (seq: number) => {
        await flow.takeSnapshotFlow(seq, state, {
            hasEngine: () => true,
            engineSnapshot: async () => ({
                type: 'SNAPSHOT',
                bytes: bytes(`snapshot ${seq}`),
                parts: [...has.names],
            }),
            partToStore: (known) => {
                const next = has.names.find((name) => !known.includes(name));
                if (next === undefined) return undefined;
                copied.push(next);
                return part(next);
            },
            persist: (at, shot, pkg, opts) =>
                refuse ? Promise.reject(refuse) : log.persistSnapshot(at, shot, pkg, opts),
            retry: { noteFailed: (e) => failures.push(e), noteOk: () => undefined },
            track: (write) => writes.push(write),
        });
        await Promise.all(writes);
    };
    const refusing = (e: Error | undefined) => {
        refuse = e;
    };
    return { state, copied, failures, take, refusing };
}

describe('what a snapshot ships', () => {
    it('a picture once, however many snapshots name it', async () => {
        const has = { names: ['a', 'b'] };
        const s = session(has);
        await s.take(1);
        await s.take(2);
        has.names.push('c');
        await s.take(3);
        expect(s.copied).toEqual(['a', 'b', 'c']);
        expect(s.failures).toEqual([]);
        expect([...(await stored()).keys()]).toEqual(['a', 'b', 'c']);
    });

    it('one that was stored ahead of it, a photo in a transaction of its own, not again', async () => {
        const s = session({ names: ['a', 'b'] });
        await log.storePart(part('a'));
        s.state.storedParts.add('a');
        await s.take(1);
        expect(s.copied).toEqual(['b']);
        expect([...(await stored()).keys()]).toEqual(['a', 'b']);
    });

    it('all of them again once the store does not have one after all', async () => {
        const s = session({ names: ['a', 'b'] });
        s.state.storedParts.add('a');
        await s.take(1);
        expect(s.failures).toHaveLength(1);
        expect((await stored()).size, 'nothing lands').toBe(0);
        expect((await log.loadRecoveryLog()).candidates).toHaveLength(1);
        await s.take(2);
        expect(s.failures).toHaveLength(1);
        expect((await stored()).size).toBe(2);
    });

    it('none again after a write that failed for another reason', async () => {
        const has = { names: ['a'] };
        const s = session(has);
        await s.take(1);
        has.names.push('b');
        s.refusing(new Error('full'));
        await s.take(2);
        s.refusing(undefined);
        await s.take(3);
        expect(s.copied).toEqual(['a', 'b', 'b']);
        expect((await stored()).size).toBe(2);
    });
});

describe('what stays in the store', () => {
    it('a picture as long as a snapshot that names it, the pinned one too', async () => {
        const parts = (...names: string[]) => ({ parts: names.map(part) });
        await log.persistSnapshot(1, bytes('1'), undefined, { pin: true, ...parts('first') });
        await log.persistSnapshot(2, bytes('2'), undefined, parts('first', 'gone'));
        await log.persistSnapshot(3, bytes('3'), undefined, parts('kept'));
        await log.persistSnapshot(4, bytes('4'));
        expect([...(await stored()).keys()].sort()).toEqual(['first', 'gone', 'kept']);
        await log.persistSnapshot(5, bytes('5'));
        expect([...(await stored()).keys()].sort()).toEqual(['first', 'kept']);
        const { candidates } = await log.loadRecoveryLog();
        expect(candidates.map((c) => c.parts)).toEqual([
            undefined,
            undefined,
            ['kept'],
            ['first'],
            undefined,
        ]);
    });

    it('nothing of it in a new session', async () => {
        await log.persistSnapshot(1, bytes('1'), undefined, { parts: [part('a')] });
        await log.openEventLog('doc-2');
        await log.persistSnapshot(1, bytes('another'));
        const { candidates, parts } = await log.loadRecoveryLog();
        expect(candidates[0]!.parts).toBeUndefined();
        expect(parts).toBeUndefined();
    });
});

describe('what a recovery gets', () => {
    it('every picture once, and is told when one is gone', async () => {
        await log.persistSnapshot(1, bytes('1'), undefined, { parts: [part('a')] });
        await log.persistSnapshot(2, bytes('2'), undefined, { parts: [part('a'), part('b')] });
        const { candidates, parts } = await log.loadRecoveryLog();
        expect(candidates.map((c) => c.parts)).toEqual([['a', 'b'], ['a'], undefined]);
        expect(parts).toEqual(new Map([part('a'), part('b')].map((p) => [p.hash, p.bytes])));
        expect(candidates.some((c) => c.partsMissing)).toBe(false);

        const db = await new Promise<IDBDatabase>((resolve) => {
            const open = indexedDB.open('engine-log');
            open.onsuccess = () => resolve(open.result);
        });
        await new Promise<void>((resolve) => {
            const tx = db.transaction('packages', 'readwrite');
            tx.objectStore('packages').delete('b');
            tx.oncomplete = () => resolve();
        });
        db.close();
        const damaged = await log.loadRecoveryLog();
        expect(damaged.candidates.map((c) => c.partsMissing)).toEqual([true, undefined, undefined]);
    });

    it('the same from a session that was set aside', async () => {
        await log.appendCommand(1, { type: 'INSERT_TEXT', text: 'x' } as never);
        await log.persistSnapshot(1, bytes('1'), undefined, { parts: [part('a')] });
        await log.writeCleanMarker(false);
        expect(await log.archiveLog()).toBeTruthy();
        await log.openEventLog('doc-2');
        expect(await log.restoreArchive()).toBe(true);
        const { candidates, parts } = await log.loadRecoveryLog();
        expect(candidates[0]!.parts).toEqual(['a']);
        expect(parts?.get('a')).toEqual(part('a').bytes);
    });
});

describe('a document with a password', () => {
    it('has its pictures encrypted, and this tab reads them', async () => {
        vi.stubGlobal('sessionStorage', undefined);
        rows.setRowKey(await rows.tabRowKey());
        await log.storePart(part('a'), { sealed: true });
        await log.persistSnapshot(1, bytes('1'), undefined, {
            sealed: true,
            parts: [{ hash: 'a' }, part('b')],
        });
        for (const content of (await stored()).values()) {
            expect(rows.isSealed(content as object)).toBe(true);
        }
        const { parts } = await log.loadRecoveryLog();
        expect(parts?.get('a')).toEqual(part('a').bytes);
        expect(parts?.get('b')).toEqual(part('b').bytes);
    });

    it('leaves none behind that was stored before it had one', async () => {
        vi.stubGlobal('sessionStorage', undefined);
        rows.setRowKey(await rows.tabRowKey());
        await log.persistSnapshot(1, bytes('1'), undefined, { parts: [part('a')] });
        /* On its way when the password comes. */
        const early = log.storePart(part('b'));
        const alone = log.persistSnapshot(2, bytes('2'), undefined, {
            alone: true,
            sealed: true,
            parts: [part('a')],
        });
        await Promise.all([early, alone]);
        const all = await stored();
        expect([...all.keys()]).toEqual(['a']);
        expect(rows.isSealed(all.get('a') as object)).toBe(true);
    });
});
