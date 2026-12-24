import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { appendStoredEntry, pseudoRandomBytes } from './zip-append';
import { boot, ENGINE_START, settle } from './helpers/editor';
import {
    bootWithoutSnapshots,
    engineWorker,
    hurryWorker,
    snapshotted,
} from './helpers/event-log';

/* D2.7 exit gate: crash recovery. Force a worker trap, then verify the UI
   shell handles the crash callback — swaps in a fresh <canvas>, respawns the
   worker via recover() — and that the respawned engine answers RPC again. */
test('UI recovers from a worker crash', async ({ page }) => {
    test.setTimeout(2.5 * ENGINE_START);
    await boot(page);

    /* Trigger the crash: forceTrap() terminates the worker and runs onTrap. */
    await page.evaluate(() => (window as any).__engineClient.forceTrap());

    /* The UI shell's onCrash callback swaps the canvas and calls recover();
       `index.ts` sets __recovered once the respawned engine is set up. */
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });

    /* The respawned worker answers a Ping. */
    const evt = await page.evaluate(
        () => (window as any).__dispatch({ type: 'PING' }) as Promise<{ type: string }>,
    );
    expect(evt.type).toBe('PONG');
});

/* The boot seed `setupEngine` paints, with the caret parked at (0, 0) — so
   typed text lands in front of it. */
const SEED = 'Hello world مرحبا بالعالم';

/* Issue #85 — real recovery: base snapshot + replayed tail.
   Type 200 characters, take a `SNAPSHOT`, arm a REAL wasm trap after the
   next logged command (`Engine.debug_force_trap` → `RuntimeError` → worker
   close → respawn → `RECOVER`), then prove on the recovered engine:
     - its `SNAPSHOT` is byte-identical to the pre-trap one (document,
       styles, stories, undo window + its carets and open typing burst,
       selection, layout config);
     - the caret is where it was (the next insert lands after the 200 chars);
     - undo works past the replayed tail: the next keystroke continues the
       open typing burst (issue #774), so one Undo takes all 201 chars;
     - `__renderer` reports the recovered engine's own backend (issue #66). */
test('document, caret and undo survive a real wasm trap; renderer reported truthfully', async ({
    page,
}) => {
    /* 200 letters are 10 s of work, and a busy machine gives a tenth of that. */
    test.setTimeout(300_000);
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });

    const typed = Array.from({ length: 200 }, (_, i) => String.fromCharCode(97 + (i % 26))).join('');

    const result = await page.evaluate(async (typedText: string) => {
        const dispatch = (window as any).__dispatch as (cmd: unknown) => Promise<any>;
        const client = (window as any).__engineClient;
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        const sha256 = async (bytes: Uint8Array): Promise<string> => {
            const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
            return Array.from(new Uint8Array(digest))
                .map((b) => b.toString(16).padStart(2, '0'))
                .join('');
        };
        /* Whole-document plain text via select-all + the clipboard read-back. */
        const documentText = async (): Promise<string> => {
            await dispatch({ type: 'SELECT_ALL' });
            const payload = await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
            return payload.type === 'CLIPBOARD_PAYLOAD' ? payload.plain : `<${payload.type}>`;
        };

        /* One burst: the engine runs them in their order, and nobody waits 200
           times for an answer. */
        await Promise.all(
            Array.from(typedText, (text) => dispatch({ type: 'INSERT_TEXT', at: undefined, text })),
        );

        const pre = await dispatch({ type: 'SNAPSHOT', seq: undefined });
        if (pre.type !== 'SNAPSHOT') return { failed: `pre-trap snapshot: ${pre.type}` };
        const preHash = await sha256(pre.bytes);

        let recoveredEvt: any = null;
        client.subscribe((e: any) => {
            if (e.type === 'RECOVERED') recoveredEvt = e;
        });

        /* Arm the fault: the worker traps right after acknowledging + logging
           the next command. PING is logged and state-free, so the pre-trap
           snapshot above is the exact state the trap interrupts. */
        await client.armTrap(1);
        const pingType = await dispatch({ type: 'PING' }).then(
            (e: any) => e.type,
            () => 'rejected',
        );
        for (let i = 0; i < 600 && (window as any).__recovered !== true; i++) {
            await sleep(50);
        }
        const recovered = (window as any).__recovered === true;
        if (!recovered) return { failed: 'recovery did not complete' };

        const post = await dispatch({ type: 'SNAPSHOT', seq: undefined });
        if (post.type !== 'SNAPSHOT') return { failed: `post-recovery snapshot: ${post.type}` };
        const postHash = await sha256(post.bytes);

        /* Caret restored: an insert at the LIVE caret lands after the typed run. */
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: '!' });
        const afterInsert = await documentText();
        /* Undo history survived (issue #774): the 200 pre-trap keystrokes
           are ONE typing burst, the snapshot carried it OPEN, so the insert
           above continues it exactly as it would have without the trap -
           one Undo takes the whole burst, one Redo brings it all back. */
        await dispatch({ type: 'UNDO' });
        const afterUndo = await documentText();
        await dispatch({ type: 'REDO' });
        const afterRedo = await documentText();

        return {
            pingType,
            preLen: pre.bytes.length,
            preHash,
            postLen: post.bytes.length,
            postHash,
            formatVersion: post.format_version,
            recoveredEvt,
            lastRecovery: client.lastRecovery,
            windowRenderer: (window as any).__renderer,
            clientRenderer: client.renderer,
            afterInsert,
            afterUndo,
            afterRedo,
        };
    }, typed);

    expect((result as any).failed, 'in-page failure').toBeUndefined();
    const r = result as any;
    console.log(
        `[recovery] snapshot ${r.preLen} B (format v${r.formatVersion}) · ` +
            `replayed ${r.recoveredEvt?.applied_commands} · renderer ${r.recoveredEvt?.renderer}`,
    );
    /* The armed trap fires AFTER the command's reply — the ping itself succeeds. */
    expect(r.pingType).toBe('PONG');
    expect(r.recoveredEvt, 'Event::Recovered broadcast').not.toBeNull();
    expect(r.recoveredEvt.snapshot_restored, 'base snapshot restored').toBe(true);
    expect(r.lastRecovery?.restored).toBe(true);
    /* Byte-identical: document + selection + undo window + layout config. */
    expect(r.postLen).toBe(r.preLen);
    expect(r.postHash).toBe(r.preHash);
    /* Caret + undo. */
    expect(r.afterInsert).toBe(`${typed}!${SEED}`);
    expect(r.afterUndo).toBe(SEED);
    expect(r.afterRedo).toBe(`${typed}!${SEED}`);
    /* Issue #66 — `__renderer` matches what the recovered engine paints with. */
    expect(['vello', 'canvas2d']).toContain(r.recoveredEvt.renderer);
    expect(r.windowRenderer).toBe(r.recoveredEvt.renderer);
    expect(r.clientRenderer).toBe(r.recoveredEvt.renderer);
    expect(r.lastRecovery?.renderer).toBe(r.recoveredEvt.renderer);
    /* Issue #315 — a recovery that lost nothing stays silent. */
    expect(r.lastRecovery?.tailDropped).toBe(false);
    expect(r.lastRecovery?.packageLost).toBe(false);
    expect(r.lastRecovery?.logTruncated).toBe(false);
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
});

/* Issue #96 — every page paints after a real trap, not just page 0.
   Page ≥ 1 canvases were transferred to the worker that died; recovery
   must remount each with a FRESH `<canvas>` (a transferred one can never
   be transferred again) and register it with the respawned worker.
   Paint evidence comes from the worker-side opaque-ink probe
   (`EngineClient.probePageInk`) — headless Chrome never composites the
   transferred placeholders, so a DOM `drawImage` readback would lie.
   Run twice: recovery from the replayed tail alone, and from an idle
   base snapshot + tail. */
for (const withSnapshot of [false, true]) {
    test(`all pages of a 3-page document repaint after a real trap (${
        withSnapshot ? 'snapshot + tail' : 'tail only'
    })`, async ({ page }) => {
        test.setTimeout(90_000);
        await (withSnapshot ? boot(page) : bootWithoutSnapshots(page));

        /* Grow the document until the paginator reports ≥ 3 pages. */
        const lines = Array.from(
            { length: 40 },
            (_, i) => `Line ${i + 1}: the quick brown fox jumps over the lazy dog.`,
        ).join('\n');
        for (let i = 0; i < 6; i++) {
            const pages = await page.evaluate(async (text: string) => {
                const dispatch = (window as any).__dispatch;
                await dispatch({ type: 'PASTE_PLAIN', text });
                const evt = await dispatch({
                    type: 'REQUEST_PAINT',
                    viewport: { x: 0, y: 0, w: 0, h: 0 },
                    dirty: undefined,
                });
                return evt.type === 'PAINTED' ? evt.page_count : 0;
            }, `${lines}\n`);
            if (pages >= 3) break;
        }
        await expect(page.locator('.editor-page')).not.toHaveCount(0);
        await expect
            .poll(() => page.locator('.editor-page canvas').count(), { timeout: 10_000 })
            .toBeGreaterThanOrEqual(3);

        const inkOf = (): Promise<Record<number, number>> =>
            page.evaluate(() => (window as any).__engineClient.probePageInk());
        /* The least-inked of pages 0–2 (`-1` when one is not registered). */
        const minInk = async (): Promise<number> => {
            const ink = await inkOf();
            return Math.min(...[0, 1, 2].map((i) => ink[i] ?? -1));
        };

        /* Baseline: all three pages carry ink before the trap. */
        await expect.poll(minInk, { timeout: 10_000 }).toBeGreaterThan(500);

        if (withSnapshot) await snapshotted(page);
        await page.evaluate(() => {
            (window as any).__prePageCanvases = Array.from(
                document.querySelectorAll('.editor-page canvas'),
            );
        });
        await page.evaluate(async () => {
            const client = (window as any).__engineClient;
            await client.armTrap(1);
            await (window as any).__dispatch({ type: 'PING' }).catch(() => undefined);
            for (let i = 0; i < 600 && (window as any).__recovered !== true; i++) {
                await new Promise((r) => setTimeout(r, 50));
            }
        });
        expect(await page.evaluate(() => (window as any).__recovered)).toBe(true);
        const info = await page.evaluate(() => (window as any).__engineClient.lastRecovery);
        expect(info.restored, 'base snapshot restored').toBe(withSnapshot);
        expect(info.layoutRestored, 'session kept, not re-seeded').toBe(true);

        /* Every page canvas is a brand-new element, registered with the NEW
           worker (its probe only sees surfaces it was handed), and painted. */
        await expect
            .poll(() => page.locator('.editor-page canvas').count(), { timeout: 10_000 })
            .toBeGreaterThanOrEqual(3);
        const reused = await page.evaluate(() => {
            const pre = new Set((window as any).__prePageCanvases as Element[]);
            return Array.from(document.querySelectorAll('.editor-page canvas')).filter((c) =>
                pre.has(c),
            ).length;
        });
        expect(reused, 'no transferred canvas survives into the new generation').toBe(0);
        await expect.poll(minInk, { timeout: 10_000 }).toBeGreaterThan(500);
    });
}

/* Issue #97 — zoom / device scale after a real trap. Set 150 % through the
   zoom control, trap, and prove the control, the engine's own report
   (`Event::Recovered.zoom` / `.device_scale`) and the painted page scale
   all agree on the recovered generation. */
test('zoom and device scale re-sync from Event::Recovered after a real trap', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    const pageHeight = (): Promise<number> =>
        page.evaluate(async () => {
            const evt = await (window as any).__dispatch({
                type: 'REQUEST_PAINT',
                viewport: { x: 0, y: 0, w: 0, h: 0 },
                dirty: undefined,
            });
            return evt.type === 'PAINTED' ? (evt.page_heights[0] ?? -1) : -1;
        });
    const zoomValues = (): Promise<string[]> =>
        page.$$eval('.nge-zoom__select', (els) =>
            els.map((el) => (el as HTMLSelectElement).value),
        );

    /* An edit before the trap: the recovery below usually has no base
       snapshot yet (the idle snapshot needs 1.5 s of quiet), so this also
       proves the shell keeps a session the replayed tail re-seeded instead
       of re-seeding a blank page over it. */
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'Z' }),
    );
    const h100 = await pageHeight();
    expect(h100).toBeGreaterThan(0);
    await page.locator('.nge-zoom__select').first().selectOption('1.5');
    await expect.poll(zoomValues).toEqual(['1.5']);
    const h150 = await pageHeight();
    expect(h150 / h100).toBeCloseTo(1.5, 3);

    const recovered = await page.evaluate(async () => {
        const client = (window as any).__engineClient;
        let evt: any = null;
        client.subscribe((e: any) => {
            if (e.type === 'RECOVERED') evt = e;
        });
        await client.armTrap(1);
        await (window as any).__dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && (window as any).__recovered !== true; i++) {
            await new Promise((r) => setTimeout(r, 50));
        }
        return { evt, dpr: window.devicePixelRatio };
    });
    expect(recovered.evt, 'Event::Recovered broadcast').not.toBeNull();
    expect(recovered.evt.zoom).toBeCloseTo(1.5, 5);
    expect(recovered.evt.device_scale).toBeCloseTo((recovered.dpr * 4) / 3, 4);

    /* The controls show the engine's zoom, and the recovered engine paints
       at exactly the pre-trap 150 % scale. */
    await expect.poll(zoomValues).toEqual(['1.5']);
    expect(await pageHeight()).toBeCloseTo(h150, 3);
    const text = await page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'SELECT_ALL' });
        const p = await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return p.type === 'CLIPBOARD_PAYLOAD' ? p.plain : `<${p.type}>`;
    });
    expect(text).toBe(`Z${SEED}`);
});

/* Issue #212 — a `.docx` whose retained source package (#134) is large:
   the package-parts fixture plus a 2 MiB incompressible
   `word/fonts/font1.odttf`, the shape of a Word document with an
   embedded font. Snapshots are persisted DETACHED — the package lands
   once in the event log's `packages` store and every snapshot row stays
   small — and a recovery re-attaches it, so the recovered session saves
   the byte-identical file. */
const PACKAGE_FIXTURE = new URL(
    '../../crates/format-docx/tests/fixtures/word_package_parts.docx',
    import.meta.url,
);
const FONT_BYTES = 2 * 1024 * 1024;

test('embedded-font document: snapshots stay small, the package is stored once, recovery saves the identical file', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const docx = appendStoredEntry(
        readFileSync(PACKAGE_FIXTURE),
        'word/fonts/font1.odttf',
        pseudoRandomBytes(FONT_BYTES),
    );
    await boot(page);
    /* The idle snapshots come at once. */
    await hurryWorker(page);
    /* A file says when it was saved (issue #127): both saves are of one time. */
    await page.clock.setFixedTime(new Date(2026, 11, 24, 21, 30));

    const result = await page.evaluate(async (b64: string) => {
        const w = window as any;
        const dispatch = w.__dispatch as (cmd: unknown) => Promise<any>;
        const client = w.__engineClient;
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        const sha256 = async (bytes: Uint8Array): Promise<string> => {
            const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
            return Array.from(new Uint8Array(digest))
                .map((b) => b.toString(16).padStart(2, '0'))
                .join('');
        };
        type Log = {
            snaps: { seq: number; size: number; packageHash?: string }[];
            packages: { hash: string; size: number }[];
        };
        const readLog = (): Promise<Log> =>
            new Promise((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction(['snapshots', 'packages'], 'readonly');
                    const snaps = tx.objectStore('snapshots').getAll();
                    const packages = tx.objectStore('packages').getAll();
                    tx.oncomplete = () => {
                        db.close();
                        resolve({
                            snaps: snaps.result.map((r: any) => ({
                                seq: r.seq,
                                size: r.bytes.length,
                                packageHash: r.packageHash,
                            })),
                            packages: packages.result.map((r: any) => ({
                                hash: r.hash,
                                size: r.bytes.length,
                            })),
                        });
                    };
                    tx.onerror = () => reject(tx.error);
                };
                open.onerror = () => reject(open.error);
            });
        /* The idle snapshot fires 1.5 s after the last logged command. */
        const awaitSnapshotCount = async (n: number): Promise<Log> => {
            for (let i = 0; i < 200; i++) {
                const log = await readLog();
                if (log.snaps.filter((s) => s.packageHash).length >= n) return log;
                await sleep(50);
            }
            throw new Error(`no ${n} package-bearing snapshot(s)`);
        };
        const save = async (): Promise<Uint8Array> => {
            const evt = await dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
            if (evt.type !== 'DOCUMENT_SAVED') throw new Error(`save: ${evt.type}`);
            return evt.bytes;
        };

        const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
        const opened = await dispatch({
            type: 'OPEN_DOCUMENT',
            bytes,
            format: 'docx',
            name: 'embedded-font.docx',
        });
        if (opened.type === 'ERROR') return { failed: `open: ${opened.message}` };
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'A' });
        /* The self-contained (#134) snapshot, for the size comparison. */
        const inline = (await client.snapshot()) as Uint8Array;
        const first = await awaitSnapshotCount(1);

        /* A second idle snapshot of the same document: small again, and
           the package is not written a second time. */
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'B' });
        const second = await awaitSnapshotCount(2);
        const preSave = await save();
        const preHash = await sha256(preSave);

        let recoveredEvt: any = null;
        client.subscribe((e: any) => {
            if (e.type === 'RECOVERED') recoveredEvt = e;
        });
        await client.armTrap(1);
        await dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
        if (w.__recovered !== true) return { failed: 'recovery did not complete' };
        const postSave = await save();
        return {
            inlineSize: inline.length,
            first,
            second,
            preSize: preSave.length,
            preHash,
            postHash: await sha256(postSave),
            recoveredEvt,
            info: client.lastRecovery,
        };
    }, Buffer.from(docx).toString('base64'));

    expect((result as any).failed, 'in-page failure').toBeUndefined();
    const r = result as any;
    const snaps = r.second.snaps.filter((s: any) => s.packageHash);
    console.log(
        `[recovery #212] inline snapshot ${r.inlineSize} B · persisted snapshots ` +
            `${snaps.map((s: any) => `${s.size} B`).join(', ')} · package ` +
            `${r.second.packages.map((p: any) => `${p.size} B`).join(', ')} · saved ${r.preSize} B`,
    );
    /* Before #212 every snapshot carried the font: > 2 MiB each. */
    expect(r.inlineSize).toBeGreaterThan(FONT_BYTES);
    for (const s of snaps) expect(s.size).toBeLessThan(256 * 1024);
    /* Stored once, named by every snapshot of the document; the font has a row
       of its own beside it (issue #1150). */
    expect(r.second.packages).toEqual(r.first.packages);
    expect(r.second.packages.filter((p: any) => p.size >= FONT_BYTES)).toHaveLength(1);
    const [pkg] = r.second.packages.filter((p: any) => p.hash === snaps[0].packageHash);
    expect(pkg.size).toBeLessThan(256 * 1024);
    for (const s of snaps) expect(s.packageHash).toBe(pkg.hash);

    expect(r.recoveredEvt?.snapshot_restored, 'base snapshot restored').toBe(true);
    expect(r.info.restored).toBe(true);
    expect(r.postHash, 'recovered session saves the identical file').toBe(r.preHash);
});

/* Issue #268 — a `packages` row lost after the snapshots naming it landed
   (before #314 a failed write could do this; now only damaged / evicted
   storage can, which the row deletion below simulates) leaves those
   snapshots naming a package the store does not hold. They still
   restore, but save through
   the minimal writer — silently dropping the `.docx`'s sibling parts.
   Recovery must prefer an OLDER snapshot whose package is present.
   Document A is opened and snapshotted (package hA stored), then document
   B (a different package, hB) is opened and snapshotted twice; the hB row
   is deleted, then a real trap. The newest snapshots restore only without
   their package; the snapshot of A still has hA, and its tail replays the
   logged `OPEN_DOCUMENT` of B — so the recovered session is B WITH its
   package and saves the identical file. */
test('a missing package row: recovery prefers an older snapshot that still has its package', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const docA = readFileSync(PACKAGE_FIXTURE);
    const docB = appendStoredEntry(
        readFileSync(PACKAGE_FIXTURE),
        'word/fonts/font1.odttf',
        pseudoRandomBytes(64 * 1024),
    );
    await boot(page);
    /* The idle snapshots come at once. */
    await hurryWorker(page);
    /* A file says when it was saved (issue #127): both saves are of one time. */
    await page.clock.setFixedTime(new Date(2026, 11, 24, 21, 30));

    const result = await page.evaluate(
        async ([a64, b64]: [string, string]) => {
            const w = window as any;
            const dispatch = w.__dispatch as (cmd: unknown) => Promise<any>;
            const client = w.__engineClient;
            const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
            const sha256 = async (bytes: Uint8Array): Promise<string> => {
                const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
                return Array.from(new Uint8Array(digest))
                    .map((b) => b.toString(16).padStart(2, '0'))
                    .join('');
            };
            const withDb = <T,>(fn: (db: IDBDatabase) => Promise<T>): Promise<T> =>
                new Promise((resolve, reject) => {
                    const open = indexedDB.open('engine-log');
                    open.onsuccess = () => {
                        const db = open.result;
                        fn(db).then(
                            (v) => {
                                db.close();
                                resolve(v);
                            },
                            (e) => {
                                db.close();
                                reject(e);
                            },
                        );
                    };
                    open.onerror = () => reject(open.error);
                });
            type Log = { snaps: { seq: number; packageHash?: string }[]; packages: string[] };
            const readLog = () =>
                withDb(
                    (db) =>
                        new Promise<Log>((resolve, reject) => {
                            const tx = db.transaction(['snapshots', 'packages'], 'readonly');
                            const snaps = tx.objectStore('snapshots').getAll();
                            const packages = tx.objectStore('packages').getAllKeys();
                            tx.oncomplete = () =>
                                resolve({
                                    snaps: snaps.result.map((r: any) => ({
                                        seq: r.seq,
                                        packageHash: r.packageHash,
                                    })),
                                    packages: packages.result as string[],
                                });
                            tx.onerror = () => reject(tx.error);
                        }),
                );
            /* Wait for `n` snapshots naming a package other than `not`. */
            const awaitSnapshots = async (n: number, not?: string): Promise<Log> => {
                for (let i = 0; i < 200; i++) {
                    const log = await readLog();
                    const named = log.snaps.filter(
                        (s) => s.packageHash !== undefined && s.packageHash !== not,
                    );
                    if (named.length >= n) return log;
                    await sleep(50);
                }
                throw new Error(`no ${n} snapshot(s) naming a package other than ${not}`);
            };
            const open = async (b64: string, name: string) => {
                const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
                const evt = await dispatch({ type: 'OPEN_DOCUMENT', bytes, format: 'docx', name });
                if (evt.type === 'ERROR') throw new Error(`open ${name}: ${evt.message}`);
            };
            const save = async (): Promise<Uint8Array> => {
                const evt = await dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
                if (evt.type !== 'DOCUMENT_SAVED') throw new Error(`save: ${evt.type}`);
                return evt.bytes;
            };

            await open(a64, 'a.docx');
            const logA = await awaitSnapshots(1);
            const hashA = logA.snaps.find((s) => s.packageHash)!.packageHash!;
            await open(b64, 'b.docx');
            await awaitSnapshots(1, hashA);
            await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'B' });
            const logB = await awaitSnapshots(2, hashA);
            const hashB = logB.snaps.find((s) => s.packageHash && s.packageHash !== hashA)!
                .packageHash!;
            const preSave = await save();

            /* The failed package write: the store never got hB. */
            await withDb(
                (db) =>
                    new Promise<void>((resolve, reject) => {
                        const tx = db.transaction('packages', 'readwrite');
                        tx.objectStore('packages').delete(hashB);
                        tx.oncomplete = () => resolve();
                        tx.onerror = () => reject(tx.error);
                    }),
            );
            const before = await readLog();

            await client.armTrap(1);
            await dispatch({ type: 'PING' }).catch(() => undefined);
            for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
            if (w.__recovered !== true) return { failed: 'recovery did not complete' };
            const postSave = await save();
            const name = new TextEncoder().encode('word/fonts/font1.odttf');
            const hasEntry = (b: Uint8Array) => {
                outer: for (let i = 0; i + name.length <= b.length; i++) {
                    for (let j = 0; j < name.length; j++) {
                        if (b[i + j] !== name[j]) continue outer;
                    }
                    return true;
                }
                return false;
            };
            return {
                hashA,
                hashB,
                before,
                info: client.lastRecovery,
                preHash: await sha256(preSave),
                postHash: await sha256(postSave),
                postHasSibling: hasEntry(postSave),
            };
        },
        [Buffer.from(docA).toString('base64'), Buffer.from(docB).toString('base64')] as [
            string,
            string,
        ],
    );

    expect((result as any).failed, 'in-page failure').toBeUndefined();
    const r = result as any;
    console.log(
        `[recovery #268] snaps=${r.before.snaps
            .map((s: any) => `${s.seq}:${(s.packageHash ?? '-').slice(0, 14)}`)
            .join(',')} packages=${r.before.packages.length} ` +
            `packageFallbacks=${r.info.packageFallbacks} packageLost=${r.info.packageLost}`,
    );
    expect(r.hashA).not.toBe(r.hashB);
    expect(r.hashA.startsWith('sha256-'), 'issue #269 key').toBe(true);
    /* Set-up: A's package is stored, B's is not, and snapshots name both. */
    expect(r.before.packages).toContain(r.hashA);
    expect(r.before.packages).not.toContain(r.hashB);
    expect(r.before.snaps.some((s: any) => s.packageHash === r.hashB)).toBe(true);

    expect(r.info.restored).toBe(true);
    expect(r.info.packageFallbacks, 'newer package-less snapshot passed over').toBeGreaterThanOrEqual(1);
    expect(r.info.packageLost, 'no silent sibling loss').toBe(false);
    expect(r.info.snapshotFallbacks).toBe(0);
    expect(r.postHasSibling, 'the recovered save keeps the sibling part').toBe(true);
    expect(r.postHash, 'recovered session saves the identical file').toBe(r.preHash);
});

/* Issue #314 — the worker used to mark a detached package as stored when
   its `packages` write was ISSUED. A snapshot taken while that write was
   still in flight then named the hash without carrying the bytes; when
   the write failed, that snapshot row landed pointing at nothing. Now a
   hash counts as stored only once a transaction holding it committed,
   and a snapshot taken during an in-flight write carries the bytes
   itself (written only if still absent).
   Reproduced with a mocked IndexedDB failure inside the engine worker:
   the FIRST `packages` put keeps its transaction open until the idle
   snapshot after one more edit has been taken and its own write waits
   behind that one, then aborts it: exactly the race. */
test('a failed package write never leaves a snapshot naming a missing package (#314)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const docx = appendStoredEntry(
        readFileSync(PACKAGE_FIXTURE),
        'word/fonts/font1.odttf',
        pseudoRandomBytes(64 * 1024),
    );
    await boot(page);
    await hurryWorker(page);
    /* A file says when it was saved (issue #127): both saves are of one time. */
    await page.clock.setFixedTime(new Date(2026, 11, 24, 21, 30));

    /* The mock: count `packages` puts; the first one's transaction is
       held open (chained no-op requests) until the next snapshot write has
       begun, then aborted. */
    const worker = await engineWorker(page);
    await worker.evaluate(() => {
        const g = globalThis as any;
        g.__pkgPuts = 0;
        g.__pkgFailing = false;
        g.__pkgFailed = false;
        g.__snapshotWrites = 0;
        const begin = IDBDatabase.prototype.transaction;
        IDBDatabase.prototype.transaction = function (stores: string[], ...options) {
            if (stores.includes('snapshots')) g.__snapshotWrites++;
            return begin.call(this, stores, ...options);
        };
        const realPut = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function (
            this: IDBObjectStore,
            value: unknown,
            key?: IDBValidKey,
        ): IDBRequest<IDBValidKey> {
            const req = realPut.call(this, value, key);
            /* Not the font, which goes ahead of the snapshot (issue #1150). */
            const inSnapshot = this.transaction.objectStoreNames.contains('snapshots');
            if (this.name === 'packages' && inSnapshot && ++g.__pkgPuts === 1) {
                g.__pkgFailing = true;
                const store = this;
                const tx = this.transaction;
                const own = g.__snapshotWrites;
                const spin = (): void => {
                    if (g.__snapshotWrites > own) {
                        tx.abort();
                        g.__pkgFailed = true;
                        return;
                    }
                    store.count().onsuccess = spin;
                };
                spin();
            }
            return req;
        };
    });
    const workerFlag = (name: string): Promise<unknown> =>
        worker.evaluate((n: string) => (globalThis as any)[n], name);

    /* 1. Open the document: its first snapshot ships the package — and
          that write is the one the mock fails, late. */
    await page.evaluate(async (b64: string) => {
        const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
        const evt = await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes,
            format: 'docx',
            name: 'race-314.docx',
        });
        if (evt.type === 'ERROR') throw new Error(`open: ${evt.message}`);
    }, Buffer.from(docx).toString('base64'));
    await expect.poll(() => workerFlag('__pkgFailing'), { timeout: 15_000 }).toBe(true);

    /* 2. One more edit while that write is in flight: only its idle snapshot
          lets the write fail. */
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'R' }),
    );
    await expect.poll(() => workerFlag('__pkgFailed'), { timeout: 15_000 }).toBe(true);

    /* 3. The event log once that second snapshot landed. */
    const log = await page.evaluate(async () => {
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        type Log = { snaps: { seq: number; packageHash?: string }[]; packages: string[] };
        const read = () =>
            new Promise<Log>((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction(['snapshots', 'packages'], 'readonly');
                    const snaps = tx.objectStore('snapshots').getAll();
                    const packages = tx.objectStore('packages').getAllKeys();
                    tx.oncomplete = () => {
                        db.close();
                        resolve({
                            snaps: snaps.result.map((r: any) => ({
                                seq: r.seq,
                                packageHash: r.packageHash,
                            })),
                            packages: packages.result as string[],
                        });
                    };
                    tx.onerror = () => reject(tx.error);
                };
                open.onerror = () => reject(open.error);
            });
        for (let i = 0; i < 200; i++) {
            const l = await read();
            if (l.snaps.some((s) => s.packageHash !== undefined)) return l;
            await sleep(50);
        }
        throw new Error('no package-bearing snapshot landed');
    });
    const puts = await workerFlag('__pkgPuts');
    console.log(
        `[recovery #314] snaps=${log.snaps
            .map((s) => `${s.seq}:${(s.packageHash ?? '-').slice(0, 14)}`)
            .join(',')} packages=${log.packages.length} packagePuts=${String(puts)}`,
    );
    /* No snapshot row names a package the store does not hold… */
    const named = log.snaps.filter((s) => s.packageHash !== undefined);
    expect(named.length).toBeGreaterThanOrEqual(1);
    for (const s of named) {
        expect(log.packages, `snapshot @${s.seq} names a stored package`).toContain(s.packageHash);
    }
    /* …because the snapshot after the failed write shipped the bytes again. */
    expect(puts, 'the package was written again after the failed write').toBeGreaterThanOrEqual(2);

    /* 4. A trap now: recovery restores that snapshot WITH its package. */
    const r = await page.evaluate(async () => {
        const w = window as any;
        const dispatch = w.__dispatch as (cmd: unknown) => Promise<any>;
        const sleep = (ms: number) => new Promise((res) => setTimeout(res, ms));
        const sha256 = async (bytes: Uint8Array): Promise<string> => {
            const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
            return Array.from(new Uint8Array(digest))
                .map((b) => b.toString(16).padStart(2, '0'))
                .join('');
        };
        const save = async (): Promise<Uint8Array> => {
            const evt = await dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
            if (evt.type !== 'DOCUMENT_SAVED') throw new Error(`save: ${evt.type}`);
            return evt.bytes;
        };
        const preHash = await sha256(await save());
        await w.__engineClient.armTrap(1);
        await dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
        if (w.__recovered !== true) return { failed: 'recovery did not complete' };
        return {
            info: w.__engineClient.lastRecovery,
            preHash,
            postHash: await sha256(await save()),
        };
    });
    expect((r as any).failed, 'in-page failure').toBeUndefined();
    const info = (r as any).info;
    expect(info.restored).toBe(true);
    expect(info.packageLost, 'package_lost is unreachable for this document').toBe(false);
    expect(info.packageFallbacks).toBe(0);
    expect((r as any).postHash, 'recovered session saves the identical file').toBe(
        (r as any).preHash,
    );
});

/* Issue #330 — the crash overlay's buttons must never lose the document.
   `TrapOverlay` used to fall back to `window.location.reload()` for both
   "Reload engine" and "Reload page"; a reload is a new session whose boot
   clears the event log, so everything typed since the last manual save was
   gone. The overlay is only visible between the TRAP and the RECOVERED
   events, and only when that takes long, so the spec holds the in-place recovery
   open with a gate on `client.recover` (the shell's `EditorCanvas` calls it
   through the same instance), puts the page's clock forward, then clicks each
   button. */
async function typeThenTrapWithOverlay(page: Page, typed: string): Promise<void> {
    await page.clock.install();
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.evaluate(async (text: string) => {
        const w = window as any;
        w.__survivedMarker = 'same-page';
        for (const ch of text) {
            await w.__dispatch({ type: 'INSERT_TEXT', at: undefined, text: ch });
        }
        const client = w.__engineClient;
        let release!: () => void;
        const gate = new Promise<void>((r) => (release = r));
        w.__releaseRecover = release;
        const orig = client.recover.bind(client);
        client.recover = async (canvas: OffscreenCanvas) => {
            await gate;
            return orig(canvas);
        };
        await client.armTrap(1);
        await w.__dispatch({ type: 'PING' }).catch(() => undefined);
    }, typed);
    await expect(page.locator('.boot-overlay')).toContainText('You can go on typing');
    await expect(page.locator('.nge-trap')).toHaveCount(0);
    await page.clock.fastForward(10_000);
    await expect(page.locator('.nge-trap')).toBeVisible({ timeout: 15_000 });
}

async function docText(page: Page): Promise<string> {
    return page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'SELECT_ALL' });
        const p = await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return p.type === 'CLIPBOARD_PAYLOAD' ? (p.plain as string) : `<${p.type}>`;
    });
}

test('#330 crash overlay "Reload engine" recovers in place and keeps the document', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await typeThenTrapWithOverlay(page, 'KEEPME');
    await page.getByRole('button', { name: 'Reload engine' }).click();
    await page.evaluate(() => (window as any).__releaseRecover());
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 15_000,
    });
    await expect(page.locator('.nge-trap')).toHaveCount(0);
    /* Same page, not a reload. */
    expect(await page.evaluate(() => (window as any).__survivedMarker)).toBe('same-page');
    expect(await docText(page)).toBe(`KEEPME${SEED}`);
});

/* Issue #683 - the overlay is `role="alertdialog" aria-modal="true"`, so it
   must behave like the modal it announces: take focus (on the safest action,
   "Reload engine"), keep Tab inside the card, never bind Escape, and give
   focus back to the editor once recovery closes it. Before, focus stayed in
   the editor's hidden textarea behind it and Tab walked the whole toolbar.
   Everything is a real key press; the setup is `typeThenTrapWithOverlay`. */
test('#683 crash overlay takes focus on "Reload engine", traps Tab, ignores Escape, hands focus back', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await typeThenTrapWithOverlay(page, 'FOCUSME');
    const overlay = page.locator('.nge-trap');
    const reload = page.getByRole('button', { name: 'Reload engine' });
    const insideOverlay = () =>
        page.evaluate(() => !!document.activeElement?.closest('.nge-trap'));

    /* Focus moved into the card the moment it mounted, onto the safe action. */
    await expect(reload).toBeFocused();
    await expect(overlay).toHaveAttribute('aria-modal', 'true');
    await expect(overlay).toHaveAttribute('aria-describedby', 'nge-trap-lede');
    await expect(page.locator('#nge-trap-lede')).toContainText('IndexedDB event log');

    /* Tab wraps from the last control to the first and never leaves the card. */
    const region = page.getByRole('region', { name: 'Stack trace' });
    await page.keyboard.press('Tab');
    await expect(region).toBeFocused();
    expect(await insideOverlay()).toBe(true);
    /* Shift+Tab wraps back to the last control. */
    await page.keyboard.press('Shift+Tab');
    await expect(reload).toBeFocused();
    for (let i = 0; i < 12; i++) {
        await page.keyboard.press('Tab');
        expect(await insideOverlay(), `Tab #${i + 1} left the overlay`).toBe(true);
    }
    for (let i = 0; i < 12; i++) {
        await page.keyboard.press('Shift+Tab');
        expect(await insideOverlay(), `Shift+Tab #${i + 1} left the overlay`).toBe(true);
    }

    /* A focus that strayed outside (a click on the page behind) is pulled back
       in by the next Tab. */
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    expect(await insideOverlay()).toBe(false);
    await page.keyboard.press('Tab');
    expect(await insideOverlay()).toBe(true);

    /* Escape binds nothing: the overlay stays and no recovery starts. */
    await page.keyboard.press('Escape');
    await expect(overlay).toBeVisible();
    expect(await page.evaluate(() => (window as any).__recovered)).not.toBe(true);

    /* Arming "Discard document" from the keyboard puts focus back on the
       safe action, so a held-down Enter cannot run through the two-step
       confirmation. */
    await reload.focus();
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Shift+Tab');
    const discard = page.getByRole('button', { name: 'Discard document' });
    await expect(discard).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('button', { name: /Confirm: discard/ })).toBeVisible();
    await expect(reload).toBeFocused();
    expect(await page.evaluate(() => (window as any).__survivedMarker)).toBe('same-page');

    /* Enter on "Reload engine" recovers in place; focus returns to the editor. */
    await page.keyboard.press('Enter');
    await page.evaluate(() => (window as any).__releaseRecover());
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 15_000,
    });
    await expect(overlay).toHaveCount(0);
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    expect(await docText(page)).toBe(`FOCUSME${SEED}`);
});

test('#330 crash overlay "Reload page" carries the document across the reload', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await typeThenTrapWithOverlay(page, 'CARRY');
    await Promise.all([
        page.waitForEvent('load'),
        page.getByRole('button', { name: /Reload page/ }).click(),
    ]);
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    expect(await page.evaluate(() => (window as any).__survivedMarker)).toBeUndefined();
    expect(await docText(page)).toBe(`CARRY${SEED}`);
    /* The carry-over is honoured once: a second plain reload is a new session. */
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    expect(await docText(page)).toBe(SEED);
});

test('#330 a healthy session restarts its engine in place without losing text', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.evaluate(async () => {
        const w = window as any;
        w.__survivedMarker = 'same-page';
        for (const ch of 'LIVE') await w.__dispatch({ type: 'INSERT_TEXT', at: undefined, text: ch });
        w.__recovered = false;
        await w.__engineClient.restartInPlace();
    });
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 15_000,
    });
    expect(await page.evaluate(() => (window as any).__survivedMarker)).toBe('same-page');
    expect(await docText(page)).toBe(`LIVE${SEED}`);
});

test('#330 "Discard document" needs a confirmation and is the only action that drops the log', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await typeThenTrapWithOverlay(page, 'GONE');
    await page.getByRole('button', { name: 'Discard document' }).click();
    /* Still on the same page: the first click only arms the confirmation. */
    expect(await page.evaluate(() => (window as any).__survivedMarker)).toBe('same-page');
    await Promise.all([
        page.waitForEvent('load'),
        page.getByRole('button', { name: /Confirm: discard/ }).click(),
    ]);
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    expect(await docText(page)).toBe(SEED);
});

/* Issue #503 (item 1) - a recovery is a door for hostile VALUES too.
 *
 * The command guards (#501 / #503) refuse a font size or a point field
 * outside Word's limits and the `.docx` reader clamps it, but a persisted
 * snapshot is neither: `Engine::restore` used to install its bytes
 * verbatim, so a `1e33` pt run or a `1e9` pt margin reached layout. Now the
 * restore clamps them (`DocumentTree::repair_bounds`), the RECOVER reply's
 * `bounds_repaired` counts them, and `RecoveryBanner` says so.
 *
 * HOW THE SPEC PRODUCES A HOSTILE SNAPSHOT. No command can put such a value
 * into the model (that is the point of the guards), so the spec edits the
 * PERSISTED row: two recognisable `f32`s are written through real commands
 * (a font size of 11.5 pt, a left margin of 123.5 pt), the worker's idle
 * snapshot lands in IndexedDB, and the spec rewrites those four-byte
 * MessagePack floats (`0xca` + big-endian bits) in the newest snapshot row
 * to `1e33` / `1e9` before a REAL trap sends the worker through the normal
 * recovery path (`EngineClient.recover` -> `pickRecoveryBase` -> `RECOVER`). */
test('a hostile snapshot is clamped on recovery and the banner says so (#503)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    /* The idle snapshots come at once. */
    await hurryWorker(page);

    const result = await page.evaluate(async () => {
        const w = window as any;
        const dispatch = w.__dispatch as (cmd: unknown) => Promise<any>;
        const client = w.__engineClient;
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        const f32 = (v: number): number[] => {
            const b = new DataView(new ArrayBuffer(4));
            b.setFloat32(0, v);
            return [0xca, b.getUint8(0), b.getUint8(1), b.getUint8(2), b.getUint8(3)];
        };
        const find = (hay: Uint8Array, needle: number[]): number[] => {
            const at: number[] = [];
            outer: for (let i = 0; i + needle.length <= hay.length; i++) {
                for (let j = 0; j < needle.length; j++) if (hay[i + j] !== needle[j]) continue outer;
                at.push(i);
            }
            return at;
        };
        const withDb = <T,>(fn: (db: IDBDatabase) => Promise<T>): Promise<T> =>
            new Promise((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    fn(db).then(
                        (v) => {
                            db.close();
                            resolve(v);
                        },
                        (e) => {
                            db.close();
                            reject(e);
                        },
                    );
                };
                open.onerror = () => reject(open.error);
            });
        const newestSnapshot = () =>
            withDb(
                (db) =>
                    new Promise<any>((resolve, reject) => {
                        const tx = db.transaction('snapshots', 'readonly');
                        const all = tx.objectStore('snapshots').getAll();
                        tx.oncomplete = () => {
                            const rows = (all.result as any[]).sort((a, b) => b.seq - a.seq);
                            resolve(rows[0]);
                        };
                        tx.onerror = () => reject(tx.error);
                    }),
            );

        const FONT = f32(11.5);
        const MARGIN = f32(123.5);
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'QQQQ' });
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'APPLY_FORMATTING', range: undefined, attrs: { font_size: 11.5 } });
        const top = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        const margins = await dispatch({
            type: 'SET_PAGE_MARGINS',
            at: top,
            top_pt: 72,
            right_pt: 72,
            bottom_pt: 72,
            left_pt: 123.5,
        });
        if (margins.type === 'ERROR') return { failed: `margins: ${margins.message}` };

        /* Wait for the idle snapshot that holds both markers. */
        let row: any;
        for (let i = 0; i < 200; i++) {
            row = await newestSnapshot();
            if (row && find(row.bytes, FONT).length > 0 && find(row.bytes, MARGIN).length > 0) break;
            row = undefined;
            await sleep(50);
        }
        if (!row) return { failed: 'no snapshot holding the markers' };

        /* Hostile-ify the persisted row: every occurrence, undo window included. */
        const bytes = new Uint8Array(row.bytes);
        const patch = (needle: number[], to: number[]) => {
            for (const at of find(bytes, needle)) bytes.set(to, at);
        };
        patch(FONT, f32(1e33));
        patch(MARGIN, f32(1e9));
        const hostile = {
            font: find(bytes, f32(1e33)).length,
            margin: find(bytes, f32(1e9)).length,
        };
        await withDb(
            (db) =>
                new Promise<void>((resolve, reject) => {
                    const tx = db.transaction('snapshots', 'readwrite');
                    tx.objectStore('snapshots').put({ ...row, bytes });
                    tx.oncomplete = () => resolve();
                    tx.onerror = () => reject(tx.error);
                }),
        );

        await client.armTrap(1);
        await dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
        if (w.__recovered !== true) return { failed: 'recovery did not complete' };

        /* The recovered engine's own snapshot no longer carries either value. */
        const snap = await dispatch({ type: 'SNAPSHOT', seq: undefined });
        const after = new Uint8Array(snap.bytes);
        return {
            hostile,
            info: client.lastRecovery,
            leftover: find(after, f32(1e33)).length + find(after, f32(1e9)).length,
            clamped: find(after, f32(1638)).length > 0,
        };
    });

    expect((result as any).failed, 'in-page failure').toBeUndefined();
    const r = result as any;
    console.log(
        `[recovery #503] hostile=${JSON.stringify(r.hostile)} boundsRepaired=${r.info.boundsRepaired} ` +
            `refused=${r.info.refusedCommands} leftover=${r.leftover}`,
    );
    expect(r.hostile.font, 'set-up: the font size marker was rewritten').toBeGreaterThan(0);
    expect(r.hostile.margin, 'set-up: the margin marker was rewritten').toBeGreaterThan(0);
    expect(r.info.restored).toBe(true);
    expect(r.info.boundsRepaired, 'the run size and the margin').toBeGreaterThanOrEqual(2);
    expect(r.info.refusedCommands).toBe(0);
    expect(r.leftover, 'no hostile value survives the restore').toBe(0);
    expect(r.clamped, "the run size was clamped to Word's 1638 pt").toBe(true);

    const banner = page.locator('.nge-recovery-banner[data-kinds~="bounds-repaired"]');
    await expect(banner).toBeVisible();
    await expect(banner).toContainText(/\d+ values? outside Word.s limits (was|were) clamped/);
});

/* Issue #503 (item 1, replay) - a LOGGED command the argument guards refuse
 * is skipped by the recovery replay and counted, not applied raw and not fatal.
 * The worker logs a command whatever it answered, so a hostile `__dispatch` of
 * a raw command (refused live with `OUT_OF_RANGE`) is still in the log: the
 * trap right after it replays it from the log base. */
test('a refused logged command is skipped by the replay, counted, and the banner says so (#503)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    const result = await page.evaluate(async () => {
        const w = window as any;
        const dispatch = w.__dispatch as (cmd: unknown) => Promise<any>;
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'KEEP' });
        const live = await dispatch({
            type: 'APPLY_FORMATTING',
            range: undefined,
            attrs: { font_size: 1e33 },
        });
        await w.__engineClient.armTrap(1);
        await dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
        return {
            live: { type: live.type, kind: live.kind },
            recovered: w.__recovered === true,
            info: w.__engineClient.lastRecovery,
        };
    });
    expect(result.live, 'refused on the live path too').toMatchObject({
        type: 'ERROR',
        kind: 'OutOfRange',
    });
    expect(result.recovered).toBe(true);
    expect(result.info.refusedCommands).toBe(1);
    expect(result.info.boundsRepaired).toBe(0);
    expect(await docText(page)).toContain('KEEP');
    const banner = page.locator('.nge-recovery-banner[data-kinds~="commands-refused"]');
    await expect(banner).toBeVisible();
    await expect(banner).toContainText('1 logged edit outside Word’s limits was skipped');
});

/* Issue #708 — crash recovery replays the event log with NO layout (no
 * layout config, no font loaded yet). A click, a double-click and the arrow
 * keys resolve against the LAID-OUT page, so the journal records what they
 * resolved to (`RESTORE_SELECTION`, `bridge::JournalForm::Resolved`), never
 * the pixel point or the key: the text typed after them replays where it
 * landed live. Real input throughout — mouse clicks on the page canvas
 * (`pointer.ts` -> `PLACE_CARET_AT_POINT` / `SELECT_UNITS_IN_PAGE`), keys and
 * typing through the hidden textarea; `__dispatch` only opens the fixture
 * and measures caret rectangles (setup) and reads the text back. The trap is
 * a REAL wasm trap (`armTrap`) armed right behind the edits, so no snapshot
 * covers them: the journal rows of the gestures are replayed (checked in the
 * log). Before the fix the replayed click answered `NotReady`, the caret
 * stayed at the document start, and `X` / `Z` / `!` were re-typed there. */
test('a click, a double-click, arrow keys and typing survive a real trap exactly (#708)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await page.setViewportSize({ width: 1280, height: 900 });
    await boot(page);
    await page.locator('.editor-page[data-page-index="0"] canvas').first().scrollIntoViewIfNeeded();
    type Rect = { x: number; y: number; w: number; h: number };
    /* Setup: open the fixture, measure two caret rectangles (page-0 local
       device px), park the caret at the document start. */
    const setup = await page.evaluate(async () => {
        const d = (window as any).__dispatch as (cmd: unknown) => Promise<any>;
        const opened = await d({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode('AAAA BBBB\nCCCC DDDD\nEEEE'),
            format: 'plain_text',
            name: 'replay-708.txt',
        });
        const top = (idx: number) => ({ steps: [{ kind: 'BLOCK', idx }] });
        const rectAt = async (block: number, offset: number): Promise<Rect> => {
            const at = { path: top(block), offset };
            const evt = await d({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
            return evt.caret as Rect;
        };
        const beforeB = await rectAt(0, 5);
        const inC = await rectAt(1, 2);
        const home = { path: top(0), offset: 0 };
        await d({ type: 'SET_SELECTION', range: { start: home, end: home }, caret: home });
        return { opened: opened.type as string, beforeB, inC };
    });
    expect(setup.opened).toBe('DOCUMENT_LOADED');

    /* The document's snapshot first, so the gestures below are replayed from
       the journal. */
    await snapshotted(page);

    const box = await page.locator('.editor-page[data-page-index="0"] canvas').first().boundingBox();
    if (!box) throw new Error('page 0 canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const toPage = (r: Rect) => ({ x: box.x + r.x / dpr, y: box.y + (r.y + r.h / 2) / dpr });

    /* The edits under test — real input, back to back. */
    const b = toPage(setup.beforeB);
    await page.mouse.click(b.x, b.y);
    await page.keyboard.type('X');
    const c = toPage(setup.inC);
    await page.mouse.dblclick(c.x, c.y);
    await page.keyboard.type('Z');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    await settle(page);

    const result = await page.evaluate(async () => {
        const w = window as any;
        const d = w.__dispatch as (cmd: unknown) => Promise<any>;
        const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
        const text = async (): Promise<string> => {
            await d({ type: 'SELECT_ALL' });
            const p = await d({ type: 'GET_SELECTION_AS_CLIPBOARD' });
            return p.type === 'CLIPBOARD_PAYLOAD' ? (p.plain as string) : `<${p.type}>`;
        };
        /* The journal as the worker wrote it (rows land off the critical
           path: wait for the last edit's row). */
        const readLog = (): Promise<{ rows: { seq: number; type: string; text?: string }[]; snaps: number[] }> =>
            new Promise((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction(['commands', 'snapshots'], 'readonly');
                    const cmds = tx.objectStore('commands').getAll();
                    const snaps = tx.objectStore('snapshots').getAllKeys();
                    tx.oncomplete = () => {
                        db.close();
                        resolve({
                            rows: (cmds.result as any[]).map((r) => ({
                                seq: r.seq,
                                type: r.cmd.type,
                                text: r.cmd.text,
                            })),
                            snaps: snaps.result as number[],
                        });
                    };
                    tx.onerror = () => reject(tx.error);
                };
                open.onerror = () => reject(open.error);
            });
        let log = await readLog();
        for (let i = 0; i < 100 && !log.rows.some((r) => r.text === '!'); i++) {
            await sleep(20);
            log = await readLog();
        }
        /* The live document (the read-back's SELECT_ALL is logged and
           replays as sent; the caret is not compared). */
        const live = await text();
        const lastSnapshot = log.snaps.reduce((m, s) => Math.max(m, s), 0);
        const clickRow = log.rows.find((r) => r.seq > lastSnapshot && r.type === 'RESTORE_SELECTION');
        const replayed = log.rows.filter((r) => r.seq > lastSnapshot).map((r) => r.type);
        const raw = log.rows
            .filter((r) => r.seq > lastSnapshot)
            .filter((r) =>
                [
                    'PLACE_CARET_AT_POINT',
                    'EXTEND_SELECTION_TO_POINT',
                    'SELECT_WORD_AT',
                    'SELECT_UNITS_IN_PAGE',
                    'MOVE_CARET',
                ].includes(r.type),
            )
            .map((r) => r.type);

        await w.__engineClient.armTrap(1);
        await d({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && w.__recovered !== true; i++) await sleep(50);
        if (w.__recovered !== true) return { failed: 'recovery did not complete' };
        return {
            live,
            replayed,
            raw,
            clickReplayed: clickRow !== undefined,
            info: w.__engineClient.lastRecovery,
            recovered: await text(),
        };
    });
    expect((result as any).failed, 'in-page failure').toBeUndefined();
    const r = result as any;
    console.log(`[#708] replayed tail: ${r.replayed.join(' ')}`);
    /* The live session did what the gestures say. */
    expect(r.live).toContain('AAAA XBBBB');
    expect(r.live).not.toContain('CCCC');
    expect(r.live).toContain('EEEE!');
    /* The gestures are in the replayed tail, journalled resolved. */
    expect(r.clickReplayed, 'the click row is after the last snapshot').toBe(true);
    expect(r.raw, 'no gesture is journalled as a pixel point / key').toEqual([]);
    expect(r.info.restored).toBe(true);
    expect(r.info.layoutDependentCommands).toBe(0);
    expect(r.info.refusedCommands).toBe(0);
    /* Every journalled gesture and edit took effect on replay (the read-back
       and the trap's PING come on top). */
    expect(r.info.appliedCommands).toBeGreaterThanOrEqual(r.replayed.length);
    /* The recovered document is the live one, and the banner stays silent. */
    expect(r.recovered).toBe(r.live);
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
});
