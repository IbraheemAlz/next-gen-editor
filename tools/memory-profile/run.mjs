#!/usr/bin/env node
/**
 * Memory snapshot harness — Phase 5 D5.2 (reworked for issue #33).
 *
 * Loads perf documents into the engine and records the engine's WASM
 * heap and the page's JS heap after a forced GC, against the §5 budgets.
 *
 * Usage:
 *   node run.mjs                 — profile every tests/perf/*.docx (report only)
 *   node run.mjs 50p             — profile just one document (any of: 50p 100p 250p 500p photos)
 *   node run.mjs 50p 250p        — profile a subset
 *   node run.mjs --budgets       — all docs, budget breach exits non-zero (CI contract)
 *   node run.mjs --lazy 50p      — measure the LAZY cold-open footprint instead
 *
 * WHAT IS MEASURED (issue #33): documents load through the interactive
 * OPEN_DOCUMENT path (viewport-culled lazy pagination — the code path
 * the product actually ships), then a deliberate EXPAND_LAYOUT forces
 * the full document layout so the recorded heap keeps the §5 budget
 * semantics ("whole document resident"). `--lazy` skips the expand and
 * measures the true cold-open footprint; the output labels which mode
 * produced each number.
 *
 * Issue #1179 — `photos` is a report of fifty photos from a telephone, made here
 * (`photos.mjs`). Its third number is what the decoder of the browser held at
 * most, from the opening to the last page: no heap shows it. Only a run that
 * names it measures it, because it is over its budget: while a file is opened
 * the engine's heap grows by four times its size (480 MiB for these 103 MiB, a
 * development build, 2026-12-24; #410). Then it belongs to every run.
 *
 * Issue #470 — needs the Vite dev server (the `window.__dispatch` hooks) and
 * finds it the way `ts/playwright.config.ts` does (`tools/lib/port.mjs`): the
 * `URL` env var, else `PW_PORT`, else a port hashed from this checkout's
 * path. When nothing answers there the harness boots `vite` itself and
 * stops it on exit; the measured URL is in the report header. Uses
 * Playwright with the system Chrome (channel:'chrome'), launched with
 * --enable-precise-memory-info and --js-flags=--expose-gc.
 *
 * Ctrl+C / SIGTERM closes the active browser before exiting — an
 * interrupted run must not leave node + Chrome orphans squatting on the
 * machine (the 2026-07 audit lost 2.5 h of RAM to exactly that).
 */
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { ensureDevServerOrExit } from '../lib/dev-server.mjs';
import { PHOTOS, photoReport, watchBitmaps } from './photos.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const PERF_DIR = join(HERE, '..', '..', 'tests', 'perf');
/* Resolved (and, if need be, booted) once the arguments check out. */
let ORIGIN = '';

const MIB = 1024 * 1024;

/* Per-document-size budgets — Phase 5 §5. */
const BUDGETS = {
    '50p': { engine: 128 * MIB, jsHeap: 64 * MIB },
    '100p': { engine: 192 * MIB, jsHeap: 96 * MIB },
    '250p': { engine: 384 * MIB, jsHeap: 128 * MIB },
    '500p': { engine: 640 * MIB, jsHeap: 192 * MIB },
    photos: { engine: 256 * MIB, jsHeap: 64 * MIB, bitmaps: 256 * MIB },
};

/* Issue #476 - regression pins, measured. The §5 budgets above are the
   product contract (the plan's table); they were never derived from a
   measurement, and on the fixtures' real size they sit 5-10x above what the
   engine uses, so a doubling of the footprint passed silently. A pin is
   "what the engine measured on a quiet machine, RELEASE wasm, the fixtures at
   their nominal page counts (three identical runs of --budgets, 2026-10-16)
   x 1.5, rounded up" - engine to 8 MiB, JS heap to 4 MiB. The engine heap is
   deterministic (all three runs read 74.0 / 80.7 / 103.1 / 138.9 MiB); the JS
   heap moves by ~0.3 MiB between runs. A run fails past EITHER the pin or
   the budget (the pin is always the lower one today; if a re-pin ever
   exceeds the budget the budget still holds).
   measured engine / jsHeap MiB : 50p 74.0 / 9.8 · 100p 80.7 / 11.2 ·
                                  250p 103.1 / 15.1 · 500p 138.9 / 21.7
   Re-pin after an INTENDED footprint change: run `node run.mjs` three times
   on a quiet machine and apply the rule above; never to silence a breach. */
const PINS = {
    '50p': { engine: 112 * MIB, jsHeap: 16 * MIB },
    '100p': { engine: 128 * MIB, jsHeap: 20 * MIB },
    '250p': { engine: 160 * MIB, jsHeap: 24 * MIB },
    '500p': { engine: 216 * MIB, jsHeap: 36 * MIB },
    photos: { engine: 256 * MIB, jsHeap: 20 * MIB, bitmaps: 72 * MIB },
};

/* Issue #476 - `Np.docx` must lay out to N pages (the budgets are per
   page). The fixtures are a calibration against the line pitch and the font
   stack (`tools/perf-fixtures` PARAS_PER_PAGE): after #329 / #475 the "50p"
   file laid out to 167 pages and every number here silently described a
   document 3.3x larger. A page count further than this fraction from
   nominal fails `--budgets`. */
const NOMINAL_PAGE_TOLERANCE = 0.1;
const nominalPages = (label) => (label === 'photos' ? PHOTOS : parseInt(label, 10));

/* Issue #33 — the old hardcoded 1_800_000 ms stats race stalled an
   interrupted run for 30 minutes with zero output. */
const STATS_TIMEOUT_MS = 120_000;
const HEARTBEAT_MS = 10_000;

const argv = process.argv.slice(2);
const enforce = argv.includes('--budgets');
const lazyMode = argv.includes('--lazy');
const requested = argv.filter((a) => !a.startsWith('--'));
for (const label of requested) {
    if (!(label in BUDGETS)) {
        console.error(
            `[memory-profile] unknown doc label '${label}' (expected: ${Object.keys(BUDGETS).join(' | ')})`,
        );
        process.exit(2);
    }
}
const labels = requested.length
    ? requested
    : Object.keys(BUDGETS).filter((label) => label !== 'photos');

const fmtMiB = (b) => `${(b / MIB).toFixed(1)} MiB`;

/* Issue #33 — SIGINT/SIGTERM must tear the browser down. */
let activeBrowser = null;
let devServer = null;
let shuttingDown = false;
async function shutdown(signal, code) {
    if (shuttingDown) return;
    shuttingDown = true;
    console.error(`[memory-profile] ${signal} — closing browser and exiting`);
    try {
        await activeBrowser?.close();
    } catch {
        /* already gone */
    }
    await devServer?.stop();
    process.exit(code);
}
process.on('SIGINT', () => void shutdown('SIGINT', 130));
process.on('SIGTERM', () => void shutdown('SIGTERM', 143));

/** Race `promise` against a timeout, with a progress heartbeat. Both
 *  timers are cleared when the race settles so a finished run exits
 *  promptly instead of idling on live timers. */
async function withHeartbeat(promise, timeoutMs, onTick, timeoutValue) {
    let timeoutHandle;
    let heartbeatHandle;
    const started = Date.now();
    try {
        return await Promise.race([
            promise,
            new Promise((resolve) => {
                heartbeatHandle = setInterval(() => onTick(Date.now() - started), HEARTBEAT_MS);
                timeoutHandle = setTimeout(() => resolve(timeoutValue), timeoutMs);
            }),
        ]);
    } finally {
        clearTimeout(timeoutHandle);
        clearInterval(heartbeatHandle);
    }
}

/** `bytes` at an address of their own. A page is closed when Playwright hands it
 *  a file of 100 MB (`route.fulfill`, an argument of `evaluate`). */
async function serve(bytes) {
    const server = createServer((_, answer) => {
        answer.setHeader('Access-Control-Allow-Origin', '*');
        answer.end(bytes);
    });
    await new Promise((listening) => server.listen(0, '127.0.0.1', listening));
    server.unref();
    return { url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

/** Load one perf document and snapshot engine + JS heap after a forced GC. */
async function profile(browser, label) {
    const docxPath = join(PERF_DIR, `${label}.docx`);
    const photos = label === 'photos';
    if (!photos && !existsSync(docxPath)) {
        console.warn(`[memory-profile] ${label}: ${docxPath} missing — skipped`);
        return null;
    }

    const t0 = Date.now();
    console.log(`[memory-profile] ${label}: starting...`);
    const ctx = await browser.newContext();
    try {
        const page = await ctx.newPage();
        page.on('pageerror', (e) =>
            console.log(`[memory-profile] ${label} pageerror: ${e.message}`),
        );
        const bitmaps = photos ? await watchBitmaps(page) : null;
        await page.goto(ORIGIN, { waitUntil: 'load', timeout: 60000 });
        await page.waitForFunction(() => window.__paintIdle === true, { timeout: 120000 });
        console.log(`[memory-profile] ${label}: page loaded ${Date.now() - t0}ms`);

        const docxBytes = photos ? photoReport() : readFileSync(docxPath);
        console.log(
            `[memory-profile] ${label}: dispatching OPEN_DOCUMENT (lazy) (${docxBytes.length}B)`,
        );
        const served = await serve(docxBytes);
        const loadStart = Date.now();
        const loaded = await withHeartbeat(
            page.evaluate(async (url) => {
                const file = await fetch(url);
                const evt = await window.__dispatch({
                    type: 'OPEN_DOCUMENT',
                    bytes: new Uint8Array(await file.arrayBuffer()),
                    format: 'docx',
                    name: undefined,
                });
                return evt.type === 'ERROR' ? evt.message : evt.type;
            }, served.url),
            300_000,
            (ms) =>
                console.log(
                    `[memory-profile] ${label}: waiting for OPEN_DOCUMENT... ${Math.round(ms / 1000)}s`,
                ),
            'TIMEOUT_300S',
        );
        served.close();
        console.log(
            `[memory-profile] ${label}: OPEN_DOCUMENT (lazy) -> ${loaded} in ${Date.now() - loadStart}ms`,
        );
        if (loaded !== 'DOCUMENT_LOADED') {
            console.error(`[memory-profile] ${label}: OPEN_DOCUMENT failed — ${loaded}`);
            return { label, ok: false };
        }

        /* Issue #33 — the §5 budgets mean "whole document resident", so
           force the full layout DELIBERATELY (and say so); `--lazy`
           keeps the product's cold-open footprint instead. One retry:
           a first expand can report a still-partial layout when the
           runway estimate undershoots the real document height. */
        let pageCount = null;
        if (!lazyMode) {
            const expandStart = Date.now();
            let full = false;
            for (let attempt = 1; attempt <= 2 && !full; attempt++) {
                const expanded = await withHeartbeat(
                    page.evaluate(async () => {
                        const evt = await window.__dispatch({
                            type: 'EXPAND_LAYOUT',
                            target_y: 1e9,
                        });
                        return evt.type === 'PAINTED'
                            ? { full: evt.is_full_layout === true, pages: evt.page_count }
                            : { full: false, pages: null };
                    }),
                    300_000,
                    (ms) =>
                        console.log(
                            `[memory-profile] ${label}: waiting for EXPAND_LAYOUT... ${Math.round(ms / 1000)}s`,
                        ),
                    { full: false, pages: null },
                );
                full = expanded.full;
                if (full) pageCount = expanded.pages;
            }
            console.log(
                `[memory-profile] ${label}: EXPAND_LAYOUT forced full layout ` +
                    `(${full ? 'complete' : 'INCOMPLETE'}) in ${Date.now() - expandStart}ms` +
                    (pageCount === null ? '' : ` -> ${pageCount} pages`),
            );
        }

        /* Every page once, as somebody reads the report. */
        if (photos) {
            await page.evaluate(async () => {
                const view = document.querySelector('.editor-viewport');
                const painted = () => window.__engineClient.picturesPainted();
                await painted();
                for (let y = 0; y < view.scrollHeight; y += view.clientHeight) {
                    view.scrollTop = y;
                    await new Promise((resolve) => setTimeout(resolve, 100));
                    await painted();
                }
            });
        }

        /* Brief settle window, then GC. */
        await page.waitForTimeout(500);
        await page.evaluate(() => window.gc?.());
        await page.waitForTimeout(100);

        console.log(`[memory-profile] ${label}: requesting stats`);
        const statsStart = Date.now();
        const stats = await withHeartbeat(
            page.evaluate(async () => {
                const evt = await window.__dispatch({ type: 'REQUEST_STATS' });
                return evt.type === 'STATS' ? evt : null;
            }),
            STATS_TIMEOUT_MS,
            (ms) =>
                console.log(
                    `[memory-profile] ${label}: waiting for REQUEST_STATS... ${Math.round(ms / 1000)}s`,
                ),
            null,
        );
        console.log(`[memory-profile] ${label}: stats returned in ${Date.now() - statsStart}ms`);
        const jsHeap = await page.evaluate(() => performance.memory?.usedJSHeapSize ?? 0);

        if (!stats) {
            console.error(
                `[memory-profile] ${label}: REQUEST_STATS did not return within ` +
                    `${STATS_TIMEOUT_MS / 1000}s — worker busy past timeout`,
            );
            return { label, ok: false };
        }
        const engine = stats.wasm_heap_bytes ?? 0;
        const budget = BUDGETS[label];
        const pin = PINS[label];
        const decoded = bitmaps ? (await bitmaps()).most : 0;
        const within = (limit) =>
            engine < limit.engine && jsHeap < limit.jsHeap && decoded <= (limit.bitmaps ?? 0);
        const withinBudget = within(budget);
        const withinPin = within(pin);
        /* Lazy mode lays out a culled band, so its page count says nothing. */
        const pagesOk =
            lazyMode ||
            (pageCount !== null &&
                Math.abs(pageCount - nominalPages(label)) <=
                    nominalPages(label) * NOMINAL_PAGE_TOLERANCE);
        const ok = withinBudget && withinPin && pagesOk;
        console.log(
            `[memory-profile] ${label}: engine ${fmtMiB(engine)} / pin ${fmtMiB(pin.engine)} ` +
                `(budget ${fmtMiB(budget.engine)}) · ` +
                `jsHeap ${fmtMiB(jsHeap)} / pin ${fmtMiB(pin.jsHeap)} (budget ${fmtMiB(budget.jsHeap)}) · ` +
                (bitmaps
                    ? `bitmaps ${fmtMiB(decoded)} / pin ${fmtMiB(pin.bitmaps)} ` +
                      `(budget ${fmtMiB(budget.bitmaps)}) · `
                    : '') +
                `tree ${fmtMiB(stats?.document_tree_bytes ?? 0)} · ` +
                (lazyMode ? '' : `${pageCount ?? 'UNKNOWN'} pages (nominal ${nominalPages(label)}) · `) +
                `${ok ? 'OK' : 'OVER BUDGET'}`,
        );
        if (!withinBudget || !withinPin) {
            console.error(
                `[memory-profile] ${label}: over its ${withinBudget ? 'regression pin' : '§5 budget'}`,
            );
        }
        if (!pagesOk) {
            console.error(
                `[memory-profile] ${label}: lays out to ${pageCount ?? 'an unknown number of'} pages, ` +
                    `not ~${nominalPages(label)} - re-calibrate tools/perf-fixtures PARAS_PER_PAGE`,
            );
        }
        return { label, ok, engine, jsHeap };
    } finally {
        await ctx.close();
    }
}

devServer = await ensureDevServerOrExit({ label: 'memory-profile' });
ORIGIN = devServer.origin;
console.log(
    `[memory-profile] origin=${devServer.describe()} docs=${labels.join(', ')} ` +
        `mode=${enforce ? 'enforce' : 'report'} layout=${lazyMode ? 'lazy cold-open' : 'forced full'}`,
);

const results = [];
for (const label of labels) {
    if (shuttingDown) break;
    /* Fresh browser per document — a clean heap baseline. */
    const browser = await chromium.launch({
        headless: true,
        channel: 'chrome',
        args: ['--enable-precise-memory-info', '--js-flags=--expose-gc'],
    });
    activeBrowser = browser;
    try {
        results.push(await profile(browser, label));
    } catch (e) {
        console.error(`[memory-profile] ${label}: ERROR ${e.message}`);
        results.push({ label, ok: false, error: e.message });
    } finally {
        activeBrowser = null;
        await browser.close();
    }
}

await devServer.stop();

const profiled = results.filter((r) => r !== null);
if (!profiled.length) {
    console.warn('[memory-profile] no perf documents — run `cargo run -p perf-fixtures`');
    process.exit(0);
}

const breached = profiled.filter((r) => !r.ok);
if (breached.length) {
    console.error(
        `[memory-profile] ${breached.length} document(s) over budget: ` +
            breached.map((r) => r.label).join(', '),
    );
    process.exit(enforce ? 1 : 0);
}
console.log(`[memory-profile] PASS — ${profiled.length} document(s) within budget`);
process.exit(0);
