---
description: Insert > Page Numbers, and the values PAGE / NUMPAGES fields show.
paths:
  - "crates/engine/src/page_numbers*.rs"
  - "crates/engine-wasm/src/page_number_commands*.rs"
  - "crates/engine-wasm/src/field_layout.rs"
  - "packages/ui/src/PageNumb*"
  - "packages/ui/src/pageNumbersModel*"
  - "ts/e2e/page-numbers.spec.ts"
---

# Page numbers (issues #1050 / #1051 / #784)

- **The rules live in the model**, `engine/src/page_numbers.rs` (module docs
  say what a number is, what goes with it and which parts get it); engine-wasm
  `page_number_commands.rs` only finds the kind of page and keeps the caret of
  a header being edited. `InsertPageNumbers` is journalled with that kind of
  page (`role`): a replay lays nothing out.
- **In review mode the same rules leave a record** (`engine/src/
  tracked_page_numbers.rs`, issue #1054): what they would take out is marked
  deleted, the line they put in is an insertion, and a line that took the place
  of an empty one gives it back when it is rejected. A deleted number is no
  number any more: whoever looks for one asks `numbers_of`, never the fields.
- **Where the caret's section is** comes from `Engine::caret_top_block()`,
  never from the last block index of its path: inside a table cell that is the
  cell's own.
- **A PAGE / NUMPAGES field without a stored result shows "1" in the model**
  (`format-docx` `parts/document.rs` `needs_no_result`) and is written back
  without one until its paragraph is edited. Other fields without a result
  stay markup.
- **A box with live values addresses the stored text**, bands and body alike
  (`field_layout::to_source_offsets`); what its glyphs read is
  `VisualRun::reads_as`, or a PDF would copy the stored number on every page.
  Not re-laid yet: a paragraph cut by a page break, one beside a float (#140),
  text boxes (#1006).
- Behaviour: UX_BEHAVIOR_SPEC §X.4a. Specs: `page_numbers_tests.rs`,
  `page_number_commands_tests.rs`, `field_cell_tests.rs`, roundtrip step 317,
  `page-numbers.spec.ts`.
