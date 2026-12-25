---
paths:
  - "fuzz/**"
  - "tools/**"
  - ".github/**"
---

# Fuzzing, memory, performance and picture harnesses

## Rules that stood in CLAUDE.md until 2026-12-24

- **Visual-diff farm (D5.1).** `tools/visual-diff/run.mjs` gained a `TIERS`
  config + farm mode — `--tier A|B|C` runs every committed golden in one
  invocation at the tier tolerance; single-case mode is preserved. The §3
  200-doc tier corpus is not populated, so the farm runs the real Phase-3
  goldens under `tools/visual-diff/golden/`.
- **Pages and lines against Word's own PDF:** `tools/layout-compare` (README there).
- **Memory snapshot (D5.2).** `tools/memory-profile/run.mjs` loads each
  `tests/perf/{50,100,250,500}p.docx` and checks the engine WASM heap + JS
  heap against the §5 budgets and, since issue #476, against measured
  **regression pins** (§5 budgets sit 5-10x above the real footprint; pin =
  three quiet release runs x 1.5, rule in the `PINS` comment). `Np.docx` must
  LAY OUT to N pages in the shell: the run prints each fixture's page count
  and `--budgets` fails when one is > 10 % off nominal.
  `tools/perf-fixtures` (a workspace crate) generates those `.docx` files with
  `build_minimal_docx`; `PARAS_PER_PAGE` (8) is a calibration against the line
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
- **Fuzzing (D5.5, scaled up by issue #90).** `fuzz/` is a cargo-fuzz crate
  in its **own workspace** with structure-aware targets, all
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
  - `html_reader` (issue #1145) — `fuzz/src/html_gen.rs` builds pasted HTML
    from pieces that repeat up to 5,000 times, so that the readers' bounds
    are reached; a seed that is markup is read as it stands.
  - `layout_paginate` (new) — `fuzz/src/layout_gen.rs` builds random
    paragraph/table/section trees straight into the paginator; a page-count
    bound stands in for a termination watchdog (`Engine::
    layout_page_count_for_fuzzing`).
  - `fuzz/examples/smoke.rs` is a stable-only driver (no nightly needed)
    proving all of them work: `systemd-run --user --scope -p MemoryMax=16G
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
    `rust-lint` job) fails loudly if they go stale.
  - Bounded post-processing (`fuzz-nightly.yml`): crash minimization has a
    per-job budget (`minimize_budget_secs`, default 900 s; <= 180 s per
    artifact, crash/leak/oom only — `timeout-*` is never tmin'd; past the budget `.min` = the
    original) and filing is capped at 3 new issues per target per run, with
    all `timeout-*` artifacts folded into ONE issue (deduped on the smallest
    reproducer's sha256) and the overflow listed in the last issue's body.
    A finding never turns the job red; only infrastructure errors do. A job
    cut off by its own limit uploads and files nothing, so `timeout-minutes`
    holds a cold build + the fuzzing + the minimizing (90, issue #1507).
- **A gate that ran nothing is red (issue #699).** `tools/lib/gated-tests.mjs` finds the `fuzz-native` tests in the
  source and fails when one did not run; a corpus summary that is missing or empty is an error, not "no finding". A
  red nightly is a broken harness (findings are filed); a flaky e2e test is a warning with a table. `pages.yml`
  publishes the newest commit of `main` whose `ci` run is green.
- **CI.** A **non-blocking** `qa-harness` job in `ci.yml` runs the
  `tools/visual-diff --tier A` farm — non-blocking because golden
  pixel-reproducibility on the GitHub runner is unproven across machines;
  `tools/memory-profile` / `tools/perf` are not wired into `ci.yml` at all
  (their heavier fixtures blew the runner's time cap — run them locally or
  on a nightly schedule). Issues #258 / #322: `tools/pdf-validate --corpus
  tier-a` runs in the same job for `1b`, `2u` and `x3` (10 documents, each made
  by a `generate_*_pdf_validate_fixture` test: a new feature of the PDF export
  gets a document there, `--regen` writes it). Issue #393
  installs veraPDF 1.30.2 on the runner (pinned official installer zip +
  SHA-256, headless IzPack install into `~/verapdf`, `actions/cache`d), so
  both pdf-validate steps run the real conformance checks under `--strict`
  (a missing veraPDF fails instead of skipping). The Playwright e2e suite (`ts/e2e/`)
  became a **blocking** `e2e` job later, issue #230 — see the Validation
  section.
