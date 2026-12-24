/* Issue #1128 - the browser's storage says nothing: neither yes nor no. A page
 * that starts waits for it a while and goes on; an answer that comes later is
 * taken. */
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { ANSWER_MS } from './time-limit';

type Log = typeof import('./event-log');
type Tabs = typeof import('./tab-session');

let log: Log;
let tabs: Tabs;
let kept: Map<string, string>;
let factory: IDBFactory;
/** The databases that say nothing until they are let go. */
let silent: Map<string, Promise<void>>;

const open = (name: string, version?: number): IDBOpenDBRequest => {
    const wait = silent.get(name);
    if (!wait) return factory.open(name, version);
    const told = { onsuccess: null } as unknown as { result: IDBDatabase } & Record<string, unknown>;
    void wait.then(() => {
        const real = factory.open(name, version);
        for (const on of ['onupgradeneeded', 'onsuccess', 'onerror'] as const) {
            real[on] = () => {
                Object.assign(told, { result: real.result, transaction: real.transaction });
                (told[on] as (() => void) | undefined)?.();
            };
        }
    });
    return told as unknown as IDBOpenDBRequest;
};

/** `name` says nothing from now on; the answer comes with the call. */
function silence(name: string): () => Promise<void> {
    let answer = (): void => undefined;
    silent.set(name, new Promise((resolve) => (answer = resolve)));
    return async () => {
        silent.delete(name);
        answer();
        for (let i = 0; i < 50; i++) await new Promise((next) => setImmediate(next));
    };
}

const storage = (rows: Map<string, string>) => ({
    getItem: (k: string) => rows.get(k) ?? null,
    setItem: (k: string, v: string) => void rows.set(k, v),
    removeItem: (k: string) => void rows.delete(k),
});

const locks = (request: (name: string, rest: unknown[]) => unknown) => ({
    query: async () => ({ held: [], pending: [] }),
    request: async (name: string, ...rest: unknown[]) => request(name, rest),
});

const granted = (_: string, rest: unknown[]) => (rest.at(-1) as () => unknown)();

beforeEach(async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    factory = new IDBFactory();
    silent = new Map();
    kept = new Map();
    vi.stubGlobal('indexedDB', {
        open,
        databases: () => factory.databases(),
        deleteDatabase: (name: string) => factory.deleteDatabase(name),
    });
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    vi.stubGlobal('localStorage', storage(kept));
    vi.stubGlobal('sessionStorage', storage(new Map()));
    vi.stubGlobal('navigator', { locks: locks(granted) });
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.resetModules();
    log = await import('./event-log');
    tabs = await import('./tab-session');
});

afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

/** How long `work` took, and how it ended. */
async function timed<T>(work: Promise<T>): Promise<{ ms: number; value?: T; error?: unknown }> {
    const began = Date.now();
    let end: { ms: number; value?: T; error?: unknown } | undefined;
    work.then(
        (value) => (end = { ms: Date.now() - began, value }),
        (error: unknown) => (end = { ms: Date.now() - began, error }),
    );
    for (let i = 0; i < 1000 && !end; i++) await vi.advanceTimersByTimeAsync(100);
    if (!end) throw new Error('it still waits');
    return end;
}

describe('storage without an answer (#1128)', () => {
    it('a silent log fails after a while, then at once, and works when it answers', async () => {
        const answer = silence(log.PRIMARY_DB);
        const first = await timed(log.inspectActiveLog());
        expect(first.ms).toBeGreaterThanOrEqual(ANSWER_MS);
        expect(first.error).toBeInstanceOf(Error);
        expect((await timed(log.inspectActiveLog())).ms).toBeLessThan(1000);

        await answer();
        await timed(log.openEventLog('doc'));
        await timed(log.appendCommand(1, { type: 'INSERT_TEXT', text: 'late' } as Command));
        expect((await timed(log.loadRecoveryLog())).value?.commands).toHaveLength(1);
    });

    it('a tab that never gives the lock back does not keep this one from starting', async () => {
        vi.stubGlobal('navigator', {
            locks: locks((name, rest) => {
                if (name !== 'nge-tab-claim') return new Promise(() => undefined);
                const { signal } = rest[0] as { signal: AbortSignal };
                return new Promise((_, no) =>
                    signal.addEventListener('abort', () => no(new DOMException('', 'AbortError'))),
                );
            }),
        });
        const { ms, value } = await timed(tabs.claimTabSession());
        expect(value?.db).toBe(log.PRIMARY_DB);
        expect(ms).toBeLessThan(15_000);
        value?.release();
    });

    it('a closed tab whose log says nothing holds nobody up, and is offered once it answers', async () => {
        const db = `${log.SECONDARY_DB_PREFIX}gone`;
        log.setActiveLogDb(db);
        await timed(log.openEventLog('doc'));
        await timed(log.appendCommand(1, { type: 'INSERT_TEXT', text: 'unsaved' } as Command));
        await timed(log.writeCleanMarker(false));
        vi.resetModules();
        log = await import('./event-log');
        tabs = await import('./tab-session');

        const answer = silence(db);
        const { ms, value } = await timed(tabs.claimTabSession());
        expect(ms).toBeLessThan(2 * ANSWER_MS);
        expect(value?.sweptArchives).toBe(0);
        expect((await factory.databases()).map((d) => d.name)).toContain(db);

        await answer();
        const offers = vi.fn();
        const sweeper = tabs.keepSweeping(value!, offers);
        await timed(sweeper.look());
        expect(offers).toHaveBeenCalledOnce();
        expect((await timed(log.listArchive())).value).toHaveLength(1);
        expect((await factory.databases()).map((d) => d.name)).not.toContain(db);
        sweeper.stop();
        value?.release();
    });
});
