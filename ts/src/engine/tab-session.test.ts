/* Issue #645 - tab liveness for the per-tab event logs (#426).
 *
 * A tab's liveness used to be its main-thread heartbeat alone: a beat
 * older than 6 s meant "gone". A hidden tab's timers fire once a minute
 * (Chrome's intensive throttling) and a frozen tab's not at all, so a new
 * tab judged a LIVE background tab gone, took its primary log (archived,
 * then cleared by INIT) or swept its secondary database. Now every page
 * holds a Web Lock for its tab token while it runs; the heartbeat is only
 * the "just left" signal and the fallback where Web Locks are missing.
 *
 * Several "pages" share one origin here: one `localStorage`, one IndexedDB
 * (fake-indexeddb) and one lock registry; each page has its own
 * `sessionStorage` and its own view of the registry (its lock client), and
 * killing a page releases its locks like the browser does. The clock is
 * faked (`Date` + the heartbeat interval), so a page that never beats is a
 * page whose timers are throttled or frozen. */
import { IDBFactory, IDBKeyRange, IDBObjectStore } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

type TabSessionModule = typeof import('./tab-session');
type EventLogModule = typeof import('./event-log');

class MemStorage {
    private map = new Map<string, string>();
    get length(): number {
        return this.map.size;
    }
    key(i: number): string | null {
        return [...this.map.keys()][i] ?? null;
    }
    getItem(k: string): string | null {
        return this.map.get(k) ?? null;
    }
    setItem(k: string, v: string): void {
        this.map.set(k, String(v));
    }
    removeItem(k: string): void {
        this.map.delete(k);
    }
    clear(): void {
        this.map.clear();
    }
    copy(): MemStorage {
        const c = new MemStorage();
        for (const [k, v] of this.map) c.setItem(k, v);
        return c;
    }
}

/** One origin's lock manager: exclusive locks, FIFO queues, per-client
 *  release on `kill` (what the browser does when a page dies). */
class LockRegistry {
    held = new Map<string, string>();
    queue: Array<{ name: string; client: string; run: () => void }> = [];

    private grantNext(name: string): void {
        const i = this.queue.findIndex((q) => q.name === name);
        if (i < 0) return;
        const [next] = this.queue.splice(i, 1);
        next!.run();
    }

    release(name: string, client: string): void {
        if (this.held.get(name) !== client) return;
        this.held.delete(name);
        this.grantNext(name);
    }

    kill(client: string): void {
        this.queue = this.queue.filter((q) => q.client !== client);
        for (const [name, owner] of [...this.held]) {
            if (owner === client) this.release(name, client);
        }
    }

    manager(client: string): LockManager {
        const reg = this;
        return {
            request(name: string, a: unknown, b?: unknown): Promise<unknown> {
                const cb = (typeof a === 'function' ? a : b) as (l: unknown) => unknown;
                return new Promise((resolve, reject) => {
                    const run = (): void => {
                        reg.held.set(name, client);
                        Promise.resolve()
                            .then(() => cb({ name, mode: 'exclusive' }))
                            .then(
                                (v) => {
                                    reg.release(name, client);
                                    resolve(v);
                                },
                                (e: unknown) => {
                                    reg.release(name, client);
                                    reject(e);
                                },
                            );
                    };
                    if (reg.held.has(name)) reg.queue.push({ name, client, run });
                    else run();
                });
            },
            async query() {
                return {
                    held: [...reg.held].map(([name, clientId]) => ({
                        name,
                        mode: 'exclusive' as const,
                        clientId,
                    })),
                    pending: reg.queue.map((q) => ({
                        name: q.name,
                        mode: 'exclusive' as const,
                        clientId: q.client,
                    })),
                };
            },
        } as unknown as LockManager;
    }
}

interface Page {
    id: string;
    session: MemStorage;
    /** The page's `navigator` (`locks` absent when Web Locks are off). */
    navigator: { locks?: LockManager };
}

let localStore: MemStorage;
let registry: LockRegistry;
let tabs: TabSessionModule;
let log: EventLogModule;
let sessions: Array<{ release(): void }>;
let pageSeq = 0;

function newPage(opts: { locks?: boolean; session?: MemStorage } = {}): Page {
    const id = `page-${++pageSeq}`;
    return {
        id,
        session: opts.session ?? new MemStorage(),
        navigator: opts.locks === false ? {} : { locks: registry.manager(id) },
    };
}

/** Boot `page`: run its tab-session claim with its own globals. */
async function claim(page: Page) {
    vi.stubGlobal('sessionStorage', page.session);
    vi.stubGlobal('navigator', page.navigator);
    const s = await tabs.claimTabSession();
    sessions.push(s);
    return s;
}

/** The page died: the browser releases its locks; its timers stop. */
function kill(page: Page, session: { release(): void }): void {
    registry.kill(page.id);
    session.release();
}

const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;

/** Give database `db` an unsaved session (what a page that typed leaves). */
async function unsavedLog(db: string, text = 'unsaved'): Promise<void> {
    log.setActiveLogDb(db);
    await log.openEventLog('doc');
    await log.appendCommand(1, insert(text));
    await log.writeCleanMarker(false);
}

async function dbNames(): Promise<string[]> {
    return (await indexedDB.databases()).map((d) => d.name ?? '');
}

const bytesIn = (value: unknown): number =>
    ArrayBuffer.isView(value)
        ? value.byteLength
        : value instanceof Object
          ? Object.values(value).reduce((sum: number, part) => sum + bytesIn(part), 0)
          : 0;

/** From now on the storage takes no value of more than `max` bytes, as Chrome's takes
 *  none over 127 MiB: the call returns, and then the transaction is aborted. */
function takeNoValueOver(max: number): void {
    const native = IDBObjectStore.prototype.put;
    const refused = new Set<IDBTransaction>();
    vi.spyOn(IDBObjectStore.prototype, 'put').mockImplementation(function (
        this: IDBObjectStore,
        ...args
    ) {
        const { transaction } = this;
        if (bytesIn(args[0]) > max && !refused.has(transaction)) {
            refused.add(transaction);
            queueMicrotask(() => transaction.abort());
        }
        return native.apply(this, args);
    });
}

beforeEach(async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
    vi.setSystemTime(1_000_000);
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    localStore = new MemStorage();
    vi.stubGlobal('localStorage', localStore);
    registry = new LockRegistry();
    sessions = [];
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.resetModules();
    log = await import('./event-log');
    tabs = await import('./tab-session');
});

afterEach(() => {
    for (const s of sessions) s.release();
    vi.useRealTimers();
    vi.restoreAllMocks();
});

describe('isTabGone (the one liveness rule)', () => {
    const now = 1_000_000;
    const beat = (age: number, left = false, lock = false) => ({
        at: now - age,
        instance: 'i',
        ...(left ? { left: true } : {}),
        ...(lock ? { lock: true } : {}),
    });

    it('a held liveness lock is a running page, however stale its beat (#645)', () => {
        expect(tabs.isTabGone(beat(10 * 60_000), now, true)).toBe(false);
        expect(tabs.isTabGone(undefined, now, true)).toBe(false);
        expect(tabs.isTabGone(beat(10 * 60_000, true), now, true)).toBe(false);
    });

    it('a left beat is mid-reload for the grace, then gone', () => {
        expect(tabs.isTabGone(beat(tabs.TAB_LEAVE_GRACE_MS - 1, true), now, false)).toBe(false);
        expect(tabs.isTabGone(beat(tabs.TAB_LEAVE_GRACE_MS + 1, true), now, false)).toBe(true);
        expect(tabs.isTabGone(beat(tabs.TAB_LEAVE_GRACE_MS + 1, true), now)).toBe(true);
    });

    it('no lock: only a fresh beat (a page holding no lock) is live', () => {
        expect(tabs.isTabGone(beat(tabs.TAB_STALE_MS - 1), now, false)).toBe(false);
        expect(tabs.isTabGone(beat(tabs.TAB_STALE_MS + 1), now, false)).toBe(true);
        expect(tabs.isTabGone(undefined, now, false)).toBe(true);
    });

    it('a page that held a lock is gone as soon as nobody holds it, but for a reload (#443)', () => {
        expect(tabs.isTabGone(beat(0, false, true), now, false)).toBe(true);
        expect(tabs.isTabGone(beat(0, true, true), now, false)).toBe(false);
        /* Whether it is held cannot be asked: the beat decides alone. */
        expect(tabs.isTabGone(beat(0, false, true), now)).toBe(false);
    });

    it('without Web Locks the beat is stale only past the throttled-timer bound', () => {
        /* A hidden tab's timers fire once a minute. */
        expect(tabs.isTabGone(beat(60_000), now)).toBe(false);
        expect(tabs.isTabGone(beat(tabs.TAB_FALLBACK_STALE_MS - 1), now)).toBe(false);
        expect(tabs.isTabGone(beat(tabs.TAB_FALLBACK_STALE_MS + 1), now)).toBe(true);
        expect(tabs.isTabGone(undefined, now)).toBe(true);
        expect(tabs.TAB_FALLBACK_STALE_MS).toBeGreaterThan(60_000);
    });
});

describe('claimTabSession with Web Locks (#645)', () => {
    it("a frozen tab that owns the primary keeps it: a new tab neither archives nor takes its live log", async () => {
        const a = newPage();
        const sa = await claim(a);
        expect(sa.db).toBe(log.PRIMARY_DB);
        await unsavedLog(log.PRIMARY_DB, 'alpha unsaved');

        /* A is frozen: no beat for two minutes, but its page still runs. */
        vi.setSystemTime(Date.now() + 120_000);
        const b = newPage();
        const sb = await claim(b);
        expect(sb.db).toMatch(/^engine-log-.+/);
        expect(sb.db).not.toBe(log.PRIMARY_DB);
        expect(localStore.getItem('nge.log-owner')).toBe(sa.token);
        /* A's log is untouched and nothing was set aside. */
        expect(await log.inspectActiveLog(log.PRIMARY_DB)).toMatchObject({
            clean: false,
            hasContent: true,
        });
        expect(await log.listArchive()).toEqual([]);
    });

    it("a frozen tab's secondary database is not swept by the next boot", async () => {
        const a = newPage();
        await claim(a);
        const b = newPage();
        const sb = await claim(b);
        await unsavedLog(sb.db, 'beta unsaved');
        vi.setSystemTime(Date.now() + 120_000);

        const c = newPage();
        const sc = await claim(c);
        expect(sc.sweptArchives).toBe(0);
        expect(await dbNames()).toContain(sb.db);
        expect(await log.inspectActiveLog(sb.db)).toMatchObject({ clean: false, hasContent: true });
        expect(await log.listArchive()).toEqual([]);
    });

    it("a tab whose page died is gone at once: its unsaved log is archived and its database deleted", async () => {
        const a = newPage();
        await claim(a);
        const b = newPage();
        const sb = await claim(b);
        await unsavedLog(sb.db, 'orphaned');
        kill(b, sb);

        const c = newPage();
        const sc = await claim(c);
        expect(sc.sweptArchives).toBe(1);
        expect(await dbNames()).not.toContain(sb.db);
        expect(await log.listArchive()).toHaveLength(1);
    });

    it('a page that holds no lock (a build before #645) is live while its beat is fresh', async () => {
        const a = newPage();
        await claim(a);
        const b = newPage();
        const sb = await claim(b);
        await unsavedLog(sb.db);
        kill(b, sb);
        localStore.setItem(
            `nge.tab-hb.${sb.token}`,
            JSON.stringify({ at: Date.now(), instance: 'an older build' }),
        );
        vi.setSystemTime(Date.now() + tabs.TAB_STALE_MS - 1);

        const sc = await claim(newPage());
        expect(sc.sweptArchives).toBe(0);
        expect(await dbNames()).toContain(sb.db);
    });

    it('a tab that crashed and is loaded again at once is the same tab, on its own log (#443)', async () => {
        const a = newPage();
        const sa = await claim(a);
        await unsavedLog(log.PRIMARY_DB, 'typed before the crash');
        kill(a, sa);

        const again = await claim(newPage({ session: a.session }));
        expect(again.token).toBe(sa.token);
        expect(again.db).toBe(log.PRIMARY_DB);
        expect(await log.inspectActiveLog(log.PRIMARY_DB)).toMatchObject({
            clean: false,
            hasContent: true,
        });
    });

    it('a tab opened right behind a crash takes over the log that is left (#443)', async () => {
        const a = newPage();
        const sa = await claim(a);
        await unsavedLog(log.PRIMARY_DB, 'typed before the crash');
        kill(a, sa);
        expect((await claim(newPage())).db).toBe(log.PRIMARY_DB);
    });

    it('a duplicated tab gets a fresh token while the original runs, even with a stale beat', async () => {
        const a = newPage();
        const sa = await claim(a);
        vi.setSystemTime(Date.now() + 120_000);
        /* Duplicate: the session storage (and with it the token) is copied. */
        const d = newPage({ session: a.session.copy() });
        const sd = await claim(d);
        expect(sd.token).not.toBe(sa.token);
        expect(sd.db).not.toBe(sa.db);
    });

    it("a reload keeps the tab's token and primary while the previous page's lock is still held", async () => {
        const a = newPage();
        const sa = await claim(a);
        /* pagehide of the reload: the left beat. */
        localStore.setItem(
            `nge.tab-hb.${sa.token}`,
            JSON.stringify({ at: Date.now(), instance: 'old-page', left: true }),
        );
        /* The successor page boots before the browser released A's lock. */
        const a2 = newPage({ session: a.session });
        const sa2 = await claim(a2);
        expect(sa2.token).toBe(sa.token);
        expect(sa2.db).toBe(log.PRIMARY_DB);
        /* Its own lock request waits behind A's and counts as live. */
        const snap = await registry.manager('probe').query();
        expect(snap.pending?.map((l) => l.name)).toContain(`${tabs.TAB_LOCK_PREFIX}${sa.token}`);
        kill(a, sa);
        expect(registry.held.get(`${tabs.TAB_LOCK_PREFIX}${sa.token}`)).toBe(a2.id);
    });

    it('the page holds its liveness lock until it dies', async () => {
        const a = newPage();
        const sa = await claim(a);
        expect(registry.held.get(`${tabs.TAB_LOCK_PREFIX}${sa.token}`)).toBe(a.id);
        /* The claim lock itself was released. */
        expect(registry.held.has('nge-tab-claim')).toBe(false);
        kill(a, sa);
        expect(registry.held.has(`${tabs.TAB_LOCK_PREFIX}${sa.token}`)).toBe(false);
    });
});

describe('claimTabSession without Web Locks (heartbeat fallback)', () => {
    it('a throttled tab (one beat a minute) keeps its log; past the fallback bound it is gone', async () => {
        const a = newPage({ locks: false });
        const sa = await claim(a);
        expect(sa.db).toBe(log.PRIMARY_DB);
        await unsavedLog(log.PRIMARY_DB, 'alpha');

        vi.setSystemTime(Date.now() + 60_000);
        const sb = await claim(newPage({ locks: false }));
        expect(sb.db).not.toBe(log.PRIMARY_DB);
        expect(localStore.getItem('nge.log-owner')).toBe(sa.token);

        kill(a, sa);
        vi.setSystemTime(Date.now() + tabs.TAB_FALLBACK_STALE_MS);
        const sc = await claim(newPage({ locks: false }));
        expect(sc.db).toBe(log.PRIMARY_DB);
        expect(localStore.getItem('nge.log-owner')).toBe(sc.token);
    });
});

describe('planSweep (#443)', () => {
    const closed = (...at: number[]) => at.map((closedAt) => ({ name: `t${closedAt}`, closedAt }));
    const names = (plan: Array<{ name: string }>): string => plan.map((l) => l.name).join(' ');

    it('offers the latest closed, the last one last', () => {
        expect(names(tabs.planSweep(closed(5, 1, 4, 2, 3), []))).toBe('t3 t4 t5');
        expect(names(tabs.planSweep(closed(1, 2), []))).toBe('t1 t2');
        expect(names(tabs.planSweep([], [1, 2, 3]))).toBe('');
    });

    it('an older one than what is offered waits, a later one does not', () => {
        expect(names(tabs.planSweep(closed(1, 2), [7, 8, 9]))).toBe('');
        expect(names(tabs.planSweep(closed(1, 2), [8, 9]))).toBe('t2');
        expect(names(tabs.planSweep(closed(1, 10), [7, 8, 9]))).toBe('t10');
        expect(names(tabs.planSweep(closed(7), [7, 8, 9])), 'no change without need').toBe('');
    });
});

describe('closed tabs, seen by one that runs (#443)', () => {
    /** The archive as it lies in the database. */
    async function inArchive<T>(ask: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
        const db = await new Promise<IDBDatabase>((resolve, reject) => {
            const open = indexedDB.open(log.PRIMARY_DB);
            open.onsuccess = () => resolve(open.result);
            open.onerror = () => reject(open.error);
        });
        const answer = await new Promise<T>((resolve) => {
            const request = ask(db.transaction('archive').objectStore('archive'));
            request.onsuccess = () => resolve(request.result);
        });
        db.close();
        return answer;
    }

    /** What the entries of the ring were typed as, the newest first. */
    const offered = async (): Promise<string[]> => {
        const list = await log.listArchive();
        log.setActiveLogDb('engine-log-reader');
        const texts = list.map(async ({ id }) => {
            const rows: Array<{ row: { cmd?: { text: string } } }> = await inArchive((store) =>
                store.getAll(IDBKeyRange.bound([id], [id, []])),
            );
            return rows.map(({ row }) => row.cmd?.text ?? '').join('');
        });
        return Promise.all(texts);
    };

    /** Tabs that typed their names and were closed one after the other. */
    async function closedTabs(...names: string[]): Promise<string[]> {
        const dbs: string[] = [];
        for (const name of names) {
            const page = newPage();
            const s = await claim(page);
            await unsavedLog(s.db, name);
            kill(page, s);
            localStore.setItem(
                `nge.tab-hb.${s.token}`,
                JSON.stringify({ at: Date.now(), instance: name, left: true, lock: true }),
            );
            dbs.push(s.db);
            vi.setSystemTime(Date.now() + 1000);
        }
        return dbs;
    }

    /** One look of `self`, as its timer does it. */
    async function look(self: { token: string; db: string }): Promise<number> {
        let offers = 0;
        const sweeper = tabs.keepSweeping(self, () => void (offers += 1));
        sweeper.stop();
        await sweeper.look();
        return offers;
    }

    it('nothing is lost by closing five tabs: three are offered, the others follow', async () => {
        const self = await claim(newPage());
        await closedTabs('one', 'two', 'three', 'four', 'five');
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['five', 'four', 'three']);
        expect(await tabs.waitingSessions(self)).toBe(2);
        expect(await look(self), 'no news').toBe(0);

        await log.discardArchive((await log.listArchive())[0]!.id);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['four', 'three', 'two']);
        await log.discardArchive((await log.listArchive())[2]!.id);
        await look(self);
        expect(await offered()).toEqual(['four', 'three', 'one']);
        expect(await tabs.waitingSessions(self)).toBe(0);
        expect((await log.listArchive()).every((a) => a.gaveWay === undefined)).toBe(true);
    });

    it('offers nobody has decided on stand back for a tab closed later, they are not lost', async () => {
        for (const text of ['old 1', 'old 2', 'old 3']) {
            await unsavedLog(log.PRIMARY_DB, text);
            await log.archiveLog();
            vi.setSystemTime(Date.now() + 1000);
        }
        await log.markArchiveSeen((await log.listArchive()).map((a) => a.id));
        const self = await claim(newPage());
        await closedTabs('just now');
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['just now', 'old 3', 'old 2']);
        expect(await tabs.waitingSessions(self)).toBe(1);
        expect(await look(self), 'and it stays like that').toBe(0);
        await log.discardArchive((await log.listArchive())[0]!.id);
        await look(self);
        expect(await offered()).toEqual(['old 3', 'old 2', 'old 1']);
        expect(await tabs.waitingSessions(self)).toBe(0);
    });

    it('nobody goes, or waits, for a session that only its closed tab can read (#446)', async () => {
        const rows = await import('./sealed-rows');
        /** A tab with a protected document is closed; its key goes with it. */
        const protectedTab = async () => {
            const [db] = await closedTabs('protected');
            const key = await rows.tabRowKey();
            rows.setRowKey(key);
            log.setActiveLogDb(db!);
            await log.appendCommand(1, insert('protected'), { sealed: true });
            vi.stubGlobal('sessionStorage', new MemStorage());
            rows.setRowKey(await rows.tabRowKey());
            vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
            return { db, key };
        };
        const self = await claim(newPage());
        const first = await protectedTab();
        expect(await look(self), 'no offer').toBe(0);
        expect(await log.listArchive()).toEqual([]);
        const own = await rows.tabRowKey();
        rows.setRowKey(first.key);
        expect(await log.listArchive(), 'but in its own tab, if that is back').toHaveLength(1);
        rows.setRowKey(own);

        await closedTabs('old 1', 'old 2', 'old 3');
        const { db } = await protectedTab();
        await look(self);
        expect(await offered()).toEqual(['old 3', 'old 2', 'old 1']);
        const entries = IDBKeyRange.upperBound([], true);
        expect(await inArchive((store) => store.count(entries)), 'nor is it kept').toBe(3);
        expect(await tabs.waitingSessions(self)).toBe(0);
        expect(await dbNames()).not.toContain(db);
        expect((await log.listArchive()).every((a) => a.gaveWay === undefined)).toBe(true);
    });

    it('makeRoom: the session of this very tab pushes nobody out either', async () => {
        const self = await claim(newPage());
        for (const text of ['old 1', 'old 2', 'old 3', 'mine']) {
            await unsavedLog(log.PRIMARY_DB, text);
            await tabs.makeRoom();
            await log.archiveLog();
            vi.setSystemTime(Date.now() + 1000);
        }
        expect(await offered()).toEqual(['mine', 'old 3', 'old 2']);
        expect(await tabs.waitingSessions(self)).toBe(1);
    });

    it('beyond the limit the longest closed go, and the banner says how many', async () => {
        const gaveWay = async (): Promise<number> =>
            (await log.listArchive()).reduce((sum, a) => sum + (a.gaveWay ?? 0), 0);
        const self = await claim(newPage());
        const names = Array.from({ length: tabs.TAB_DBS_MAX + 3 }, (_, i) => `tab ${i}`);
        await closedTabs(...names);
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        await look(self);
        expect(await offered()).toEqual(names.slice(-3).reverse());
        expect(await tabs.waitingSessions(self)).toBe(tabs.TAB_DBS_MAX);
        expect(await gaveWay()).toBe(0);

        await closedTabs('one more', 'and another');
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        await look(self);
        expect(await offered()).toEqual(['and another', 'one more', names.at(-1)]);
        expect(await tabs.waitingSessions(self)).toBe(tabs.TAB_DBS_MAX);
        expect(await gaveWay()).toBe(2);
        /* The two that went were the first two. */
        for (const { id } of await log.listArchive()) await log.discardArchive(id);
        for (let i = 0; i < 3; i++) await look(self);
        for (const { id } of await log.listArchive()) await log.discardArchive(id);
        await look(self);
        for (const { id } of await log.listArchive()) await log.discardArchive(id);
        await look(self);
        expect(await offered()).toEqual(['tab 3', 'tab 2']);
    });

    it('many tabs closed at one stroke: the same', async () => {
        const self = await claim(newPage());
        const pages = Array.from({ length: tabs.TAB_DBS_MAX + 5 }, () => newPage());
        const opened = [];
        for (const page of pages) opened.push(await claim(page));
        for (const [i, s] of opened.entries()) {
            await unsavedLog(s.db, `tab ${i}`);
            vi.setSystemTime(Date.now() + 1);
            kill(pages[i]!, s);
        }
        await look(self);
        const last = opened.length - 1;
        expect(await tabs.waitingSessions(self)).toBe(tabs.TAB_DBS_MAX);
        expect(await log.listArchive()).toHaveLength(3);
        const gaveWay = (await log.listArchive()).map((a) => a.gaveWay ?? 0);
        expect(gaveWay.reduce((sum, n) => sum + n, 0)).toBe(last + 1 - 3 - tabs.TAB_DBS_MAX);
    });

    it('what was saved is not offered, its database goes', async () => {
        const self = await claim(newPage());
        const [db] = await closedTabs('saved');
        log.setActiveLogDb(db!);
        await log.writeCleanMarker(true);
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(0);
        expect(await dbNames()).not.toContain(db);
        expect(await log.listArchive()).toEqual([]);
    });

    it('what waited for the engine is offered, though the log says that all is saved (#1370)', async () => {
        const self = await claim(newPage());
        const [saved, busy] = await closedTabs('saved', 'typed at last');
        for (const db of [saved!, busy!]) {
            log.setActiveLogDb(db);
            await log.openEventLog('doc', `session of ${db}`);
            await log.appendCommand(1, insert(db === busy ? 'typed at last' : 'saved'));
            await log.writeCleanMarker(true);
        }
        const notes = await import('./page-note');
        const unrun = [{ cmd: insert('!') }];
        const left = { newest: 1, rows: [], unrun, lost: 0, tries: 0 };
        notes.leavePageNote(busy!, `session of ${busy}`, left, false);
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['typed at last']);
        expect(notes.readPageNote(busy!)).toBeUndefined();
    });

    it('the log of the main database is offered by a tab beside it, once', async () => {
        const first = newPage();
        const s1 = await claim(first);
        const self = await claim(newPage());
        expect([s1.db, self.db]).toEqual([log.PRIMARY_DB, expect.stringMatching(/^engine-log-/)]);
        await unsavedLog(log.PRIMARY_DB, 'first tab');
        expect(await look(self), 'it runs').toBe(0);
        kill(first, s1);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['first tab']);
        /* The next tab finds an empty log there. */
        expect(await log.inspectActiveLog(log.PRIMARY_DB)).toMatchObject({
            clean: true,
            hasContent: false,
        });
        expect(await look(self)).toBe(0);
        expect((await claim(newPage())).db).toBe(log.PRIMARY_DB);
    });

    /** A snapshot with `sizes.length` pictures in the log of database `db`. */
    async function pictures(db: string, ...sizes: number[]): Promise<void> {
        log.setActiveLogDb(db);
        const parts = sizes.map((size, i) => ({ hash: `picture ${i}`, bytes: new Uint8Array(size) }));
        await log.persistSnapshot(1, new Uint8Array(10), undefined, { parts });
    }

    it('a log larger than one value may be is offered, and whole (#1404)', async () => {
        const self = await claim(newPage());
        const [db] = await closedTabs('two photos');
        await pictures(db!, 700, 700);
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        takeNoValueOver(1000);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['two photos']);
        expect(await dbNames()).not.toContain(db);

        log.setActiveLogDb(self.db);
        expect(await log.restoreArchive()).toBe(true);
        const { commands, parts } = await log.loadRecoveryLog();
        expect(commands.map((c) => c.cmd)).toEqual([insert('two photos')]);
        expect([...parts!.values()].map((part) => part.length)).toEqual([700, 700]);
    });

    it('one that cannot be copied costs no offer its place, nor another closed tab (#1404)', async () => {
        for (const text of ['old 1', 'old 2']) {
            await unsavedLog(log.PRIMARY_DB, text);
            await log.archiveLog();
            vi.setSystemTime(Date.now() + 1000);
        }
        const self = await claim(newPage());
        const [, large] = await closedTabs('small', 'too large');
        await pictures(large!, 700);
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        takeNoValueOver(500);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['small', 'old 2', 'old 1']);

        await log.discardArchive((await log.listArchive())[0]!.id);
        await closedTabs('later');
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['later', 'old 2', 'old 1']);
        expect(await look(self)).toBe(0);
        expect(await offered()).toEqual(['later', 'old 2', 'old 1']);
        expect(await tabs.waitingSessions(self)).toBe(1);
    });

    it('one offer too many is what a page leaves that dies in a look: none is lost (#1404)', async () => {
        const self = await claim(newPage());
        for (const text of ['old 1', 'old 2', 'old 3', 'old 4']) {
            await unsavedLog(self.db, text);
            await log.archiveLog(self.db, { spare: true });
            vi.setSystemTime(Date.now() + 1000);
        }
        await log.openEventLog('doc');
        expect(await offered()).toHaveLength(4);
        await closedTabs('just now');
        vi.setSystemTime(Date.now() + tabs.TAB_LEAVE_GRACE_MS);
        expect(await look(self)).toBe(1);
        expect(await offered()).toEqual(['just now', 'old 4', 'old 3']);
        expect(await tabs.waitingSessions(self)).toBe(2);
        expect((await log.listArchive()).every((a) => a.gaveWay === undefined)).toBe(true);
    });

    it('a tab in the background leaves it to the one somebody looks at', async () => {
        const self = await claim(newPage());
        await closedTabs('closed by mistake');
        const page = Object.assign(new EventTarget(), { visibilityState: 'hidden' });
        vi.stubGlobal('document', page);
        vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
        const found = vi.fn();
        const sweeper = tabs.keepSweeping(self, found);
        await vi.advanceTimersByTimeAsync(3 * tabs.TAB_SWEEP_MS);
        expect(await log.listArchive()).toEqual([]);

        page.visibilityState = 'visible';
        page.dispatchEvent(new Event('visibilitychange'));
        await vi.advanceTimersByTimeAsync(tabs.TAB_FIRST_SWEEP_MS);
        await vi.waitFor(() => expect(found).toHaveBeenCalledTimes(1));
        sweeper.stop();
        vi.stubGlobal('document', undefined);
        expect(await offered()).toEqual(['closed by mistake']);
    });
});
