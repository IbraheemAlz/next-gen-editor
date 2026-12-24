---
description: Insert > Page Numbers, and the values PAGE / NUMPAGES fields show.
paths:
  - "crates/engine/src/page_numbers*.rs"
  - "crates/engine-wasm/src/page_number_commands*.rs"
  - "crates/engine-wasm/src/field_layout.rs"
  - "crates/engine-wasm/src/live_field*.rs"
  - "crates/engine-wasm/src/box_field_tests.rs"
  - "packages/ui/src/PageNumb*"
  - "packages/ui/src/pageNumbersModel*"
  - "ts/e2e/page-number*.spec.ts"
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
- **A text box is laid out for its page** (#1006): nothing flows behind it, so
  `field_layout::LiveStory` puts the values into its text first. The page's
  number is `PageDecor::number`, `None` in the code view. The other texts of a
  drawing (`DrawingBox::live`) are laid out again only where a value differs.
- **F9 stores what a text box shows, a save never does**: it must leave the
  bytes of a box nobody touched. A box in a header or footer stores the first
  page that shows it; the other texts of a drawing are only shown. The open box
  is followed by its turn (`text_box_after_update`), not by what it says.
- **A value that does not fit where the stored one stood lays the document out
  again** (`live_fields.rs`, #1055 / #140): the box says which value it lacks
  (`LazyLayoutInfo::wanted`), the block gets it in its text, at most
  `MAX_ROUNDS` times, then the layout carries a `PageRefCap` note (a roman
  number can push itself over the break and back). The blocks laid out that
  way are kept by the `Arc` of the stored one, or every key would lay the
  document out in full.
- **What a field stores after an update is the page it stands on**
  (`field_layout::stands_in`), not the first page of its paragraph. The caret
  stays behind the text it stood behind (`pos_after_update`).
- Behaviour: UX_BEHAVIOR_SPEC §X.4a. Specs: `page_numbers_tests.rs`,
  `page_number_commands_tests.rs`, `field_cell_tests.rs`,
  `live_field_tests.rs`, `box_field_tests.rs`, roundtrip step 317,
  `page-numbers.spec.ts`, `page-number-places.spec.ts`.
