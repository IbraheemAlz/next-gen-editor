#!/usr/bin/env node
/**
 * Visual-diff harness for the engine's canvas output — Phase 5 D5.1 farm.
 *
 * Modes:
 *   node run.mjs                — FARM: every golden case at Tier-A
 *   node run.mjs --tier B       — FARM at the given tier (A | B | C)
 *   node run.mjs <case> [tol]   — single case (back-compat)
 *   node run.mjs --check-manifest — presence check, no browser: every case in
 *                                 expected-cases.json (BOTH renderers, incl.
 *                                 the Vello goldens, which CI has no GPU to
 *                                 run) has a decodable golden of its viewport
 *                                 size, and no golden is unlisted (issue #698)
 *   UPDATE=1 node run.mjs ...   — regenerate goldens instead of diffing
 *
 * Issue #698 — the farm no longer trusts "whatever .png is in golden/":
 * `expected-cases.json` is the contract. A missing golden, an unlisted one
 * and an empty run are hard failures at any tier; under `CI` a missing golden
 * is never created (only `UPDATE=1` writes goldens); and under GitHub Actions
 * the per-case table goes to the job summary and every failure is a red
 * annotation, because `qa-harness` is `continue-on-error` and a red job there
 * leaves the workflow green (`tools/lib/ci-report.mjs`).
 *
 * Issue #470 — needs the Vite dev server and finds it the way
 * `ts/playwright.config.ts` does (`tools/lib/port.mjs`): the `URL` env var,
 * else `PW_PORT`, else a port hashed from this checkout's path (so a
 * worktree never captures a sibling's server). When nothing answers there
 * the harness boots `vite` itself and stops it on exit; the URL it captured
 * from is printed first. Uses Playwright with the system Chrome
 * (channel:'chrome') — no extra browser download. When a case may be
 * photographed says `capture.mjs`.
 *
 * Phase 5 §3 specifies a 200-document tier corpus driven by a `__loadFixture`
 * hook; neither the corpus nor the hook exists yet (corpus population is D5.1
 * follow-up work). This farm runs the committed Phase-3 goldens in
 * tools/visual-diff/golden/ — the real, reproducible suite — at the §3 tier
 * tolerances.
 */
import { readFileSync, writeFileSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join, basename } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PNG } from 'pngjs';
import pixelmatch from 'pixelmatch';
import { chromium } from 'playwright';
import { ensureDevServerOrExit } from '../lib/dev-server.mjs';
import { capture } from './capture.mjs';
import { annotate, appendSummary, cell } from '../lib/ci-report.mjs';
import {
    compareCases,
    listGoldens,
    manifestProblems,
    readManifest,
} from '../lib/golden-manifest.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
/* PR #19 cherry-pick — dual-tier goldens. Canvas2D goldens live at
   `golden/`; Vello goldens at `golden/vello/`. CLI `--renderer vello`
   switches both the golden dir and the harness `?renderer=vello`
   query param so the worker boots Vello. */
const ROOT_GOLDEN_DIR = join(HERE, 'golden');
const VELLO_GOLDEN_DIR = join(ROOT_GOLDEN_DIR, 'vello');
/* The evidence of a failing case. In the checkout, so that two of them never
   overwrite each other's (issue #958). */
const DIFF_DIR = join(HERE, 'diff');
const MANIFEST_PATH = join(HERE, 'expected-cases.json');
/* Annotations are workflow commands: only meaningful (and only printed) on a
   GitHub runner. */
const ON_ACTIONS = process.env.GITHUB_ACTIONS === 'true';
mkdirSync(ROOT_GOLDEN_DIR, { recursive: true });
mkdirSync(DIFF_DIR, { recursive: true });

/* Per-tier pass criteria (Phase 5 §3). `tol` is the maximum diff fraction a
   case may show; `threshold` is the share of cases that must pass. The
   per-pixel colour sensitivity is fixed — it is not the diff cutoff. */
const TIERS = {
    A: { tol: 0.005, threshold: 1.0 },
    B: { tol: 0.02, threshold: 0.8 },
    C: { tol: 0.05, threshold: 0.6 },
};
const PIXELMATCH_THRESHOLD = 0.1;

/* Resolved (and, if need be, booted) once the arguments check out. */
let ORIGIN = '';
const update = process.env.UPDATE === '1';

/* Per-case viewport. A4 cases render a full 595x842 pt page 1:1; single-glyph
   and single-word cases stay 400x400. VIEWPORT=WxH overrides. */
const VIEWPORTS = {
    'a4-justified-mixed': { width: 595, height: 842 },
    'a4-kashida': { width: 595, height: 842 },
    'rich-text': { width: 595, height: 842 },
    'editing-arabic': { width: 595, height: 842 },
    'docx-round-trip': { width: 595, height: 842 },
    'tab-stops-center-kind-ltr': { width: 595, height: 842 },
    'tab-stops-right-kind-ltr': { width: 595, height: 842 },
    'tab-stops-decimal-kind-ltr': { width: 595, height: 842 },
    'table-merges': { width: 595, height: 842 },
    'table-styles': { width: 595, height: 842 },
    'table-lines': { width: 595, height: 842 },
    /* Issue #1060 — colours of the theme and patterns behind text. */
    shading: { width: 595, height: 842 },
    'cell-text': { width: 595, height: 842 },
    'row-exceptions': { width: 595, height: 842 },
    'autofit-long-url-overflow': { width: 595, height: 842 },
    'list-bullet-numbered': { width: 595, height: 842 },
    'rich-text-caps': { width: 595, height: 842 },
    'rich-text-cs-size': { width: 595, height: 842 },
    'visible-text': { width: 595, height: 420 },
    'page-borders': { width: 595, height: 842 },
    'line-numbers': { width: 595, height: 842 },
    'drop-cap': { width: 595, height: 842 },
    'cell-paragraph-decor': { width: 595, height: 330 },
    'border-styles': { width: 595, height: 842 },
    'picture-framing': { width: 595, height: 842 },
    'page-marks': { width: 595, height: 842 },
    shapes: { width: 595, height: 842 },
    'theme-fonts': { width: 1190, height: 360 },
    'font-substitution': { width: 1190, height: 640 },
    formulas: { width: 1190, height: 920 },
    'soft-hyphen': { width: 1190, height: 400 },
    'run-content': { width: 1190, height: 440 },
    hyphenation: { width: 1190, height: 1000 },
    'hyphenation-off': { width: 1190, height: 1000 },
    charts: { width: 1190, height: 1540 },
    'charts-report': { width: 1190, height: 1540 },
};
/** The committed viewport of a case (what its golden was captured at). */
function defaultViewport(name) {
    return VIEWPORTS[name] ?? { width: 400, height: 400 };
}
function viewportFor(name) {
    if (process.env.VIEWPORT) {
        const [w, h] = process.env.VIEWPORT.split('x').map((n) => parseInt(n, 10));
        return { width: w, height: h };
    }
    return defaultViewport(name);
}

/** The picture of one case. `renderer === 'vello'` boots Vello against the
 *  parallel `golden/vello/` corpus. */
async function captureCase(browser, name, renderer) {
    const viewport = viewportFor(name);
    const ctx = await browser.newContext({ viewport });
    try {
        const url = `${ORIGIN}/?test=${name}${renderer === 'vello' ? '&renderer=vello' : ''}`;
        const page = await ctx.newPage();
        const shot = await capture(page, url, viewport);
        /* Issue #606 - without a WebGPU adapter Canvas2D paints instead, and
           its picture is within the tolerance of Vello's. */
        const painted = await page.evaluate(() => window.__renderer);
        if (painted !== renderer) {
            throw new Error(`${name} was painted by ${painted}, not by ${renderer}: no WebGPU adapter?`);
        }
        return shot;
    } finally {
        await ctx.close();
    }
}

/** Diff an actual capture against the committed golden in `goldenDir`. */
function diffGolden(name, actualBuf, tol, goldenDir) {
    const goldenPath = join(goldenDir, `${name}.png`);
    if (!existsSync(goldenPath)) return { status: 'no-golden', pct: 1 };
    const golden = PNG.sync.read(readFileSync(goldenPath));
    const actual = PNG.sync.read(actualBuf);
    if (golden.width !== actual.width || golden.height !== actual.height) {
        return { status: 'size-mismatch', pct: 1 };
    }
    const out = new PNG({ width: golden.width, height: golden.height });
    const diffPx = pixelmatch(golden.data, actual.data, out.data, golden.width, golden.height, {
        threshold: PIXELMATCH_THRESHOLD,
    });
    const pct = diffPx / (golden.width * golden.height);
    if (pct > tol) {
        writeFileSync(join(DIFF_DIR, `${name}.diff.png`), PNG.sync.write(out));
        /* The capture itself, so a CI artifact is enough to judge (and, if
           the change is intended, to seed the new golden from). */
        writeFileSync(join(DIFF_DIR, `${name}.actual.png`), actualBuf);
        console.error(`[visual-diff]   see ${join(DIFF_DIR, name)}.{diff,actual}.png`);
    }
    return { status: pct <= tol ? 'pass' : 'fail', pct };
}

/* ---- the expected-case contract (issue #698) ------------------------- */

/** Read the manifest or end the run: a manifest that cannot be read must
 *  stop the harness, never shrink it. */
function loadManifestOrExit() {
    try {
        return readManifest(MANIFEST_PATH);
    } catch (e) {
        console.error(`[visual-diff] FAIL: ${e.message}`);
        if (ON_ACTIONS) annotate('error', 'visual-diff manifest', e.message);
        appendSummary(`## visual-diff — FAIL\n\nCannot read the expected-case manifest: ${e.message}\n`);
        process.exit(1);
    }
}

/** Per-golden structural problems that need no browser: the file decodes and
 *  has the size of the case's committed viewport. */
function goldenFileProblems(renderer, dir, names) {
    const problems = [];
    for (const name of names) {
        const file = join(dir, `${name}.png`);
        let png;
        try {
            png = PNG.sync.read(readFileSync(file));
        } catch (e) {
            problems.push(`${renderer}: golden ${name} does not decode as a PNG (${e.message})`);
            continue;
        }
        const want = defaultViewport(name);
        if (png.width !== want.width || png.height !== want.height) {
            problems.push(
                `${renderer}: golden ${name} is ${png.width}x${png.height}, its case captures ` +
                    `${want.width}x${want.height} (VIEWPORTS in run.mjs)`,
            );
        }
    }
    return problems;
}

/** `--check-manifest`: presence + sanity of EVERY renderer's goldens, no
 *  browser, no dev server. Returns the exit code. */
function checkManifestMode() {
    const manifest = loadManifestOrExit();
    const problems = [];
    const rows = [];
    for (const [r, dir] of [
        ['canvas2d', ROOT_GOLDEN_DIR],
        ['vello', VELLO_GOLDEN_DIR],
    ]) {
        const cmp = compareCases(manifest[r], listGoldens(dir));
        const mine = manifestProblems(r, `tools/visual-diff/golden${r === 'vello' ? '/vello' : ''}`, cmp);
        mine.push(...goldenFileProblems(r, dir, cmp.present));
        problems.push(...mine);
        rows.push(`| ${r} | ${manifest[r].length} | ${cmp.present.length} | ${mine.length} |`);
    }
    for (const p of problems) console.error(`[visual-diff] FAIL: ${p}`);
    if (ON_ACTIONS) for (const p of problems) annotate('error', 'visual-diff manifest', p);
    appendSummary(
        `## visual-diff golden presence — ${problems.length ? 'FAIL' : 'PASS'}\n\n` +
            `| Renderer | Expected | Present | Problems |\n|---|---:|---:|---:|\n${rows.join('\n')}\n` +
            (problems.length ? `\n${problems.map((p) => `- ${cell(p)}`).join('\n')}\n` : ''),
    );
    console.log(
        `[visual-diff] manifest check: ${problems.length ? `${problems.length} problem(s)` : 'ok'} ` +
            `(canvas2d ${manifest.canvas2d.length}, vello ${manifest.vello.length} expected)`,
    );
    return problems.length ? 1 : 0;
}

/* ---- mode dispatch --------------------------------------------------- */

const args = process.argv.slice(2);
const tierIdx = args.indexOf('--tier');
const rendererIdx = args.indexOf('--renderer');
/* `--tier` + `--renderer` are flag pairs; a positional case is anything
   not preceded by either flag. */
const flagValuePositions = new Set([
    tierIdx >= 0 ? tierIdx + 1 : -1,
    rendererIdx >= 0 ? rendererIdx + 1 : -1,
]);
const firstPositional = args.find(
    (a, i) => !a.startsWith('--') && !flagValuePositions.has(i),
);
const singleCase = tierIdx < 0 && firstPositional !== undefined;

const tier = (tierIdx >= 0 ? args[tierIdx + 1] : 'A')?.toUpperCase() ?? 'A';
const renderer =
    rendererIdx >= 0 ? args[rendererIdx + 1]?.toLowerCase() : 'canvas2d';
if (renderer !== 'canvas2d' && renderer !== 'vello') {
    console.error(
        `[visual-diff] unknown renderer '${renderer}' (expected canvas2d or vello)`,
    );
    process.exit(2);
}
const GOLDEN_DIR = renderer === 'vello' ? VELLO_GOLDEN_DIR : ROOT_GOLDEN_DIR;
mkdirSync(GOLDEN_DIR, { recursive: true });
if (!singleCase && !TIERS[tier]) {
    console.error(`[visual-diff] unknown tier '${tier}' (expected A, B or C)`);
    process.exit(2);
}

if (args.includes('--check-manifest')) {
    process.exit(checkManifestMode());
}

const devServer = await ensureDevServerOrExit({ label: 'visual-diff' });
ORIGIN = devServer.origin;
console.log(`[visual-diff] origin=${devServer.describe()}`);

const browser = await chromium.launch({ headless: true, channel: 'chrome' });
let exitCode = 0;
try {
    if (singleCase) {
        const name = firstPositional;
        const tol = parseFloat(args[args.indexOf(name) + 1] ?? '0.02');
        console.log(
            `[visual-diff] single case=${name} tol=${(tol * 100).toFixed(2)}% ` +
                `renderer=${renderer}`,
        );
        const buf = await captureCase(browser, name, renderer);
        if (!update && !existsSync(join(GOLDEN_DIR, `${name}.png`)) && process.env.CI) {
            /* Issue #698 - a missing golden is a failure on CI, never a
               silently created (and so trivially passing) one. */
            const why = `no golden for ${name} (${renderer}); CI never creates one - UPDATE=1 does`;
            console.error(`[visual-diff] FAIL: ${why}`);
            if (ON_ACTIONS) annotate('error', `visual-diff ${name}`, why);
            exitCode = 1;
        } else if (update || !existsSync(join(GOLDEN_DIR, `${name}.png`))) {
            writeFileSync(join(GOLDEN_DIR, `${name}.png`), buf);
            console.log(`[visual-diff] golden ${update ? 'updated' : 'created'}: ${name}`);
        } else {
            const r = diffGolden(name, buf, tol, GOLDEN_DIR);
            console.log(`[visual-diff] ${name}: ${r.status} (diff ${(r.pct * 100).toFixed(3)}%)`);
            if (r.status !== 'pass') exitCode = 1;
        }
    } else {
        const cfg = TIERS[tier];
        const manifest = loadManifestOrExit();
        const goldenRel = `tools/visual-diff/golden${renderer === 'vello' ? '/vello' : ''}`;
        const found = listGoldens(GOLDEN_DIR);
        const cmp = compareCases(manifest[renderer], found);
        const problems = manifestProblems(renderer, goldenRel, cmp);
        /* Diffing runs every golden that exists (a stray one is still
           compared, and reported UNLISTED); UPDATE=1 also (re)creates the
           listed cases whose golden is gone. */
        const cases = update ? [...new Set([...found, ...manifest[renderer]])].sort() : found;
        if (!cases.length) {
            problems.push(`${renderer}: nothing to run - an empty farm is not a pass`);
        }
        for (const p of problems) console.error(`[visual-diff] ${update ? 'WARN' : 'FAIL'}: ${p}`);
        console.log(
            `[visual-diff] FARM tier=${tier} renderer=${renderer} ` +
                `tol=${(cfg.tol * 100).toFixed(2)}% ` +
                `cases=${cases.length}/${manifest[renderer].length} expected${update ? ' (UPDATE)' : ''}`,
        );
        let passes = 0;
        const results = [];
        for (const name of cases) {
            try {
                const buf = await captureCase(browser, name, renderer);
                if (update) {
                    writeFileSync(join(GOLDEN_DIR, `${name}.png`), buf);
                    console.log(`[visual-diff]   ${name}: golden updated`);
                    passes++;
                    continue;
                }
                const r = diffGolden(name, buf, cfg.tol, GOLDEN_DIR);
                if (r.status === 'pass') passes++;
                results.push({ name, status: r.status, pct: r.pct });
                console.log(`[visual-diff]   ${name}: ${r.status} (diff ${(r.pct * 100).toFixed(3)}%)`);
            } catch (e) {
                results.push({ name, status: 'ERROR', pct: 1, note: e.message });
                console.error(`[visual-diff]   ${name}: ERROR — ${e.message}`);
            }
        }
        const rate = cases.length ? passes / cases.length : 0;
        console.log(
            `[visual-diff] tier-${tier} renderer=${renderer} ` +
                `pass rate ${(rate * 100).toFixed(1)}% ` +
                `(${passes}/${cases.length}, threshold ${(cfg.threshold * 100).toFixed(0)}%)`,
        );
        if (update) {
            console.log('[visual-diff] goldens regenerated — eyeball every change before commit');
        } else {
            const failing = results.filter((r) => r.status !== 'pass');
            if (problems.length || rate < cfg.threshold) exitCode = 1;
            /* Issue #698 - the job is non-blocking, so the verdict must be
               impossible to miss: a red annotation per failure and the whole
               table in the job summary. */
            if (ON_ACTIONS) {
                for (const p of problems) annotate('error', 'visual-diff manifest', p);
                for (const r of failing) {
                    annotate(
                        'error',
                        `visual-diff ${r.name}`,
                        `${r.status}${r.status === 'ERROR' ? `: ${r.note}` : ` (diff ${(r.pct * 100).toFixed(3)}%, tolerance ${(cfg.tol * 100).toFixed(2)}%)`}`,
                    );
                }
            }
            appendSummary(
                `## visual-diff ${renderer} tier ${tier} — ${exitCode ? 'FAIL' : 'PASS'}\n\n` +
                    `${passes}/${cases.length} cases pass (threshold ${(cfg.threshold * 100).toFixed(0)}%, ` +
                    `tolerance ${(cfg.tol * 100).toFixed(2)}%), ${manifest[renderer].length} expected.\n\n` +
                    (problems.length
                        ? `**Manifest problems**\n\n${problems.map((p) => `- ${cell(p)}`).join('\n')}\n\n`
                        : '') +
                    `| Case | Result | Diff |\n|---|---|---:|\n` +
                    results
                        .map(
                            (r) =>
                                `| ${r.name} | ${r.status === 'pass' ? 'pass' : `**${r.status}**`} | ` +
                                `${(r.pct * 100).toFixed(3)}% |`,
                        )
                        .join('\n') +
                    '\n',
            );
        }
    }
} finally {
    await browser.close();
    await devServer.stop();
}
process.exit(exitCode);
