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

# Speed of long documents (issues #922 / #870 / #829 / #1071 / #1337)

**A key costs what it changes plus the pages on screen, never the length of the document** (page 400 of 500: a letter 125 → 16 ms, an arrow 121 → 7). A step on the path of a key (layout, paint, reply, broadcast, shell effect) that walks every block, page or node is a regression. `node tools/perf/run.mjs --strict` gates it; natively: `cargo test -p engine-wasm --release --lib profile_long_document -- --ignored --nocapture`.

- **Which blocks changed is a pointer question.** Every block stands behind its own `Arc` (`engine::Vector`), the tables beside the body behind `engine::Shared`: `Vector::changed_since`, `Shared::same`. Write a block through `set` / `get_mut` / the `mutate_*` helpers, never by rebuilding the list, not even to bring numbers and fields up to date: a rebuilt block reads as changed. A field of the document that reaches past its block is named in `same_rules` (exhaustive destructuring: a new field does not compile until classified).
- **An edit lays out its own pages** (`incremental_layout.rs`). The pages in front of the change stay; the flow goes on from the `FlowPoint` in front of it; where it stands behind the change as it stood before (`is_where`), the pages behind are taken over. Whatever the paginator carries from one block to the next is part of `FlowPoint`.
- **A letter in a note lays out the pages of the note** (#1337): a block that refers to a changed note counts as changed (an endnote: the last block of its section or of the document), and `Reuse::renew_notes` lays that note out anew in the tables the flow takes notes from. Which stories read differently is asked once, in `changed_stories.rs`; `same_rules` leaves them to it.
- **No command throws the layout caches away (#1319):** their keys hold what a layout is made of (`render.md`), so a
  style, a list level or a larger font lays out the paragraphs it changed.
- **A letter in a header or footer is put on the pages that show it** (#1337, `renewed_bands.rs`): the part is laid out once per page geometry, stands on every page of the last layout with that page's values, and in the points from which the flow goes on. The values are written into it when somebody reads the blocks on that page (`layout::BandBlocks::later`, #1379), so on the way of a key never read the header or footer blocks of every page (`source_rid` costs nothing; `PageBox::change_bars` reads every line of a page, so it is asked only of one that has a canvas or is exported, #1389). Only where the text keeps its room and the part's objects stay where they were (`leaves_the_text`): whatever else the paginator learns to take from a header is asked there too.
- **A story beside the body is shared by itself** (#1337): `engine::Parts` holds the headers, footers and notes, each behind its own pointer. A letter in a note copies that note, not all of them, and `written_since` names what an edit wrote; never compare or rebuild a whole table for one entry.
- **A reuse is a prediction, checked every time**: a known point in front of the change is passed again, known pages are compared; a mismatch lays out everything and notes `FastPathMismatch`. Laid out whole on purpose: the field-code view, notes numbered by their pages (`note_numbers.rs`), line numbers, and the one letter with which a header or footer gets higher or lower inside the text or moves its objects: every page gives way (#1337). So is a letter in a note that a header refers to, which Word does not know.
- **The proof** is `incremental_layout_tests`: one engine that reuses and one that does not, in lock step over random edits, equal box for box, and the screen reader's mirror with them. After a change here: `SEEDS=100` on a release build. A new kind of block or edit joins `varied_documents.rs` and `something`. Never pin a test to one seed: `documents` goes from the first one on until enough layouts were made from the one before, because which document a seed makes changes with `varied_documents.rs`, and one that is always laid out whole (a held object, #1341) proves nothing.
- **Geometry is asked for by window** (`geometry_window.rs`). A caret, a click, a vertical step or a selection reads the pages that can hold the answer: a run of pages in document order, chosen by `page_facts.rs` (kept per page by its `stamp`). A window that cannot answer widens; it never answers "nothing". `document_geometry` over all pages is for exports and tests. A canvas skips its paint by the same `stamp`.
- **Under a click or a drag the model is asked first** (#1144): only a place with a check box, a prompt or another object beside it reads lines to see whether the pointer hit it.
- **What a page holds is kept by its `stamp`** (#1163): whether a picture stands on it (`PageFacts::pictures`), the marks of its comments (`comment_marks.rs`; nothing is posted while none moved). What is stamped on a page it says nothing about stays the default, or that page is another one for every key.
- **What every key asks of the whole document is a tally** (`engine::BlockTally`, `ChangeTally`: does it hold a tracked change, how many pictures): it counts the blocks and rows an edit made new. A new such question is a tally too.
- **A review view is another document, made anew for every key** (#1148): `ReviewLens::sharing` builds what says the same as before out of the very same blocks, rows, headers and notes, so that to the rest it is an edit like any other. A part of the document a view rewrites joins it.
- **A command that moves the lines above the caret lays out down to it before it answers** (`laid_out_caret`, then `lazy_nav_reach_pos`: `commit_page_setup`, #1332), and so does `SetSelection` (`go_to_selection`, #1282). Behind the pages laid out so far the caret has no line, and the answer names the first one of the document.
- **Laid-out lines share their glyph runs** with the cache (`layout::LineRuns`): change a run through `make_mut`, never copy lines to stamp something on them.
- **The text of a header or footer comes out of the cache like all other text** (`band_paragraph_cached`, #1383): every page shows it with its own number, and each pass of a layout asks for all of them. The cuts beside a logo are part of its key. Never lay such a paragraph out past it.
- **A wrapped float costs the paragraphs it cuts**, not its page (`wrap::cuts_meet`, #870).
- **The screen reader's mirror** (`a11y_memory.rs`): an edit reads and sends its own blocks; what stands behind only moves its number (`A11yPatch::Shift`, first in the delta, #829). A changed footnote is read with the first block that refers to it, a header, a footer or an endnote as the one node it is (#1337). A node that names its place joins `shift_node`; what makes the rest read anew (notes that came or went, section ends, directions, rules) is listed in `a11y_since`.
- **The shell:** page cards always exist, their canvas and overlays only around the view and at the caret (`mounted-pages.ts`). A per-page component goes inside `PageContent`; nothing may assume that a page has a canvas. A signal that every page reads fires only when its value changed (`pageGeometry`).

## Long tables (#1071 / #796 / #62)

A table is ONE block of the body, and a key in it still costs its own row: a letter in a table of 5,000 rows (186 pages) went from 740 ms to 34, and eighty undo steps of it fit into 280 MiB.

- **`Table::rows` is a `Vector` like the blocks:** which rows an edit changed is a pointer question. Read with `iter`, change through `get_mut`; `iter_mut` copies every row it hands out that an undo step holds too.
- **`kept_table.rs` keeps the last layout of each long table of the body** (32 rows and more) and lays out the rows that changed, those merged with them, and those the table's formatting has something new to say about. A row that is taken over depends on what the module's head lists; whatever else may move it joins that list, and `kept_table_tests` (taken over = laid out, random tables and edits).
- **A new width of the columns moves rows, it does not lay them out:** a paragraph says from which width on it stands on its line (`ParaFlow::fits_from`), and `TablePlan::take_in` moves a cell whose paragraphs all do. In a table without stated widths a letter in the widest cell moves every column.
- **What a walk over all rows asks of a row is answered by `RowCells::facts`** (its lines, merges, notes, floats, fields, how far it reaches), kept with the cells and gone with the first write to them. A new question per row joins `RowFacts`; no step of a key reads the cells of all rows.
- **What a table's style gives its cells is asked for all of them at once** (`resolve_row_layers`): `resolve_cell_layer` reads every row of the table for one cell, so it belongs to a caret, never into a loop (#1124: a pasted table of 1,000 rows, and a letter in a long one).
- **The rows behind the page being filled wait outside the flow** (`paginate/table_rest.rs`): cutting off a page costs that page.
- **The screen reader gets the rows that changed** (`A11yPatch::Rows`). Its table is laid out as blocks (`a11y.css`): Chrome lays a real one out as a whole for every changed row.
- **A recovery snapshot writes the whole document down.** Its undo window is weighed by the blocks at every depth, one that cannot be stored is tried again on its clock, never behind every key (`snapshotDue`), and its bytes are counted before they are written: nine copies of that table were 228 MB, and the store refused them.
- **Still whole:** a table in a cell, a note, a text box, a header or a footer; in text in columns the rows do not wait.
