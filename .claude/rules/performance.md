---
description: Speed of long documents — what a key may cost, what is reused, how each reuse is checked.
paths:
  - "crates/engine-wasm/src/**"
  - "crates/engine/src/persistent.rs"
  - "crates/engine/src/shared.rs"
  - "crates/layout/src/**"
  - "ts/src/state/**"
  - "ts/src/components/ExtraPageCanvas.tsx"
  - "tools/perf/**"
---

# Speed of long documents (issues #922 / #870 / #829)

**A key costs what it changes plus the pages on screen, never the length of the document** (page 400 of 500: a letter 125 → 16 ms, an arrow 121 → 7). A step on the path of a key (layout, paint, reply, broadcast, shell effect) that walks every block, page or node is a regression. `node tools/perf/run.mjs --strict` gates it; natively: `cargo test -p engine-wasm --release --lib profile_long_document -- --ignored --nocapture`.

- **Which blocks changed is a pointer question.** Every block stands behind its own `Arc` (`engine::Vector`), the tables beside the body behind `engine::Shared`: `incremental_layout::common_ends`, `Shared::same`. Write a block through `set` / `get_mut` / the `mutate_*` helpers, never by rebuilding the list: a rebuilt block reads as changed. A field of the document that reaches past its block is named in `same_rules` (exhaustive destructuring: a new field does not compile until classified).
- **An edit lays out its own pages** (`incremental_layout.rs`). The pages in front of the change stay; the flow goes on from the `FlowPoint` in front of it; where it stands behind the change as it stood before (`is_where`), the pages behind are taken over. Whatever the paginator carries from one block to the next is part of `FlowPoint`.
- **A reuse is a prediction, checked every time**: a known point in front of the change is passed again, known pages are compared; a mismatch lays out everything and notes `FastPathMismatch`. Laid out whole on purpose: the field-code view, notes numbered by their pages (`note_numbers.rs`), line numbers, a composition outside the body.
- **The proof** is `incremental_layout_tests`: one engine that reuses and one that does not, in lock step over random edits, equal box for box, and the screen reader's mirror with them. After a change here: `SEEDS=100` on a release build. A new kind of block or edit joins `varied_documents.rs` and `something`.
- **Geometry is asked for by window** (`geometry_window.rs`). A caret, a click, a vertical step or a selection reads the pages that can hold the answer: a run of pages in document order, chosen by `page_facts.rs` (kept per page by its `stamp`). A window that cannot answer widens; it never answers "nothing". `document_geometry` over all pages is for exports and tests. A canvas skips its paint by the same `stamp`.
- **Laid-out lines share their glyph runs** with the cache (`layout::LineRuns`): change a run through `make_mut`, never copy lines to stamp something on them.
- **A wrapped float costs the paragraphs it cuts**, not its page (`wrap::cuts_meet`, #870).
- **The screen reader's mirror** (`a11y_memory.rs`): an edit reads and sends its own blocks; what stands behind only moves its number (`A11yPatch::Shift`, first in the delta, #829). A node that names its place joins `shift_node`; what makes the rest read anew (notes, section ends, directions, rules) is listed in `a11y_since`.
- **The shell:** page cards always exist, their canvas and overlays only around the view and at the caret (`mounted-pages.ts`). A per-page component goes inside `PageContent`; nothing may assume that a page has a canvas. A signal that every page reads fires only when its value changed (`pageGeometry`).
- **Still whole:** a table is ONE block, laid out and copied for every edit in it (#1071).
