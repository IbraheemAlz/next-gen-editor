#!/usr/bin/env node
/**
 * PDF conformance validation harness — Phase 5 D5.4 (+ issue #28 flavours).
 *
 * Drives the real engine (in its Web Worker, exactly as a user would) to export
 * each corpus document to PDF, then validates the output against the selected
 * conformance profile: PDF/A-1b, PDF/A-2u or PDF/X-3.
 *
 * Usage:
 *   node run.mjs                              — validate tests/corpus/tier-a
 *   node run.mjs --corpus tier-a --profile 1b — explicit corpus + profile
 *   node run.mjs --profile 2u                 — PDF/A-2u flavour
 *   node run.mjs --profile x3                 — PDF/X-3 (structural check only)
 *   node run.mjs --profile ua1                — PDF/UA-1 (tagged, on PDF/A-2u)
 *   node run.mjs --strict                     — fail if veraPDF is unavailable
 *   node run.mjs --regen                      — regenerate tests/corpus/tier-a
 *   node run.mjs --check-fixtures             — CI gate: fail if stale
 *   node run.mjs --native --profile 2u        — natively exported fixtures
 *                                               (no browser / dev server)
 *
 * Issue #470 — the browser path needs the Vite dev server and finds it the
 * way `ts/playwright.config.ts` does (`tools/lib/port.mjs`): the `URL` env
 * var, else `PW_PORT`, else a port hashed from this checkout's path. When
 * nothing answers there the harness boots `vite` itself and stops it on
 * exit; the URL it exported against is printed in the report header.
 * `--native`, `--regen` and `--check-fixtures` never touch a server. Uses
 * Playwright with the system Chrome (channel:'chrome') — no 150 MB chromium
 * download.
 *
 * veraPDF is optional locally: when it is not on PATH the harness still exports
 * every PDF and runs an in-process structural check for the profile's markers,
 * but external conformance is reported as skipped (a hard failure under
 * --strict, which the release pipeline uses). veraPDF validates PDF/A only —
 * it has no PDF/X flavour, so `--profile x3` always stops at the structural
 * check and says so.
 *
 * When the corpus directory holds no .docx fixtures the harness falls back to
 * exporting the editor's seeded document, so it always produces at least one
 * PDF to validate. Corpus population is separate Phase 5 work (D5.1).
 *
 * Issue #258 — `--regen` / `--check-fixtures` never touch the browser. Every
 * `tests/corpus/tier-a/*.docx` fixture is generated in Rust by an
 * `#[ignore]`d `engine-wasm` test named `generate_*_pdf_validate_fixture`
 * (`crates/engine-wasm/src/{toc_pdf_export_tests,pdf_validate_fixtures_tests}.rs`)
 * that writes straight into the working tree — the same idiom
 * `tools/visual-diff`'s `UPDATE=1` goldens and `tools/perf-fixtures` use for
 * "committed, regeneratable fixture". `--regen` runs every one of them via a
 * single substring-filtered `cargo test` (any test whose name contains
 * `pdf_validate_fixture` — no hard-coded list, so a future generator
 * following the naming convention is picked up automatically) and leaves the
 * regenerated files for review/`git add`. `--check-fixtures` does the same
 * regeneration into the working tree, diffs it against HEAD with `git
 * status --porcelain`, restores the working tree via `git checkout --`
 * either way (this check must never leave a dirty tree behind), and fails
 * when the regeneration produced a difference — i.e. a committed fixture is
 * stale. `build_minimal_docx` (`crates/format-docx/src/writer.rs`) is
 * deterministic (issue #258 also fixed 3 unsorted `HashMap` walks that made
 * multi-image documents serialize in a different byte order every run), so
 * two regenerations of an unchanged generator produce byte-identical files
 * and `--check-fixtures` never false-fails on its own re-run.
 *
 * Issue #327 — font subsetting size gate. Every exported ONE-PAGE document
 * must be smaller than 10 % of the raw size of the font files it embeds: a
 * subset embeds only the glyphs the page shows, so a page of text costs a
 * few KB of font program, never the multi-hundred-KB face. The embedded
 * faces are read back from the PDF's `/BaseFont` names (minus the
 * `ABCDEF+` subset tag) and sized from the editor's own font registry
 * (`ts/public/fonts.json` → `ts/public/fonts/*`). A full (unsubset)
 * embedding of any registry face fails this gate on its own. The same
 * bound is asserted natively on every regenerated fixture by the
 * `--regen` / `--check-fixtures` generators (`assert_exports_cleanly` in
 * `crates/engine-wasm/src/pdf_validate_fixtures_tests.rs`), so a
 * subsetting regression fails there too, without a browser.
 *
 * Issue #361 — `--native` validates PDFs the Rust exporter writes directly
 * instead of exporting the corpus through the browser: the `#[ignore]`d
 * `write_native_pdf_validate_outputs` test in `crates/format-pdf` exports a
 * mixed Latin + Arabic page set in CFF-flavoured OpenType faces (OFL
 * TrueType faces from `ts/fonts/` converted to CFF at test time — no
 * binary font fixture in the tree) plus its TrueType twin, into
 * `tmp/pdf-validate/native/<profile>/`. The same structural, size and
 * veraPDF checks then run on those files; a `cff-*` document must also
 * embed `CIDFontType0` + `FontFile3 /Subtype /CIDFontType0C` and no
 * `FontFile2`. No dev server is needed — it is the CI-friendly path.
 *
 * Issue #360 — `--profile ua1` validates the tagged export
 * (`PdfConformance::Ua1`: PDF/UA-1 on a PDF/A-2u base). veraPDF checks it
 * twice, against its `ua1` AND `2u` flavours — the file claims both. Every
 * document is also exported untagged as PDF/A-2u (the browser path exports
 * it alongside; `--native` reads the `2u` twin) and the tagged file must
 * stay within `UA_SIZE_BUDGET` (15 %) of it: tagging is a structure tree,
 * marked content and an XMP identification block, never a second copy of
 * the document (the tagged writer packs its dictionaries into an object
 * stream to keep it so — `crates/format-pdf/src/objstm.rs`).
 *
 * Poppler, where installed (`pdfinfo` / `pdftotext` on PATH), is a second
 * independent reader for every profile: `pdfinfo` must parse the file
 * without a syntax error (and, for ua1, report `Tagged: yes` and a title)
 * and `pdftotext` must extract some text. Skipped, with a note, when
 * poppler is absent.
 */
import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync, statSync } from 'node:fs';
import { dirname, join, basename } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { inflateSync } from 'node:zlib';
import { ensureDevServer } from '../lib/dev-server.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..', '..');

const argValue = (flag, fallback) => {
    const i = process.argv.indexOf(flag);
    return i >= 0 && i + 1 < process.argv.length ? process.argv[i + 1] : fallback;
};
const hasFlag = (flag) => process.argv.includes(flag);

/* ---- --regen / --check-fixtures — no browser, no corpus/profile flags -- */

if (hasFlag('--regen') || hasFlag('--check-fixtures')) {
    const checkOnly = hasFlag('--check-fixtures');
    const corpusRel = join('tests', 'corpus', 'tier-a');

    console.log(
        `[pdf-validate] ${checkOnly ? 'checking' : 'regenerating'} ${corpusRel} via ` +
            "'cargo test -p engine-wasm --lib -- --ignored pdf_validate_fixture'",
    );
    const build = spawnSync(
        'cargo',
        ['test', '-p', 'engine-wasm', '--lib', '--', '--ignored', 'pdf_validate_fixture', '--test-threads=1'],
        { cwd: REPO, stdio: 'inherit' },
    );
    if (build.status !== 0) {
        console.error('[pdf-validate] FAIL: fixture regeneration did not complete cleanly');
        process.exit(build.status ?? 1);
    }

    if (!checkOnly) {
        console.log(
            `[pdf-validate] regenerated ${corpusRel}. Review with ` +
                `\`git diff --stat -- ${corpusRel}\` and stage intentionally.`,
        );
        process.exit(0);
    }

    /* `git diff HEAD` (a single commit argument) compares the working tree
       directly to HEAD regardless of the index, and — unlike `git status`
       — never reports untracked files: a fixture generator that is new in
       this very change (working tree ahead of HEAD, nothing to compare
       against yet) is not "stale", so it must not fail this gate. Only a
       HEAD-tracked fixture whose regenerated bytes differ counts. */
    const diff = spawnSync('git', ['diff', '--stat', '--exit-code', 'HEAD', '--', corpusRel], {
        cwd: REPO,
        encoding: 'utf8',
    });
    const stale = diff.status !== 0;
    /* This check must never leave the working tree modified, pass or
       fail — `checkout HEAD --` restores every HEAD-tracked path
       regeneration touched; it is a no-op for paths HEAD doesn't have. */
    spawnSync('git', ['checkout', 'HEAD', '--', corpusRel], { cwd: REPO });

    if (stale) {
        console.error(`[pdf-validate] FAIL: ${corpusRel} is stale — regeneration changed:`);
        console.error((diff.stdout ?? '').trim());
        console.error('[pdf-validate] run `node tools/pdf-validate/run.mjs --regen` and commit the result');
        process.exit(1);
    }
    console.log(`[pdf-validate] PASS — ${corpusRel} fixtures are up to date`);
    process.exit(0);
}

const corpus = argValue('--corpus', 'tier-a');
const profile = argValue('--profile', '1b');
const strict = hasFlag('--strict');
const native = hasFlag('--native');

/* Engine `PdfConformance` value per harness profile (issue #28 added the
   PDF/A-2u + PDF/X-3 targets). `veraFlavour` is the veraPDF `--flavour`
   argument; null means veraPDF cannot validate the profile (it is a PDF/A +
   PDF/UA validator — no PDF/X flavour exists) and the structural check is
   the harness's last word. */
const PROFILES = {
    '1b': { conformance: 'A1b', veraFlavour: '1b' },
    '2u': { conformance: 'A2u', veraFlavour: '2u' },
    'x3': { conformance: 'X3', veraFlavour: null },
    /* Issue #360 — tagged PDF/UA-1 on PDF/A-2u: veraPDF checks both
       claims, and `baseline` is the untagged twin the size budget is
       measured against. */
    'ua1': { conformance: 'Ua1', veraFlavour: 'ua1', extraFlavours: ['2u'], baseline: 'A2u' },
};
const profileSpec = PROFILES[profile];
if (!profileSpec) {
    console.error(
        `[pdf-validate] unsupported --profile '${profile}'; ` +
            `expected one of: ${Object.keys(PROFILES).join(', ')}`,
    );
    process.exit(2);
}
const { conformance, veraFlavour } = profileSpec;
const veraFlavours = veraFlavour === null ? [] : [veraFlavour, ...(profileSpec.extraFlavours ?? [])];
/* Issue #360 — the tagged export's size budget over its untagged twin. */
const UA_SIZE_BUDGET = 0.15;

const OUT_DIR = join(REPO, 'tmp', 'pdf-validate');
mkdirSync(OUT_DIR, { recursive: true });

const exported = native ? exportNative() : await exportViaBrowser();

/* ---- Issue #361 — natively exported fixtures (no browser) ------------- */

function exportNative() {
    const nativeRoot = join(OUT_DIR, 'native');
    console.log(
        `[pdf-validate] profile=${profile} native: ` +
            "'cargo test -p format-pdf --lib -- --ignored write_native_pdf_validate_outputs'",
    );
    const run = spawnSync(
        'cargo',
        ['test', '-p', 'format-pdf', '--lib', '--', '--ignored', 'write_native_pdf_validate_outputs', '--test-threads=1'],
        { cwd: REPO, stdio: 'inherit', env: { ...process.env, PDF_VALIDATE_NATIVE_OUT: nativeRoot } },
    );
    if (run.status !== 0) {
        console.error('[pdf-validate] FAIL: the native export did not complete cleanly');
        process.exit(run.status ?? 1);
    }
    const dir = join(nativeRoot, profile);
    const docs = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith('.pdf')).sort() : [];
    return docs.map((f) => {
        const path = join(dir, f);
        const bytes = readFileSync(path);
        const count = /\/Type \/Pages[^]*?\/Count (\d+)/.exec(searchableText(bytes));
        const doc = { name: basename(f, '.pdf'), path, size: bytes.length, pages: count ? Number(count[1]) : 0 };
        /* Issue #360 — the untagged twin the ua1 size budget compares. */
        const twin = join(nativeRoot, '2u', f);
        if (profileSpec.baseline && existsSync(twin)) doc.baselineSize = statSync(twin).size;
        console.log(`[pdf-validate] native ${doc.name} -> ${path} (${doc.size} B, ${doc.pages}p)`);
        return doc;
    });
}

/* ---- Export every corpus case through the live engine ----------------- */

async function exportViaBrowser() {
    let chromium;
    try {
        ({ chromium } = await import('playwright'));
    } catch {
        console.error('[pdf-validate] playwright is not installed.');
        console.error('[pdf-validate] run: pnpm install --dir tools/pdf-validate');
        process.exit(2);
    }

    /* Build the case list. Each case is a name + an optional .docx to load first;
       a null docx means "export whatever the editor already shows". */
    const corpusDir = join(REPO, 'tests', 'corpus', corpus);
    const fixtures = existsSync(corpusDir)
        ? readdirSync(corpusDir).filter((f) => f.toLowerCase().endsWith('.docx'))
        : [];
    const cases = fixtures.length
        ? fixtures.map((f) => ({ name: basename(f, '.docx'), docx: join(corpusDir, f) }))
        : [{ name: 'seeded-default', docx: null }];
    if (!fixtures.length) {
        /* Issue #698 - the fallback is a local convenience. On CI an emptied
           or misplaced corpus directory would otherwise validate ONE seeded
           document and pass: the run shrinks from the 10 tier-a fixtures to
           1 and nothing says so. */
        if (process.env.CI) {
            console.error(`[pdf-validate] FAIL: no .docx fixtures in ${corpusDir} (CI never falls back)`);
            process.exit(1);
        }
        console.warn(`[pdf-validate] no .docx fixtures in ${corpusDir}`);
        console.warn("[pdf-validate] falling back to the editor's seeded document");
    }

    let devServer;
    try {
        devServer = await ensureDevServer({ label: 'pdf-validate' });
    } catch (e) {
        console.error(`[pdf-validate] no editor dev server: ${e.message}`);
        process.exit(2);
    }
    const serverUrl = devServer.origin;
    console.log(
        `[pdf-validate] profile=${profile} conformance=${conformance} ` +
            `url=${devServer.describe()} cases=${cases.length}`,
    );

    const exported = [];
    const browser = await chromium.launch({ headless: true, channel: 'chrome' });
    try {
        const page = await (await browser.newContext()).newPage();

        try {
            /* A freshly booted Vite transforms on first request; 20 s was
               sized for a warm one. */
            await page.goto(serverUrl, {
                waitUntil: 'load',
                timeout: devServer.booted ? 60000 : 20000,
            });
            await page.waitForFunction(() => window.__paintIdle === true, {
                timeout: devServer.booted ? 60000 : 30000,
            });
        } catch (e) {
            console.error(`[pdf-validate] cannot reach a ready editor at ${serverUrl}`);
            console.error(`[pdf-validate] (${e.message})`);
            await browser.close();
            await devServer.stop();
            process.exit(2);
        }

        for (const testCase of cases) {
            if (testCase.docx) {
                const docxBytes = Array.from(readFileSync(testCase.docx));
                const loaded = await page.evaluate(async (bytes) => {
                    const evt = await window.__dispatch({
                        type: 'LOAD_DOCX',
                        bytes: new Uint8Array(bytes),
                    });
                    return evt.type;
                }, docxBytes);
                if (loaded === 'ERROR') {
                    console.error(`[pdf-validate] ${testCase.name}: LOAD_DOCX failed — skipping`);
                    continue;
                }
            }

            const exportAs = (conf) =>
                page.evaluate(async (c) => {
                    const evt = await window.__dispatch({ type: 'EXPORT_PDF', conformance: c });
                    if (evt.type !== 'PDF_EXPORTED') {
                        return { ok: false, error: evt.type === 'ERROR' ? evt.message : evt.type };
                    }
                    return { ok: true, bytes: Array.from(evt.bytes), pages: evt.pages };
                }, conf);
            const result = await exportAs(conformance);
            /* Issue #360 — the untagged twin for the ua1 size budget. */
            const baseline = profileSpec.baseline ? await exportAs(profileSpec.baseline) : null;

            if (!result.ok) {
                console.error(`[pdf-validate] ${testCase.name}: EXPORT_PDF failed — ${result.error}`);
                continue;
            }

            const pdfPath = join(OUT_DIR, `${testCase.name}.pdf`);
            writeFileSync(pdfPath, Buffer.from(result.bytes));
            exported.push({
                name: testCase.name,
                path: pdfPath,
                size: result.bytes.length,
                pages: result.pages,
                ...(baseline?.ok ? { baselineSize: baseline.bytes.length } : {}),
            });
            console.log(
                `[pdf-validate] exported ${testCase.name} -> ${pdfPath} ` +
                    `(${result.bytes.length} B, ${result.pages}p)`,
            );
        }
    } finally {
        await browser.close();
        await devServer.stop();
    }
    return exported;
}

if (!exported.length) {
    console.error('[pdf-validate] FAIL: no documents were exported');
    process.exit(1);
}

/* ---- Structural self-check (runs with or without veraPDF) ------------- */

/* The per-profile structures crates/format-pdf must emit. This is a cheap
   sanity gate — it confirms the markers exist; veraPDF (where it supports the
   flavour) is the authority on whether they are correct. */
/* Issue #360 — the file as text with every object stream inflated and
   appended: a tagged PDF 1.5+ export packs its dictionaries (catalog,
   pages, structure tree) into one, out of reach of a plain byte search. */
function searchableText(pdf) {
    const body = pdf.toString('latin1');
    let out = body;
    let at = body.indexOf('/Type /ObjStm');
    while (at >= 0) {
        const s = body.indexOf('stream\n', at);
        const e = s < 0 ? -1 : body.indexOf('\nendstream', s);
        if (e < 0) break;
        try {
            out += '\n' + inflateSync(pdf.subarray(s + 7, e)).toString('latin1');
        } catch {
            /* not a stream we can read — leave it to veraPDF */
        }
        at = body.indexOf('/Type /ObjStm', e);
    }
    return out;
}

function structuralMarkers(pdf) {
    const body = searchableText(pdf);
    const common = {
        'OutputIntent': body.includes('/OutputIntent'),
        'embedded ICC profile': body.includes('/DestOutputProfile') && body.includes('acsp'),
        'document /ID': body.includes('/ID'),
        'EOF marker': pdf.toString('latin1').trimEnd().endsWith('%%EOF'),
    };
    /* Issue #121 — image XObjects. PDF/A-1b (ISO 19005-1 §6.4) and
       PDF/X-3:2003 forbid transparency, so format-pdf flattens PNG alpha
       onto white there and must never emit an /SMask; PDF/A-1 also bans
       JPEG 2000 (/JPXDecode). Vacuously true for image-free documents. */
    const noTransparency = {
        'no image /SMask (transparency)': !body.includes('/SMask'),
    };
    switch (profile) {
        case '1b':
            return {
                'PDF 1.4 header': body.startsWith('%PDF-1.4'),
                'GTS_PDFA1 subtype': body.includes('GTS_PDFA1'),
                'XMP pdfaid:part': body.includes('pdfaid:part>1'),
                'XMP pdfaid:conformance': body.includes('pdfaid:conformance>B'),
                'no JPEG 2000 (/JPXDecode)': !body.includes('/JPXDecode'),
                ...noTransparency,
                ...common,
            };
        case '2u':
            return {
                'PDF 1.7 header': body.startsWith('%PDF-1.7'),
                'GTS_PDFA1 subtype': body.includes('GTS_PDFA1'),
                'XMP pdfaid:part': body.includes('pdfaid:part>2'),
                'XMP pdfaid:conformance': body.includes('pdfaid:conformance>U'),
                'ToUnicode CMaps': body.includes('/ToUnicode'),
                ...common,
            };
        case 'ua1':
            return {
                'PDF 1.7 header': body.startsWith('%PDF-1.7'),
                'GTS_PDFA1 subtype': body.includes('GTS_PDFA1'),
                'XMP pdfaid:part': body.includes('pdfaid:part>2'),
                'XMP pdfaid:conformance': body.includes('pdfaid:conformance>U'),
                'XMP pdfuaid:part': body.includes('pdfuaid:part>1'),
                'pdfuaid extension schema': body.includes('<pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>'),
                'XMP dc:title': body.includes('<dc:title>'),
                'StructTreeRoot': body.includes('/StructTreeRoot'),
                'MarkInfo /Marked true': body.includes('/Marked true'),
                'catalog /Lang': /\/Lang \(/.test(body),
                'DisplayDocTitle': body.includes('/DisplayDocTitle true'),
                'page /StructParents': body.includes('/StructParents'),
                'ToUnicode CMaps': body.includes('/ToUnicode'),
                ...common,
            };
        case 'x3':
            return {
                'PDF 1.4 header': body.startsWith('%PDF-1.4'),
                'GTS_PDFX subtype': body.includes('/S /GTS_PDFX'),
                'GTS_PDFXVersion': body.includes('PDF/X-3:2003'),
                'Info /Title': body.includes('/Title'),
                'Info /Trapped': body.includes('/Trapped /False'),
                'Info dates': body.includes('/CreationDate') && body.includes('/ModDate'),
                'per-page TrimBox': body.includes('/TrimBox'),
                ...noTransparency,
                ...common,
            };
        /* Unreachable — PROFILES gates the flag upfront. */
        default:
            return common;
    }
}

/* Issue #361 — a CFF-flavoured face must embed as CIDFontType0 with its
   bare CFF program (`FontFile3 /Subtype /CIDFontType0C`), never the
   TrueType font type. Applies to the `--native` `cff-*` documents. */
function cffMarkers(pdf) {
    const body = searchableText(pdf);
    return {
        'CIDFontType0 descendant font': /\/Subtype \/CIDFontType0\s/.test(body),
        'FontFile3 /CIDFontType0C program': body.includes('/FontFile3') && body.includes('/Subtype /CIDFontType0C'),
        'no FontFile2 (TrueType) program': !body.includes('/FontFile2'),
    };
}

let structuralOk = true;
for (const doc of exported) {
    const bytes = readFileSync(doc.path);
    const markers = {
        ...structuralMarkers(bytes),
        ...(doc.name.startsWith('cff-') ? cffMarkers(bytes) : {}),
    };
    const missing = Object.entries(markers)
        .filter(([, present]) => !present)
        .map(([name]) => name);
    if (missing.length) {
        structuralOk = false;
        console.error(`[pdf-validate] ${doc.name}: structural FAIL — missing: ${missing.join(', ')}`);
    } else {
        console.log(
            `[pdf-validate] ${doc.name}: structural PASS ` +
                `(${Object.keys(markers).length}/${Object.keys(markers).length} '${profile}' markers)`,
        );
    }
}

/* ---- Issue #327 — one-page size gate (font subsetting) --------------- */

/* Font id → raw file size, from the editor's font registry. */
function registryFontSizes() {
    const publicDir = join(REPO, 'ts', 'public');
    const registry = JSON.parse(readFileSync(join(publicDir, 'fonts.json'), 'utf8'));
    const sizes = new Map();
    for (const font of registry.fonts ?? []) {
        const file = join(publicDir, font.url);
        if (existsSync(file)) sizes.set(font.id, statSync(file).size);
    }
    return sizes;
}

/* The distinct faces a PDF embeds: every `/BaseFont` name with its
   `ABCDEF+` subset tag stripped (the Type0 and CIDFont dictionaries both
   carry it — deduplicated). */
function embeddedFontIds(pdf) {
    const body = searchableText(pdf);
    const ids = new Set();
    for (const m of body.matchAll(/\/BaseFont\s*\/(?:[A-Z]{6}\+)?([^\s/<>()[\]{}%]+)/g)) {
        ids.add(m[1]);
    }
    return [...ids];
}

const SIZE_GATE_RATIO = 0.1;
const registrySizes = registryFontSizes();
let sizeOk = true;
for (const doc of exported) {
    if (doc.pages !== 1) {
        console.log(`[pdf-validate] ${doc.name}: size gate n/a (${doc.pages} pages; one-page documents only)`);
        continue;
    }
    /* `--native` documents name their faces' raw sizes in a sidecar (their
       faces are test-time fonts, not registry entries). */
    const sidecar = doc.path.replace(/\.pdf$/, '.font-sizes.json');
    const fontSizes = existsSync(sidecar)
        ? new Map([...registrySizes, ...Object.entries(JSON.parse(readFileSync(sidecar, 'utf8')))])
        : registrySizes;
    const ids = embeddedFontIds(readFileSync(doc.path));
    const unknown = ids.filter((id) => !fontSizes.has(id));
    if (!ids.length || unknown.length) {
        console.warn(
            `[pdf-validate] ${doc.name}: size gate skipped — ` +
                (ids.length ? `font(s) not in the registry: ${unknown.join(', ')}` : 'no embedded fonts'),
        );
        continue;
    }
    const raw = ids.reduce((sum, id) => sum + fontSizes.get(id), 0);
    const pct = ((100 * doc.size) / raw).toFixed(1);
    const pass = doc.size < SIZE_GATE_RATIO * raw;
    if (!pass) sizeOk = false;
    console.log(
        `[pdf-validate] ${doc.name}: size ${pass ? 'PASS' : 'FAIL'} — ${doc.size} B = ${pct} % ` +
            `of ${raw} B raw font data (${ids.join(', ')}); bound < ${SIZE_GATE_RATIO * 100} %`,
    );
}

/* ---- Issue #360 — the tagged export's size budget -------------------- */

let uaSizeOk = true;
if (profileSpec.baseline) {
    for (const doc of exported) {
        if (doc.baselineSize === undefined) {
            uaSizeOk = false;
            console.error(`[pdf-validate] ${doc.name}: tagging size FAIL — no untagged twin to compare`);
            continue;
        }
        const delta = (doc.size - doc.baselineSize) / doc.baselineSize;
        const pass = delta < UA_SIZE_BUDGET;
        if (!pass) uaSizeOk = false;
        console.log(
            `[pdf-validate] ${doc.name}: tagging size ${pass ? 'PASS' : 'FAIL'} — ${doc.size} B tagged vs ` +
                `${doc.baselineSize} B untagged PDF/A-2u = ${(100 * delta).toFixed(1)} %; ` +
                `bound < ${UA_SIZE_BUDGET * 100} %`,
        );
    }
}

/* ---- Poppler — an independent second reader, where installed ---------- */

function havePoppler() {
    return ['pdfinfo', 'pdftotext'].every((bin) => !spawnSync(bin, ['-v'], { encoding: 'utf8' }).error);
}

let popplerOk = true;
if (havePoppler()) {
    for (const doc of exported) {
        const info = spawnSync('pdfinfo', [doc.path], { encoding: 'utf8' });
        const text = spawnSync('pdftotext', [doc.path, '-'], { encoding: 'utf8' });
        const problems = [];
        if (info.status !== 0 || /error/i.test(info.stderr ?? '')) {
            problems.push(`pdfinfo: ${(info.stderr ?? '').trim() || `exit ${info.status}`}`);
        }
        if (profile === 'ua1') {
            if (!/^Tagged:\s+yes$/m.test(info.stdout ?? '')) problems.push('pdfinfo: not Tagged');
            if (!/^Title:\s+\S/m.test(info.stdout ?? '')) problems.push('pdfinfo: no Title');
        }
        if (text.status !== 0 || !(text.stdout ?? '').trim()) {
            problems.push(`pdftotext: ${text.status !== 0 ? `exit ${text.status}` : 'no text extracted'}`);
        }
        if (problems.length) popplerOk = false;
        console.log(
            `[pdf-validate] ${doc.name}: poppler ${problems.length ? `FAIL — ${problems.join('; ')}` : 'PASS'}`,
        );
    }
} else {
    console.log('[pdf-validate] poppler (pdfinfo / pdftotext) not on PATH — reader cross-check skipped.');
}

/* ---- External veraPDF validation ------------------------------------- */

function findVeraPdf() {
    for (const bin of ['verapdf', 'veraPDF']) {
        const probe = spawnSync(bin, ['--version'], { encoding: 'utf8' });
        if (!probe.error) return bin;
    }
    return null;
}

const localOk = structuralOk && sizeOk && uaSizeOk && popplerOk;
if (veraFlavour === null) {
    console.log(
        `[pdf-validate] veraPDF has no '${profile}' flavour (it validates PDF/A + ` +
            'PDF/UA only) — the structural check above is the final result.',
    );
    process.exit(localOk ? 0 : 1);
}

const veraPdf = findVeraPdf();
if (!veraPdf) {
    console.warn('[pdf-validate] veraPDF not found on PATH — external validation skipped.');
    console.warn(`[pdf-validate] install veraPDF to validate; PDFs are in ${OUT_DIR}`);
    if (strict) {
        console.error('[pdf-validate] FAIL: --strict set and veraPDF is unavailable');
        process.exit(1);
    }
    process.exit(localOk ? 0 : 1);
}

let veraOk = true;
for (const flavour of veraFlavours) {
    console.log(`[pdf-validate] validating with ${veraPdf} --flavour ${flavour}`);
    for (const doc of exported) {
        const run = spawnSync(
            veraPdf,
            ['--flavour', flavour, '--format', 'text', '-v', doc.path],
            { encoding: 'utf8' },
        );
        const report = `${run.stdout ?? ''}${run.stderr ?? ''}`.trim();
        const pass = run.status === 0 && /^PASS\b/m.test(report) && !/^FAIL\b/m.test(report);
        if (!pass) veraOk = false;
        console.log(`[pdf-validate] ${doc.name}: veraPDF ${flavour} ${pass ? 'PASS' : 'FAIL'}`);
        if (report) {
            console.log(report.split('\n').map((line) => `    ${line}`).join('\n'));
        }
    }
}

if (!localOk || !veraOk) {
    console.error('[pdf-validate] FAIL');
    process.exit(1);
}
const claim = profile === 'ua1' ? 'PDF/UA-1 + PDF/A-2u' : `PDF/A-${profile}`;
console.log(`[pdf-validate] PASS — ${exported.length} document(s) conform to ${claim}`);
process.exit(0);
