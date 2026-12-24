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

**Phase status:** Phases 1 (PoC), 2 (worker bridge + memory), 3 (canvas rendering + native RTL), and 4 (headless UI shell — Solid.js, pointer + IME input, accessibility) are **complete**. Phase 5 (`PHASE_5_HARDENING_RELEASE.md`) — the **engineering** deliverables (D5.1–D5.5 QA harnesses + fuzzing, D5.7 telemetry, D5.8 release pipeline) are **complete**. Twelve post-`beta.1` backlog / tech-debt sprints then closed the bulk of the old backlog doc (since migrated to GitHub Issues) — rich-text decorations + faces (with faux bold / italic on both Canvas2D and Vello), Kashida ink, incremental relayout, typography, `.docx` interoperability, the Vello/WebGPU activation, fine-grained accessibility deltas, the inline IME preview, and the core arrow-key / multi-click / select-all navigation layer (cut `v0.5.0-beta.3`). The "Monaco Standard" SDK split (`packages/`) and the Sprint 1–14 (UI Edition) waves followed — the `@nge/ui` shelf (zoom, images, revisions, comments, page setup, ruler, Dev HUD) plus viewport-culled lazy pagination (`LazyLayoutState` + `Command::ExpandLayout`); the cut is now `v0.6.0-beta.2`. D5.6 (external security audit), D5.9 (operator runbook) and D5.10 (Arabic typography sign-off) are human / external deliverables still pending — this is a **beta**, not the final MVP.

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
  format-doc/     legacy .doc (Word 97-2003) read-only importer (issue #567, see .claude/rules/docx.md)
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
- **Crash recovery**: a WASM trap (`/RuntimeError|unreachable/`) → worker posts `{ trap: true }` + `self.close()` → `EngineClient.onTrap` rejects pending + fires the UI `onCrash` callback → `App` bumps the `canvasGen` signal, remounting `EditorCanvas` with a fresh `<canvas>`, and calls `recover()` → respawn + `Command::Recover`. `loadRecoveryLog` returns every retained snapshot (newest first, then the snapshot-less base) + the command rows + `lastSeq`, so the recovered worker resumes `logSequence` (never restarts at 0) and falls back to an older snapshot when the newest will not restore (issue #241). Pruning only ever drops commands at or before a *pruned* snapshot, in the same transaction — never without a retained snapshot — so every retained snapshot keeps its full tail. Issue #268 — candidates are **scored**, not just tried until one restores: full tail + package present > full tail with its package lost (`Event::Recovered.package_lost` — since issue #314 a package hash counts as stored only once its `packages` transaction commits and is cleared on failure, so a snapshot can no longer name a package that was never written; the fallback stays for logs written before #314) > the pinned base alone > nothing, and `RecoveryInfo` reports `packageFallbacks` / `packageLost` / `pinnedBase` / `tailDropped` (+ `rendererDowngraded` / `baseSnapshotAt` / `cause`). Issue #315: every *degraded* recovery (tail dropped, log truncated, package lost, renderer switched) is shown to the user by the `@nge/ui` `RecoveryBanner` (`role="alert"`, dismissible, says what was lost and what to do), mirrored in Dev HUD rows and carried on the telemetry `CRASH` sample as additive `bridge::RecoveryFlags`; a recovery that lost nothing stays silent. Each document's first snapshot is **pinned** (`meta` row `pinned`, re-pinned after `OPEN_DOCUMENT` / `LOAD_DOCX` / `RENDER_PAGE`): exempt from pruning (its tail is not), so an all-but-pinned-unreadable log restores the document as of that snapshot instead of losing it.
- **The boot never replaces a document that is already open (issue #906).** `setupEngine` (`ts/src/App.tsx`) decides AFTER the fonts have loaded, in the task that posts the first paint: a recovery brought the layout config back (`RecoveryInfo.layoutRestored`, exactly "`Recovered.device_scale` is there") -> `SET_DEVICE_SCALE`; else the engine holds a document (`EngineClient.holdsDocument`, read once no `openingDocument` is left: an open / load / close took effect, or `Recovered.document_restored`) -> `SET_LAYOUT_CONFIG` (`RENDER_PAGE` without its page: a view command, so no new session and no clean marker); else the start page. Commands dispatched while `EngineClient.init` still reads the event log wait for `INIT` / `RECOVER` and are posted right behind it. Behind the loading screen the whole `.nge-shell` is `inert`, and `onReady` hands the focus to the hidden input. Anything that runs before the first paint must work without a layout config. e2e: `early-open.spec.ts` (holds the font files back).
- **Recovery = base snapshot + replayed tail (issue #85).** `Command::Snapshot` → `Event::Snapshot { bytes }` is the versioned `engine::snapshot` envelope (`NGES` magic + format-version byte + named-field MessagePack; every model struct is `#[serde(default)]`, maps serialize sorted so equal states are byte-identical). It carries the document tree (styles, numbering, header/footer stories, media, comments), a size-bounded undo window, the selection, the active story, sticky formatting, review flags and the layout config. A document setting its build did not read yet is not "off": the restore takes it from the source package (`format_docx::complete_restored_settings`, issue #860; format v3 = the snapshot knows the page colour), so a new field of `SettingsPart` is classified there. The worker snapshots every `SNAPSHOT_EVERY` logged commands *inside* the command task after the reply (so the seq is exact) and on a 1.5 s idle timer; the IndexedDB write stays off the critical path. `Command::Recover { snapshot, log_tail }` restores, then replays the tail through `apply` with the layout config stashed (no fonts yet → nothing may paint), and answers `Recovered { applied_commands, snapshot_restored, renderer }` — the renderer is re-probed on the fresh canvas and reported by the engine itself (#66). `setupEngine(restored = true)` re-loads fonts and re-asserts the device scale instead of re-seeding. `ARM_TRAP` (`EngineClient.armTrap`) is the fault-injection hook: a real `Engine.debug_force_trap` after K logged commands, log flushed first. The #99 Vello crash-loop streak is **persisted** (issue #240, `meta` row `renderer-streak`: count + timestamp + renderer + a `live` token; a clean `pagehide` leaves the token in `localStorage`, so only a generation that died with its tab counts): a boot within 24 h of reaching `VELLO_TRAP_LIMIT` starts on Canvas2D without probing (`INIT.forceRenderer`), and the Dev HUD shows the sticky fallback with a "Retry vello" action (`EngineClient.retryGpuRenderer`) — since issue #270 the retry is **in place**: the worker is retired (everything already sent is applied and logged, a snapshot is taken, writes flushed, then `self.close()`), and the shell respawns it through the normal recovery path without a trap, so the document, zoom and the page survive — never `window.location.reload()`, which starts a new session.
- **Crash overlay never loses the document (issue #330).** `TrapOverlay` (shown between `TRAP` and `RECOVERED`) has no `window.location.reload()` fallback any more: "Reload engine" = `EngineClient.restartInPlace()` (joins a recovery already under way, otherwise retires the worker like #270 — bounded by `RETIRE_TIMEOUT_MS` — and respawns through the normal recovery path, `RecoveryInfo.cause = 'engine-reload'`); "Reload page (keeps document)" = `prepareCarryOver()` (retire + a one-shot `sessionStorage` token) then reload, and the next boot's `init()` honours the token **once** by recovering from the log instead of `INIT` (`cause = 'page-reload'`; `RECOVER`'s reply now also carries `crossOriginIsolated`); "Discard document" (two-step confirm) is the only action that starts a new session. **A new session — `INIT` → `openEventLog` — is the only thing that clears the event log**; a plain F5 still does, with or without unsaved edits (no `beforeunload` guard yet). Buttons whose `EngineClientLike` method (`restartInPlace` / `prepareCarryOver`) is absent are hidden, not left as reloads. e2e: `crash-recovery.spec.ts` holds the recovery open with a gate on `client.recover` so the overlay can be clicked.
- **The journal replays without layout (issue #708).** `Recover` replays the tail with no layout config and no font, so a command resolved against the LAID-OUT document (a click's pixel point, an arrow key over the line geometry, the page a header band belongs to) is never journalled as sent: `bridge::CommandMeta::journal` classifies it `Resolved` (pointer selections, `MoveCaret`, `EnterHeaderFooter`), and right after the reply (D2.8) the worker logs `Engine.journal_entry(cmd, ok)` instead (`ts/src/engine/journal-safe.ts` `journalEntry`, the ONE place; `crates/engine-wasm/src/replay_journal.rs`). The resolved form is `Command::RestoreSelection { state }`: the selection SESSION in the engine's versioned envelope (selection, active story + stashed body selection, sticky style, #489 mark selection, #615 placed ends (re-stamped in the replaying engine's revision), affinity, #555 line hint). It is validated like a snapshot's selection; a session in another story part replays #728's composition flush, as every live story switch does. Composition state (#663 `CompositionOrigin`, the #728 tombstone) is NOT journalled: the replayed Begin / Update / flush rebuild it, and a composition commit decides "did it land" from the undo revision, never from the reply type (a replay has no layout to answer with). A band entry is journalled with its resolved `EnterHeaderFooter.slot` instead, so the replay materializes the same part; a cell step (`MoveCaret { NextCell | PrevCell }`, #745) is journalled AS SENT (`replays_as_sent`: it reads no layout, and NextCell in the last cell appends a row no selection session can carry), and a `SetDropCap` (#865) with the size its letter came to (`measured`: a replay has no fonts to size it with). Every replayed command lands in exactly ONE `Event::Recovered` bucket (issue #712, `replay_journal::classify_replay`): `applied_commands` (took effect; a reply-stage `NotReady` from the reply's geometry still counts), `refused_commands` (#503 guards), `layout_dependent_commands` (its EFFECT needed layout, counted by `LayoutAudit` at `build_pages_pass` outside a `display_scope()` (paint, reply geometry, a story's display-only anchor page); shown as the `layout-dependent` RecoveryBanner notice: a raw pointer row from an older journal, F9 over PAGE fields, a TOC, a title-page toggle inside a header #750), and `skipped_commands` (an error that changed nothing; Dev HUD only). `package_lost` is cleared only by a replayed `new_document` command that took effect. A new handler that reads layout for its effect either gets journalled resolved or is reported by the audit. Never re-add a hand list in the worker. Specs: `replay_journal_tests.rs`, `crash-recovery.spec.ts` (#708).
- **A failed snapshot write is retried on its own clock (issue #333).** `takeSnapshot`'s write failure rewinds `lastSnapshotAt` (so the position is snapshotted again, not skipped as "taken") and schedules a bounded retry — `SNAPSHOT_RETRY_DELAYS_MS` = 2 s, 4 s, 8 s, independent of new commands; a success resets the run. After the last retry also fails the worker posts `{ notice: 'CHECKPOINT', state: 'exhausted' }` (unsolicited, id-less like the a11y delta) → `EngineClient.checkpointStatus` / `onCheckpointStatus` → `createEditorState().checkpointFailing` → `RecoveryBanner` ("Changes are not being checkpointed … Save your work now", `data-kinds="checkpoint-failing"`, cleared by the next landed write). Every failed write also fires `onCheckpointFailure` → telemetry `ERROR / CHECKPOINT_FAILED` sample (`bridge::ErrorCode::CheckpointFailed`). e2e: `event-log-replay.spec.ts` mocks `IDBObjectStore.put` in the worker to abort the first N `snapshots` puts.
- **A plain reload with unsaved edits no longer loses them (issue #388).** The worker keeps a `clean` marker in the event-log `meta` store, folded from every command by the ONE shared rule `ts/src/engine/clean-state.ts` (`nextCleanState`: `new_document` commands → clean, a `SAVE_DOCX` or a docx `SAVE_DOCUMENT` that answered `DOCUMENT_SAVED` → clean (File → Save / Ctrl+S into the user's own file: only once that file is written, issue #895), refused commands change nothing, and any other command makes it dirty exactly when the ENGINE says the document changed: issue #742 — the worker reads `Engine::document_mutation_seq` around the dispatch and the reply carries `documentChanged`, NOT `meta.mutates_doc`, which only means "may change"; a Bold toggle on a collapsed caret, an Undo with no history or a Backspace at the document start are accepted no-ops that no longer dirty it; a reply without the field falls back to the class, conservatively; Undo back to the saved text stays dirty — the revision counts steps, there is no content hash; `EngineClient` folds the same rule on the main thread for the synchronous answer, `hasUnsavedChanges`). Anything a save writes must move `mutation_seq`: history steps do via the undo revision, the Track Changes switch (saved as `<w:trackRevisions/>`, outside history) bumps it in `do_toggle_track_changes` — a new engine-side setting that a save writes needs the same bump. Open follow-up: commands that push an undo step for an unchanged result (`SetParagraphAlign` to the current alignment, `ApplyFormatting` with the attributes already there) still count as an edit — #783. e2e: `unsaved-noop.spec.ts`. `attachUnloadGuard` (`ts/src/state/unload-guard.ts`) raises the browser's `beforeunload` prompt while the document is not clean (`attachUnloadGuard(client, { enabled })` / `VITE_NGE_UNLOAD_GUARD=0` for hosts that autosave; a prepared carry-over, #330, is not guarded). At boot — no carry-over token — `EngineClient.init` calls `inspectActiveLog`: a log whose marker is `false` is copied into ONE `archive` row (`archiveActiveLog`, DB v3; a newer unsaved session replaces an older undecided one) BEFORE `INIT` clears the active stores, and `previousSession` / `onPreviousSession` publish it (an undecided offer survives further reloads). `@nge/ui` `RecoveryBanner` shows "Recover previous document?" with **Recover** (`recoverPreviousSession`: retire the fresh worker, `restoreArchive` swaps the archive in as the active log in one transaction, respawn through the normal recovery path, `cause = 'session-restore'`) and **Discard** (`discardPreviousSession`); the archive is cleared only by Discard or by Recover. A log with no marker (written before #388) reads as "unknown" and is never offered. e2e: `unsaved-session.spec.ts`.
- **Per-tab event logs + an archive ring (issue #426, supersedes the single shared log of #388).** Every tab used to open the same `engine-log` DB, so a second tab archived and then cleared the first tab's LIVE session. `ts/src/engine/tab-session.ts` (`claimTabSession`, run first thing in `EngineClient.init` under a Web Lock) gives each page generation an identity: a tab token in `sessionStorage` (survives reloads; a duplicated tab's copy is detected by its live heartbeat `instance` and re-issued), a heartbeat per token in `localStorage` (`nge.tab-hb.<token>`, 2 s beats, `left` on `pagehide`; `isTabGone` = no beat / stale > 6 s / `left` past a 4 s reload grace, the #240 `live`-token idea), and ownership of the PRIMARY DB `engine-log` (`nge.log-owner`). A page whose primary is owned by another live tab logs into its own `engine-log-<token>` DB; `EngineClient` hands the name to the worker as `INIT.logDb` / `RECOVER.logDb` (`event-log.ts` `setActiveLogDb`; the renderer streak and the archive always live in the primary). A boot therefore archives only logs whose tab is gone (its own previous page, a primary whose owner died, or — swept at boot — a closed tab's secondary DB, which is then deleted). The archive is a RING (`ARCHIVE_RING_SIZE` = 3 entries keyed by id, each with a decision state `undecided` / `seen`; `RecoveryBanner` Dismiss marks `seen`; a full ring evicts the oldest `seen` entry before an `undecided` one); `previousSessions` / `onPreviousSessions` publish it and Recover / Discard take an entry id (`restoreArchive(id)` writes the active log first, then drops the entry — a crash between leaves a duplicate offer, never a lost session). e2e: `unsaved-session.spec.ts` (two pages in one context). Issue #645 — liveness is a Web Lock, not the heartbeat: every page holds `nge-tab-live.<token>` for its whole life and peers ask `navigator.locks.query()` (held or waited for = running), so a hidden / throttled / frozen tab is never judged gone; the beat only marks a reload (`left`, the 4 s grace), keeps a lockless page with a < 6 s beat live, and is the sole signal without Web Locks (stale past `TAB_FALLBACK_STALE_MS` = 90 s, above the once-a-minute throttled timer). `isTabGone(beat, now, locked)` is the one rule (`tab-session.test.ts`; e2e `tab-liveness.spec.ts` stops page A with `Debugger.pause` — headless Chrome does not freeze a visible page). Issue #646 — an unsaved log whose `archiveLog` fails is never INIT-cleared: the boot reopens it in place (`RECOVER`, `cause = 'session-kept'`, `recoveryNotices` kind `session-kept`). Issue #649 — Recover terminates the retired worker BEFORE the swap (a retirement that timed out kept it writing) and first archives the session it replaces when that is unsaved (`archiveLog(…, { leaving })`: the entry being recovered is neither evicted nor counted); if that archive fails nothing is swapped and the banner shows why.
- **The event log's health is a typed bridge event, and the command journal is retried too (issue #390).** The ad-hoc `{ notice: 'CHECKPOINT' }` worker message is gone: the worker broadcasts an additive `Event::CheckpointState { ok, failures, last_error, journal_failing }` (id-less, unsolicited like the a11y delta — no `Command`, `EXPECTED_VARIANT_COUNT` unchanged) on `subscribe()`; every event with `failures > 0` is exactly one failed attempt (the exhausting failure is a single `ok: false` event), `failures: 0` ends a run. Three failure sources share the 2/4/8 s clock: an engine-side `SNAPSHOT` dispatch that answers anything but `SNAPSHOT` (or throws) → `noteSnapshotFailed`, the snapshot's IndexedDB write (#333), and an `appendCommand` row write → `journalBacklog` + `drainJournal` (rounds, not rows: a keystroke burst failing together is ONE round; a later successful append drains an exhausted backlog). The failed seqs are also recorded best-effort in the `meta` row `journal-gap`; `RECOVER` counts the ones still missing after the restored base (plus holes in the retained tail) as `RecoveryInfo.journalGap` (reply field `journalGap`, `recoveryNotices` kind `journal-gap`). `@nge/core` `createEditorState().checkpointState()` (`CheckpointHealth`) mirrors the event (seeded from `engine.checkpointStatus`; `checkpointFailing()` is `!ok`); `RecoveryBanner` shows `journal-failing` ("Your edits are not being recorded", `checkpointNotices(failing, journalFailing)`) beside the #333 `checkpoint-failing` notice; telemetry gets `ERROR / CHECKPOINT_FAILED` per attempt and `ERROR / JOURNAL_FAILED` (`bridge::ErrorCode::JournalFailed`) once per exhausted run. e2e: `journal-failure.spec.ts` (mocked failing `commands` store).
- **A refused keyboard edit is visible (issue #364).** `Engine::tracked_delete` answers `Event::Error { kind: Some(ErrorKind::TrackedDeletionRefused) }` (additive `bridge::ErrorKind` variant) for a tracked deletion the engine refuses — since issue #365 only a range whose end addresses no paragraph (a range across cells / over a table is recorded: rows marked deleted). `@nge/core` `createEditorState().lastError()` (`EditorError`: `kind`, `command` parsed from the `<Command>: ` message prefix, `message`, running `count`, `at`) moves on EVERY `Event::Error` reply; `@nge/ui` `ErrorToast` (mounted in `SdkShelf`) renders the kinds that have copy in `ERROR_TOAST_COPY` in a persistent `.nge-toast` `role="status"` live region for 4 s (a newer error restarts the timer; `PackageTooLarge` keeps the File menu's presentation, untyped errors are HUD-only), and the Dev HUD has a "Last error" row. A new typed `ErrorKind` that the user must see needs a copy entry there. e2e: `error-toast.spec.ts` (a typed refusal fed through the client's event stream — no keyboard edit reaches one since #365 — shows the toast and the HUD row; fails without the toast; review mode + real Backspace across a table records the deletion with no toast). Issue #461: telemetry samples a typed refusal as `ERROR` with the additive `kind` field (`code` stays `UNKNOWN`; untyped errors carry no kind); every `ErrorKind` must be listed in `telemetry.ts` `ERROR_KIND_SAMPLING` (`sampled` or `not-sampled`) — `tsc` and the `tools/parity` floor fail on a new kind until classified. Issue #491: every open-time reader failure is classified in ONE table, `engine-wasm/src/open_error.rs` (`open_error_event`; `PackageTooLarge` / `EncryptedDocument` / `WrongPassword` as before, a legacy `.doc` `InvalidDocument`, and a damaged package — `MalformedXml` (#483), `Xml`, `Utf8`, `Zip`, `MissingEntry`, `UnsafePartName` — the additive `DocumentUnreadable`, message `<Command>: <part>: <detail>` with backtick-quoted / listed document bytes scrubbed, `scrub_detail`); `DocumentUnreadable` is an `'own'` presentation shown by the File menu's open banner (`packages/ui/src/openErrorCopy.ts`, "This document is damaged and cannot be opened: …"), never the toast. e2e: `open-damaged.spec.ts`.
- **e2e suite**: `ts/e2e/*.spec.ts` + `ts/playwright.config.ts` — `@playwright/test` with `channel: 'chrome'` (system Chrome, no download); `webServer` auto-boots Vite. Run: `pnpm exec playwright test` from `ts/`.
- **Race-class e2e specs use the synchronous `burst` helper (issue #310).** `page.keyboard` / `page.mouse` round-trip through CDP per event — slow enough that the worker answers between two simulated inputs and the shell's mirrored state is already fresh, so a spec passes against the very race it targets (the #286 real-keyboard spec did). `ts/e2e/helpers/editor.ts` exports `burst(page, steps)`, which fires the whole sequence (`'B'` Ctrl+B, `'BTN'` Bold button, `'ENTER'`, `{ pointerdown: { x, y, shift? } }` / `{ pointerup }` on a page canvas through the real `pointer.ts`, or any other string as `insertText`) from ONE synchronous `page.evaluate`, so no engine reply can interleave; read results via `documentText` / `settle` (worker round-trips, FIFO behind the burst). Calling `__dispatch` directly is NOT a race test — it bypasses `pointer.ts` / `HiddenInput`. **A new race spec must be shown to fail** against a deliberately re-introduced deferral in the shell (e.g. `setTimeout(…, 0)` around `placeCaret`/`extendTo`/the Enter dispatch/`toggleFormat`/`cmd.toggleFormatting`); a bare delay needs a trailing keystroke queued behind it in the burst (the readback arrives too late to notice a delay on its own). Keep one slow real-input smoke per scenario, but never as the only guard. The engine ignores a stale `at` on `SPLIT_PARAGRAPH` when a selection exists, so "stale mirror" regressions of Enter surface only as shell-side deferral.

## Phase 3 — rendering, RTL, box model

- **Hierarchical box model** (`layout/boxes.rs`): `PageBox → ParagraphBox → LineBox → VisualRun → PositionedGlyph`. Every box's `origin` is parent-relative; the renderer accumulates origins down the tree. `layout_paragraph` owns all geometry — line stacking and the alignment offset are baked into `LineBox.origin`, so the renderer is a pure traversal.
- **ICU 2.x** — `icu_segmenter` / `icu_properties` bumped 1.5 → 2.2; `LineSegmenter::new_auto` now takes `LineBreakOptions`.
- **Priority-band Kashida** (`text-pipeline/justify_kashida.rs`): candidates from Unicode `Joining_Type`, scored into Microsoft P1–P5 bands; one Kashida per word at its best stroke. Width is an `x_advance` bump, not yet a `U+0640` tatweel glyph.
- **FontStack** (`text-pipeline/fonts.rs`, §13.A): per-script font fallback. `build_line` segments runs by BiDi level × script × style span. Issue #472: the per-script default is an explicit priority (`FontStack::with_priority`, declared by the shell's `fonts.json` `defaults_by_script` via `Command::SetFontPriority`, mirrored by `tools/harness-fonts`), not whichever covering face sorts first by id — see `.claude/rules/render.md`.
- **Rich text** — `engine::Paragraph` carries `Vec<StyleRun>` style spans; `Command::ApplyFormatting` applies font-size + colour, plus bold/italic/underline **flags** stored on `SpanStyle` in Phase 4 (rendering of bold/italic faces + underline strokes was deferred at the time — shipped later, see "Where the deferred work landed" below).
- **PDF export** (`format-pdf`, D3.7): box tree → single-page PDF, Y-axis inverted, full `Type0`/`CIDFontType2` font embedding. Not PDF/A-1b at the time — strict PDF/A-1b shipped later (D5.4, see below).
- **DirtyTracker** (`render/dirty.rs`, D3.8): bounding-rect invalidation; `render_canvas2d` clips fills/strokes and culls off-region glyph runs (`put_image_data` ignores the canvas clip).
- **Vello/WebGPU** is runtime-activated: the worker probes `detect_backend()` at INIT and boots `Engine::with_vello` when a WebGPU adapter is acquirable; Canvas2D is the fallback and the CI / golden-farm default (no GPU in dev/CI).

## Phase 4 — headless UI shell

- **Solid.js shell.** `ts/src/index.tsx` is the entry: a `?test=<case>` query routes to the preserved visual-diff harness and never mounts Solid; otherwise it mounts `App.tsx`. Built with `vite-plugin-solid`. `ts/src/` is split into `engine/`, `components/`, `input/`, `state/`, `styles/`, `harness/`.
- **`EditorCanvas`** (`components/EditorCanvas.tsx`) owns the `<canvas>` and `transferControlToOffscreen()`s it once. Crash recovery is a Solid remount: `App` bumps a `canvasGen` signal, `<For each={[canvasGen()]}>` disposes the dead `<canvas>` and mounts a fresh one. The canvas carries **no `tabindex`** — a focusable canvas steals focus from the hidden textarea.
- **The engine owns the selection.** It holds `selection` (anchor + caret) and `composition` state; every interactive edit is caret-relative, advances the engine caret, and emits `SelectionChanged`. The worker queue serializes commands, so a stale UI-side caret never misplaces text — fast typing and async clipboard stay correct. This is *the* invariant that makes the UI race-free.
- **Hit-testing** (`engine-wasm`): `document_geometry` flattens the box tree into per-line `CaretSlot`s (absolute x ↔ source byte), inverting the renderer's coordinate walk. pixel→logical, logical→caret-rect, and selection rects all go through it. Selection rects are per-line bounding boxes at the time (discontinuous BiDi rects shipped later, see "Where the deferred work landed" below).
- **A click resolves its CELL first, then its line by HIT BAND (issues #568 / #572, clean-room memo §2).** `nearest_line` — the ONE resolution behind `HitTest`, `PlaceCaretAtPoint`, `ExtendSelectionToPoint`, `SelectWordAt` / `SelectParagraphAt` / `SelectCellAt` — first keeps only the lines of the innermost table cell whose border box holds the point (`LineGeom::cells`, outermost first, one per `Cell` path step; a vMerge restart cell spans its merge, a `<w:bidiVisual>` table is already mirrored), so a click in the empty part of a short cell never lands in its taller neighbour; then it ranks by the line's vertical HIT band (`band_top..band_bottom`): a paragraph owns its applied space-before / space-after, a cell's first / last line the cell space above / below its text (`block_hit_claims`: claims never cross the column neighbour's box, the upper block's space-after served first), then x over the line's hit rectangle — a body paragraph's is its COLUMN (its box), not the page width. Never add a second click resolver in `pointer.ts` or beside it. Specs: `click_hit_tests.rs`, `ts/e2e/click-hit-test.spec.ts`.
- **A point past a line's ink is its LOGICAL end, never the nearest slot (issue #553).** In a mixed-direction line the visually outermost caret slot is not an end of the text (an LTR paragraph ending in an RTL run has that run's logical START at its right edge), so `hit_test_geom` resolves an `x` at or beyond the outermost slots through `line_edge_at` from the paragraph's base direction alone (`LineGeom::rtl`): right of an LTR line / left of an RTL one = `end_byte`, the other side = `start_byte`; single-direction lines are unchanged. `SelectWordAt` does not probe the nearest SLOT either (a slot sits between two characters, so the right half of a word's last letter selected the space after it): `word_target_geom` picks the CHARACTER under the pointer (`char_start_under_x`, adjacent stops of one run, smaller byte) and, past a line's end, that line's last word (`word_probe_offset` skips trailing whitespace). The boundary itself is still the whitespace classifier `Paragraph::word_bounds` (offset = the character to its right; not yet UAX #29, see `UX_BEHAVIOR_SPEC.md`). Word motion (`step_word_left/right`) was already purely logical. Specs: `word_select_tests.rs`, `ts/e2e/word-select-bidi.spec.ts`.
- **The caret's line is ONE resolution (epic #555, memo §1/§4).** A caret at a wrap point (line k's `end_byte` == line k+1's `start_byte`) lies on two lines; `caret_line(geom, pos, hint)` picks one with the engine's `caret_line_hint` (`LineHint::Following` = the start of the next line, the default; `Preceding` = the end of its own line). Only geometry sets it: `PlaceCaretAtPoint` / `ExtendSelectionToPoint` from the line hit, Up / Down / PageUp / PageDown from the line landed on, End (`Preceding`), Home (`Following`); `apply` resets it for every other `moves_selection` command. The caret rect, the vertical walk, `line_home` / `line_end` and `page_step` resolve the current line through it — never a bare `.find(start..=end)`. Vertical moves land only on lines `reachable_at_x(geom, ideal_x)` (inside a table: the cell of each row nearest to the sticky x, at every nesting level), so a taller neighbour cell is never "the next line" (a click needs no x-only probe: it resolves the cell under the POINT by its border box, #568, see the click bullet above). With a selection, Left / Right only collapse it (to its end when the press is logically forward after the RTL flip). Undo / Redo restore the selection around the step (`Engine::undo_carets`, keyed by `UndoStack::current_step()` ids, recorded by `apply`); Enter in an empty list item outdents / leaves the list (`empty_list_item_exit`). Specs: `nav_cursor_tests.rs`, `ts/e2e/nav-cursor-matrix.spec.ts`.
- **`HiddenInput`** (`components/HiddenInput.tsx`): the `<textarea>` is the OS text-input citizen. `beforeinput` → engine commands; IME via `Begin`/`Update`/`EndComposition`, committed on end, with an inline underlined on-canvas preview during composition (shipped in Phase 5, see below); native `copy`/`cut`/`paste` events → the async `navigator.clipboard`. It tracks the caret so IME popups anchor, and refocuses on `pointerup` — a canvas click blurs focus to `<body>` first. Issue #650 — the async cut deletes what it COPIED, never the live selection after the awaited clipboard write: `planCutDelete` compares `EngineClient.sentWrites` (selection-moving / document-changing commands POSTED, + generation) at the copy and at the delete — nothing posted → `DELETE_AT_CARET`; only the selection moved → `DELETE_RANGE` of `CLIPBOARD_PAYLOAD.range` (the copied linear BODY range; absent for a story / cell rectangle); otherwise nothing is deleted (`CutNotDeletedError`, a UI message). e2e: `cut-selection-race.spec.ts` (the `'CUT'` burst step).
- **An IME commit belongs to the story it was composed in (issues #663 / #727 / #728, clean-room memo §10).** A click ends a composition by blurring the textarea, so the click's command reaches the engine BEFORE the `EndComposition` the browser's `compositionend` posts. `CompositionOrigin` records the selection / story the composition started from and `Engine::commit_composition_with` commits there (the live selection stays where the click put it). Every command that switches `active_story` (the `PlaceCaretAtPoint` text-box / note routers, `EnterHeaderFooter`, `ExitHeaderFooter`, `InsertFootnote` / `InsertEndnote` / `InsertTextBox`) first calls `Engine::flush_composition_for_story_switch` — right before the switch, after everything that can refuse the command: the composition commits in its own story (protection gate included, one undo step) and `composition_flushed` makes the trailing `UpdateComposition` / `EndComposition` no-ops. A new story-switch path must call it too. Every end of a composition goes through `Engine::take_composition` (the handler, the protection gate's refusal and the form-field edits the gate performs itself, `perform_form_edit`), never a bare `composition.take()`. Specs: `text_cursor_tests.rs`, `ts/e2e/text-cursor-matrix.spec.ts` row 37.
- **Undo / Redo keep the open story, never another one (issues #715 / #787).** The undo stack is shared with the body, so a step can move the section of the open header or the anchor of the open text box. `Engine::story_history` reads what is needed off the tree the step LEAVES, and `story_validity_guard` maps the story to the one it goes to: `engine::section_after_history_step`, `engine::text_box_after_history_step` (the step is one change of the block list; a box inside it is found by its content, #787). What cannot be mapped goes back to the body. A new story addressed by a body position needs its arm there. Specs: `hf_story_history_tests.rs`, `text_box_history_tests.rs`; e2e: `hf-undo-section.spec.ts`, `text-box-undo.spec.ts`.
- **A composition looks like its commit (issue #1008).** The composed text has the formatting it is about to get (`composition_style`: the replaced text's, else what typing there produces, with formatting armed for typing on top) through the one style fold; never read the run's own attributes for it. Outside tables the paragraph's layout splices it in (`composition_preview`); a table is laid out from its content, so for a cell the layout runs on the document the commit would make (`Engine::with_cell_composition`). `Engine::typed_over` is the one edit behind typing, the commit and that preview. Specs: `composition_style_tests.rs` (every line and glyph before the commit = after it).
- **Pictures paint from bitmaps the WORKER decodes, after every command that can add a blob (issue #506).** The renderer draws a grey placeholder for a picture whose `ImageBitmap` the engine's `image_cache` lacks, and the worker used to decode only after `OPEN_DOCUMENT` / a recovery — an `INSERT_IMAGE` painted grey for the rest of the session. Now `handleClientCommand` runs `mediaDecodePlan(commandMeta(cmd), reply)` (`ts/src/engine/media-decode.ts`, unit-tested: any `mutates_doc` / `new_document` command that did not answer `ERROR`), asks `Engine::pending_media_entries()` (only the blobs with no bitmap or a STALE one — `engine-wasm/src/media_registry.rs` fingerprints the bytes each bitmap was decoded from, because the engine re-mints `nge_img_<n>` after an undone insert and a key-only check would paint the old picture), decodes them with `createImageBitmap`, registers them, and repaints once (`runMediaPass` → `repaintAllPages`). Issue #574 — a NEW document repaints too: its page canvases are re-registered (and paint) only when the open changes the page count, so skipping the repaint left an opened one-page document's pictures grey until the next edit (e2e: `open-pictures-paint.spec.ts`). A blob that does not decode is reported once and keeps the placeholder. Vello still draws the placeholder for every picture (`vello_backend.rs`, issue #1); the registration itself is renderer-agnostic. Dev-only test hook `EngineClient.probePagePixels(page, points)` reads single pixels back worker-side (the grey placeholder is opaque non-white, so `probePageInk` cannot tell a bitmap from it).
- **An inserted picture is sized by ONE rule: natural size, scaled DOWN to the text area (issue #720).** `InsertImage` used to scale every picture to a fixed 6 in (`FitPage`: 5 in), blowing small ones up. Now `engine::natural_extent_emu` (`engine/src/image_natural.rs`: pixels at 96 dpi, or the density a PNG `pHYs` / JPEG JFIF header declares — header bytes only, bounded by `MAX_PNG_CHUNKS` / `MAX_JPEG_SEGMENTS`) gives the natural size, `DocumentTree::text_area_at(path)` is the ONE "room at this position" (the section's `column_width_pt`, or the INNERMOST table cell's content width — the same `cell_content_twips` `InsertTable` divides for a nested table, #563; paragraph indents do not narrow it), and `engine::shrink_to_fit` only ever shrinks (`FitWidth` = width, `FitPage` = width + the page's content height, `Original` = no shrink); `fit_extent_within_bound` (#459) still runs last. Never add a second "available width" computation or a fixed picture width. e2e: `image-insert-size.spec.ts` (real file input, `GET_IMAGE_RECTS` `width_emu`); native: `engine-wasm/src/image_fit_tests.rs`.
- **A selected picture is an OBJECT selection that replaces the caret (issue #554; clean-room memo `onlyoffice-cursor-memo.md` §9).** Image selection is shell-side (`selectImageByPoint`), so the engine's caret stays wherever it was; `CaretOverlay` is hidden while `store.selectedImage()` is set and `HiddenInput.onKeyDown` resolves the key against the picture first (`ts/src/input/image-keys.ts`, `planImageKey` pure + unit-tested, `runImageKey` posts the commands synchronously so they are queued ahead of any `beforeinput`): Delete / Backspace → ONE `DELETE_RANGE` over the 3-byte `U+FFFC` sentinel (one undo entry, caret left at the anchor); Left / Right → `SET_SELECTION` collapsing to the picture's VISUAL edge (`ImageRect.rtl` says whether `at` or `at + 3` is the left one) and stop; Up / Down → caret before / after, then `MOVE_CARET`; a typing key (a character, space, an IME / dead-key placeholder: `isTextKey`) and Enter → `SET_SELECTION` at `at + 3`, the caret just AFTER the picture, then the key proceeds — the character goes in behind the picture and the picture is KEPT (never replaced), Enter splits behind it so the picture stays on its line (issue #780: Word for the web, oracle epic #733 K1-K3, verified live; "after" is the LOGICAL end whatever the paragraph direction, only the arrows are visual; Insert Picture needs no engine change — `INSERT_IMAGE` already answers with the caret past the new sentinel and the shell object-selects the picture, so the first keystroke continues behind it); Escape and Home / End → caret just before the anchor, then the key proceeds (the line's start / end, as in Word). Issue #789 (Word for the web, 2026-12-24): Tab / Shift+Tab object-select the next / previous picture of the same story in DOCUMENT order and insert nothing (`adjacentPicture` + the store's `stepSelectedImage`: it scrolls the picture into view, stays put at the ends, and grows the lazy layout while `PAINTED.image_count` says pictures are not listed yet); PageUp / PageDown scroll `.editor-viewport` and keep the picture selected; Ctrl+V / Ctrl+Shift+V keep it selected and the paste REPLACES it as one undo step (`HiddenInput.pasteHere` → `PasteOptions.replacing`: the sentinel's `SET_SELECTION` is posted right before the command that inserts, so nothing comes between them and an empty clipboard changes nothing — nor does a plain paste whose every character the text door drops, over any selection: `do_paste_plain`, like the rich paste without content); a picture that is selected only because it was just put in (`ImageAddr.inserted`, a click or Tab drops it) is NOT replaced, the paste goes behind it (`pasteOver`: two screenshots pasted in a row are two pictures); the Ctrl+Z after a replacing paste shows the picture object-selected again (`reselectUndonePicture`, matched against the picture list, never guessed from the range). A picture inside a text box is addressed by a story-rooted path, so its keys only act while the engine is editing THAT box (`storyMatches`; `DeleteRange` is body-only, so Delete there is `SET_SELECTION` + `DELETE_AT_CARET`, gated on the engine echoing exactly the sentinel range); from outside its box Delete is swallowed — never continued, a continued Delete would eat a character at the stale caret. Issue #573 — the pictures of the header / footer being EDITED are objects the same way (memo §2: only the active story's drawing layer is hit-tested): `GET_IMAGE_RECTS` lists them only while their part is the active story (anchor page, `ImageRect.story_area` `Header` / `Footer` + `story_rid` = the part, `story` empty, `path` rooted in the part); `RESIZE_IMAGE` / `MOVE_IMAGE` / `SET_IMAGE_WRAP` with an empty `story` address the part (`StoryPolicy::PictureStories`, refused in notes); `pictureHittable` keeps header pictures inert from the body and body pictures inert from the header, and `pointer.ts` resolves a press on the active part's picture BEFORE the band-zone gate (a header drawing that reaches below the band still selects); a double-click on a body picture from the header exits AND selects it. What takes the caret elsewhere (`GO_TO_*`, a selected range that is not the picture's own, an undone step elsewhere) ends the object selection, or the next key acts on a picture out of sight: `leavesPicture` (`image-keys.ts`), asked once in `engine-store.ts`; a new command that jumps joins it (e2e: `image-selection-flows.spec.ts`). e2e: `text-cursor-matrix.spec.ts` row 11. e2e: `image-insert-keys.spec.ts` parks the caret at the top of the document before clicking the picture (a caret left right after the insert makes Backspace pass by accident, and typing / Enter now land behind the picture from the caret the insert leaves — only a parked caret proves the plan placed it); its #780 block is the K1-K3 matrix through real keys plus a click + letter + Enter burst (shown to fail when `runImageKey` is deferred by a task or typing / Enter plan `before`). The text `documentText` reads leaves pictures out (#579), so a spec that asserts WHERE a picture sits uses `textWithPictures` (`ts/e2e/helpers/images.ts`: the sentinel put back from `GET_IMAGE_RECTS` `path` + `at`).
- **A formula is an inline object like a picture, set by us and saved as it came (issue #858).** `<m:oMath>` / `<m:oMathPara>` used to show as nothing. `format-docx` `parts::omml` reads it into `engine::math::MathFormula` (`InlineKind::Math`: one U+FFFC, one caret stop on each side, Backspace takes it whole), `layout::math` sets it by The TeXbook, MathML Core and the font's OpenType `MATH` table, every painter gets glyph runs and rectangles, and the writer replays the element's bytes. `MathFormula::linear_text` is its plain text, its `role="math"` label (`A11yObjectKind::Math`) and its text in the PDF. The face (`fonts.json` `math`, DejaVu Math TeX Gyre) loads for a document's first formula, never at boot (`Event::MathFontWanted`, ahead of the reply → the font registry, which counts it among the loads an export waits for). Rules: `render.md` and `docx.md`, "Formulas". Read-only: editing is #898, finer layout #899. e2e: `formulas.spec.ts`.
- **Shapes, lines, groups and VML are drawings, not grey boxes (issue #856).** `InlineObject::drawing` (`engine::Drawing`, read from DrawingML, VML and a SmartArt's drawing part) is a read-only view beside the source bytes; layout lowers it to one `layout::DrawingBox` of path / picture / text items that all three painters read (`.claude/rules/render.md` "Shapes and vector drawings", reader rules in `docx.md`). For the shell a shape IS a picture without a blob: it is in `GET_IMAGE_RECTS` with an empty media key, so selection, handles, keys, wrap, delete and undo are the picture's. A resize or a drag is saved in the numbers of its `<w:drawing>`; a wrap change and VML are not yet (#941). A copied shape does not paste yet: the paste notice says so (#968). Golden `shapes` (the worker packs the text fixture itself, `ts/src/harness/stored-zip.ts`); e2e: `shapes.spec.ts`.
- **Content controls work like Word's (issue #862; the old form fields: #275 / #448).** `SelectionChanged.control` (`ControlState`: kind and value, title, range, rects, locks, look) says which control the selection is in; `Command::SetControlValue { at, value }` ticks, chooses or sets a date, one undo step, nothing when nothing changes. `engine-wasm/src/content_controls.rs` holds every rule and stands right behind the protection gate (`control_gate`): a placeholder is one object (`widen_over_placeholders` in `store_selection`) that goes with the first character and is back, selected, in the edit that empties the control (`settle_controls`); the arrows and a click stop ON a check box, Space ticks it; locks and controls that take no typing answer a typed error (`ControlContentLocked`, `ControlLocked`, `ControlNotTypable`) the toast words, and the formatting buttons go through `protectionRefusal` too. A link command asks about the text it changes, not about the caret (`control_link_gate`); Replace says why, Replace All counts what it left (`replaced.skipped`); a match never lies across a control's boundary and a prompt is no text (`engine::content_control::search_walls`, #845). A new command that puts content at the caret joins `edits_at_selection`. A click ticks through a SECOND command: the reply to the press says `control.clicked`, `pointer.ts` sends `SET_CONTROL_VALUE` when the button comes up without a drag; a selection command never edits the document. `@nge/ui` `ContentControls` (one per page) draws the frame, the title tab, the list and the calendar (`controlCalendar.ts`, Hijri with it); `aria-hidden` frame, the state in words in its live region. e2e: `content-controls.spec.ts`, `form-fields.spec.ts`; native: `content_controls_tests.rs`, `form_field_tests.rs`.
- **A picture crosses the clipboard by its BYTES, never by its media key alone (issue #579).** A key (`nge_img_<n>`) means something only in the document that minted it — every document counts from one, so in another tab it names nothing or ANOTHER picture. `GetSelectionAsClipboard` writes each picture as `<img src="data:…">` (`engine::html::to_clipboard_html`; the `data-rel-id` / `data-media-key` pointer rides along) plus the additive `ClipboardPayload.media` blobs, and leaves pictures out of `plain` (`DocumentTree::targets_plain_text`, the #561 walk: no U+FFFC — a picture-only copy has an EMPTY `plain`, so the shell's "nothing to copy" test is `isEmptyPayload`, never `plain === ''`). The payload embeds at most `engine::media::MAX_CLIPBOARD_MEDIA_BYTES` (16 MiB) of pictures in all; past it (or for a format outside png / jpeg / gif / webp) a picture travels by key only, marked `data-nge-media="too-large"` / `"unsupported"` with its `data-nge-media-fp` fingerprint. `PasteHtml` (and a `.html` open) resolves every `<img>` through `engine::html::HtmlTarget` (its picture half): a `data:` picture (decoded by `engine::media::decode_image_data_uri` — allow-listed type, matching file signature, size-bounded before decoding) is registered under a key minted in the TARGET (`engine::media::mint_media_key`, the ONE minting rule `insert_inline_image_at` uses too) unless its own key still names those very bytes there (same-document paste keeps the pointer); a key-only picture whose key names no blob here, or another blob than its fingerprint says, is dropped — never a bytes-less picture (it would save as an `r:embed` no relationship resolves) or the wrong one. The worker's #506 decode pass paints the new blob. The shell also writes a lone PNG picture as `image/png` (`pictureFlavour`). `engine::base64` is the ONE base64 codec (format-html / format-docx use it). e2e: `clipboard-picture-cross-document.spec.ts` (two pages; B's own picture owns the source's key).
- **A copy carries what a paragraph and a table ARE, and a paste reads it back (issues #714 / #716 / #713).** `engine::html::to_clipboard_html(blocks, source_doc)` writes a paragraph as `<p>` / `<hN>` (`outline_heading_level` 1–6) with `dir`, `style="text-align:start|end|center|justify"` (logical) and `data-nge-style="<style id>"`; consecutive list paragraphs as nested `<ul>` / `<ol>` (the level's number format) with `data-nge-list="<numId>"`, one list element per level, so the NESTING depth is the level (a skipped level opens an unmarked `<li style="list-style-type:none">`); a link as `<a href>` (`safe_link_target`: `#anchor`, relative, or http / https / mailto / ftp / tel — a control character anywhere (a browser drops tabs / newlines, `java\nscript:`) refuses it, anything else is no link, on both sides); a table with `<colgroup>` (exact `pt` widths), `colspan` (`gridSpan`), `rowspan` and no cell where a merge covers one — `engine::Table::row_spans()` is the ONE reading of a vertical merge (by GRID column; the clipboard, `format-html`, the a11y mirror and PDF tagging all use it). `PasteHtml` / a `.html` open adopt the fragment through `engine::html::HtmlTarget::new(doc)` → `from_html_blocks_into` → `finish()` (`HtmlAdoption { media, numbering }`): `BlockFrame`s (every block container is pushed, so its end tag pops exactly it; implied `</p>` / `</li>`) give each paragraph its innermost declared `dir` / alignment (physical `left` / `right` read against the declared direction, else the first strong letter) / style (`data-nge-style`, else `<hN>` → `HeadingN`), an `<li>` its list at the nesting depth (the fragment's `numId` kept where the target defines that level with the same kind — a paste back continues its list — else `synth_list_definition` of the item's kind, once per fragment list), the target's style cascade re-derives `props` (#560) and the list is bound through `StyleCascade::bind_list` (#630: the MARKUP decides membership — a non-item paragraph whose style binds a list records the explicit removal); `<td>` / `<th>` are placed on the HTML grid (`rowspan` → `Restart` + covered `Continue` cells, `rowspan="0"` to the end, spans bounded by 63 columns), nested tables stay in their cell. Issue #617 — a table's OWN formatting crosses in `engine/src/html_table.rs` (both directions): each cell's CSS carries the borders / shading it PAINTS (`DocumentTree::table_format`, for other applications), and `data-nge-table-style` / `data-nge-table` / `data-nge-row` / `data-nge-cell` lists carry style id, `<w:tblLook>`, table borders, widths, alignment, indent, margins, row height / header / cantSplit and which cell values are only `inherited` — dropped again where the target defines the style (or the table names none), kept as direct formatting where it does not (then the id is dropped). A new table / row / cell property that should survive a copy is added there, bounded on read. Issue #801 — text in a character style crosses the same way in `engine/src/html_char_style.rs`: the markup shows its whole look, the run's `<span>` names the style (`data-nge-character-style`) and which of those values are the run's own (`data-nge-own`); a target that knows the style takes just these (a Word built-in it lacks comes along, `HtmlAdoption::styled`), any other keeps the look as direct formatting. Every attribute value the writers take from the document goes through ONE escaper, `engine::html::escape_attr_into` (`&` `<` `>` `"` `'`; `format-html` uses it too), and `extract_attr` decodes character references. e2e: `clipboard-structure.spec.ts`, `clipboard-tables.spec.ts`; native: `clipboard_fidelity_tests.rs`, `clipboard_range_tests.rs`.
- **Links have ONE reading and ONE edit (issues #846 / #149 / #285).** `Paragraph::links()` is every link of a paragraph, a `<w:hyperlink>` or a `HYPERLINK` field, with `Hyperlink::address()` (the clipboard writer and the PDF read it too, #890; the HTML file export writes no link yet, #918); `DocumentTree::link_scope` decides what a link command is about (the link touched, the selected text, a new link at the caret) for the dialog and the command alike, `try_set_link` / `try_remove_links` (`engine/src/links.rs`) do it in any story, one undo step, recorded in review mode as deletion + insertion. Typed text stays OUTSIDE a link at both ends and never takes its look (`Paragraph::typing_style_beside_links`): deliberately not Word's rule at the end, Google Docs agrees with us. An address is data: `engine::openable_url` is the ONE rule for what may be opened (absolute + `safe_link_target`'s schemes), asked when a link is made, again when it is resolved (`LinkDestination::{Url, Place, Missing, Blocked}`) and by the PDF export before it makes one clickable; `normalizeLinkAddress` (`@nge/core`) only turns typing into a target and words the refusal. Commands: `SetLink`, `RemoveLink`, `GetLinkContext`, `ResolveLinkAtPoint` (read-only, in the story under the point), `GoToPlace { Bookmark | Heading }` (enters the story the place is in as a search does, lays the document out as far as the place needs; the navigation pane and the Bookmark dialog use it too), `GetDocumentOutline` (every heading and every bookmark, #866); `SELECTION_CHANGED.link_at_caret`. Shell: one `LinkDialog` per engine (`linkDialogFor`; `beforeShow` hands over a selected picture; Insert waits for `GET_LINK_CONTEXT`, else a quick Enter replaces the selected text), one `LinkCard` (full stored address, nothing is ever fetched for it), `ts/src/input/link-follow.ts` (Ctrl/Cmd+click, the hand), new tab only (`openExternalLink`); an address on screen goes through `shownAddress` (an override character in it would draw another host). Specs: `link_tests.rs` (engine, engine-wasm), `writer_link_tests.rs`, roundtrip step 115, `ts/e2e/links.spec.ts`; UX_BEHAVIOR_SPEC §XI.
- **Caret / selection / a11y are DOM overlays**, not canvas-drawn — `CaretOverlay`, `SelectionOverlay`, and a visually-hidden `AccessibilityTree` (`role="document"`, one `<p dir>` per paragraph, `<span>` per style run; the browser's UAX-#9 handles BiDi for the screen reader). The worker broadcasts an `AccessibilityTreeDelta` (changed-paragraph patches) after every doc mutation (fine-grained deltas shipped in Phase 5, see below). Engine geometry is device-px; overlays divide by `devicePixelRatio`.
- **The a11y mirror's list and heading semantics (issues #758 / #628).** `A11yParagraph` carries the facts, the shell builds the structure. `list` (`A11yListItem { num_id, level, marker }`, `engine-wasm/src/a11y_delta.rs` `a11y_list_item`: from `list_item` + `resolved_marker`; a list paragraph that shows no marker is none) becomes REAL nested lists (`<ul role="list">` > `<li role="listitem" aria-level>`: the marker as text, the `<p dir>`, the item's own text box / footnote regions, its nested list) — `ts/src/a11y/lists.ts` `planLists` (pure, unit-tested) decides who nests in whom, `tree.ts` `arrange` moves only what is out of place and keeps the `<li>`s. `aria-posinset` / `aria-setsize` are counted by the SHELL, and only for a numbered list an ordinary paragraph interrupts; never put a count in the bridge node (an Enter would re-send every item). `heading` (`engine::toc::HeadingLevels`, the memoized walk of `outline_heading_level` — the one resolution the TOC, the PDF outline and the HTML export use) becomes `role="heading"` + `aria-level`; a NUMBERED heading is a heading whose text starts with its number, not a list item. `diff_a11y` ignores marker text when it matches paragraphs and sends the new numbers as `A11yPatch::Relabel { index, markers }`, last in the delta with final indices: an Enter at the top of a 200-item list is 1.8 KB, not 56 KB; one keystroke in it is one ~280-byte `Update`. The changed region grows or shrinks at the ONE place that needs the fewest `Update`s (`split_point`), so an Enter above a table does not re-send the paragraphs in between, and what only stands on another block number afterwards (a table, a text box) gets one `A11yPatch::Shift`, first in the delta (#829). A new `A11yParagraph` field must be compared in `same_but_marker` (destructured whole). A list item's paragraph is no direct child of `.a11y-mirror`: e2e specs find it with `.a11y-mirror p`. Specs: `a11y_semantics_tests.rs`, `lists.test.ts`, `ts/e2e/a11y-lists-headings.spec.ts` (Chrome's computed tree through CDP).
- **The caret is the TEXT's height, not the line box's (issue #557, clean-room memo §11).** `caret_rect_geom` hangs it off the line's baseline (`LineGeom::baseline`): top = baseline − the caret run's ascent (raised by its sub / superscript shift), height = that run's ascent + descent (`RunGeom::caret`, measured in the geometry walk from the face the line pitch uses — `metrics_font`, else the run's face — via `LineMetrics::caret_extents`, no line gap); at a same-x style seam the run on the LEFT wins (`caret_slot`). A runless line (empty paragraph, doubled soft break) takes the paragraph MARK's extent (`Engine::caret_mark_extents` → `mark_line_metrics`, the one resolution `mark_line_extents` also sizes that line with). Selection rects keep the full line box. `CaretOverlay` only converts to page-local CSS px, draws in `attrs_at_caret.color` and restarts its blink on every caret update; the reveal (`createCaretReveal`) fires only when the caret MOVED (`caretMoved`: another rect or story, or an edit — a no-move key keeps a scrolled view). A new document answers `DOCUMENT_LOADED`, not `SELECTION_CHANGED`, so the worker broadcasts `Engine::selection_event()` after one (else the overlay keeps the previous document's caret). e2e: `caret-extent.spec.ts`.
- **The overlay draws ONE caret write per frame; a vertical move writes at once (issue #559, memo §11).** The engine store owns the only scheduler (`ts/src/components/caret-frame.ts`, `createCaretFrameScheduler`, unit-tested with a hand-driven clock) between `SELECTION_CHANGED` and what the `CaretOverlay`s draw: `store.caret` stays the engine's latest rect (IME anchoring, the reveal, the toolbar), `store.overlayCaret` is the rect applied by the newest rAF callback — a burst of replies is one `.caret` style write and one blink restart per frame, a hidden tab is served by a 100 ms timer (`createCaretReveal`'s fallback), and `applyCaretAtOnce` (the ONE policy, `caret-frame.ts`) applies a reply in the task that delivers it — superseding any waiting value — when it answers a vertical `MOVE_CARET` (Up / Down / PageUp / PageDown, flagged by `client.onCommandReply` which runs before the fan-out), when no caret is drawn (a picture is object-selected or a #506 hold is pending: its release is a microtask AFTER the fan-out and must not reveal the previous rect), or when the caret entered / left a story (the band overlay switches in that task). The e2e helper `settle()` therefore also waits two animation frames: a spec that reads `.caret` after a worker round-trip sees the applied rect. A new path that moves the caret must go through `store.overlayCaret`, never restyle `.caret` itself. e2e: `caret-frame-coalesce.spec.ts` (an in-page `MutationObserver` + rAF frame counter; shown to fail with every push immediate, and with vertical pushes deferred).
- **A collapsed Backspace / Delete has ONE planner for the body and every story (issue #565).** `Engine::collapsed_delete_plan(doc, caret, forward, by_word, tracking)` resolves the step over whichever tree it is handed (`delete_target_in` — the caret's own paragraph, the `doc_paragraph_neighbor` document-order walk, the row 20 word classes, field widening) and answers `Nothing` / `Range` / `SelectField` (#570: a step reaching into a field selects it first) / `EnterNextTable` / `RemoveAboveTable` (#555 row 28, Word for the web 2026-12-23: a step that leaves the caret's container deletes nothing; Delete at the end of a non-empty paragraph before a table moves the caret to the start of its first cell, no edit and no undo step; only an EMPTY paragraph there is removed — recorded in review mode, never across a section break — and the caret goes to the END of the paragraph above it, else to the first cell: #756, `DocumentTree::remove_empty_paragraph_above_table`); `do_delete_at_caret` applies it to `undo.current()` and `story_delete_at_caret` to the story's synthetic tree (it used to address `bpos_top(top_idx, …)`, the TABLE for a caret in a header / footer cell, so the range straddled two containers and nothing was removed). Issue #776 — Backspace is finer than the caret: it takes ONE combining mark (`Mn` / `Me`: a haraka, a Hebrew point, a combining accent) and leaves the letter; a ZWNJ, or a ZWJ that joins no two emoji, goes alone the same way (#811) (`engine::Paragraph::backspace_offset`, module `backspace`, which also lists what stays whole: emoji sequences, variation selectors, the U+FFFC sentinel); arrows, forward Delete and Ctrl+Backspace keep whole clusters / words (`prev_offset` / `next_offset`). Tracked text edits work the same in every story (#368, `.claude/rules/docx.md` "Tracked changes in every story"); paragraph formatting inside a story is not recorded yet. e2e: `story-table-delete.spec.ts`, `backspace-combining-mark.spec.ts`; native: `story_delete_tests.rs`, `backspace_mark_tests.rs`.
- **Hidden text (`<w:vanish/>`) is not there for the reader and never lost unseen (issue #857).** WHICH bytes are hidden is ONE rule, `engine::HiddenText` (`engine/src/hidden_text.rs`, over the text-style cascade: a paragraph, character or table style can hide text, a run can show itself again), and the text a reader sees is `VisibleText` (both offset maps). Whoever shows, counts or hands out text goes through it: layout (`.claude/rules/render.md`), the a11y mirror, `to_plain_text` (the word count DOES count hidden words, #788), both clipboard flavours and the HTML export (`DocumentTree::without_hidden_text`), the PDF, the TOC, note numbering. A new reader of `Paragraph::text` whose result a user sees or takes away (Find and Replace: `find::SeenParagraph`) must do the same. In the editor every logical step (arrows, words, Backspace / Delete, selection ends) walks `hidden_view::CaretWalk`, never `p.text`: hidden text beside a character is crossed with it, a wholly hidden paragraph is no stop, a delete removes exactly what was seen (hidden text BETWEEN deleted visible text goes with it, at the selection's edge it stays — Word). Text put beside hidden text shows: a new text door calls `shown_insertion` (in the model `DocumentTree::with_shown_text`; or `shown_lines` / `shown_split`), else what the user types inherits `vanish` and disappears. Whether a caret stands at the start or end of its paragraph is asked of `VisibleText::{at_start, past_hidden_tail}`, never `offset == 0` or `== text.len()`: an arrow or a click stores it beside the hidden text. HTML from elsewhere (issue #981, `engine/src/html_hidden.rs`, before anything reads the markup): what its page does not display (`display:none`, the `hidden` attribute) stays out as a whole, Word's `display:none;mso-hide:all` comes in as hidden text. The Font dialog's Hidden box is `TextAttrsPatch.effects` (`engine-wasm/src/text_effects.rs`); a selection across hidden text reads `AttrsMixed.hidden`, and clearing the box brings it back. That box is the only tool that reads hidden text: the toolbar's look and its mixed states, the toggles and the Format Painter read what of the selection shows (`Engine::first_shown`, `attrs_mixed_over`, `range_flags`, `copy_formatting`), unless nothing else is selected. Not built yet: a "Show hidden text" view (#910) and Word's join of a paragraph whose mark alone is hidden with the next one (#911). e2e: `hidden-text.spec.ts`; native: `hidden_text_tests.rs`, `hidden_view_tests.rs`, `text_effects_tests.rs`.
- **Insert Table goes where the ENGINE's caret is (issues #600 / #754 / #771 / #779 / #759, oracle epic #733).** The toolbar sends `Command::InsertTableAtCaret { rows, cols }` (no position: the shell's mirror lagged a click); `InsertTable { at }` stays the explicit block-position form. `DocumentTree::insert_table_at_caret` (`engine/src/table_insert.rs`): a caret inside a paragraph's text splits it around the table, at a paragraph's start the table goes above it, at its end (an empty paragraph included — Google Docs keeps it, owner rule) below it; a section-ending paragraph keeps the table in its section. Every new table's grid divides `text_area_at` (the section column, or the cell a nested table lands in — never the old 6 765-twip constant), its paragraphs take a `TableSeed` (the insertion point's typing formatting on their marks; a right-to-left insertion paragraph by the layout's resolved direction → `<w:bidiVisual/>` + `<w:bidi/>` cells), and a cell minted into an existing table (Tab row, Insert Row / Column, split) takes the seed of its donor cell's end (`TableSeed::like_cell_end`, inside `cell_formatted_like`). Enter at the very start of the first cell of a table with no paragraph in front of it in its container inserts an empty paragraph above the table (`paragraph_above_leading_table`, hooked in `do_split_paragraph`). Native: `table_insert_tests.rs`, `insert_table_at_caret_tests.rs`; e2e: `insert-table-at-caret.spec.ts` (`burst` `{ click }` pins the click-then-toolbar race).
- **Page Setup is ONE change (issues #874 / #610).** The dialog sends one `Command::SetPageSetup` with only the parts the user changed (`packages/ui/src/pageSetupModel.ts` `changedParts`; nothing changed = nothing sent, #812). `DocumentTree::try_set_page_setup_at` (`engine/src/page_setup.rs`) makes them together or refuses them together (`NoTextArea`, measured on the page that comes out of it), and `SetPageMargins` / `SetPageOrientation` / `SetSectionDirection` are the same function with one part: never a second margin or orientation path. Mirrored margins (`<w:mirrorMargins/>`) are the DOCUMENT's, the other parts the section's; the side margins are then called Inside / Outside (`sideLabel`, the menu too). e2e: `page-setup-menus.spec.ts`.
- **Formatting tools and keys: ONE table, one engine command each (issues #847 / #848).** Every formatting key is a row of `@nge/core` `formatShortcuts.ts` (key + modifiers -> a ready `Command` without a position, or `'font-dialog'`); WHICH key a press is answers `shortcutCode(e)` alone (issue #971: the Latin letter it types, else the physical key), never `e.code` compared with a letter; `ts/src/input/edit-shortcuts.ts` is the one question `HiddenInput` asks, `withShortcut(title, id)` writes the same key into a toolbar tooltip: never a second key list, never a key label typed by hand. The default is prevented for every row, also when the engine refuses the command. Zoom has no key (the browser's, as in Word for the web); a dialog opened by a key goes through `requestUi` / `onUiRequest`. The commands (`ClearFormatting`, `CopyFormatting` / `PasteFormatting`, `ChangeCase`, `FormatSelection`: `engine-wasm/src/format_commands.rs`) act on the LIVE selection (range, cell rectangle, any story) and end in `Engine::commit_format`: one undo step, or none. The alignment KEYS toggle as in Word for the web (`DocumentTree::align_key_back`, asked once for the whole selection); the buttons' `SetParagraphAlign` never does. The rules live in the model: `engine/src/clear_format.rs` (a paragraph is reset when its mark or whole text is selected; links, language, highlight, direction stay), `format_painter.rs` (the target LOOKS like the source, ONE paragraph of the selection: the least direct formatting over its own style; a character style goes along by NAME, and clearing drops the name, #801), `change_case.rs` (Unicode's full mapping; spans move with the text, `CaseChange::map` moves the selection), `format_steps.rs` (each paragraph / run steps from what it SHOWS). "No highlight" is a fully transparent `bg_color`: whatever paints, saves or copies the colour behind text reads `SpanStyle::shading()`, never the field, or it comes out black (#1028). The painter's brush is ONE state per engine (`formatPainterFor`: off / once / locked), painted from `pointer.ts`'s `pointerup` behind the press's own selection command; Escape puts it down before it means anything else. Spec: UX_BEHAVIOR_SPEC §IX; e2e: `format-shortcuts.spec.ts` (every key once), `format-tools.spec.ts`.
- **List keys follow Word (issues #752 / #768 / #744).** A collapsed Backspace at offset 0 of a list item or of a paragraph with a direct start indent is `CollapsedDelete::Outdent` in the ONE planner (`collapsed_delete_plan`): the item first leaves its list keeping its text indent as direct `w:ind`, then the indent steps back to the previous 720-twip stop, and only then does the paragraph join (`engine/src/list_edit.rs`, `DocumentTree::backspace_outdent_at`); each such press is its own undo step, never part of a #774 delete burst (`Engine::burst_for`). `Engine::resolve_tab_key` routes Tab by Word's rule: at an item's START (or over whole items) the level changes — on the list's FIRST item the whole list moves (`Command::ShiftListIndent`, that list alone) — also inside a table cell; elsewhere in a cell Tab walks cells; inside an item's text Tab is a tab character. `Command::SetListNumbering { Restart | Continue }` (the `@nge/ui` "Numbering options" menu) rebinds the item and every later item of its list. e2e: `list-edit-keys.spec.ts`.
- **A list shows the number Word shows (issues #803 / #765 / #746 / #825).** Word counts per `<w:abstractNum>`, not per `<w:num>`: ONE rule, `engine::numbering::ListCounter`, for the reader and every edit; a new numbered list gets a definition of its own; `numbering.xml` is patched, never regenerated; what nothing uses is not saved; one speller for every counter (`engine::counter_format`). Rules and Word's measured sequences: `.claude/rules/docx.md` "How lists count". A spec that checks saved numbers uses `packageMarkers` (`ts/e2e/helpers/lists.ts`), a Word-rule reader that shares nothing with the engine. e2e: `list-numbering-word.spec.ts`.
- **A command that evaluates DATE / TIME fields says so (issues #793 / #751).** `CommandMeta::reads_clock` (F9, Insert Field, saves, exports, opens): `EngineClient` stamps it with the time it was issued, the worker installs that clock (`SetRenderDate`) right before the command in the same queue task and journals it right before the command's own row, so a replay reads the same time. `ts/src/engine/render-clock.ts` `clockAfter` alone decides whether the clock stays in force: a save, an export or a refused command puts the previous one back, a command that changed nothing repaints. The engine core never reads a wall clock; never send `SET_RENDER_DATE` by hand.
- **Find and replace is answered over the document as it is; nothing keeps a position (issue #845).** Every request carries the query and is read against the current tree; "current" is the match the SELECTION covers. ONE matcher, `engine/src/find.rs` (`DocumentTree::find`; `FindQuery` is the option set): full Unicode case folding, composed = decomposed, accents count, spaces / quotes / hyphens unified, the kashida never counts, harakat only with `match_harakat`, alef / ya / ta marbuta forms are one only with `same_letters`, a soft line break is a space, objects / live fields / page breaks are walls, tracked-deleted and hidden text (#857) is not there, a grapheme cluster is never cut, whole words are `Paragraph::word_bounds`. A match may span hidden text; the replacement leaves it where it is (nobody can see what would be lost). A paragraph is read where it stands (`DocumentTree::paragraph_in`, `find::Reader`), never through `story_tree`, which copies the story, for the body the whole document; stories are edited in place and a paragraph is gone through once, however many matches it has (review mode too: `replace/sweep.rs`). Order: body (a text box where its anchor stands), headers, footers, footnotes, endnotes; a part once however many pages paint it. ONE replacement, `engine/src/replace.rs` (`replace_matches`: first character's formatting, the tracked path in review mode, links / comments / fields moved along, `Replaced::moved` maps the caret and the stashed selection): Replace is one undo step, Replace All one for the whole document. engine-wasm `find_replace.rs` holds the commands: `Find` (exact count, <= 500 rows), `GetFindHighlights` (searches only the pages asked for, <= 50), `GoToMatch` (enters the match's story, grows the band only through `lazy_nav_reach_shown`, journalled as `RestoreSelection`), `ReplaceMatch` / `ReplaceAllMatches` (journalled as sent; under `forms` protection only form content is replaced, the rest counted in `SELECTION_CHANGED.replaced.skipped`). `can_enter` is the list of stories a match can be gone to: relax it with #162, the pane already says so per row. Shell: `@nge/ui` `findSession.ts` is the state machine (no DOM, unit-tested; the pane publishes it with `provideFindSession`, the per-page `FindHighlights` overlays read it): one search in flight, the newest text wins, a step sends the waiting text FIRST, its own commands are no news, an edit (`createEditorState().documentRevision`) redraws the highlights of the visible pages at once and counts again after 200 ms. The current match is never drawn as a highlight. The search box is not bound to engine replies. Words of the pane: `navigationModel.ts`; its Headings tab reads `GetDocumentOutline`. Spec: UX_BEHAVIOR_SPEC §VI. e2e: `find-replace.spec.ts` (the `burst` step `{ into, text | press }` types into any box); native: `find_tests.rs`, `replace_tests.rs`, `find_replace_tests.rs`.
- **A caret reveal placed by estimate is repeated (issue #845).** A jump past the laid-out pages is answered before the new page cards are mounted, and every card's rounding (~0.45 px) makes the extrapolated place wrong (34 px at page 76, a page in a long book). The host's `caretBox` sets `ViewBox.estimated` while the caret's own card is missing (`shellCaretBox`), and `createCaretReveal` looks again after each paint until it is not, standing down for a later user scroll as always.
- **Schema growth (additive).** Phase 4 added the `HitTest`, `SelectWordAt`, `DeleteAtCaret`, `RequestAccessibilityTree`, `GetSelectionAsClipboard`, `PastePlain` commands; the `HitResult` and `ClipboardPayload` events; the `Point` type; and `can_undo`/`can_redo` on `SelectionChanged`. The dead `AccessibilityTreeChanged` + `A11yDelta`/`A11yNode` were repurposed (the event now carries `A11yTree`) — done only because they had zero consumers.

## Phase 5 — hardening, QA harnesses, telemetry, release

The Phase 5 **engineering** work is complete (`v0.5.0-beta.1`). D5.6 / D5.9 /
D5.10 are external/human sign-offs, not code.

- **Visual-diff farm (D5.1).** `tools/visual-diff/run.mjs` gained a `TIERS`
  config + farm mode — `--tier A|B|C` runs every committed golden in one
  invocation at the tier tolerance; single-case mode is preserved. The §3
  200-doc tier corpus is not populated, so the farm runs the real Phase-3
  goldens under `tools/visual-diff/golden/`.
- **Memory snapshot (D5.2).** `tools/memory-profile/run.mjs` loads each
  `tests/perf/{50,100,250,500}p.docx` and checks the engine WASM heap + JS
  heap against the §5 budgets and, since issue #476, against measured
  **regression pins** (§5 budgets sit 5-10x above the real footprint; pin =
  three quiet release runs x 1.5, rule in the `PINS` comment). `Np.docx` must
  LAY OUT to N pages in the shell: the run prints each fixture's page count
  and `--budgets` fails when one is > 10 % off nominal.
  `tools/perf-fixtures` (a workspace crate) generates those `.docx` files with
  `build_minimal_docx`; `PARAS_PER_PAGE` (6) is a calibration against the line
  pitch + font stack, not a property of the text — re-calibrate it (module
  docs) when a pitch change moves the page counts (it had drifted to 3.3x
  after #329 / #475). It also emits
  `crates/engine-wasm/tests/fixtures/long_single_section.docx`, the frozen
  1000-paragraph anchor the engine-wasm layout fingerprint pins read, so a
  perf re-calibration never re-pins them.
- **Performance harness (D5.3).** `tools/perf/run.mjs` measures cold start,
  insert-char p95 (one-page seeded doc) and open-50p-doc against §6 tier
  budgets. `--strict` gates cold start, worker boot, SAB transfer, insert p95
  and (issue #476) open-50p — it opens in tens of ms since incremental
  relayout shipped, so the old "ungated" excuse expired — and fails when
  `50p.docx` no longer lays out to ~50 pages. The timing budgets stay at the
  §6 contract values: insert p95 on a shared box spreads 5-13 ms between
  identical runs, too wide to pin tighter.
- **PDF/A-1b (D5.4).** `format-pdf` emits true PDF/A-1b for `PdfProfile::A1b`;
  `crates/format-pdf/build.rs` synthesizes the sRGB ICC profile — no binary
  blob in the tree. `tools/pdf-validate` is the veraPDF harness.
- **Fuzzing (D5.5, scaled up by issue #90).** `fuzz/` is a cargo-fuzz crate
  in its **own workspace** with six structure-aware targets, all
  compile-checked on stable via `cargo check --manifest-path fuzz/Cargo.toml`
  (`cargo +nightly fuzz run` is the nightly flow, `.github/workflows/
  fuzz-nightly.yml`, ≥ 30 min/target with `-fork=4` so one already-known
  crash doesn't stop a whole session, crash minimization + `gh issue create`
  auto-filing):
  - `docx_reader` / `docx_roundtrip` (new) — `fuzz/src/docx_gen.rs` builds
    schema-shaped WML (random `pPr`/`rPr`/`tbl`/`sectPr` trees, valid and
    deliberately-invalid attributes) inside a minimal OPC zip, not raw
    bytes, then `read_docx` / `read → write → read`.
    Issue #358 widened it: complex fields (balanced / not, nested to 40),
    `fldSimple`, block + inline `w:sdt` (to 5000 deep), paragraph- and
    run-level `mc:AlternateContent` with random `Requires`, drawings whose
    `r:embed` resolves to nothing, `NaN` / unit / hex numbers, 60-deep
    tables, and a splice mode (spec snippets, raw input bytes, flips,
    truncation) — all chains, linear in depth, `document.xml` capped at
    2 MB (#422). `docx_roundtrip` also asserts the zero-edit save keeps
    the text (exception: a namespace-ill-formed source). The nightly
    passes `-dict=dictionaries/docx.dict` to both legs.
  - `rpc_command` — `fuzz/src/command_gen.rs` derives `arbitrary::Arbitrary`
    for `Command` (bridge's `arbitrary` feature, optional + off by default,
    zero cost to the wasm build) and drives sequences end to end through
    the real `Engine::apply` dispatcher via `Engine::apply_sync` (the
    `engine-wasm` `fuzz-native` feature, also off by default) — no browser
    needed: `Engine::new_headless` skips the `OffscreenCanvas` requirement,
    and `apply`'s auto-repaint still runs the full layout pipeline (only
    the final canvas blit is unreachable, and already skipped whenever no
    canvas is registered). Issue #341: a command answered with
    `Event::Error` must leave the document, selection, active story,
    document name and undo depth unchanged
    (`Engine::state_fingerprint_for_fuzzing`; the only exception is a
    reply-stage error after a committed edit on a never-painted headless
    engine, `is_post_commit_report_error`).
  - `snapshot_decode` (issue #341) — `fuzz/src/snapshot_gen.rs` takes the
    engine's own snapshot of a generated session, parses the MessagePack
    into a tree and mutates it (hostile ints / floats, truncated or lying
    containers, dangling stories, v1 / v2 / forged package keys, a wrong
    magic / version byte), ≤ 4 MB; `Engine::restore` must answer `Ok` or a
    typed error, then one `apply` round keeps
    `Engine::check_invariants_for_fuzzing`, and `Command::Recover` must
    answer `Recovered`. Seeds (`corpus/snapshot_decode/`, v1 FNV + v2
    `sha256-` detached packages, hostile envelopes) come from
    `examples/regen-seeds`.
  - `layout_paginate` (new) — `fuzz/src/layout_gen.rs` builds random
    paragraph/table/section trees straight into the paginator; a page-count
    bound stands in for a termination watchdog (`Engine::
    layout_page_count_for_fuzzing`).
  - `fuzz/examples/smoke.rs` is a stable-only driver (no nightly needed)
    proving all six work: `systemd-run --user --scope -p MemoryMax=16G
    --quiet -- cargo run --manifest-path fuzz/Cargo.toml --example smoke
    --release` — always under the cap (issue #422, see "Bash / agent
    ergonomics"); it prints `smoke: peak RSS …` (keep it < 4 GB) and
    aborts on its own on a runaway input (live-heap ceiling, `RLIMIT_AS`,
    per-input timeout), naming the input.
  - Issue #229 — the `rpc_command` corpus's #186/#187 regression seeds are
    derived from `command_gen::Scenario`'s explicit builder (a fixed-prefix
    fast path in `gen_targeted_command`, immune to unrelated arms' byte-
    consumption changes) rather than hand-tuned raw bytes; regenerate them
    with `cargo run --manifest-path fuzz/Cargo.toml --example regen-seeds`,
    and `cargo test --manifest-path fuzz/Cargo.toml` (now also in `ci.yml`'s
    `rust-native` job) fails loudly if they go stale.
  - Bounded post-processing (`fuzz-nightly.yml`): crash minimization has a
    per-job budget (`minimize_budget_secs`, default 900 s; <= 180 s per
    artifact, crash/leak/oom only — `timeout-*` is never tmin'd; past the budget `.min` = the
    original) and filing is capped at 3 new issues per target per run, with
    all `timeout-*` artifacts folded into ONE issue (deduped on the smallest
    reproducer's sha256) and the overflow listed in the last issue's body.
    A finding never turns the job red; only infrastructure errors do.
- **Telemetry (D5.7).** Schema in `crates/bridge/src/telemetry.rs`; the UI
  collector `ts/src/state/telemetry.ts` batches samples and `console.log`s
  them every 60 s — a **mock** transport (no live collector for the MVP).
- **Release pipeline (D5.8).** `.github/workflows/release.yml` is
  tag-triggered (`v*`): builds the WASM artifact + static site + SBOM and
  publishes a GitHub Release, but only after its `ci` job (issue #691: ci.yml
  reused through `workflow_call`, so the tagged commit runs the same blocking
  `rust-native` / `wasm` / `e2e` gates as `main`) is green. Cosign signing is a
  commented-out stub.
- **CI.** A **non-blocking** `qa-harness` job in `ci.yml` runs the
  `tools/visual-diff --tier A` farm — non-blocking because golden
  pixel-reproducibility on the GitHub runner is unproven across machines;
  `tools/memory-profile` / `tools/perf` are not wired into `ci.yml` at all
  (their heavier fixtures blew the runner's time cap — run them locally or
  on a nightly schedule). Issue #258 added `tools/pdf-validate --corpus
  tier-a --profile 1b` to the same job (~9 s locally for all 6 documents,
  reusing the wasm build the visual-diff step already needs). Issue #393
  installs veraPDF 1.30.2 on the runner (pinned official installer zip +
  SHA-256, headless IzPack install into `~/verapdf`, `actions/cache`d), so
  both pdf-validate steps run the real conformance checks under `--strict`
  (a missing veraPDF fails instead of skipping). The Playwright e2e suite (`ts/e2e/`)
  became a **blocking** `e2e` job later, issue #230 — see the Validation
  section.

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
   amber **"Engine pending"** badge (the live instance is `@nge/ui`
   `ImageWrapPicker.tsx`; the snippet is in `.claude/rules/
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
  job runs it and fails if the named tests did not execute.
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
  `node tools/perf/run.mjs --strict`, alongside cold start and insert p95.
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
  `unit` step of the `e2e` job, before Playwright.
- `pnpm exec playwright test` (from `ts/`) — the full e2e suite in `ts/e2e/`
  (`workers: 1`, well under a minute locally) all green.
  **Blocking since issue #230**: `ci.yml`'s `e2e` job reuses the `wasm`
  job's build (`actions/upload-artifact` / `download-artifact` of
  `crates/engine-wasm/pkg` — TS imports it by relative path, no npm
  indirection, so no Rust toolchain / wasm-pack rerun), ensures
  `google-chrome-stable` is present (`channel: 'chrome'` — no Playwright
  browser download), then runs `pnpm exec playwright test --reporter=line`
  with `CI=true`; `ts/test-results/` uploads on failure. `playwright.config.ts`
  sets `retries: process.env.CI ? 1 : 0` — a rare cold-Vite-dep-cache flake
  observed once locally ("Execution context was destroyed" mid-`evaluate`),
  not a mask for a repeatable failure; local runs stay retry-free.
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
  run never lints it; `ci.yml`'s `rust-native` job runs this as its own step.
- `cargo check --manifest-path fuzz/Cargo.toml` — the D5.5 fuzz crate
  compiles. `cargo test --manifest-path fuzz/Cargo.toml` (issue #229) — the
  fuzz crate's own unit tests, including the #186/#187 regression-seed
  checks. Both run inside `ci.yml`'s blocking `rust-native` job, alongside
  fmt/clippy/`cargo test --workspace` — not a separate silent lane.
- CI (`ci.yml`), blocking: `rust-native` (fmt + clippy + `cargo test
  --workspace` + `--features fuzz-native` + shape-regression + roundtrip + the two fuzz-crate steps
  above; 30 min cap), `wasm` (build + size
  budget + `wasm-pack test` + the `engine-wasm-pkg` artifact upload),
  `e2e` (this suite, issue #230). Non-blocking (`continue-on-error: true`):
  `qa-harness` runs `tools/visual-diff --tier A` (capped at 3 min) then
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
- **An undo step is a BURST, not a keystroke (issue #774, oracle H1).** Consecutive `InsertText` at the advancing caret (and, separately, consecutive collapsed `DeleteAtCaret` of one direction / unit) in the same story amend the step the burst's first keystroke pushed (`UndoStack::coalesce_next_push`), so one Ctrl+Z takes the burst (caret back at its start, Redo at its end — `Engine::undo_carets`) and the depth bound counts steps. ONE rule, `engine-wasm/src/undo_burst.rs`, decided in `apply`: any other logged command that changes the document or moves the selection ends the burst (a click, arrows, Enter, paste, formatting, an IME composition, undo / redo); view commands and read-backs do not. No word / pause split (the oracle showed none), and no clock: grouping is a pure function of the logged commands and is judged by what the command did to the undo stack, not by its reply (a replayed command answers `NotReady`), so `Command::Recover` rebuilds the same steps; the snapshot persists the undo window's carets with the open burst (`EngineSnapshotV1::undo_carets`). `SELECTION_CHANGED.undo_depth` therefore no longer moves per keystroke — "the document changed" is `document_revision`. e2e: `undo-typing-burst.spec.ts`.
- After every mutation, if a `layout_cfg` was cached, the engine **auto-repaints** and invalidates the `DirtyTracker`: it lays out and paints the pages the edit changed (#922, `.claude/rules/performance.md`). `Command::RequestPaint` does a clipped partial repaint (D3.8); the auto-repaint path paints whole pages.
- BiDi **levels** are resolved once per PARAGRAPH (UAX #9 P2–I2), the visual **reordering** runs per LINE (L1–L2) — issue #706, `text_pipeline::ParagraphBidi` (`new` once per composition, `line(range)` per line). Never resolve a line's text on its own (a number after an Arabic word would swap order with the wrap position), and don't flatten visual order across line breaks. A `<w:cr/>` (U+000D) is classified as white space like U+2028, never as a paragraph separator; a real class-B character inside a paragraph (U+2029, U+0085, #676) splits the line into pieces laid out in the base direction's reading order.
- Line break opportunities come from `icu_segmenter::LineSegmenter::new_auto()`. Greedy fit is fine for PoC; Knuth-Plass is Phase 3.
- **File > New / Close / Open replace the document, and ask first (issue #399).** `FileMenu` `leaveDocument(reason)` is the ONE way out of a document: `packages/ui/src/leaveDocument.ts` `mustAskBeforeLeaving` waits for the writes in flight and reads `EngineClient.hasUnsavedChanges` (the #388 / #742 fold, never a second dirty flag; no answer = ask), then `UnsavedChangesDialog` offers Save / Don't save / Cancel. A save that failed, or that had to repair the document (`DocumentSaved.notes`), does not leave. A file dropped on the page (`<FileMenu acceptDrops>`) is an Open like any other. New and Close are the same command, `CLOSE_DOCUMENT { defaults }` (additive; `defaults` = the host's page setup, as for `OPEN_DOCUMENT`): `Engine::install_new_document` gives a clean session (no undo history, no source package, no document name), and the event log, the clean marker and the unload guard follow from its `new_document` class. It answers a plain `SELECTION_CHANGED`, so shell state that belongs to one document (scroll, the lazy layout's high-water mark) resets through `ts/src/state/document-swap.ts` `onDocumentSwap(client, fn)`, which asks the command table — never a `DOCUMENT_LOADED` listener. Ctrl+N is the browser's. e2e: `new-close-document.spec.ts`.
- **Printing prints the DOCUMENT, never the web page (issue #849).** File > Print and Ctrl+P (`fileShortcuts.ts`, taken in the capture phase so the browser never acts on it, also while a print runs or fails) export `PdfConformance::Plain` (the conforming profiles leave CMYK pictures out) and hand the PDF to a hidden same-origin `blob:` frame (`.nge-print-frame`) whose own `contentWindow.print()` is called; when the frame is refused a new tab, then a click for a blocked pop-up, then a download. `packages/ui/src/printFlow.ts` is the state machine (one print at a time, unit-tested with a fake browser), `printSurface.ts` the browser half (a PDF frame fires no `afterprint`: the blob is revoked at `load`, the frame goes when the dialog closes or the next print starts). The export runs in the worker, so typing goes on. Nothing calls `window.print()`; `@media print` in `editor.css` says where Print is, for the browser menu's own Print. Never print in the owner's Chrome from a test: `ts/e2e/helpers/print.ts` records the calls. e2e: `print.spec.ts`.
- **What an export left out reaches the user (issue #190).** `Event::PdfExported.notes` (`bridge::ExportNote`, additive, absent when empty; `engine-wasm/src/export_report.rs` lowers `format_pdf`'s warnings and skipped pictures, one entry per kind, exhaustive on both enums) → `createEditorState().lastExportNotes()` (replaced by every export or print, cleared by an open / close / restored session) → `exportNotices()` → `RecoveryBanner` (`data-kinds="export-notes"`), the Dev HUD "Last export" row, and a `DOC_EXPORT` telemetry sample for incomplete exports only. An error a control explains itself (`EXPORT_PDF`, `GO_TO_PAGE`) is named in `packages/ui/src/errorOwners.ts` and shown there only: no toast, no second announcement. e2e: `export-notes.spec.ts`.
- **Go to page (issue #850).** `Command::GoToPage { page }` (1-based, counted from the start whatever `pgNumType` prints) puts the caret on the page's first line; a page past the lazy band goes through `Engine::lazy_nav_expand_until`, a page that does not exist is a typed `OutOfRange` that changes nothing, and the journal keeps the resolved selection (#708). The status bar's `PageCounter` shows the page in VIEW (`ts/src/state/page-in-view.ts`), "14+" while the layout is not complete, and its box is the user's: filled in once, never written by a reply (`createDraftInput`, `untrack`). e2e: `go-to-page.spec.ts`.
- **Insert > Symbol offers only what the editor draws (issues #851 / #763).** `packages/ui/src/symbols.json` is the table (hex code points, names, search words, a label for what paints nothing); `tools/harness-fonts/tests/symbols.rs` lays every character out with the boot faces alone, in Latin and in Arabic text and fails on glyph 0 — add a character there, never in the component. `SymbolPicker` inserts through `cmd.insertText` at the engine's caret, stays open, and draws its buttons with `--nge-font-symbols` (the shell's `@font-face` rules over the same files). e2e: `symbol-picker.spec.ts`.
- **Text enters the model clean (issue #467).** XML 1.0 cannot carry C0 controls other than TAB / LF / CR, `U+FFFE` or `U+FFFF`, so ONE table (`engine::text_input`) decides what every text door accepts: C0 controls are dropped, `U+000B` becomes a line break (`U+2028`), `U+000C` stays the model's page break and `U+000E` its column break (issue #871), `U+FFFC` (the inline-object sentinel, issue #580) is dropped — text from a door carries no object, so it would be an orphan — and `U+FFFE` / `U+FFFF` are refused with `Event::Error { kind: InvalidArgument }` (nothing applied). The dispatcher runs it over every text-bearing command argument (`engine-wasm/src/text_input_guard.rs`, right after the #407 finiteness guard). Issue #485 — the guard has NO field list of its own: every `command_meta!` entry ends in `; (field: class, ...)` (`()` for no text; `T::Body` / `T::Line` / `T::Nested` / `T::Exempt("why")`), which the macro turns into `CommandMeta::text` and an exhaustive `Command::visit_text_mut` (payload structs implement `bridge::TextSlots` with an exhaustive destructure). A new variant does not compile unclassified; a new `String` field on an existing variant fails `bridge`'s `every_command_string_field_is_classified` (it reads `command.rs` / `common.rs`); text the user cannot retype (a decoded HTML entity, a `.txt` / `.html` file) is repaired to `U+FFFD` instead of refused. A lone UTF-16 surrogate cannot reach Rust (the wasm string glue substitutes `U+FFFD`), so the worker refuses it first (`ts/src/engine/text-guard.ts`, unlogged). The writer is the last line: `push_escaped` / `push_escaped_attr` write any forbidden character as `U+FFFD` and the save report (`format_docx::save_docx_with_notes`) carries `WriteNote::ForbiddenCharactersReplaced`. **The save report reaches the user (issue #485).** `Engine::save_docx_bytes` answers `Event::DocumentSaved { notes }` (additive `Vec<bridge::SaveNote>`, skipped on the wire when empty; `engine-wasm/src/save_report.rs` lowers `WriteNote`s, one entry per kind, repeats summed — a new `WriteNote` variant does not compile until classified there); `@nge/core` `createEditorState().lastSaveNotes()` mirrors it (replaced by every save, cleared by an open / close / restored session) and `saveNotices()` words it; `@nge/ui` `RecoveryBanner` shows it dismissibly (`data-kinds="save-notes"`, one line per kind), the Dev HUD has a "Last save" row, and a repaired save samples telemetry `DOC_SAVE` (`size_bytes` + per-kind `save_notes` counts; clean saves emit nothing). The e2e (`save-notes.spec.ts`) produces a REAL note through the one door left open: a restored snapshot (`RECOVER` with a hand-patched `SNAPSHOT` whose text holds C0 bytes) — command doors drop them.
- **A range command reaches every paragraph of the range (issue #509).** Character
  and paragraph formatting over a logical range resolve the range ONCE, through
  `DocumentTree::range_targets` (document order, any depth: cells row by row,
  nested tables, a body -> table boundary; vMerge-continue cells skipped; the
  first paragraph from the start offset, the last up to the end offset, the rest
  whole; wire block indices clipped to what exists, #422) or, for a
  `TABLE_CELLS` selection, `cell_rect_targets` (the RECTANGLE, never the
  document-order range between the corners). `apply_style` / `tracked_format_change`
  and the eleven paragraph-level range commands (alignment, direction, indent,
  style, tab stops, line spacing, shading, borders, list toggle / level / clear) all
  go through it and `mutate_changed_paragraphs_in_top` (each top-level block cloned
  once, so a 5 000-cell table is not 5 000 table clones; issue #783 — through
  `mutate_format_in_top`, which keeps only the paragraphs whose formatting
  changed (`same_format`) and puts the others back source bytes included, so a
  command that sets what is already there answers `None` from its
  `try_*` form: no undo step, no `mutation_seq` move, nothing dirtied); never grow a new
  `same_parent` / first-paragraph-only fallback. engine-wasm owns the rectangle:
  `Engine::format_targets_in` (character formatting, `attrs_mixed_over`, the
  `ToggleFormatting` state `range_flags`: all on -> clear, else set) and
  `format_pieces` / `fold_pieces` (a paragraph-level command folded over one range
  per selected cell); a range that is not the live selection's stays linear.
  **A covered paragraph MARK takes character formatting too (issue #489,
  `RangeTarget::mark`).** A mark is covered when the range runs PAST its paragraph's
  end (every paragraph but the last of a linear range), and for every paragraph of
  a rectangle. The last paragraph's mark is covered too when the selection includes
  it: Select All, a triple-click or a drag by paragraphs (`SelectParagraphAt`,
  `SelectUnitsInPage { unit: Paragraph }` — both through `select_unit_range`), a
  cell selection (`SelectCellAt`). The model has no caret position after a mark,
  so those commands record it (`Engine::mark_selection`, dropped by `apply` once the selection
  changes) and `format_targets_in` asks `range_targets_with_end_mark`. A range
  that stops at the last character leaves the mark. The mark's face sizes the last
  line (`mark_line_metrics`), so "Ctrl+A -> 8 pt" shrinks every line, and an
  emptied paragraph types with it (#293). Readers (`attrs_mixed_over`,
  `range_flags`) still sample a mark only for a paragraph with no text. Review
  mode records the mark's change too (issue #372: one `FormatChange` per mark in
  `mark_revisions`, written as the mark's `<w:rPrChange>` — see `docx.md`). The
  writer adds the mark's `<w:rPr>` as a pure insertion (`tools/roundtrip` step 66).
  e2e: `mark-format.spec.ts` reads line heights off the selection overlay. List
  markers are stamped over the same deep walk (`visit_rendered_paragraphs` /
  `rendered_paragraphs_mut`, also the `.docx` reader's `resolve_markers_blocks`):
  a numId counts in document order through cells; a marker stamp is derived state
  and never dirties a table. Stories resolve the same way
  (`format_story_paragraphs`).
- **Deleting / copying a range reaches every paragraph too (issue #561).** Every
  untracked selection delete (Delete / Backspace, typing / pasting / Enter / IME
  over a selection, `DeleteRange`, `ReplaceRange`, body and stories) goes through
  `Engine::delete_range_in` -> `DocumentTree::delete_range_at`
  (`engine/src/range_delete.rs`): no paragraph merges across a cell boundary
  (memo §7); a range whose ends lie in different containers snaps to WHOLE ROWS
  of every table it enters (#615, `DocumentTree::snap_range_to_rows`;
  `Engine::store_selection` is the one normalisation and keeps the placed ends for
  Shift-extension) — Delete and every replace (typing, a paste, Enter,
  an IME commit: #756) CLEAR those rows (cells keep one paragraph, rows
  stay), Backspace / Cut REMOVE them (`RowDelete`, chosen in
  `row_delete_for_key`; every replace starts from `Engine::replace_base`), and
  a body paragraph covered from its start goes with its mark; a reached cell stays and loses the covered text, a row / table the
  range covers WHOLE is removed (memo §6), and the replacement is inserted where
  the range's START landed (it may have been inside a removed nested table — never
  reuse the old `start`). A live `TABLE_CELLS` rectangle clears its cells
  (`clear_cell_rect`) unless it is a Tab / `SelectCellAt` cell span
  (`is_cell_content_span`). Issue #757 — a rectangle over EVERY cell is the table:
  the Backspace key (and Cut, sent as one) deletes it (`Engine::delete_selection_in`
  -> `DocumentTree::delete_whole_table`, tracked: `tracked_delete_whole_table`);
  Delete and a replace still clear it, a whole row is cleared by both keys. The rectangle is
  GRID columns in every walk (`clear_cell_rect` like `cell_rect_targets`, #810).
  **The three clipboard flavours read ONE target list (issue #617).**
  `do_get_selection_as_clipboard` resolves `Engine::format_targets_in` once:
  `text/plain` is `targets_plain_text` over it (cells `\t`, rows `\n`), and both
  rich flavours are written from `DocumentTree::slice_targets`
  (`engine/src/range_slice.rs`): the innermost container's covered blocks, a table
  entered from outside by its WHOLE rows (every grid column), a range inside one
  table by the rows x grid columns it reaches, unreached and merge-covered cells
  empty, cut merges settled. The `.docx` fragment is `DocumentTree::clipboard_fragment`
  of that slice (pictures, list definitions, root bindings). Never add a second
  slicing walk or a `same_parent` branch. A paste that opens with a table at the
  start of a paragraph goes ABOVE it (`paste_goes_above`: no empty head, unless a
  table is right in front), so a table cut and pasted back is where it was.
  Copied cells pasted into a table's cells still nest a table (#833).
  Review mode keeps #365 for Backspace; Delete and a replace mark the entered rows' cell text
  (`try_tracked_delete_range_rows`). A rectangle that is not the whole table marks
  only its own cells' text, whichever key (#618, `tracked_delete_cell_rect`).
  Spec: UX_BEHAVIOR_SPEC §IV.3 / §IV.10 / §IV.11.
- **A paste reads every flavour and never drops a picture in silence
  (issues #613 / #614 / #616 / #749 / #781).** `HiddenInput.onPaste` hands
  the event's own `clipboardData` to `input/clipboard.ts` `paste()` (the raw
  HTML — Word's `<style>` `@list` rules survive only there — and a
  screenshot's picture file), else the async clipboard; ONE pure decision,
  `ts/src/input/paste-plan.ts` `planPaste`, picks picture / HTML / plain. A
  picture alone goes in through `INSERT_IMAGE` (`FitWidth`), and an insert
  aimed at the live selection REPLACES it (`do_insert_image` → `paste_base`).
  `PASTE_HTML` answers `SELECTION_CHANGED.pictures_not_pasted` (per
  `PictureSkipReason`: too large, unsupported format, web address — never
  fetched, COEP and privacy, decision #614 —, linked file, no data); the
  shell's own refusals ride `EngineClient.reportPasteNotes`; both land in
  `@nge/core` `lastPasteNotes()` → `RecoveryBanner` `paste-notes`. The CSS
  readers in `engine::html` (`css_color_value`: alpha 0 / `transparent` paints
  nothing, translucent is composited on white; `css_font_size_pt`: every
  unit in POINTS — the writers emit `pt`; `css_font_family`: Word for the
  web's `*_MSFontService` / `*_EmbeddedFont` aliases are their base family,
  generic families are none) are ONE each: run styles, cell shading and
  border colours share them. Spec: UX_BEHAVIOR_SPEC §V.2 / §V.2a.
- **The word count is Word for the web's, from ONE module (issue #788,
  `engine/src/text_count.rs`).** What counts: the body (tables, hidden text,
  tracked insertions) and its footnotes / endnotes; NOT headers, footers, text
  boxes or tracked deletions. A word ends at white space (NBSP included) and at
  an en / em dash, never at a hyphen, apostrophe, slash, comma or full stop;
  every CJK ideograph is one; a sign standing alone is one. The total
  (`EngineStats`, polled every 1.5 s) and the selection
  (`SELECTION_CHANGED.selection_words`, over `Engine::format_targets_in`; absent
  for a caret, so typing costs no count) use the same counter; `StatusBar` shows
  `3 of 104 words`. e2e: `word-count.spec.ts`.
- **Table commands and the `TABLE_CELLS` rectangle address GRID columns (issues
  #484 / #175).** `InsertColumn`, `DeleteColumn`, `MergeCells`, `SplitCell`,
  `SetCellShading`, `SetCellBorders` and the selection rectangle take the
  `<w:tblGrid>` index (`Table::cell_at_grid` / `grid_col_of` / `cell_region` /
  `owner_at_grid` are the ONE translation); `PathStep::Cell` stays a cell index
  (the content address). `Table::check_merge_rect` is the mergeability rule.
  `table_path` addresses a table at any depth. The commands keep the table's
  shape (`DocumentTree::table_shape_defects` — ragged rows, orphan `vMerge`
  continuations, cell-less rows, row-less tables — never raised, a fuzz
  invariant): a row inserted inside a vertical merge continues it and a deleted
  first row hands the merged cell down (`Table::inserted_row_cells` /
  `remove_row_keeping_merges`, #634; other row removals `heal_orphan_continuations`),
  the last row / column deletes the table (#635), `InsertColumn` takes its width
  from the column it was inserted beside and moves no other (#641), and a command
  that changes nothing (`try_split_cell` / `try_merge_cells` / `try_set_cell_*` /
  `try_set_table_bidi_visual` -> `None`, `mutate_table`'s closure answers
  `changed`) is no undo step and leaves the table clean (#642,
  `Engine::apply_table_edit`).
- **The table tools (issue #864): "Table design", "Table layout", Table
  Properties, Sort.** The engine says what is selected and how it looks
  (`GET_TABLE_PROPERTIES`: the rectangle in grid columns, every value the
  selection SHARES, absent = mixed, plus the laid-out sizes); the shell asks
  right before each action (`packages/ui/src/createTableTools.ts`, shared by the
  menu and the context menu) and never derives a rectangle itself. A dialog's OK
  is ONE `SetTableProperties` patch holding only what the user changed
  (`tablePropertiesForm.ts`, pure) = one undo step. `DistributeTable` and
  `AutoFitTable` work from the LAID-OUT sizes, so they are journalled resolved
  (`Engine::table_journal_entry` fills `measured`, #708). A width edit keeps
  `<w:tblGrid>` and every `<w:tcW>` in step (`engine/src/table_props.rs`).
  `SortTable` (`engine/src/table_sort.rs`: the documented collation, numbers,
  dates; repeating header rows never move) refuses cells merged across rows;
  comments go with their rows, and one over several covers them afterwards too.
  A cell's borders are the ones it SHOWS (`engine::resolve_cell_borders`): the
  read-back reports them, and `SetCellBorders` stores only what differs from the
  table's own lines, an edge switched off as an explicit removal
  (`direct_borders::cell_borders_showing`, the #432 rule).
  Table property changes are not tracked in review mode yet (#660). e2e:
  `table-tools.spec.ts`.
- **Text names its character style; the document defines it (issue #801).** A
  run holds the id and its own formatting, never the style's values
  (`.claude/rules/docx.md` "A run NAMES its character style"). The style menu
  (`@nge/ui` `StylesDropdown`, `styleMenuModel` decides, unit-tested) lists
  `STYLE_GALLERY.character_styles` in a section of its own; a row sends
  `cmd.applyCharacterStyle(id)`, "Default Paragraph Font" sends no id
  (clear). `SELECTION_CHANGED.character_style_id` is the typing style's at a
  caret and, over a selection, the one ALL its text is in. Text in the
  character half of a linked style ("Heading 1" on a few words) shows as that
  paragraph style. It is run formatting under document protection, not a
  paragraph style. e2e: `character-styles.spec.ts`.
- **Paragraph commands write DIRECT formatting; the shown value is the cascade's
  (issues #630 / #432).** The list a paragraph is in is ONE rule,
  `ParaProperties::list_binding`: its own `<w:numPr>` (`direct_overrides.list_item`)
  else its style chain's — derived by the reader and by `StyleCascade::recompute`
  (ApplyStyle, ModifyStyle, the `w:next` split, every minted paragraph), so a
  list style shows its marker at once; list commands go through
  `StyleCascade::bind_list` (leaving a style's list = Word's `numId` 0), and the
  writer spells only `Paragraph::direct_list_binding`. `SetParagraphBorders` stores
  `direct_overrides.borders` (`StyleCascade::set_direct_borders`). Never set a
  resolved `props` field alone from a command: the next re-cascade drops it.
  Details: `.claude/rules/docx.md` "List bindings" / "Paragraph borders".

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
  server can no longer be silently reused as the wrong tree under test —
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
`Command::ExpandLayout`). The cut is `v0.6.0-beta.2`. PDF/A-2u and PDF/X-3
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
