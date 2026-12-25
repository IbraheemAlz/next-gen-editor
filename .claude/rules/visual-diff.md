---
description: Visual-diff harness rules — Playwright + golden management.
paths:
  - "tools/visual-diff/**"
  - "tests/corpus/**"
  - "ts/src/index.ts"
  - "ts/src/engine.worker.ts"
---

# Visual-diff rules

## Harness setup
- **Playwright with `channel: 'chrome'`** — uses system Chrome, NO 150 MB chromium download.
- `chromium.launch({ headless: true, channel: 'chrome' })`.
- Per-case viewport in `VIEWPORTS` map at top of `tools/visual-diff/run.mjs`:
  - A4 cases (`a4-justified-mixed`, `editing-arabic`, `docx-round-trip`): `595 × 842`
  - Single-glyph + single-word cases (`glyph-a`, `hello-latin`, `hello-arabic`): `400 × 400`
- `VIEWPORT=WxH` env var overrides.
- The harness's canvas has no size in its style: the engine makes it as large as the page (A4: 596 px, 1191 at zoom 2),
  one canvas pixel is one pixel of the picture, and the picture cuts the last, white column. Held at 595 px every A4
  golden had lost the column in its middle (until 2026-12-24).

## Waiting for paint
- **Never use `chrome --virtual-time-budget` alone** for capture. It does NOT wait for real network/WASM I/O — produces blank screenshots.
- Canonical readiness signal: `page.waitForFunction(() => window.__paintIdle === true, { timeout: 15000 })`.
- The worker posts `{ type: 'IDLE' }` after the test-case sequence completes; `index.ts` sets `window.__paintIdle = true` on receipt.

## Golden management
- Goldens live in `tools/visual-diff/golden/<case>.png`. Committed.
- `UPDATE=1 node run.mjs <case>` regenerates and overwrites the golden.
- **Every regeneration MUST be eyeballed** in the diff before merging. The harness only confirms reproducibility, not correctness.
- Tolerance: `0.02` (2 %) default; per-case override via 2nd CLI arg.

## Test-case routing
- `?test=<case>` query param hides UI chrome (status div, page padding) so the canvas is the only content captured.
- The worker switches on `testCase` to decide what to render. Which faces a case is set in says
  `ts/src/harness/case-faces.ts`, by their ids in the shell's own `fonts.json` (issue #490): Latin alone unless the case
  is listed there. There is no `interactive` case: the editor never takes this path.
- Adding a new case: (1) register viewport in `run.mjs` `VIEWPORTS` map; (2) add case in `engine.worker.ts` switch (and its faces, if it needs more than the Latin one); (3) add case in `canvasSizeForCase()` if A4; (4) list the name in `tools/visual-diff/expected-cases.json` (issue #698 - the farm's contract: a listed case with no golden, a golden that is not listed and an empty run are all hard failures); (5) run `UPDATE=1` to seed golden (eyeball it).

## Console error filtering
- Filter `Failed to load resource` errors — these are browser auto-fetches (`/favicon.ico`) not page errors.
- Real `pageerror` events fail the test.

## CI thresholds
- Tier A (deterministic): 100 % pass rate, ≤ 0.5 % per-case diff.
- Tier B (LibreOffice parity, Phase 3+): ≥ 80 % pass rate, ≤ 2 % per-case diff.
- Tier C (Word parity, best-effort): ≥ 60 % pass rate, ≤ 5 % per-case diff.

Phase 1 PoC ships with all 6 cases at **0.000 % diff**.

## Expected cases + failures that stay visible (issue #698)
- `tools/visual-diff/expected-cases.json` lists the cases per renderer (`canvas2d`, `vello`). `node tools/visual-diff/run.mjs --check-manifest` (no browser, run first in CI) checks BOTH lists against `golden/` and `golden/vello/`: present, decodable PNG, the case's `VIEWPORTS` size, nothing unlisted. This is the only CI check the 4 Vello goldens get (no GPU runner).
- **Vello pictures need a real GPU (issue #606).** Chrome's software adapter
  (`--enable-unsafe-webgpu --use-webgpu-adapter=swiftshader`) starts Vello and takes its fourteen submits, but none was
  done before the browser gave the device up (36 to 73 s, 2026-12-25; in a window, with ANGLE's software driver and
  without the watchdog alike): the page stays blank. Without an adapter Canvas2D paints, whose picture is within any
  tolerance of Vello's: `run.mjs` refuses a picture painted by the other renderer.
- Under `CI` a missing golden is never created (only `UPDATE=1` writes goldens).
- `qa-harness` is `continue-on-error`, so a red job leaves the workflow green. Each harness step therefore writes a job-summary section and a red `::error` annotation (`tools/lib/ci-report.mjs`; the farm also writes its per-case table), the harness steps are themselves `continue-on-error` (a visual-diff failure no longer skips pdf-validate), and the closing "QA verdict" step fails the job naming every failed harness. The job is still non-blocking.
