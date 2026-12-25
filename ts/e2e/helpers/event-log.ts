import { expect, type Page, type Worker } from '@playwright/test';
import { boot, ENGINE_START, settle } from './editor';

/* A tab's event log: the database the next boot, or the recovery after a
 * crash, reads the session back from. The worker writes it in its own time,
 * after it has answered a command, and takes a snapshot 1.5 s after the last
 * one. A spec that sleeps "long enough" for either proves nothing on a slow
 * machine: what it wanted to find in the log was not there yet. */

export interface EventLog {
    /** The sequence numbers of the command rows, and of the snapshots. */
    commands: number[];
    snapshots: number[];
    /** The worker's mark (issue #388): `false` while there are unsaved edits. */
    clean: boolean | null;
    /** The command rows it knows it could not write (issue #390). */
    gap: number[];
    /** The rows up to here were dropped with the snapshot that held them. */
    pruned: number;
    /** The document's first snapshot, never dropped (issue #268). */
    pinned: number | null;
    /** The keys of the stored source packages (issue #212). */
    packages: string[];
    /** What the document begins with (issue #1156), and what it is called
     *  (issue #1258). */
    firstWords: string | null;
    documentName: string | null;
}

/** This tab's log, with everything the worker was told so far in it. */
export async function eventLog(page: Page): Promise<EventLog> {
    /* Every command is answered, so its rows are on their way; a transaction
       that may write waits for all the writes before it. */
    await settle(page);
    return page.evaluate(
        () =>
            new Promise<EventLog>((resolve, reject) => {
                const tab = JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { db?: string };
                const open = indexedDB.open(tab.db ?? 'engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const db = open.result;
                    const stores = ['commands', 'snapshots', 'packages', 'meta'];
                    const tx = db.transaction(stores, 'readwrite');
                    const keys = (store: string) => tx.objectStore(store).getAllKeys();
                    const meta = (id: string): IDBRequest<any> => tx.objectStore('meta').get(id);
                    const commands = keys('commands');
                    const snapshots = keys('snapshots');
                    const packages = keys('packages');
                    const clean = meta('clean');
                    const gap = meta('journal-gap');
                    const pruned = meta('pruned');
                    const pinned = meta('pinned');
                    const words = meta('first-words');
                    const name = meta('document-name');
                    tx.onerror = () => reject(tx.error);
                    tx.oncomplete = () => {
                        db.close();
                        resolve({
                            commands: commands.result as number[],
                            snapshots: snapshots.result as number[],
                            packages: packages.result as string[],
                            clean: clean.result?.clean ?? null,
                            gap: gap.result?.seqs ?? [],
                            pruned: pruned.result?.through ?? 0,
                            pinned: pinned.result?.seq ?? null,
                            firstWords: words.result?.text ?? null,
                            documentName: name.result?.text ?? null,
                        });
                    };
                };
            }),
    );
}

/** Does `act` and waits until the `rows` commands it sends, or a snapshot behind
 *  them, are in the log. A row of a document with a password is encrypted before
 *  its transaction starts, so {@link eventLog} does not wait for it. */
export async function logged(page: Page, rows: number, act: () => Promise<void>): Promise<void> {
    const newest = async () => {
        const { commands, snapshots } = await eventLog(page);
        return Math.max(0, ...commands, ...snapshots);
    };
    const before = await newest();
    await act();
    await expect
        .poll(newest, { message: 'the browser has stored what was typed' })
        .toBeGreaterThanOrEqual(before + rows);
}

/** What the client says about a recovery (`RecoveryInfo`). */
export type Recovery = Record<string, any>;

/** Crashes the engine for real, a wasm trap in its worker, and waits until the
 *  shell is back (`timeout`: a long document takes longer). Answers what the
 *  recovery reports. */
export async function crash(page: Page, timeout = ENGINE_START): Promise<Recovery> {
    await page.evaluate(async () => {
        const w = window as any;
        w.__recovered = false;
        await w.__engineClient.armTrap(1);
        await w.__dispatch({ type: 'PING' }).catch(() => undefined);
    });
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout,
    });
    return page.evaluate(() => (window as any).__engineClient.lastRecovery);
}

/** Runs `code` in every worker of the engine before its own script: what the
 *  browser is to be like. Before the page is opened. */
export async function beforeWorker(page: Page, code: string): Promise<void> {
    await page.route('**/*engine.worker*', async (route) => {
        const response = await route.fetch();
        await route.fulfill({ response, body: `${code}\n${await response.text()}` });
    });
}

/** The engine that is started after the next crash does not come until the answer
 *  is called: what a test does meanwhile does not depend on a machine's speed. */
export async function holdNextEngine(page: Page): Promise<() => Promise<void>> {
    await page.evaluate(() => {
        const w = window as any;
        const client = w.__engineClient;
        const recover = client.recover.bind(client);
        const engine = new Promise<void>((resolve) => (w.__letTheEngineCome = resolve));
        client.recover = (canvas: OffscreenCanvas) => engine.then(() => recover(canvas));
        w.__recovered = false;
    });
    return async () => {
        await page.evaluate(() => (window as any).__letTheEngineCome());
        await page.waitForFunction(() => (window as any).__recovered === true);
    };
}

/** Answers the next question of the browser with Cancel, and resolves with its
 *  type (`beforeunload`: whether the page may go). In a handler: the click that
 *  leads to it does not return before it is answered. */
export function cancelNextQuestion(page: Page): Promise<string> {
    return new Promise((resolve) => {
        page.once('dialog', (question) => {
            void question.dismiss();
            resolve(question.type());
        });
    });
}

/** The worker the engine runs in. */
export async function engineWorker(page: Page): Promise<Worker> {
    const isEngine = (w: Worker): boolean => w.url().includes('engine.worker');
    return page.workers().find(isEngine) ?? page.waitForEvent('worker', isEngine);
}

/** The engine is busy from now on, as with a very long document: it hears nothing and
 *  stores nothing, for `ms`, or until its worker is stopped. In a task of its own: a
 *  worker that hangs in a command of the debugger, as `evaluate` is, Chrome never
 *  stops, and what it had begun to write keeps the log locked. */
export async function engineIsBusy(page: Page, ms?: number): Promise<void> {
    const worker = await engineWorker(page);
    await worker.evaluate((ms) => {
        setTimeout(() => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms));
    }, ms);
}

/**
 * Makes the worker's timers run 20 times as fast until `stop`. What they wait
 * for, the idle snapshot and the retries of a failed write, then comes in
 * milliseconds; `delays` are the waits of a second and more it asked for.
 */
export async function hurryWorker(
    page: Page,
): Promise<{ delays(): Promise<number[]>; stop(): Promise<void> }> {
    const worker = await engineWorker(page);
    await worker.evaluate(() => {
        const g = globalThis as any;
        const native = g.setTimeout;
        const delays: number[] = [];
        g.setTimeout = (fn: () => void, ms = 0) => {
            if (ms >= 1000) delays.push(ms);
            return native(fn, ms / 20);
        };
        g.__hurry = { delays, stop: () => (g.setTimeout = native) };
    });
    return {
        delays: () => worker.evaluate(() => (globalThis as any).__hurry.delays as number[]),
        stop: () => worker.evaluate(() => void (globalThis as any).__hurry.stop()),
    };
}

/** Waits for a snapshot that holds everything done so far, so that a recovery
 *  starts from it. It is the worker's own idle snapshot, without the idling. */
export async function snapshotted(page: Page): Promise<void> {
    const clock = await hurryWorker(page);
    /* Any logged command starts the idle time again, now the short one. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'PING' }));
    await expect
        .poll(
            async () => {
                const { commands, snapshots } = await eventLog(page);
                return Math.max(...snapshots) - Math.max(...commands);
            },
            { message: 'the newest snapshot holds the newest command', timeout: 10_000 },
        )
        .toBe(0);
    await clock.stop();
}

/** Makes the next `count` rows the worker writes into `stores` fail, as they do
 *  on a full or broken disk. Answers how many it has tried to write since. `by`:
 *  somebody else than the worker (the page writes its own rows when it must). */
export async function failWrites(
    page: Page,
    stores: ('commands' | 'snapshots')[],
    count = Number.MAX_SAFE_INTEGER,
    by?: Page,
): Promise<() => Promise<number>> {
    const writer = by ?? (await engineWorker(page));
    await writer.evaluate(
        ({ stores, count }) => {
            const g = globalThis as any;
            g.__failing = { stores, count, tried: 0 };
            if (g.__failingInstalled) return;
            g.__failingInstalled = true;
            for (const method of ['put', 'add'] as const) {
                const write = IDBObjectStore.prototype[method];
                IDBObjectStore.prototype[method] = function (this: IDBObjectStore, ...row) {
                    const request = write.apply(this, row);
                    const failing = g.__failing;
                    if (failing.stores.includes(this.name) && ++failing.tried <= failing.count) {
                        this.transaction.abort();
                    }
                    return request;
                };
            }
        },
        { stores, count },
    );
    return () => writer.evaluate(() => (globalThis as any).__failing.tried as number);
}

/** `boot`, with a log that never gets a snapshot: a recovery replays every
 *  command, however long the test took to its crash. */
export async function bootWithoutSnapshots(page: Page): Promise<void> {
    await Promise.all([boot(page), failWrites(page, ['snapshots'])]);
}
