# CLAUDE.md — engineering DNA

Booting into this repo? Read this first. Everything below is a learned-the-hard-way invariant from Phases 1–4. Don't relitigate without a measurement that contradicts it.

## Project management: GitHub Issues is the single source of truth

**GitHub Issues is the absolute single source of truth for all project
management** — bugs, missing features, and technical debt. Do not create,
maintain, or read local markdown files for backlogs, roadmaps, or missing
features. Rely exclusively on the `gh` CLI (`gh issue list`, `gh issue
create`, `gh issue view`) for querying and creating tasks.

This repo used to carry a set of hand-maintained backlog/tracker docs under
`plans/` (`BACKLOG.md`, `CONSOLIDATED_MASTER_BACKLOG.md`,
`UI_SURFACE_MAPPING.md`, `DEFERRED_FEATURES_TRACKER.md`,
`LEGACY_BACKLOG_PLAN.md`, `CORE_SPRINTS_PLAN.md`, `SUPPORTED_FEATURES.md`).
These were deleted (2026-07-03) and their content migrated to GitHub Issues
to stop tracking from fragmenting across the repo and the issue tracker.
The historical narrative below (phase-by-phase what-shipped-when) is kept
because it's project history, not an open backlog — but any *currently
open* gap belongs in `gh issue list`, not a new markdown file. The
remaining `plans/*.md` docs (`PHASE_*.md`, `MASTER_PLAN.md`,
`OOXML_ROADMAP.md`, `UX_BEHAVIOR_SPEC.md`, `ECMA_376_COMPLIANCE_AUDIT.md`)
are architecture/spec/behavior references, not backlogs, and stay.

**Phase status:** Phases 1 (PoC), 2 (worker bridge + memory), 3 (canvas rendering + native RTL), and 4 (headless UI shell — Solid.js, pointer + IME input, accessibility) are **complete**. Phase 5 (`PHASE_5_HARDENING_RELEASE.md`) — the **engineering** deliverables (D5.1–D5.5 QA harnesses + fuzzing, D5.7 telemetry, D5.8 release pipeline) are **complete**. Twelve post-`beta.1` backlog / tech-debt sprints then closed the bulk of the old backlog doc (since migrated to GitHub Issues) — rich-text decorations + faces (with faux bold / italic on both Canvas2D and Vello), Kashida ink, incremental relayout, typography, `.docx` interoperability, the Vello/WebGPU activation, fine-grained accessibility deltas, the inline IME preview, and the core arrow-key / multi-click / select-all navigation layer (cut `v0.5.0-beta.3`). The "Monaco Standard" SDK split (`packages/`) and the Sprint 1–14 (UI Edition) waves followed — the `@nge/ui` shelf (zoom, images, revisions, comments, page setup, ruler, Dev HUD) plus viewport-culled lazy pagination (`LazyLayoutState` + `Command::ExpandLayout`), cut `v0.6.0-beta.2`; the newest cut is `v0.7.0-beta.1` (2026-12-25). D5.6 (external security audit), D5.9 (operator runbook) and D5.10 (Arabic typography sign-off) are human / external deliverables still pending — this is a **beta**, not the final MVP.

---

## Architecture (non-negotiable)

- **Rust → WASM core.** Engine lives in `crates/engine-wasm/`. No vendored binary blobs, ever. If a feature requires C++, vendor the **source** under `vendor/` and build it in CI.
- **Headless UI.** No `iframe` as the editor (the one throw-away frame is the hidden one File > Print loads its PDF into, issue #849). The TypeScript shell owns the canvas, the worker, and the DOM chrome. The engine never touches the DOM.
- **Single dedicated Web Worker.** WASM is loaded exactly once in `ts/src/engine/engine.worker.ts`. `OffscreenCanvas` is `transferControlToOffscreen()`-ed at INIT and never re-transferred — that call is one-shot per element, so crash recovery swaps in a **fresh** `<canvas>` element.
- **Cross-origin isolated.** Vite dev and prod serve with `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`, `Cross-Origin-Resource-Policy: same-origin`. SAB depends on this; check `self.crossOriginIsolated` on boot.
- **Memory budget.** Compressed WASM artifact ≤ **15 MiB** (CI gate). Initial WASM heap 64 MiB, max 2 GiB (linker flags). Per-worker soft budget ≤ 256 MiB on a 50-page document.

## Toolchain (pinned and load-bearing)

- Rust **1.95.0** via `rust-toolchain.toml`. Do not bump without verifying every crate's MSRV.
- Targets: `wasm32-unknown-unknown` + native.
- `wasm-pack` via **Homebrew** (`brew install wasm-pack`).
- `wasm-opt` is invoked automatically by `wasm-pack build --release`.
- `pnpm` for TS. Node ≥ 22.

### `.cargo/config.toml` rules

- **Do not** set `[build] target = "wasm32-unknown-unknown"` at the global level. That breaks `cargo check --workspace` on native tooling.
- **Do** set `[target.wasm32-unknown-unknown] rustflags = [...]` for wasm-specific linker args.
- Stack size on modern `wasm-ld`: pass as **two** args, `-z` then `stack-size=N`. The old `--stack-size=N` form is rejected.
- SIMD-128 + bulk-memory + mutable-globals + sign-ext + nontrapping-fptoint are on.

### Build profile

- `[profile.release]`: `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- **Do not use `lto = "fat"`** for the wasm artifact. `compiler-builtins` ships precompiled object files for intrinsics that aren't LLVM bitcode; fat LTO rejects them.

## Workspace layout

```
crates/
  bridge/         RPC Command/Event types (serde + tsify-next)
  engine/         Pure-Rust document model (engine::Vector) + UndoStack + style spans
  engine-wasm/    #[wasm_bindgen] surface; orchestrates everything
  text-pipeline/  fonts + FontStack + shape + bidi + line_break + justify + script
  layout/         hierarchical box model (PageBox→ParagraphBox→LineBox→VisualRun)
  render/         backend-agnostic DisplayList; Canvas2D + Vello backends; DirtyTracker
  format-docx/    .docx reader (zip + quick-xml) + writer (preserves siblings)
  format-doc/     legacy .doc (Word 97-2003) read-only importer (issue #567, see .claude/rules/doc-import.md)
  format-pdf/     PDF export (pdf-writer) — box tree + subset font embedding
ts/               Vite + TS shell, worker, EngineClient, event log, e2e suite
packages/         pnpm workspace — Monaco Standard SDK split (post-beta.3)
  core/           @nge/core — Locked Surface + Headless API (Solid.js primitives)
  ui/             @nge/ui — default UI components (vanilla CSS, .nge-* prefix)
tools/
  visual-diff/    Playwright + pixelmatch golden farm (tiered, D5.1)
  memory-profile/ engine + JS heap snapshot harness (D5.2)
  perf/           cold-start + insert-latency + open-doc harness (D5.3)
  pdf-validate/   veraPDF PDF/A-1b validation harness (D5.4)
  perf-fixtures/  generates the synthetic perf .docx load files
  shape-regression/  rustybuzz output snapshots
  roundtrip/      .docx open → edit → save → byte-diff harness
fuzz/             cargo-fuzz crate, own workspace (D5.5)
```

## Topic rules (`.claude/rules/`)

Each file is loaded when a file it is about is read; read it yourself before you design in its area.

- `session-and-recovery.md`: Event log, crash recovery, unsaved work, tabs
- `saving-and-carets.md`: Caret, clicks, keys, selection, undo
- `pictures.md`: Pictures, shapes, formulas as objects
- `clipboard-and-links.md`: Clipboard, HTML, links
- `text-model.md`: Text, characters, styles, formatting commands
- `equations.md`: Equations: typing, changing, their size and colour (issues #898 / #1027 / #899)
- `formatting-marks.md`: Formatting marks (issue #1261)
- `lists-and-dates.md`: Lists, numbers, date fields
- `tab-stops.md`: Tab stops of styles and paragraphs
- `tables.md`: Tables
- `files-and-pages.md`: File menu, printing, export notes, page setup, find
- `accessibility.md`: The accessibility mirror
- `e2e.md`: Browser tests
- `qa-harnesses.md`: Fuzzing, memory, performance and picture harnesses
- `doc-import.md`: Legacy `.doc` import (issue #567)
- `docx.md`: `.docx` round-trip rules
- `interface-language.md`: The interface in English and Arabic (issue #454)
- `own-fonts.md`: Fonts inside a document, font files of one's own (issues #1306 / #1307)
- `page-numbers.md`: Page numbers (issues #1050 / #1051 / #784)
- `performance.md`: Speed of long documents (issues #922 / #870 / #829)
- `phonetic-guides.md`: The small text over a word, ruby (issue #1189)
- `render.md`: Render / layout rules
- `review.md`: Review mode (issues #47 / #67 / #368 / #830 / #967 / #867)
- `ribbon.md`: Ribbon rules
- `rust.md`: Rust / WASM rules
- `sdk-architecture.md`: SDK + UI architecture rules
- `sections-and-notes.md`: Breaks, sections, notes
- `typescript.md`: TypeScript / browser rules
- `visual-diff.md`: Visual-diff rules

## Crate / dep conventions

- **`tsify-next`**, not `tsify` (original unmaintained since 2022). `default-features = false, features = ["js"]`.
- **`unicode-bidi`**, not `icu_bidi` (icu_bidi is not on crates.io at version 1.5).
- **`serde_bytes`** + `#[tsify(type = "Uint8Array")]` for `Vec<u8>` fields that must travel as binary. Without this, serde-wasm-bindgen rejects `Uint8Array` with `invalid type: byte array, expected a sequence` and falls back to a 4-8× heap-inflated number array.
- Bridge command/event enums **always** carry `#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]`. TS sees `{ type: "INSERT_TEXT", ... }`.
- **Every `Command` variant is classified once, in `crates/bridge/src/meta.rs`** (issue #342 — `command_meta!`, no wildcard, pinned to `EXPECTED_VARIANT_COUNT`): `logged` (the worker's event-log filter), `read_only` (`EngineClient.writesInFlight` / `writeEpoch`), `new_document` (the #268 pinned-snapshot set), `story` (the engine's `story_gate`), `status` (`Implemented` / `Partial { issue }` / `Stub { issue }`). Never re-add a hand-kept command list in the worker, the client or the engine. A bridge change regenerates `packages/core/src/commandMeta.generated.ts` (`NGE_UPDATE_COMMAND_META=1 cargo test -p bridge`; `cargo test` fails while it is stale) and classifies the variant in `packages/core/src/facadeMap.ts` (tsc refuses a facade method that dispatches a `Stub`).
- Workspace member `Cargo.toml`s inherit via `.workspace = true` for `version`, `edition`, `license`, `rust-version`. Don't duplicate.
- **let-chains** (`if let X && let Y`) are available (Rust ≥ 1.88; toolchain 1.95).

## TS / browser conventions

- TS strict, `noUncheckedIndexedAccess`, `noImplicitOverride`, `exactOptionalPropertyTypes`.
- `tsify-next` renders `Option<T>` as `T | undefined`. Pass **`undefined`**, not `null`, from TS.
- `web-sys 0.3.98+`: `set_fill_style_str(&str)`, not the deprecated `set_fill_style(&JsValue)`.
- Worker boot via wasm-pack `--target web` output. `init({ module_or_path: new URL(...) })` — the bare-URL form is deprecated.
- Worker ↔ main RPC: the production path is **`EngineClient`** (`ts/src/engine/engine-client.ts`) — `id`-routed `{ id, cmd }` requests, `{ id, ok, evt }` replies, a `pending` map, `subscribe()` for unidirectional events (the a11y tree rides this). The Phase-1 `{ type: 'COMMAND', id, cmd }` / `{ type: 'COMMAND_RESULT', id, event }` harness path still lives in the worker (visual-diff `?test=` cases only), driven by `ts/src/harness/visual-diff.ts`. Expose `window.__dispatch` for tests — but only through `ts/src/dev-hooks.ts` (issue #340, see "Live validation hooks" below); never assign engine handles to `window` unconditionally.
- Hidden `<textarea>` (`components/HiddenInput.tsx`) is the only legitimate text-input source. `beforeinput` is the canonical event; when `e.isComposing` is set, defer to the composition handlers.

## Phase 2 — worker bridge, event log, crash recovery

- **`EngineClient`** (`ts/src/engine-client.ts`) is the typed main-thread RPC layer: spawns the worker, matches replies by `id`, exposes `dispatch` / `subscribe` / `recover`, and `loadFont` / `openDocument` (which pass byte buffers as `Transferable`s — zero-copy).
- **Worker dual-protocol** (`ts/src/engine/engine.worker.ts`): the `EngineClient` `id`-routed path and the Phase-1 `?test=` visual-diff harness path coexist; a worker instance only ever sees one. The interactive editor uses `EngineClient`; `harness/visual-diff.ts` keeps the harness path alive for the `?test=` goldens.
- **Bridge schema** is split across `crates/bridge/src/{common,command,event}.rs`. Every layer landed **additively**: §4–§5 on the Phase-1 PoC subset, then Phase 4's pointer / IME / clipboard / a11y commands on §4–§5 (see the Phase 4 section). The discipline is permanent — extend, never break a consumer.
- **IndexedDB event log** (`ts/src/event-log.ts`): one `engine-log` DB; stores `commands` / `snapshots` / `meta` / `packages`; snapshots pruned to the newest 3. Snapshots are persisted **detached** (issue #212, `Command::Snapshot.detach_package`): an opened `.docx`'s retained source package (#134) is stored once per document in `packages` under its content key (`Event::Snapshot.package_hash` — `sha256-<hex>` since issue #269, snapshot format v2; the v1 `pkg-<len>-<fnv>` key and FNV media references are still accepted on restore for one release), handed back on `Command::Recover.package`, and garbage-collected when no retained snapshot names it — a missing/mismatched package falls back to the minimal-package writer. The worker logs **off the critical path** — `handleClientCommand` posts the RPC reply *before* `logCommand()` runs (D2.8 backpressure; sustains 1000+ cmds/s).
- **Crash recovery**: a WASM trap (`/RuntimeError|unreachable/`, as a rule an uncaught error of the worker) → worker posts `{ trap: true }` with the rows it had not stored + `self.close()` → `EngineClient.onTrap` rejects pending + fires the UI `onCrash` callback → `App` bumps the `canvasGen` signal, remounting `EditorCanvas` with a fresh `<canvas>`, and calls `recover()` → respawn + `Command::Recover` with the log and what only the page still had (`log-tail.ts`, issue #98: a crash costs the key it happened in; keys pressed meanwhile wait). `loadRecoveryLog` returns every retained snapshot (newest first, then the snapshot-less base) + the command rows + `lastSeq`, so the recovered worker resumes `logSequence` (never restarts at 0) and falls back to an older snapshot when the newest will not restore (issue #241). Pruning only ever drops commands at or before a *pruned* snapshot, in the same transaction — never without a retained snapshot — so every retained snapshot keeps its full tail. Issue #268 — candidates are **scored**, not just tried until one restores: full tail + package present > full tail with its package lost (`Event::Recovered.package_lost` — since issue #314 a package hash counts as stored only once its `packages` transaction commits and is cleared on failure, so a snapshot can no longer name a package that was never written; the fallback stays for logs written before #314) > the pinned base alone > nothing, and `RecoveryInfo` reports `packageFallbacks` / `packageLost` / `pinnedBase` / `tailDropped` (+ `rendererDowngraded` / `baseSnapshotAt` / `cause`). Issue #315: every *degraded* recovery (tail dropped, log truncated, package lost, renderer switched) is shown to the user by the `@nge/ui` `RecoveryBanner` (`role="alert"`, dismissible, says what was lost and what to do), mirrored in Dev HUD rows and carried on the telemetry `CRASH` sample as additive `bridge::RecoveryFlags`; a recovery that lost nothing stays silent. Each document's first snapshot is **pinned** (`meta` row `pinned`, re-pinned after `OPEN_DOCUMENT` / `LOAD_DOCX` / `RENDER_PAGE`): exempt from pruning (its tail is not), so an all-but-pinned-unreadable log restores the document as of that snapshot instead of losing it.
- **e2e suite**: `ts/e2e/*.spec.ts` + `ts/playwright.config.ts` — `@playwright/test` with `channel: 'chrome'` (system Chrome, no download); `webServer` auto-boots Vite. Run: `pnpm exec playwright test` from `ts/`.

## Phase 3 — rendering, RTL, box model

- **Hierarchical box model** (`layout/boxes.rs`): `PageBox → ParagraphBox → LineBox → VisualRun → PositionedGlyph`. Every box's `origin` is parent-relative; the renderer accumulates origins down the tree. `layout_paragraph` owns all geometry — line stacking and the alignment offset are baked into `LineBox.origin`, so the renderer is a pure traversal.
- **ICU 2.x** — `icu_segmenter` / `icu_properties` bumped 1.5 → 2.2; `LineSegmenter::new_auto` now takes `LineBreakOptions`.
- **Kashida** (`text-pipeline/justify_kashida.rs`, `layout/src/kashida.rs`): only where `w:jc` is `lowKashida` / `mediumKashida` / `highKashida`; which joints open, in which turn and how far is read from Word's own PDFs (issue #1271, `.claude/rules/render.md`).
- **FontStack** (`text-pipeline/fonts.rs`, §13.A): per-script font fallback. `build_line` segments runs by BiDi level × script × style span. Issue #472: the per-script default is an explicit priority (`FontStack::with_priority`, declared by the shell's `fonts.json` `defaults_by_script` via `Command::SetFontPriority`, mirrored by `tools/harness-fonts`), not whichever covering face sorts first by id — see `.claude/rules/render.md`.
- **Rich text** — `engine::Paragraph` carries `Vec<StyleRun>` style spans; `Command::ApplyFormatting` applies font-size + colour, plus bold/italic/underline **flags** stored on `SpanStyle` in Phase 4 (rendering of bold/italic faces + underline strokes was deferred at the time — shipped later, see "Where the deferred work landed" below).
- **PDF export** (`format-pdf`, D3.7): box tree → single-page PDF, Y-axis inverted, full `Type0`/`CIDFontType2` font embedding. Not PDF/A-1b at the time — strict PDF/A-1b shipped later (D5.4, see below).
- **DirtyTracker** (`render/dirty.rs`, D3.8): bounding-rect invalidation; `render_canvas2d` clips fills/strokes and culls off-region glyph runs (`put_image_data` ignores the canvas clip).
- **Canvas2D is the renderer of every session** (issue #233). Vello/WebGPU runs only where somebody chose it (`EngineClient.setRenderer('vello')`, a dev surface: `INIT.probeGpu`), never because a browser offers WebGPU: it draws the first page only and no pictures. Headless Chrome has a software adapter for tests: `--enable-unsafe-webgpu --use-webgpu-adapter=swiftshader`.

## Phase 4 — headless UI shell

- **Solid.js shell.** `ts/src/index.tsx` is the entry: a `?test=<case>` query routes to the preserved visual-diff harness and never mounts Solid; otherwise it mounts `App.tsx`. Built with `vite-plugin-solid`. `ts/src/` is split into `engine/`, `components/`, `input/`, `state/`, `styles/`, `harness/`.
- **`EditorCanvas`** (`components/EditorCanvas.tsx`) owns the `<canvas>` and `transferControlToOffscreen()`s it once. Crash recovery is a Solid remount: `App` bumps a `canvasGen` signal, `<For each={[canvasGen()]}>` disposes the dead `<canvas>` and mounts a fresh one. The canvas carries **no `tabindex`** — a focusable canvas steals focus from the hidden textarea.
- **The engine owns the selection.** It holds `selection` (anchor + caret) and `composition` state; every interactive edit is caret-relative, advances the engine caret, and emits `SelectionChanged`. The worker queue serializes commands, so a stale UI-side caret never misplaces text — fast typing and async clipboard stay correct. This is *the* invariant that makes the UI race-free.
- **Hit-testing** (`engine-wasm`): `document_geometry` flattens the box tree into per-line `CaretSlot`s (absolute x ↔ source byte), inverting the renderer's coordinate walk. pixel→logical, logical→caret-rect, and selection rects all go through it. Selection rects are per-line bounding boxes at the time (discontinuous BiDi rects shipped later, see "Where the deferred work landed" below).
- **Content controls work like Word's (issue #862; the old form fields: #275 / #448).** `SelectionChanged.control` (`ControlState`: kind and value, title, range, rects, locks, look) says which control the selection is in; `Command::SetControlValue { at, value }` ticks, chooses or sets a date, one undo step, nothing when nothing changes. `engine-wasm/src/content_controls.rs` holds every rule for values and typing, `control_gate.rs` right behind the protection gate the locks of every other command (issue #1045, `docx.md` "Locks"): a placeholder is one object (`widen_over_placeholders` in `store_selection`) that goes with the first character and is back, selected, in the edit that empties the control (`settle_controls`); the arrows and a click stop ON a check box, Space ticks it; locks and controls that take no typing answer a typed error (`ControlContentLocked`, `ControlLocked`, `ControlNotTypable`) the toast words, and the formatting buttons go through `protectionRefusal` too. A link command asks about the text it changes, not about the caret (`control_link_gate`); Replace says why, Replace All counts what it left (`replaced.skipped`); a match never lies across a control's boundary and a prompt is no text (`engine::content_control::search_walls`, #845). A new command says what it changes with its `.reach(..)`; one that puts content at the caret joins `insertion_range`. A click ticks through a SECOND command: when the button comes up without a drag, `pointer.ts` sends `SET_CONTROL_VALUE` without a place, and the engine ticks the box the press hit, if it hit one (issue #1490); a selection command never edits the document. `@nge/ui` `ContentControls` (one per page) draws the frame, the title tab, the list and the calendar (`controlCalendar.ts`, Hijri with it); `aria-hidden` frame, the state in words in its live region. e2e: `content-controls.spec.ts`, `form-fields.spec.ts`; native: `content_controls_tests.rs`, `form_field_tests.rs`.
- **Caret / selection / a11y are DOM overlays**, not canvas-drawn — `CaretOverlay`, `SelectionOverlay`, and a visually-hidden `AccessibilityTree` (`role="document"`, one `<p dir>` per paragraph, `<span>` per style run; the browser's UAX-#9 handles BiDi for the screen reader). The worker broadcasts an `AccessibilityTreeDelta` (changed-paragraph patches) after every doc mutation (fine-grained deltas shipped in Phase 5, see below). Engine geometry is device-px; overlays divide by `devicePixelRatio`.
- **Schema growth (additive).** Phase 4 added the `HitTest`, `SelectWordAt`, `DeleteAtCaret`, `RequestAccessibilityTree`, `GetSelectionAsClipboard`, `PastePlain` commands; the `HitResult` and `ClipboardPayload` events; the `Point` type; and `can_undo`/`can_redo` on `SelectionChanged`. The dead `AccessibilityTreeChanged` + `A11yDelta`/`A11yNode` were repurposed (the event now carries `A11yTree`) — done only because they had zero consumers.

## Phase 5 — hardening, QA harnesses, telemetry, release

The Phase 5 **engineering** work is complete (`v0.5.0-beta.1`). D5.6 / D5.9 /
D5.10 are external/human sign-offs, not code.

- **PDF/A-1b (D5.4).** `format-pdf` emits true PDF/A-1b for `PdfProfile::A1b`;
  `crates/format-pdf/build.rs` synthesizes the sRGB ICC profile — no binary
  blob in the tree. `tools/pdf-validate` is the veraPDF harness.
- **Telemetry (D5.7).** Schema in `crates/bridge/src/telemetry.rs`; the UI
  collector `ts/src/state/telemetry.ts` batches samples and `console.log`s
  them every 60 s — a **mock** transport (no live collector for the MVP).
- **Release pipeline (D5.8).** `.github/workflows/release.yml` is
  tag-triggered (`v*`): builds the WASM artifact + static site + SBOM and
  publishes a GitHub Release, but only after its `ci` job (issue #691: ci.yml
  reused through `workflow_call`, so the tagged commit runs the same blocking
  `rust-lint` / `rust-native` / `wasm` / `e2e` gates as `main`) is green. Cosign signing is a
  commented-out stub. Before the tag: the version in `Cargo.toml`, the four `package.json`, both `Cargo.lock`s,
  `README.md` and `ts/public/about.html`. After it: notes written by hand (`gh release edit <tag> --notes-file`).

## SDK architecture — the "Monaco Standard" (post-`beta.3`)

The shell is split into a headless SDK + an isolated default UI, following the
Monaco Editor's "Locked Surface with Headless Controls" precedent. The split is
**load-bearing**: violations are never acceptable shortcuts.

- **`pnpm` workspace** at the repo root. `pnpm-workspace.yaml` globs
  `packages/*`, `ts`, `tools/*`. Inter-package deps use `workspace:*`.
- **`@nge/core`** (`packages/core/`) — the Locked Surface + Headless API.
  - Contains: `EditorSurface` (owns `<canvas>` + hidden `<textarea>` +
    `transferControlToOffscreen` lifecycle), `EngineProvider` (Solid
    context), `createEditorCommands` (typed facade over `dispatch`),
    `createEditorState` (Solid signals derived from engine events).
  - Re-exports every bridge type (`Command`, `Event`, `TextAttrsPatch`,
    `BridgeCellBorders`, `InsertSide`, `PageOrientation`, `ListKind`,
    `ParagraphStyleId`, `STYLE_PRESETS`, …). Downstream UI imports
    **only from `@nge/core`** — never from `crates/engine-wasm/pkg`.
  - Built with **Solid.js primitives** (`createSignal`, `createEffect`,
    `onCleanup`, `useContext`). No React patterns.
- **`@nge/ui`** (`packages/ui/`) — the default UI shelf.
  - Strict **`.nge-*` CSS namespace prefix** on every selector.
    Theme variables on `:root` / `.nge-root` (e.g. `--nge-color-primary`,
    `--nge-space-3`, `--nge-radius-md`). Sibling `Component.css`
    imports per component.
  - **Zero Tailwind. Zero Shadcn. Zero external UI libraries.**
  - Modals use `solid-js/web` `<Portal>` (escapes the canvas z-index).
- **Framework rule.** The shell is **Solid.js** (`vite-plugin-solid`,
  `jsxImportSource: "solid-js"`). Default to Solid primitives, never
  React hooks / lifecycle. The existing `ts/src/App.tsx` is Solid; the
  SDK packages are Solid; downstream code is Solid.
- **Migration anchor.** `ts/src/sdk-bridge.tsx` wires the concrete
  `EngineClient` (still living in `ts/src/engine/`) into
  `EngineProvider` and mounts the `@nge/ui` shelf. Eventually
  `EngineClient` moves into `@nge/core`; that refactor is a separate
  PR.

## Clean-room reference protocol (load-bearing, legal)

Copyleft competitor source (OnlyOffice AGPL, LibreOffice MPL) is cloned for
*study* at `/data/code/reference/` — **outside** this repo. The full protocol
is `plans/cleanroom/PROTOCOL.md`. The hard rules:

- **The implementing context never opens any file under
  `/data/code/reference/`.** Only dedicated Reader subagents do, and their
  sole output is a sanitized methods memo (ideas, math, prose, paths-as-
  pointers — never code, identifiers, constants, or case-ordering).
- Never copy/symlink/commit anything from the reference trees into this repo.
- Reader memos live in `plans/cleanroom/` and pass a leakage review before
  use. Feature indexes: `plans/cleanroom/{onlyoffice,libreoffice}.yaml`.
- Copyleft study is the last resort — spec / UAX / literature / permissive
  code / black-box diffing come first (preference order in PROTOCOL.md).

This project is `MIT OR Apache-2.0`; the wall is what keeps it that way.

## "Honest UX" discipline — never ship Phantom UI

If an engine path is stubbed, missing, or partial, the UI must **visibly
gate** the affordance. Three discipline rules, in priority order:

1. **No silent dead buttons.** A button that dispatches into a
   `phase3_stub` / `Event::Error` path must render `disabled` with an
   amber **"Engine pending"** badge (the snippet is in `.claude/rules/
   sdk-architecture.md`). The badge element carries
   `data-nge-command="<WIRE_NAME>"` + `data-nge-pending-issue="<n>"`
   matching the command's `bridge::meta` status — `tools/parity`
   (issue #342) fails CI on a badge without them, a badge that
   disagrees with meta, a `Partial` with no badge, or a `Stub` exposed
   on the facade or in the UI.
2. **Log the gap immediately.** When you discover a missing core
   feature, a pragmatic workaround, or tech debt outside the current
   sprint's scope, use the `gh-issue-logger` skill (`/gh-issue-logger`)
   **before** concluding your turn. The skill enforces the issue
   format and label discipline.
3. **Surface the wire shape, not the user wish.** When the spec calls
   for a command the bridge does not have, audit the bridge first
   (`grep crates/bridge/src/`). Surface the gap via `AskUserQuestion`
   before writing speculative Rust. Memory rule
   [[feedback_pragmatic_scope]] is load-bearing.

The standing backlog of "engine pending" issues lives in the GitHub
Issues tracker — labels `core-engine` / `ui` / `enhancement` /
`tech-debt`. Each Sprint X (UI Edition) JSDoc note that says "see Core
Engine backlog" references a real issue.

## Validation (CI gates, all -D warnings)

- `cargo fmt --all -- --check` clean.
- `cargo fmt --manifest-path fuzz/Cargo.toml -- --check` clean (issue #412 —
  `fuzz/` is its own workspace, so `--all` does not reach it).
- `cargo clippy --workspace --all-targets -- -D warnings` clean.
- `cargo test --workspace` (native unit tests), **plus** `cargo test -p
  engine-wasm --features fuzz-native` (issue #321): the bridge-level tests
  that drive real `Command`s through `Engine::apply` natively
  (`fuzz_native_surface_drives_engine_end_to_end`, the two `OpenDocument.defaults`
  bridge tests) are `cfg`-gated on that off-by-default
  feature, so `--workspace` alone collects 0 of them. CI's `rust-native`
  job runs it and fails when one of the gated tests did not run (`tools/lib/gated-tests.mjs`).
- `wasm-pack test --headless --chrome crates/engine-wasm` (browser unit tests).
- `wasm-pack build --release` then assert artifact `< 15728640` bytes.
- `cargo run -p shape-regression --release` — 0 failed on the corpus.
  **CI-enforced since issue #287** (`rust-native`, ~4 s warm).
- `cargo run -p roundtrip --release` — PASS, and `-- --fixtures` (47
  fixtures). **CI-enforced since issue #287** (`rust-native`, ~40 s warm +
  <1 s); the step tees its output to `roundtrip-dump/*.log`, uploaded as the
  `roundtrip-dump` artifact on failure (the harness has no separate
  diff-file dump — its `FAIL:` line carries the inline diff).
- `tools/visual-diff` on the goldens — every case ≤ **2 %** pixel diff (most cases 0.000 %).
- **Timing budgets live in `tools/perf`, never in the blocking e2e suite**
  (issue #425). A wall-clock assertion in Playwright fails under machine load
  with the code unchanged (`boot.spec.ts` once read 717 ms at load 43-58).
  `ts/e2e/boot.spec.ts` is a smoke (`__bootMs` / `__engineReady` reported);
  the D2.1 worker-boot < 500 ms gate is `workerBootMs` and the D2.4 50 MB SAB-transfer < 50 ms gate is `sabTransferMs` (issue #452; `sab-transfer.spec.ts` is a functional smoke) in
  `node tools/perf/run.mjs --strict`, alongside cold start, insert p95 and
  `commandBurstMs` (1 000 commands sent at once, issue #956).
- `pnpm -r test` (issue #332) — the TypeScript **unit** tests: `vitest`
  (pinned, workspace root dev dep; shared node-environment config in
  `vitest.shared.ts`, **no jsdom** — a module under test must not touch
  the DOM), `fake-indexeddb` for `ts/src/engine/event-log.ts`, a scripted
  fake `Worker` for `EngineClient`. Tests sit beside the code
  (`*.test.ts`, `src/**` of `ts/`, `packages/core`, `packages/ui`) and run in
  about a second. Pure TS logic (event-log scoring / pruning / package GC /
  the #314 write-confirm, the #333 retry schedule, `recoveryNotices()`,
  `nextCleanState`, `devHooksEnabled` / `resolveTelemetryEndpoint`) is
  tested here, **not** through Playwright; the e2e suite keeps what needs a
  real browser + the wasm engine. `engine.worker.ts` imports the wasm
  engine and cannot be loaded by vitest: extract a pure decision into its
  own module (as `retry-schedule.ts`) to unit-test it. CI runs it as the
  `unit` step of the `e2e` job, behind `pnpm -r tsc` and before Playwright.
- `pnpm exec playwright test` (from `ts/`) — the full e2e suite in `ts/e2e/`
  all green: about 900 tests, 8 minutes with `--workers=4` (the config's local
  default is one worker, because many checkouts share a machine).
  **Blocking since issue #230**: `ci.yml`'s `e2e` job reuses the `wasm`
  job's build (`actions/upload-artifact` / `download-artifact` of
  `crates/engine-wasm/pkg` — TS imports it by relative path, no npm
  indirection, so no Rust toolchain / wasm-pack rerun), ensures
  `google-chrome-stable` is present (`channel: 'chrome'` — no Playwright
  browser download), then runs `pnpm exec playwright test --reporter=line`
  with `CI=true`; `ts/test-results/` uploads on failure. `playwright.config.ts`
  sets `retries: process.env.CI ? 1 : 0` — a rare cold-Vite-dep-cache flake
  observed once locally ("Execution context was destroyed" mid-`evaluate`),
  not a mask for a repeatable failure (what passed only on the retry is named
  in a warning and in the job summary); local runs stay retry-free.
- `cargo run -p parity --release -- --verify-issues` (issue #342) — the
  Command parity matrix (`bridge::meta` × facade map × UI badges × e2e ×
  fuzz) into the `rust-native` job summary; its floor also runs as
  `parity`'s unit tests in `cargo test --workspace`. Issue #693: the e2e
  column is two — `e2e-any` (a wire-name literal anywhere in `ts/e2e`, floor
  45) and `e2e-non-raw` (a literal that is neither a `dispatch(...)` argument
  nor a `type:` command-object value, `scan_e2e_literals`). Neither measures
  the user-facing path (a key / pointer / `burst` driven command has no
  literal); that needs the shell-origin command trace of issue #724.
- `cargo clippy --manifest-path fuzz/Cargo.toml --all-targets -- -D warnings`
  (issue #437) — the fuzz crate is its own workspace, so the workspace clippy
  run never lints it; `ci.yml`'s `rust-lint` job runs this as its own step.
- `cargo check --manifest-path fuzz/Cargo.toml` — the D5.5 fuzz crate
  compiles. `cargo test --manifest-path fuzz/Cargo.toml` (issue #229) — the
  fuzz crate's own unit tests, including the #186/#187 regression-seed
  checks. Both run in `ci.yml`'s blocking `rust-lint` job, behind fmt and clippy.
- CI (`ci.yml`), blocking: `rust-lint` (fmt + clippy + the two fuzz-crate steps
  above), `rust-native` in two halves side by side (`cargo test --workspace`;
  `--features fuzz-native` + shape-regression + roundtrip + parity; 30 min cap
  each), `wasm` (build + size
  budget + `wasm-pack test` + the `engine-wasm-pkg` artifact upload),
  `e2e` (this suite, issue #230, in four parts side by side: `--shard`, about 50
  tests a minute each, 20 min cap; add a part when one comes near it).
  Non-blocking (`continue-on-error: true`):
  `qa-harness` runs `tools/visual-diff --tier A` (capped at 3 min), then
  `first-paint.spec.ts` in a window under `xvfb-run` (issue #699), then
  `tools/pdf-validate --corpus tier-a --profile 1b --strict` (issue #258,
  capped at 1 min; real veraPDF 1.30.2 since issue #393) then
  `tools/pdf-validate --native --strict` (issue #393, browserless Rust
  export of the Latin + Arabic CFF / TrueType fixtures, capped at 2 min;
  its `cargo test -p format-pdf --lib --no-run` pre-build is a separate
  uncapped step) — the whole job stays non-blocking because golden pixel-reproducibility on the GitHub
  runner's Chrome is still unproven across machines. Issue #698: non-blocking
  no longer means invisible — the farm has an expected-case manifest
  (`tools/visual-diff/expected-cases.json`, both renderers; `--check-manifest`
  is the browser-less presence check that also covers the Vello goldens), a
  missing / unlisted golden or an empty run is a hard failure, `CI` never
  creates a golden, and every harness failure becomes a job-summary section +
  a red annotation + a failing "QA verdict" step (`tools/lib/ci-report.mjs`)
  while the workflow stays green. Issue #486: the
  visual-diff and pdf-validate steps start no dev server and pin no `URL` —
  each harness boots (and stops) its own Vite through `ensureDevServer` on
  the per-checkout port, with that boot inside the step's `timeout` cap.
  `tools/memory-profile`
  and `tools/perf` are **not** wired into `ci.yml` at all — the heavier
  fixtures (100p/250p/500p) blew the runner's time cap; run them locally
  (`node tools/memory-profile/run.mjs --budgets`, `node tools/perf/run.mjs
  --strict`) or against a dedicated nightly runner.

## Visual-diff harness

- **Playwright with `channel: 'chrome'`** — uses system Chrome, no 150 MB chromium download.
- `chrome --virtual-time-budget` alone **does not wait for real I/O** (network, WASM compile). Use `page.waitForFunction(() => window.__paintIdle)` instead.
- Per-case viewport mapping in `tools/visual-diff/run.mjs` `VIEWPORTS` map. A4 cases get 595×842 (1 pt = 1 px); single-glyph cases get 400×400.
- Tests pass `?test=<case>` which hides UI chrome so the canvas is the only thing in the screenshot.
- `UPDATE=1` env var regenerates the golden. Every regeneration must be eyeballed in the diff before merging.

## Known issue — headless Chrome does not composite the interactive canvas

A headless-Chrome screenshot of the **full interactive app** (`localhost:5173/`,
the Solid `App`) shows a **blank page**. This is a headless-only compositing
artifact — **not an engine bug. Do not re-investigate it.**

- The engine renders correctly: `render_canvas2d` paints every glyph and a
  `get_image_data` readback confirms the pixels land on the `OffscreenCanvas`.
- Headless Chrome simply never syncs the `transferControlToOffscreen`
  placeholder `<canvas>` to the displayed DOM for the full app. It is not the
  DOM nesting, the canvas creation path, DPR, fonts, or a boot race — all were
  ruled out (Phase 5 backlog sprint 7 investigation).
- The `?test=<case>` visual-diff harness path **does** screenshot correctly in
  the same headless Chrome — so the golden suite is unaffected and trustworthy.
- The real app renders perfectly in a normal (non-headless) Chrome window.

**Verify interactive-app rendering in a real browser — never via a headless
screenshot.** Headless screenshots are valid only for the `?test=` harness.

### Live validation hooks (issue #340)

`window.__dispatch`, `__engineClient`, `__fontRegistry`,
`__setTelemetryEnabled`, `__telemetryFlush`, `__clipboardPrefetch`,
`__forceContextLoss` (issue #502 — synthetic 2D `contextlost` /
`contextrestored` on a page's `OffscreenCanvas`) and
`__lastStats` — and the `?telemetryEndpoint=` and `?clipboardPrefetch=0`
URL parameters, and the `@nge/ui` `SettingsMenu`'s URL-driven renderer
switch (`<EngineProvider debugSurfaces>`, issue #389) — are
installed/honoured **only**
when `devHooksEnabled()` (`ts/src/dev-hooks.ts`): the Vite dev server
(`import.meta.env.DEV`), a `?test=` page, or a build made with
**`VITE_NGE_DEV_HOOKS=1`**. Live validation against a **built** bundle
(`vite build` + `vite preview`, or any non-dev deploy) therefore needs
`VITE_NGE_DEV_HOOKS=1 pnpm exec vite build`; a plain release build exposes no
engine handle on `window` (`ts/e2e/prod-build.spec.ts` builds both ways and
asserts it, plus no `#stats` box, `?clipboardPrefetch=0` ignored, no renderer
switch). The passive status flags — exactly `__paintIdle`, `__engineReady`,
`__renderer`, `__recovered` and `__bootMs` — are the ONLY unconditional
`window.__*` values: they are not capabilities and a production smoke test
waits on them. The visible stats readout is the Dev HUD (Ctrl+Shift+D), not a
fixed `#stats` box; production kill switches are build constants
(`VITE_NGE_CLIPBOARD_PREFETCH=0`, `VITE_NGE_UNLOAD_GUARD=0`) or provider
props, never URL parameters.
`playwright.config.ts` sets the flag on its dev server. The telemetry
collector endpoint is the build constant `VITE_NGE_TELEMETRY_ENDPOINT` (or
`<EngineProvider telemetryEndpoint>`); the URL parameter works only under the
flag. The SDK packages (`@nge/core`, `@nge/ui`) install no globals.

## Editor invariants

- Document model is **immutable + structurally shared** (`engine::Vector<Block>`, every block behind its own `Arc`). Cloning a tree is O(1), and two trees say in O(blocks) pointer compares which blocks differ (#922).
- **`UndoStack`** is bounded (depth 100). Pushing a new snapshot truncates the redo branch.
- After every mutation, if a `layout_cfg` was cached, the engine **auto-repaints** and invalidates the `DirtyTracker`: it lays out and paints the pages the edit changed (#922, `.claude/rules/performance.md`). `Command::RequestPaint` does a clipped partial repaint (D3.8); the auto-repaint path paints whole pages.
- BiDi **levels** are resolved once per PARAGRAPH (UAX #9 P2–I2), the visual **reordering** runs per LINE (L1–L2) — issue #706, `text_pipeline::ParagraphBidi` (`of_runs` once per composition: what a run says about its direction counts, issue #852; `line(range)` per line). Never resolve a line's text on its own (a number after an Arabic word would swap order with the wrap position), and don't flatten visual order across line breaks. A `<w:cr/>` (U+000D) is classified as white space like U+2028, never as a paragraph separator; a real class-B character inside a paragraph (U+2029, U+0085, #676) splits the line into pieces laid out in the base direction's reading order.
- Line break opportunities come from `icu_segmenter::LineSegmenter::new_auto()`. Greedy fit is fine for PoC; Knuth-Plass is Phase 3.

## `.docx` round-trip invariants

- The reader stashes every non-`word/document.xml` archive entry verbatim in `DocxArchive.other_entries`.
- The writer emits those entries **byte-identical** + a freshly serialized `word/document.xml`. Don't re-serialize content types or rels.
- **Edit-drift bound (issue #251) — fidelity first, size second.** The
  primary bound is `edit_check.source_bytes_rewritten == 0`: an edited save
  must not respell or drop a single byte of the ORIGINAL `word/document.xml`
  — everything the edit changes must be a pure insertion. The secondary
  bound is size: `document.xml` byte delta ≤ `2 × inserted UTF-8 bytes` +
  a per-new-run allowance (48 B/run — the measured ≈43 B markup cost of an
  empty `<w:r><w:t xml:space="preserve"></w:t></w:r>` wrapper, rounded up;
  `new_run_count` comes from a cheap tag-count heuristic, not a real diff),
  since a faithful insertion may legitimately need to mint a new `<w:r>`
  (e.g. appending after a differently-styled run, or opening a self-closing
  `<w:p/>`). Both bounds live on `EditCheck` in `tools/corpus-native/src/
  pipeline.rs` and are asserted the same way in `tools/roundtrip`'s default
  step 6b/6c. The old size-only `≤ 2×N` bound is kept as an informational
  column (`bound_bytes` / `within_bound`) — it cannot distinguish a
  faithful insertion from a lossy regeneration that happens to land in
  bounds (issue #199: a fix that drove `source_bytes_rewritten` down from
  134 to a small residual simultaneously drove the old bound's violation
  count *up*, 82 → 92, because faithful new runs cost bytes a silent
  regeneration didn't).
- Every document that still rewrites source bytes gets a cheap root-cause
  tag (`hyperlink` / `comment anchor` / `form field` / `sdt` / `fldSimple`
  / `move` / `table` / `rPr` / `other`, plus the one-byte shapes
  `empty <w:p/>` (#267) and `t preserve`, issue #248) so the corpus can be
  tracked against the filed issues (#242–#249) — see
  `tools/corpus-native`'s `classify_rewrite` and `report.mjs`'s
  root-cause histogram.
- XML escapes: `&` `<` `>` only. `xml:space="preserve"` on every `<w:t>` to keep trailing whitespace.

## Bash / agent ergonomics

- **Working dir drifts** between Bash tool calls. Use absolute paths or `cd /home/ibrahim/Desktop/code/next-gen-editor &&` at the top of every multi-step command.
- Long-running processes (vite dev, wasm-pack build) run in `run_in_background: true`.
- **Heavy local runs go through a memory-capped scope (issue #422).** The
  fuzz smoke driver / sweeps, `tools/corpus-native`, Playwright and `cargo
  test --workspace` run as `systemd-run --user --scope -p MemoryMax=16G
  --quiet -- <command>` (inherits env + cwd). On 2026-10-09 one uncapped
  smoke input reached 46.5 GB and the OOM killer took the whole terminal
  scope — session, agents, merge queues, Chrome. `fuzz/examples/smoke.rs`
  also self-limits (`RLIMIT_AS` 8 GiB, a 2 GiB live-heap ceiling, a 300 s
  per-input timeout — `SMOKE_AS_LIMIT_MB` / `SMOKE_RSS_LIMIT_MB` /
  `SMOKE_TIMEOUT_SECS`; the offending input is printed and, with
  `SMOKE_ARTIFACT_DIR`, saved) and prints its peak RSS at exit; bisect a
  heavy input with `--from/--to/--log-inputs`.
- Don't `git add .` blindly. Stage by explicit path.
- Commit messages: heredoc + a `Co-Authored-By:` trailer naming the model that wrote the change (e.g. `Claude Fable 5.1`, `Claude Opus 5.5`, `Claude Sonnet 5`, each `<noreply@anthropic.com>`); the session that merges adds its `Claude-Session:` link.
- **Parallel agents in git worktrees.** A shared `CARGO_TARGET_DIR` across
  worktrees is *unsound*: cargo fingerprints workspace-relative paths, so a
  sibling worktree's stale rlib (built from different sources) satisfies your
  fingerprint and you link against their version — phantom "missing field"
  errors and false-green gates. Rules: agents `touch` every `.rs` and rebuild
  immediately before their gates (or use a private target dir when disk
  allows); merge gates on `main` run only in the private `target-main/`
  cache (gitignored) that nothing else writes to; judge every gate by exit
  code. Large merge-conflict hunks are rebuilt by construction, never
  keep-both — the shared closing brace may belong to different modules.
  A merge gate on `main` must also compile the browser unit tests for
  wasm32 — `cargo test -p engine-wasm --target wasm32-unknown-unknown
  --no-run` — because `wasm-pack test` builds the whole test module for
  wasm32 and a native-only `cfg` on a helper that tests use breaks CI while
  every native gate stays green (2026-09-25 incident).
  Disk is the binding constraint on this 32-core / 128 GB box (the data
  volume, not RAM): a private `target-private/` per worktree is ~8 GB and
  the gate's `target-main/` ~17 GB — delete stale `target*/` dirs first.
  Playwright ports are per-checkout too (issue #205): `ts/playwright.config.ts`
  derives its port from a stable hash of the absolute repo path (5200–5999)
  instead of a fixed 5173, so a sibling worktree's already-running Vite
  server can no longer be silently reused as the wrong tree under test (when
  the port is held, the first free one of a list, issue #621: `tools/lib/listen.mjs`) —
  override with `PW_PORT`, or opt back into reuse with `PW_REUSE_SERVER=1`.
  The `tools/*` browser harnesses (`perf`, `memory-profile`, `pdf-validate`,
  `visual-diff`) resolve the very same port (issue #470): the derivation
  lives in ONE module, `tools/lib/port.mjs` (imported by
  `playwright.config.ts`, the telemetry specs and the harnesses), and
  `tools/lib/dev-server.mjs` `ensureDevServer` picks the origin as `URL` >
  `PW_PORT` > the path hash, reuses a server already answering there and
  otherwise boots `pnpm exec vite --port N --strictPort` itself (stopped on
  exit). Each report header names the measured URL; they no longer assume
  5173 (`URL=http://localhost:5173` still pins a harness to a server you
  started yourself; `ci.yml` no longer does — since issue #486 the
  `qa-harness` steps let the harnesses boot their own server, so CI runs
  on the hashed port like a local run). `pnpm --filter tools-lib test`
  covers the derivation (pinned values) and the boot/reuse paths.

## Things to never do

- ❌ Vendor binary blobs (the `ranuts/document` anti-pattern).
- ❌ `iframe`-based editor.
- ❌ WASM on the main thread.
- ❌ `lto = "fat"` for wasm builds.
- ❌ `icu_bidi` dep (doesn't exist).
- ❌ Mix BiDi paragraph-wide visual order with line breaking (levels per paragraph, reordering per line — #706).
- ❌ Skip the COOP/COEP server config "just for now".
- ❌ Use `chrome --screenshot` + `--virtual-time-budget` for runtime assertions (use Playwright `waitForFunction`).
- ❌ Regenerate goldens without visually diffing.
- ❌ Block the RPC reply on the IndexedDB event-log write — log off the critical path.
- ❌ Re-call `transferControlToOffscreen()` on a consumed canvas — swap in a fresh `<canvas>`.
- ❌ Default to React patterns. The shell + SDK are Solid.js. Use
  `createSignal` / `createEffect` / `<Show>` / `<For>` / `<Portal>`.
- ❌ Add a Tailwind / Shadcn / external UI library to `@nge/ui`. Vanilla
  CSS with `.nge-*` prefix + CSS variables. No exceptions.
- ❌ Import from `crates/engine-wasm/pkg` outside `@nge/core`. The SDK
  boundary owns that coupling.
- ❌ Ship a UI button that silently dispatches into a stubbed engine
  path ("Phantom UI"). Disable + amber "Engine pending" badge + filed
  GitHub issue is the only acceptable state.
- ❌ Discover a missing core engine feature mid-sprint and forget to
  file the issue. Use `/gh-issue-logger` before concluding the turn.

## Where the deferred work landed

Phases 1–4 are complete; Phase 5's engineering deliverables shipped at
`v0.5.0-beta.1`. Twelve post-`beta.1` backlog sprints then closed the bulk of
the old backlog (now migrated to GitHub Issues) — rich-text decorations +
bold/italic faces (with the Vello path now applying the same faux synthesis
as Canvas2D), tatweel-glyph Kashida, incremental relayout, dynamic line
height, paragraph auto-direction (since issue #731 a WRITE-time decision:
Arabic typed into an empty paragraph makes it explicitly RTL, saved as
`<w:bidi/>`; a paragraph's direction is never inferred from its text at
layout, as in Word — `.claude/rules/render.md`), discontinuous BiDi
selection rects, the toolbar pickers, pending formatting, rich clipboard + the `.docx` `<w:rPr>`
round-trip, PDF `FlateDecode` + `/ToUnicode`, fine-grained accessibility
deltas, the Vello/WebGPU render-path activation, the inline IME composition
preview, and core keyboard navigation (arrow keys with ideal-x, Shift-extend,
`Ctrl/Cmd+A`, triple-click paragraph selection) — cut `v0.5.0-beta.3`. The
SDK split and the Sprint 1–14 (UI Edition) waves then shipped the `@nge/ui`
shelf and viewport-culled lazy pagination (`LazyLayoutState` +
`Command::ExpandLayout`), cut `v0.6.0-beta.2`; the newest is `v0.7.0-beta.1`. PDF/A-2u and PDF/X-3
conformance shipped after that (GitHub issue #28, closed).

PDF font subsetting shipped too (issue #327: the `subsetter` crate, glyph
ids renumbered through content codes / `/W` / `/ToUnicode` / `/CIDSet`,
+67 KB raw wasm; `tools/pdf-validate` gates one-page exports at < 10 % of
their fonts' raw size), as did the CFF font type (issue #361: an `.otf`
with CFF outlines embeds as `CIDFontType0` + `FontFile3 /CIDFontType0C`;
`tools/pdf-validate --native` veraPDF-checks a test-time-synthesized CFF
font, no browser needed).

Still open, tracked in `gh issue list`: Vello as the
*default* renderer (issue #1 — the harness has a `--renderer vello` mode
with committed `golden/vello/` goldens, and runtime activation is verified
on real GPU hardware; the remaining gap is a GPU CI runner + default
promotion); IME `target_range` sub-segment styling (issue #2); and stable
per-paragraph accessibility ids.

Phase 5 → MVP hand-off:

- The bridge schema grew **additively** throughout — the latest additions are
  the D5.7 `telemetry` module and the §10 `AccessibilityTreeDelta`. Phase-1 PoC
  commands (`RenderPage`, `RasterizeGlyph`, `ShapeAndRasterize`, `LoadDocx`,
  `SaveDocx`) are still live for the visual-diff `?test=` harness.
- `Command::Recover` is real since issue #85 (`Engine::snapshot()` /
  `Engine::restore()`, persisted event-log snapshots, replayed tail — see
  the Phase 2 section). `EngineStats.last_paint_ms` / `last_command_ms` and
  `Event::Painted.paint_ms` are still `0.0` dummies — the D5.7 telemetry
  pipeline is wired and will carry real numbers once they are.
- Remaining for the MVP `v0.1.0`: D5.6 (external security audit), D5.9
  (operator runbook), D5.10 (Arabic typography sign-off), then the §10 exit
  gate. `v0.6.0-beta.2` is the engineering-complete beta.
