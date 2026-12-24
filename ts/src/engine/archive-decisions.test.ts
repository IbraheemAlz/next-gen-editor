/* What the user decided about a kept session holds, whatever happens to the page
 * right after it: Discard and a reload at once, a crash in the middle of Recover
 * (issue #443). A page that dies is played by a storage that refuses the step it
 * did not come to. */
import { IDBFactory, IDBKeyRange, IDBObjectStore } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from './types';

type EventLogModule = typeof import('./event-log');
let log: EventLogModule;
let local: Map<string, string>;

const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;

/** An unsaved session in database `db`, of the one command `text`. */
async function session(db: string, text: string): Promise<void> {
    log.setActiveLogDb(db);
    await log.openEventLog(text);
    await log.appendCommand(1, insert(text));
    await log.writeCleanMarker(false);
}

/** The texts of the live session in the current database. */
async function live(): Promise<unknown[]> {
    const { commands } = await log.loadRecoveryLog();
    return commands.map(({ cmd }) => (cmd as { text?: string }).text);
}

const offered = async (): Promise<string[]> => (await log.listArchive()).map((a) => a.id);

/** From now on nothing can be deleted from the archive. */
function refuseDeletion(): () => void {
    const native = IDBObjectStore.prototype.delete;
    const spy = vi.spyOn(IDBObjectStore.prototype, 'delete').mockImplementation(function (
        this: IDBObjectStore,
        ...args
    ) {
        const request = native.apply(this, args);
        if (this.name === 'archive') this.transaction.abort();
        return request;
    });
    return () => spy.mockRestore();
}

beforeEach(async () => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    local = new Map();
    vi.stubGlobal('localStorage', {
        getItem: (k: string) => local.get(k) ?? null,
        setItem: (k: string, v: string) => void local.set(k, v),
        removeItem: (k: string) => void local.delete(k),
    });
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.resetModules();
    log = await import('./event-log');
});
afterEach(() => vi.restoreAllMocks());

describe('Discard', () => {
    it('is decided before the browser has deleted anything', async () => {
        await session('engine-log', 'given up');
        const id = await log.archiveLog();
        const deleted = log.discardArchive(id);
        const noted = new Map(local);
        await deleted;
        expect(local.size, 'nothing is left to do').toBe(0);

        /* The page that was gone before the deletion: what it had noted is there,
           and so is the entry. */
        await session('engine-log', 'given up, too');
        const second = await log.archiveLog();
        for (const [k, v] of noted) local.set(k, v.replace(id, second));
        expect(await offered()).toEqual([]);
        /* The next start finishes it. */
        await log.deleteGivenUp();
        expect(local.size).toBe(0);
        expect(await offered()).toEqual([]);
    });

    it('is taken back when the browser refuses, and says so', async () => {
        await session('engine-log', 'still here');
        const id = await log.archiveLog();
        refuseDeletion();
        await expect(log.discardArchive(id)).rejects.toThrow();
        expect(await offered()).toEqual([id]);
    });

    it('works where nothing can be noted (storage blocked)', async () => {
        vi.stubGlobal('localStorage', undefined);
        await session('engine-log', 'given up');
        await log.discardArchive(await log.archiveLog());
        expect(await offered()).toEqual([]);
    });

    it('an entry given up takes no place from the ones nobody has decided on', async () => {
        const ids: string[] = [];
        for (const text of ['one', 'two', 'three']) {
            await session('engine-log', text);
            ids.push(await log.archiveLog());
        }
        local.set('nge.archive-given-up', JSON.stringify([ids[2]]));
        await session('engine-log', 'four');
        const four = await log.archiveLog();
        const list = await log.listArchive();
        expect(list.map((a) => a.id).sort()).toEqual([ids[0], ids[1], four].sort());
        expect(list.every((a) => a.gaveWay === undefined), 'nobody had to go').toBe(true);
    });
});

describe('Recover', () => {
    it('in the tab with the main database: the entry goes in the same step', async () => {
        await session('engine-log', 'before');
        const id = await log.archiveLog();
        await session('engine-log', 'after');
        const restore = refuseDeletion();
        /* Without the deletion there is no swap either: never both. */
        await expect(log.restoreArchive(id)).rejects.toThrow();
        expect(await live()).toEqual(['after']);
        expect(await offered()).toEqual([id]);
        restore();
        expect(await log.restoreArchive(id)).toBe(true);
        expect(await live()).toEqual(['before']);
        expect(await offered()).toEqual([]);
        expect(local.size).toBe(0);
    });

    it('in another tab: a page that dies in between does not offer it twice', async () => {
        await session('engine-log', 'before');
        const id = await log.archiveLog();
        await session('engine-log-b', 'after');
        const restore = refuseDeletion();
        expect(await log.restoreArchive(id), 'the session is back').toBe(true);
        expect(await live()).toEqual(['before']);
        expect(await offered(), 'and no longer an offer').toEqual([]);

        /* It died before it could even note that. */
        restore();
        local.clear();
        expect(await offered()).toEqual([id]);
        const again = await log.archiveLog('engine-log-b');
        expect(await offered(), 'one session, one offer').toEqual([again]);
    });

    it('a new session in that tab stands for nothing but itself', async () => {
        await session('engine-log', 'before');
        const id = await log.archiveLog();
        log.setActiveLogDb('engine-log-b');
        const restore = refuseDeletion();
        await log.restoreArchive(id);
        restore();
        local.clear();
        await session('engine-log-b', 'another document');
        const other = await log.archiveLog('engine-log-b');
        expect((await offered()).sort()).toEqual([id, other].sort());
    });
});
