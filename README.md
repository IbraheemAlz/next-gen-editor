# Next-Gen Web Document Editor

A Rust + WebAssembly document editor with **first-class Arabic / RTL support**.
No `iframe`s, no vendored binary blobs — the engine is built from source.

[![ci](https://github.com/IbraheemAlz/next-gen-editor/actions/workflows/ci.yml/badge.svg)](https://github.com/IbraheemAlz/next-gen-editor/actions/workflows/ci.yml)
[![pages](https://github.com/IbraheemAlz/next-gen-editor/actions/workflows/pages.yml/badge.svg)](https://github.com/IbraheemAlz/next-gen-editor/actions/workflows/pages.yml)
![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)

> **Status — beta (`v0.7.0-beta.1`).**
> A word processor that runs in the browser: it opens, edits and saves Word
> documents, writes PDF, and is used in English or in Arabic. Microsoft Word is
> the reference for how it behaves and how a page looks; Google Docs comes
> second. Typing, selecting, and Arabic and mixed-direction text are the parts
> worked out furthest. What is missing is under
> [Known limitations](#known-limitations) and in [GitHub Issues](../../issues).
> It is a **beta**: the external security audit, the operator runbook and the
> Arabic typography sign-off are still pending.

## Live demo

**https://ibraheemalz.github.io/next-gen-editor/**

Type, or open a Word document with File > Open or by dropping it on the page.
Nothing is uploaded: the engine runs in the page, and a document stays on the
computer it was opened on.

## Why this exists

Existing browser editors either ship a 2-year-stale OnlyOffice WASM blob
(57 MB, unbuildable) behind an `iframe`, or have no real RTL support at
all. This project builds a lean engine from source, in Rust, with Arabic
as a day-one requirement rather than an afterthought.

## Features

- **Word documents** — opens and saves `.docx`, `.dotx`, `.docm` and `.dotm`,
  also with a password, and opens the old `.doc`. What an edit does not touch is
  written back byte for byte, and so is what the editor does not know.
- **Arabic and mixed text** — cursive shaping (`rustybuzz`), the Unicode
  Bidirectional Algorithm resolved per paragraph and ordered per line, a line
  that turns right-to-left with the first Arabic letter, lists that begin with
  `١.` and `أ.`, dates in the language of the text (Hijri ones too), and
  "Justify Low / Medium / High" as Word draws them. The caret, the selection and
  the mouse follow the letters as they stand on the page.
- **An interface in English or Arabic** — the Arabic one is mirrored. Light and
  dark, from a wide screen down to a phone.
- **Text** — styles (one's own too), fonts and font files of one's own, text
  effects, tab stops, borders, shading, columns, drop caps, hyphenation, line
  numbers.
- **Objects** — tables with styles and sorting, pictures with cropping and text
  around them, shapes, text boxes, charts with their data sheet, equations,
  symbols and emoji.
- **Long documents** — headers and footers, page numbers, footnotes and endnotes,
  tables of contents and of figures, captions, cross-references, bookmarks,
  fields, sections, watermarks, page borders and colours.
- **Review** — track changes and comments with replies, the views of the markup,
  protected documents, forms and content controls.
- **PDF** — plain, PDF/A-1b, PDF/A-2u, PDF/UA-1 and PDF/X-3, with subset fonts
  and text that is copied out in its reading order. Also HTML and plain text,
  and printing.
- **Keeps the work** — every edit is logged in the browser, off the typing path;
  after a crash or a closed tab the document is back.
- **Fast on long documents** — an edit lays out and paints the pages it changed;
  pages further down flow in while one scrolls.
- **Keyboard, IME and screen reader** — Word's keys, native composition for
  Arabic and CJK, the system clipboard with formatting, and a hidden mirror of
  the document (`role="document"`) that a screen reader reads.
- **Lean and built from source** — one Rust → WASM engine of 12.8 MiB (CI stops
  at 15), in a Web Worker of its own, drawing on an `OffscreenCanvas`. No
  `iframe`, no server.
- **An SDK in two halves** — the headless `@nge/core` and the default interface
  `@nge/ui`, both in Solid.js.
- **Checked** — native, browser and fuzz tests, a farm of reference pictures,
  veraPDF, and harnesses for memory, speed and `.docx` round trips.

## Architecture

```
Browser main thread          Dedicated Web Worker
──────────────────           ────────────────────
TS shell + <canvas>   ◄────►  Rust WASM engine
hidden <textarea>     RPC      ├ document model + undo + style spans
                               ├ text pipeline (BiDi, shape, break, justify, fonts)
                               ├ layout (hierarchical box model)
                               ├ Canvas2D renderer
                               ├ .docx reader / writer, .doc reader
                               └ PDF + HTML + plain-text export
```

Engineering invariants are documented in [`CLAUDE.md`](CLAUDE.md).

## Build from source

Prerequisites: Rust 1.95 (`rust-toolchain.toml` pins it), `wasm-pack`,
Node ≥ 22, `pnpm`.

```bash
# Build the WASM engine
wasm-pack build --target web --release crates/engine-wasm

# Run the dev server
cd ts
pnpm install
pnpm dev          # → http://localhost:5173
```

Production build:

```bash
wasm-pack build --target web --release crates/engine-wasm
cd ts && pnpm install && pnpm build    # → ts/dist/
```

The `dist/` folder is a self-contained static site; every release carries it
as `next-gen-editor-site.tar.gz`. Serve it with the cross-origin isolation
headers (`COOP: same-origin`, `COEP: require-corp`) that the Vite config sets
for dev and preview. Without them, as on GitHub Pages, it runs too, only
without `SharedArrayBuffer`.

## Project structure

```
crates/
  bridge/         RPC Command/Event types (serde + tsify-next)
  engine/         document model (immutable, shared) + undo + style spans
  engine-wasm/    #[wasm_bindgen] surface
  text-pipeline/  fonts + FontStack, shaping, BiDi, line break, justify, script
  layout/         hierarchical box model + paragraph layout
  render/         Canvas2D + Vello backends, DirtyTracker
  format-docx/    .docx reader + writer
  format-doc/     reader for the old .doc (Word 97-2003)
  format-html/    HTML export
  format-pdf/     PDF export with font embedding
packages/
  core/           @nge/core — headless SDK (Solid.js primitives + bridge types)
  ui/             @nge/ui — default UI components (vanilla CSS, .nge-* prefix)
ts/               Vite + TypeScript shell, worker, dispatch channel
tools/
  visual-diff/    Playwright golden farm (tiered)
  memory-profile/ engine + JS heap snapshot harness
  perf/           cold-start + insert-latency + open-doc harness
  pdf-validate/   veraPDF harness for every PDF profile
  perf-fixtures/  generates the synthetic perf .docx load files
  shape-regression/  rustybuzz output snapshots
  roundtrip/      .docx open → edit → save → byte-diff harness
fuzz/             cargo-fuzz crate — .docx reader + RPC command targets
plans/            planning + design docs (roadmap, phases, specs) — open work
                  and deferred scope are tracked in GitHub Issues, not here
  MASTER_PLAN.md    macro architecture + 5-phase roadmap
  PHASE_*.md        per-phase execution plans
```

## Roadmap

| Phase | Scope |
| --- | --- |
| **1 — PoC** ✅ | Engine, shaping, BiDi, layout, editing, `.docx` round-trip |
| **2** ✅ | Worker bridge hardening, full RPC schema, memory + crash recovery |
| **3** ✅ | Box model, Kashida, font fallback, rich text, PDF export, dirty tracking |
| **4** ✅ | Headless UI shell: Solid.js, pointer + caret + selection, IME, toolbar, accessibility, clipboard, drag-drop |
| **5 — Hardening** ✅ | QA harness farm (visual-diff / memory / perf), `cargo-fuzz`, PDF/A-1b export, telemetry, release pipeline — engineering complete (`v0.5.0-beta.1`) |
| **Post-beta** 🚧 | Word's features and behaviour, area by area, with Word itself as the reference — cut `v0.7.0-beta.1`; the external security audit, the operator runbook and the Arabic typography sign-off are pending |

See [`MASTER_PLAN.md`](plans/MASTER_PLAN.md) and the `PHASE_*.md` documents.

## Known limitations

- Not there: mail merge, citations and bibliographies (issue #1034). SmartArt
  and phonetic guides are drawn but cannot be made or changed; WordArt shows as
  plain text or not at all (issue #944). What cannot be shown stays in the file.
- Macros stay in the file and are never run.
- The fonts that come with the editor cover Latin, Greek, Cyrillic, Hebrew and
  Arabic text, symbols and emoji. Text in other scripts needs a font added by
  hand (issue #907).
- Shapes are drawn without shadows, glow and 3-D effects; charts without a
  second pair of axes (issues #942, #948).
- Not planned: editing one document together, AI features and spelling
  dictionaries.
- The WebGPU renderer (Vello) is an experiment behind the development tools; every
  session draws with Canvas2D (issue #1157).

## Licenses

Code is dual-licensed **MIT OR Apache-2.0** — see [`LICENSE-MIT`](LICENSE-MIT)
and [`LICENSE-APACHE`](LICENSE-APACHE).

Bundled fonts under `ts/public/fonts/` ship under their own licenses:

| Font | License |
| --- | --- |
| Amiri, Cairo, Noto Naskh Arabic, Scheherazade New | SIL Open Font License 1.1 |
| Liberation Sans, Liberation Serif, Liberation Mono | SIL Open Font License 1.1 |
| Carlito, Caladea, Gelasio, Selawik | SIL Open Font License 1.1 |
| Noto Sans Symbols, Noto Sans Symbols 2 | SIL Open Font License 1.1 |
| Noto Color Emoji | SIL Open Font License 1.1 |
| DejaVu Math TeX Gyre (formulas) | Bitstream Vera license ([text](ts/public/fonts/licenses/DejaVuMath-LICENSE.txt)) |
