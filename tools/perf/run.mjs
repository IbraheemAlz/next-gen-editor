#!/usr/bin/env node
/**
 * Performance harness — Phase 5 D5.3.
 *
 * Measures the §6 budgets (+ the D2.1 worker-boot gate, issue #425) against the live editor:
 *   - cold start to first paint
 *   - insert char @ caret, p95 over 100 keystrokes (one-page seeded document)
 *   - open a 50-page .docx
 *   - 1 000 commands in one burst (the D2.8 gate, issue #956)
 *
 * plus, issue #379, the table-heavy repaint: open
 * `tests/perf/tables-30p.docx` (30 three-deep nested autofit tables,
 * `tools/perf-fixtures`), lay it out in full, and time one-character body
 * edits above every table — each one a repaint that re-lays (or, with the
 * cross-paint table cache, reuses) every table and repaints the page
 * canvases whose display list changed (issue #497). Its p95 is gated by a
 * measured regression pin (`PINS`) under --strict.
 *
 * And, issue #922, typing in a LONG document: `500p.docx`, with only its
 * first pages laid out and laid out to its end, a letter, an arrow key,
 * Enter, Backspace and undo four fifths down, each timed until the engine is
 * free for the next key. What a key costs follows from what it changes and
 * from the pages on screen, never from the length of the document: --strict
 * gates both the time (`PINS`) and the ratio of the two states
 * (`LONG_DOC_GROWTH`), which does not depend on the machine. So do a click
 * and one step of a drag on that page (issue #1144), and a letter in a
 * footnote of the first page (issue #1337), by the ratio alone. The same keys
 * (issue #1071) in a table of 5,000 rows (`table-5000r.docx`), which is one
 * block, and in the paragraph above it, with the wasm heap a hundred undo
 * steps leave behind. Its columns state no width, so a letter in the widest
 * cell moves every one of them: the dearest letter there is.
 *
 * Usage:
 *   node run.mjs                    — report only, Tier-2 budgets
 *   node run.mjs --hardware tier-1  — Tier-1 (stricter) budgets
 *   node run.mjs --strict           — a budget breach exits non-zero
 *   node run.mjs --book             - a book of 300 pages worked in, near its
 *                                     beginning and near page 200 (`book.mjs`);
 *                                     printed, never a gate, and nothing else
 *                                     (`--lang ar`: the same book in Arabic)
 *
 * Issue #470 — needs the Vite dev server (the `window.__dispatch` hooks), and
 * finds it the way `ts/playwright.config.ts` does (`tools/lib/port.mjs`): the
 * `URL` env var, else `PW_PORT`, else a port hashed from this checkout's
 * path (so a worktree never measures a sibling's server). When nothing
 * answers there the harness boots `vite` itself, warms it with one
 * throw-away load, and stops it on exit. The measured URL is the first line
 * of the report. Uses Playwright with the system Chrome (channel:'chrome') —
 * no extra browser download.
 *
 * Issue #476 - fixture honesty: after the timed open, each fixture is laid
 * out in full (`EXPAND_LAYOUT`) and its page count is reported; --strict
 * fails when `50p.docx` is more than NOMINAL_PAGE_TOLERANCE away from 50
 * pages. The page count is a calibration against the font stack and line
 * pitch (it drifted to 167 after #329 / #475), so a layout change that moves
 * it must re-calibrate `tools/perf-fixtures` (see its module docs) instead of
 * silently turning "open a 50-page document" into something else.
 *
 * Insert latency is measured on the one-page seeded document — the case the
 * §6 <8/16 ms budget targets.
 */
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { ensureDevServerOrExit } from '../lib/dev-server.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const PERF_DOC = join(HERE, '..', '..', 'tests', 'perf', '50p.docx');
/* Issue #379 — the table-heavy repaint fixture. */
const TABLES_DOC = join(HERE, '..', '..', 'tests', 'perf', 'tables-30p.docx');
/* Issue #922 — the long document and the long table. */
const LONG_DOC = join(HERE, '..', '..', 'tests', 'perf', '500p.docx');
const LONG_TABLE = join(HERE, '..', '..', 'tests', 'perf', 'table-5000r.docx');

const argv = process.argv.slice(2);
const argValue = (flag, fallback) => {
    const i = argv.indexOf(flag);
    return i >= 0 && i + 1 < argv.length ? argv[i + 1] : fallback;
};
const hardware = argValue('--hardware', 'tier-2');
const strict = argv.includes('--strict');

/* Performance budgets — Phase 5 §6. */
const BUDGETS = {
    /* `workerBootMs` = D2.1 exit gate (issue #425): the engine worker boots
       cold (spawn + WASM load + engine construction) in < 500 ms. It lives
       here, on a quiet runner, and NOT in the blocking e2e suite
       (`ts/e2e/boot.spec.ts` is only a smoke) - a wall-clock budget there
       fails under machine load with the code unchanged. */
    /* `sabTransferMs` = D2.4 exit gate (issue #452): a 50 MB ArrayBuffer
       round-trips through a worker via Transferable in < 50 ms. Moved out of
       `ts/e2e/sab-transfer.spec.ts` (now a functional smoke) for the same
       reason as `workerBootMs`. */
    /* `commandBurstMs` = D2.8 exit gate (issue #956): 1 000 commands sent in
       one burst are answered in < 1 s, best of COMMAND_BURSTS.
       `ts/e2e/rpc-throughput.spec.ts` keeps the functional half. */
    'tier-1': { coldStartMs: 3000, workerBootMs: 500, sabTransferMs: 50, commandBurstMs: 1000, insertP95Ms: 8, openDocMs: 1000 },
    'tier-2': { coldStartMs: 8000, workerBootMs: 500, sabTransferMs: 50, commandBurstMs: 1000, insertP95Ms: 16, openDocMs: 2500 },
};
const budget = BUDGETS[hardware];
if (!budget) {
    console.error(`[perf] unknown --hardware '${hardware}' (tier-1 | tier-2)`);
    process.exit(2);
}

const INSERT_KEYSTROKES = 100;
const COMMAND_BURSTS = 5;
/* Issue #476 - the pages `tests/perf/50p.docx` must lay out to, and how far
   it may drift before the "open a 50-page document" metric stops meaning
   that. */
const NOMINAL_PAGES = 50;
const NOMINAL_PAGE_TOLERANCE = 0.1;
/* ... and `tables-30p.docx`, whose repaint timing is only meaningful on the
   30-page document it is named for. */
const NOMINAL_TABLE_PAGES = 30;
/* Issue #379 — body edits timed on the table-heavy fixture. */
const TABLE_REPAINT_KEYSTROKES = 40;

/* Issue #497 - regression pins, measured (the #476 convention of
   tools/memory-profile): what the editor measured on a quiet machine,
   RELEASE wasm, three runs of `node run.mjs` (2026-10-16) x 1.5, rounded up
   to the next 5 ms. There is no §6 budget for this metric; the pin is the
   gate. The table-heavy repaint was report-only, and it read p50 ~40 ms /
   p95 ~50-90 ms once #476 laid the fixture out in full before timing it:
   every edit re-rasterized all 30 page canvases. Since #497 an edit repaints
   only the pages whose display list changed.
   measured table-repaint p95 ms : 22.2 / 19.4 / 21.1 (p50 8.8 / 9.5 / 8.6; load avg 6.7-7.4)
   Re-pin after an INTENDED cost change: run `node run.mjs` three times on a
   quiet machine (load average < 8) and apply the rule above; never to
   silence a breach. */
const PINS = {
    tableRepaintP95Ms: 35,
    /* Issue #922 - a letter and an arrow on page 400 of `500p.docx`, laid out
       to its end: the MEDIAN of forty, the slowest of three release runs
       (2026-12-24, a busy machine: load average 53-69) x 1.5, rounded up to
       5 ms. The p95 of these runs says what else the machine did (9-58 ms).
       measured p50 ms : letter 19.1 / 12.7 / 14.5 · arrow 10.9 / 3.6 / 7.3
       before #922     : letter 138 · arrow 123 (load average 35-42)
       Re-pin by the rule above. */
    longDocLetterP50Ms: 30,
    longDocArrowP50Ms: 20,
    /* Issue #1071 - the same around row 4,000 of `table-5000r.docx`, and a
       letter in the paragraph above that table:
       load 60-79      : letter 33.9 · arrow 16.8 · above 46.8 · 253 / 277 MiB
       load 78-110     : letter 59.4 · arrow 20.4 · above 55.1 · 252 / 278 MiB
                         (the letter in 500 pages took 48.5 in that run)
       before #1071    : letter 742 (forty rounds ran out of memory) */
    longTableLetterP50Ms: 60,
    longTableArrowP50Ms: 30,
    aboveTableLetterP50Ms: 75,
};
/* ... and the wasm heap the forty rounds may leave behind, with eighty undo
   steps on the stack. */
const LONG_TABLE_HEAP_MB = 300;

/* Issue #922 - rounds of the six keys timed in each long document. */
const LONG_ROUNDS = 40;
/* ... and what makes them the same on any machine: with all 500 pages laid
   out a key may cost twice what it costs with the first pages only, plus
   8 ms (then, before #922: 138 ms against 15, 123 against 5). */
const LONG_DOC_GROWTH = { factor: 2, plusMs: 8 };
const NOMINAL_LONG_PAGES = 500;
const LONG_KEYS = {
    letter: { type: 'INSERT_TEXT', text: 'x' },
    arrow: { type: 'MOVE_CARET', direction: 'Right', extend: false },
    down: { type: 'MOVE_CARET', direction: 'Down', extend: false },
    Enter: { type: 'SPLIT_PARAGRAPH' },
    Backspace: { type: 'DELETE_AT_CARET', forward: false, by_word: false },
    undo: { type: 'UNDO' },
};
/* Issue #1071 - above the table: neither key that moves the caret, which
   would end up in it. */
const { arrow: _arrow, down: _down, ...EDIT_KEYS } = LONG_KEYS;
/* Issue #1337 - in a note, which stays as long as it is. */
const NOTE_KEYS = { letter: LONG_KEYS.letter, Backspace: LONG_KEYS.Backspace };
/* Issue #1144 - and with the pointer: one step of a drag from the caret, then
   a click, which leaves a caret for the next letter. Held to the ratio alone:
   no pin has been measured. `page` counts from 1. */
const keysAndPointer = (page) => ({
    ...LONG_KEYS,
    drag: { type: 'EXTEND_SELECTION_TO_POINT', page: page - 1, at: { x: 400, y: 520 } },
    click: { type: 'PLACE_CARET_AT_POINT', page: page - 1, at: { x: 300, y: 500 } },
});

function percentile(samples, p) {
    const sorted = [...samples].sort((a, b) => a - b);
    const rank = Math.ceil((p / 100) * sorted.length) - 1;
    return sorted[Math.min(sorted.length - 1, Math.max(0, rank))];
}

/**
 * Issue #922 — type in a long document: open `file` in a page of its own, lay
 * it out to its end (`whole`) or leave it at its first pages, put the caret
 * where `caret` says and time each of `keys` (commands, both given the page
 * count) until the engine has answered it AND is free again (a `PING`
 * behind it): the next key waits for that, not for the reply alone. `heapMb`
 * is the wasm heap at the end, `undoSteps` what it holds.
 */
async function keysInLongDocument(browser, origin, file, { whole, caret, rounds, keys }) {
    const context = await browser.newContext();
    const page = await context.newPage();
    try {
        await page.goto(origin, { waitUntil: 'load', timeout: 60000 });
        await page.waitForFunction(() => window.__paintIdle === true, { timeout: 60000 });
        const pages = await page.evaluate(
            async ({ bytes, whole }) => {
                const opened = await window.__dispatch({
                    type: 'OPEN_DOCUMENT',
                    bytes: new Uint8Array(bytes),
                    format: 'docx',
                    name: 'long.docx',
                });
                if (opened.type === 'ERROR') throw new Error(JSON.stringify(opened));
                const laidOut = await window.__dispatch({
                    type: 'EXPAND_LAYOUT',
                    target_y: whole ? 1e9 : 10,
                });
                return laidOut.type === 'PAINTED' && laidOut.is_full_layout === whole
                    ? laidOut.page_count
                    : null;
            },
            { bytes: Array.from(readFileSync(file)), whole },
        );
        if (pages === null) return { pages, samples: null, heapMb: null };
        /* The shell mounts its page cards and paints what is on screen. */
        await page.waitForTimeout(whole ? 3000 : 1500);
        const timed = await page.evaluate(
            async ({ caret, keys, rounds }) => {
                const send = async (cmd) => {
                    const reply = await window.__dispatch(cmd);
                    if (reply.type === 'ERROR') throw new Error(JSON.stringify(reply));
                };
                await send(caret);
                await new Promise((done) => setTimeout(done, 1000));
                const samples = Object.fromEntries(Object.keys(keys).map((k) => [k, []]));
                for (let round = 0; round <= rounds; round += 1) {
                    for (const [name, cmd] of Object.entries(keys)) {
                        const start = performance.now();
                        await send(cmd);
                        await send({ type: 'PING' });
                        /* The first round fills the caches. */
                        if (round > 0) samples[name].push(performance.now() - start);
                    }
                }
                const stats = await window.__dispatch({ type: 'REQUEST_STATS' });
                return {
                    samples,
                    heapMb: stats.wasm_heap_bytes / (1024 * 1024),
                    undoSteps: stats.undo_stack_depth,
                };
            },
            { caret: caret(pages), keys: keys(pages), rounds },
        );
        return { pages, ...timed };
    } finally {
        await context.close();
    }
}

const devServer = await ensureDevServerOrExit({ label: 'perf' });
const ORIGIN = devServer.origin;
console.log(
    `[perf] origin=${devServer.describe()} hardware=${hardware} mode=${strict ? 'strict' : 'report'}`,
);

if (argv.includes('--book')) {
    const { measureBook } = await import('./book.mjs');
    await measureBook(ORIGIN, { lang: argValue('--lang', 'en') });
    process.exit(0);
}

const browser = await chromium.launch({ headless: true, channel: 'chrome' });
let coldStartMs = 0;
let workerBootMs = null;
let sab = null;
let burstMs = [];
let samples = [];
let openDocMs = null;
let openDocPages = null;
let tables = null;
let longDoc = null;
let longNote = null;
let longTable = null;
try {
    /* A server this run just booted has transformed nothing yet: its first
       page load pays Vite's one-off module transforms (and the dependency
       optimizer's reload), which is the dev server's warm-up, not the
       editor's cold start. One throw-away load pays it, so the measured
       cold start is the same quantity as against a server that was already
       running. */
    if (devServer.booted) {
        const t = Date.now();
        const warm = await (await browser.newContext()).newPage();
        await warm.goto(ORIGIN, { waitUntil: 'load', timeout: 60000 });
        await warm.waitForFunction(() => window.__paintIdle === true, { timeout: 60000 });
        await warm.context().close();
        console.log(`[perf] warm-up load of the freshly booted dev server: ${Date.now() - t} ms (not measured)`);
    }
    const page = await (await browser.newContext()).newPage();

    /* --- Cold start to first paint --- */
    const t0 = Date.now();
    await page.goto(ORIGIN, { waitUntil: 'load', timeout: 30000 });
    await page.waitForFunction(() => window.__paintIdle === true, { timeout: 30000 });
    coldStartMs = Date.now() - t0;
    workerBootMs = await page.evaluate(() =>
        typeof window.__bootMs === 'number' ? window.__bootMs : null,
    );

    /* --- D2.4: 50 MB zero-copy worker round-trip (issue #452) --- */
    sab = await page.evaluate(async () => {
        const SIZE = 50 * 1024 * 1024;
        const src = 'self.onmessage = (e) => { const b = e.data; self.postMessage(b, [b]); };';
        const worker = new Worker(URL.createObjectURL(new Blob([src], { type: 'text/javascript' })));
        try {
            const buf = new ArrayBuffer(SIZE);
            const t0 = performance.now();
            const echoed = await new Promise((resolve) => {
                worker.onmessage = (e) => resolve(e.data);
                worker.postMessage(buf, [buf]);
            });
            return {
                ms: performance.now() - t0,
                ok: buf.byteLength === 0 && echoed.byteLength === SIZE,
            };
        } finally {
            worker.terminate();
        }
    });

    /* --- D2.8: 1 000 commands in one burst (issue #956) --- */
    burstMs = await page.evaluate(async (bursts) => {
        const out = [];
        for (let i = 0; i < bursts; i++) {
            const start = performance.now();
            await Promise.all(Array.from({ length: 1000 }, () => window.__dispatch({ type: 'PING' })));
            out.push(performance.now() - start);
        }
        return out;
    }, COMMAND_BURSTS);

    /* --- Insert char @ caret, p95 (one-page seeded document) --- */
    samples = await page.evaluate(async (n) => {
        const timings = [];
        for (let i = 0; i < n; i++) {
            const start = performance.now();
            /* `at` is honoured only when the engine holds no selection; the
               seeded caret means every insert lands at the live caret and
               advances it — a faithful "type one character" keystroke. */
            await window.__dispatch({
                type: 'INSERT_TEXT',
                at: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: i },
                text: 'x',
            });
            timings.push(performance.now() - start);
        }
        return timings;
    }, INSERT_KEYSTROKES);

    /* --- Open a 50-page document --- */
    if (existsSync(PERF_DOC)) {
        const docxBytes = Array.from(readFileSync(PERF_DOC));
        ({ openMs: openDocMs, pages: openDocPages } = await page.evaluate(async (bytes) => {
            const start = performance.now();
            const evt = await window.__dispatch({
                type: 'LOAD_DOCX',
                bytes: new Uint8Array(bytes),
            });
            const elapsed = performance.now() - start;
            if (evt.type !== 'DOCUMENT_LOADED') return { openMs: -1, pages: null };
            /* Issue #476 - not timed: the laid-out page count, so the fixture
               cannot drift away from "50 pages" unnoticed. */
            const full = await window.__dispatch({ type: 'EXPAND_LAYOUT', target_y: 1e9 });
            return {
                openMs: elapsed,
                pages: full.type === 'PAINTED' && full.is_full_layout ? full.page_count : null,
            };
        }, docxBytes));
    } else {
        console.warn(`[perf] ${PERF_DOC} missing — skipping open-doc metric`);
    }

    /* --- Issue #379: repaint on a table-heavy document --- */
    if (existsSync(TABLES_DOC)) {
        const docxBytes = Array.from(readFileSync(TABLES_DOC));
        tables = await page.evaluate(
            async ({ bytes, n }) => {
                const start = performance.now();
                const evt = await window.__dispatch({
                    type: 'LOAD_DOCX',
                    bytes: new Uint8Array(bytes),
                });
                const openMs = performance.now() - start;
                if (evt.type !== 'DOCUMENT_LOADED') return { openMs: -1, samples: [], pages: null };
                const full = await window.__dispatch({ type: 'EXPAND_LAYOUT', target_y: 1e9 });
                const pages =
                    full.type === 'PAINTED' && full.is_full_layout ? full.page_count : null;
                /* One-character edits in the intro paragraph, above every
                   table: the engine's reply follows its auto-repaint, so the
                   round trip is the repaint an edit elsewhere triggers. */
                const samples = [];
                for (let i = 0; i < n; i++) {
                    const t = performance.now();
                    await window.__dispatch({
                        type: 'INSERT_TEXT',
                        at: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
                        text: 'x',
                    });
                    samples.push(performance.now() - t);
                }
                return { openMs, samples, pages };
            },
            { bytes: docxBytes, n: TABLE_REPAINT_KEYSTROKES },
        );
    } else {
        console.warn(`[perf] ${TABLES_DOC} missing — skipping table repaint metric (run tools/perf-fixtures)`);
    }

    /* --- Issue #922: typing in a long document --- */
    const far = (pages) => Math.max(1, Math.floor((pages * 4) / 5));
    const onPage = (pages) => ({ type: 'GO_TO_PAGE', page: far(pages) });
    const pointerToo = (pages) => keysAndPointer(far(pages));
    longDoc = {
        first: await keysInLongDocument(browser, ORIGIN, LONG_DOC, {
            whole: false,
            caret: onPage,
            rounds: LONG_ROUNDS,
            keys: pointerToo,
        }),
        all: await keysInLongDocument(browser, ORIGIN, LONG_DOC, {
            whole: true,
            caret: onPage,
            rounds: LONG_ROUNDS,
            keys: pointerToo,
        }),
    };
    const inANote = {
        caret: () => ({
            type: 'INSERT_FOOTNOTE',
            at: { path: { steps: [{ kind: 'BLOCK', idx: 1 }] }, offset: 0 },
        }),
        rounds: LONG_ROUNDS,
        keys: () => NOTE_KEYS,
    };
    longNote = {
        first: await keysInLongDocument(browser, ORIGIN, LONG_DOC, { whole: false, ...inANote }),
        all: await keysInLongDocument(browser, ORIGIN, LONG_DOC, { whole: true, ...inANote }),
    };
    longTable = {
        inside: await keysInLongDocument(browser, ORIGIN, LONG_TABLE, {
            whole: true,
            caret: onPage,
            rounds: LONG_ROUNDS,
            keys: () => LONG_KEYS,
        }),
        above: await keysInLongDocument(browser, ORIGIN, LONG_TABLE, {
            whole: true,
            caret: () => ({ type: 'GO_TO_PAGE', page: 1 }),
            rounds: LONG_ROUNDS,
            keys: () => EDIT_KEYS,
        }),
    };
} finally {
    await browser.close();
    await devServer.stop();
}

const p50 = percentile(samples, 50);
const p95 = percentile(samples, 95);
const maxInsert = Math.max(...samples);

console.log(`[perf] cold start to first paint : ${coldStartMs} ms (budget ${budget.coldStartMs} ms)`);
console.log(
    `[perf] worker boot (__bootMs)    : ` +
        `${workerBootMs === null ? 'NOT REPORTED' : `${workerBootMs.toFixed(1)} ms`} ` +
        `(budget ${budget.workerBootMs} ms)`,
);
console.log(
    `[perf] SAB 50 MB transfer        : ` +
        `${sab === null ? 'NOT REPORTED' : `${sab.ms.toFixed(1)} ms${sab.ok ? '' : ' (NOT ZERO-COPY)'}`} ` +
        `(budget ${budget.sabTransferMs} ms)`,
);
const bestBurstMs = Math.min(...burstMs);
console.log(
    `[perf] 1000 commands in a burst  : ${bestBurstMs.toFixed(1)} ms, best of ${burstMs.length} ` +
        `(budget ${budget.commandBurstMs} ms)`,
);
console.log(
    `[perf] insert @ caret x${INSERT_KEYSTROKES}     : ` +
        `p50 ${p50.toFixed(2)} ms · p95 ${p95.toFixed(2)} ms · max ${maxInsert.toFixed(2)} ms ` +
        `(p95 budget ${budget.insertP95Ms} ms)`,
);
if (openDocMs !== null) {
    const shown = openDocMs < 0 ? 'LOAD_DOCX failed' : `${openDocMs.toFixed(0)} ms`;
    console.log(
        `[perf] open 50-page document     : ${shown} (budget ${budget.openDocMs} ms) · ` +
            `lays out to ${openDocPages === null ? 'UNKNOWN' : openDocPages} pages ` +
            `(nominal ${NOMINAL_PAGES} +/- ${NOMINAL_PAGE_TOLERANCE * 100}%)`,
    );
}

if (tables !== null) {
    if (tables.openMs < 0) {
        console.log('[perf] table-heavy document      : LOAD_DOCX failed');
    } else {
        const tp50 = percentile(tables.samples, 50);
        const tp95 = percentile(tables.samples, 95);
        console.log(
            `[perf] table-heavy doc (#379)    : open ${tables.openMs.toFixed(0)} ms · ` +
                `repaint after body edit x${tables.samples.length} p50 ${tp50.toFixed(2)} ms · ` +
                `p95 ${tp95.toFixed(2)} ms (pin ${PINS.tableRepaintP95Ms} ms) · ` +
                `${tables.pages === null ? 'UNKNOWN' : tables.pages} pages ` +
                `(nominal ${NOMINAL_TABLE_PAGES})`,
        );
    }
}

const keyTimes = (samples) =>
    Object.entries(samples)
        .map(([k, v]) => `${k} ${percentile(v, 50).toFixed(1)} (p95 ${percentile(v, 95).toFixed(1)})`)
        .join(' · ');
for (const [name, run] of [
    ['500p, first pages (#922)  ', longDoc?.first],
    ['500p, all pages (#922)    ', longDoc?.all],
    ['a note, first pages (#1337)', longNote?.first],
    ['a note, all pages (#1337)  ', longNote?.all],
    ['5,000-row table (#1071)   ', longTable?.inside],
    ['above that table (#1071)  ', longTable?.above],
]) {
    if (!run) continue;
    console.log(
        `[perf] ${name}: ` +
            (run.samples === null
                ? 'did not open or did not lay out as asked'
                : `${run.pages} pages · p50 ms ${keyTimes(run.samples)} · ` +
                  `${run.heapMb.toFixed(0)} MiB, ${run.undoSteps} undo steps`),
    );
}

/* Gated budgets: cold start, worker boot, SAB transfer, the command burst,
   insert p95 and (issue #476) open-50p - the achievable §6 numbers a
   regression must fail on. */
const breaches = [];
if (coldStartMs >= budget.coldStartMs) breaches.push(`cold start ${coldStartMs}ms`);
if (workerBootMs === null) breaches.push('worker boot never reported (__bootMs)');
else if (workerBootMs >= budget.workerBootMs) breaches.push(`worker boot ${workerBootMs.toFixed(1)}ms`);
if (sab === null || !sab.ok) breaches.push('SAB transfer not zero-copy / not reported');
else if (sab.ms >= budget.sabTransferMs) breaches.push(`SAB transfer ${sab.ms.toFixed(1)}ms`);
if (!(bestBurstMs < budget.commandBurstMs)) breaches.push(`command burst ${bestBurstMs.toFixed(1)}ms`);
if (p95 >= budget.insertP95Ms) breaches.push(`insert p95 ${p95.toFixed(2)}ms`);

/* Issue #476 - open-doc is gated now. It was reported only while a
   multi-page open was dominated by whole-document relayout; incremental,
   viewport-culled layout shipped (CLAUDE.md: LazyLayoutState), and the
   50-page fixture opens in tens of milliseconds, far inside the budget, so a
   breach is a real regression. A failed load, or a fixture that no longer
   lays out to ~50 pages (the measurement would silently describe another
   document), fails the run as well. */
if (openDocMs !== null) {
    if (openDocMs < 0) breaches.push('open-doc LOAD_DOCX failed');
    else if (openDocMs >= budget.openDocMs) breaches.push(`open-doc ${openDocMs.toFixed(0)}ms`);
    if (openDocPages === null) {
        breaches.push('open-doc page count not reported (EXPAND_LAYOUT did not complete)');
    } else if (Math.abs(openDocPages - NOMINAL_PAGES) > NOMINAL_PAGES * NOMINAL_PAGE_TOLERANCE) {
        breaches.push(
            `50p.docx lays out to ${openDocPages} pages, not ~${NOMINAL_PAGES} ` +
                '(re-calibrate tools/perf-fixtures PARAS_PER_PAGE)',
        );
    }
}

/* Issue #497 - the table-heavy repaint's p95 against its measured pin. A
   failed load fails the run too: the metric would silently go missing. */
if (tables !== null && tables.openMs < 0) breaches.push('table-heavy LOAD_DOCX failed');
if (tables !== null && tables.openMs >= 0) {
    const tp95 = percentile(tables.samples, 95);
    if (tp95 >= PINS.tableRepaintP95Ms) {
        breaches.push(`table-heavy repaint p95 ${tp95.toFixed(2)}ms (pin ${PINS.tableRepaintP95Ms}ms)`);
    }
    if (
        tables.pages === null ||
        Math.abs(tables.pages - NOMINAL_TABLE_PAGES) > NOMINAL_TABLE_PAGES * NOMINAL_PAGE_TOLERANCE
    ) {
        breaches.push(
            `tables-30p.docx lays out to ${tables.pages ?? 'an unknown number of'} pages, ` +
                `not ~${NOMINAL_TABLE_PAGES} (re-calibrate tools/perf-fixtures TABLE_TOWERS)`,
        );
    }
}

/* Issue #922 - a key in a long document: against its pin, and against the
   same key with only the first pages laid out. Issue #1337 - and in a note. */
for (const [where, states, keys] of [
    [
        '500p',
        longDoc,
        [
            ['letter', PINS.longDocLetterP50Ms],
            ['arrow', PINS.longDocArrowP50Ms],
            ['drag', Infinity],
            ['click', Infinity],
        ],
    ],
    ['500p, in a note:', longNote, Object.keys(NOTE_KEYS).map((key) => [key, Infinity])],
]) {
    if (states === null) continue;
    const { first, all } = states;
    if (first.samples === null || all.samples === null) {
        breaches.push(`${where} did not open or did not lay out as asked`);
        continue;
    }
    for (const [key, pin] of keys) {
        const few = percentile(first.samples[key], 50);
        const whole = percentile(all.samples[key], 50);
        const most = few * LONG_DOC_GROWTH.factor + LONG_DOC_GROWTH.plusMs;
        const shown = `${where} ${key} p50 ${whole.toFixed(1)}ms`;
        if (whole >= pin) breaches.push(`${shown} (pin ${pin}ms)`);
        if (whole >= most) {
            breaches.push(`${shown} against ${few.toFixed(1)}ms with the first pages only`);
        }
    }
    if (Math.abs(all.pages - NOMINAL_LONG_PAGES) > NOMINAL_LONG_PAGES * NOMINAL_PAGE_TOLERANCE) {
        breaches.push(`${where} lays out to ${all.pages} pages, not ~${NOMINAL_LONG_PAGES}`);
    }
}

/* Issue #1071 - a key in a table of 5,000 rows, and above it. */
if (longTable !== null) {
    for (const [name, run, pins] of [
        ['in the 5,000-row table', longTable.inside, { letter: PINS.longTableLetterP50Ms, arrow: PINS.longTableArrowP50Ms }],
        ['above the 5,000-row table', longTable.above, { letter: PINS.aboveTableLetterP50Ms }],
    ]) {
        if (run.samples === null) {
            breaches.push(`${name}: did not open or did not lay out as asked`);
            continue;
        }
        for (const [key, pin] of Object.entries(pins)) {
            const took = percentile(run.samples[key], 50);
            if (took >= pin) breaches.push(`${key} ${name} p50 ${took.toFixed(1)}ms (pin ${pin}ms)`);
        }
        if (run.heapMb >= LONG_TABLE_HEAP_MB) {
            breaches.push(`${name}: ${run.heapMb.toFixed(0)} MiB of wasm heap (pin ${LONG_TABLE_HEAP_MB} MiB)`);
        }
    }
}

if (breaches.length) {
    console.error(`[perf] OVER ${hardware} BUDGET — ${breaches.join('; ')}`);
    process.exit(strict ? 1 : 0);
}
console.log(
    `[perf] PASS — cold start, worker boot, SAB, command burst, insert p95 and open-doc within ${hardware} budgets; ` +
        'table-heavy repaint p95 and the keys in a 500-page document and a 5,000-row table within their pins',
);
process.exit(0);
