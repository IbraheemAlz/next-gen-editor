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
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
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
});

describe('isTabGone (the one liveness rule)', () => {
    const now = 1_000_000;
    const beat = (age: number, left = false) => ({
        at: now - age,
        instance: 'i',
        ...(left ? { left: true } : {}),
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

    it("a tab whose page died is gone once its beat is stale: its unsaved log is archived and its database deleted", async () => {
        const a = newPage();
        await claim(a);
        const b = newPage();
        const sb = await claim(b);
        await unsavedLog(sb.db, 'orphaned');
        kill(b, sb);
        vi.setSystemTime(Date.now() + tabs.TAB_STALE_MS + 1);

        const c = newPage();
        const sc = await claim(c);
        expect(sc.sweptArchives).toBe(1);
        expect(await dbNames()).not.toContain(sb.db);
        expect(await log.listArchive()).toHaveLength(1);
    });

    it('a dead page whose last beat is still fresh is not swept yet (a page holding no lock looks the same)', async () => {
        const a = newPage();
        await claim(a);
        const b = newPage();
        const sb = await claim(b);
        await unsavedLog(sb.db);
        kill(b, sb);
        vi.setSystemTime(Date.now() + tabs.TAB_STALE_MS - 1);

        const sc = await claim(newPage());
        expect(sc.sweptArchives).toBe(0);
        expect(await dbNames()).toContain(sb.db);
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
