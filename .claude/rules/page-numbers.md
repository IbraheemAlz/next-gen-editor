---
description: Insert > Page Numbers, and the values PAGE / NUMPAGES / STYLEREF / SECTION fields show.
paths:
  - "crates/engine/src/page_numbers*.rs"
  - "crates/engine-wasm/src/page_number_commands*.rs"
  - "crates/engine-wasm/src/field_layout.rs"
  - "crates/engine-wasm/src/field_order*.rs"
  - "crates/engine-wasm/src/live_field*.rs"
  - "crates/engine-wasm/src/box_field_tests.rs"
  - "crates/engine-wasm/src/page_texts*.rs"
  - "crates/engine/src/style_ref*.rs"
  - "crates/engine-wasm/src/chapter_page_tests.rs"
  - "ts/e2e/chapter-*.spec.ts"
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
- **The tab stops of a new Header or Footer style fit the paper**
  (`builtin_styles::band_stops`): the middle and the end of the text between
  margins of an inch, 4513 / 9026 twips on A4 and 4680 / 9360 on Letter. The
  margins of the document and a page on its side do not count. Word for the
  web writes 4680 / 9360 on A4 too (measured 2026-12-25), but lays its new
  header out in a table of three cells; ours has the stops alone. e2e:
  `new-header-stops.spec.ts`.
- **A header or footer being edited is laid out like any other** (#1106): no
  page, paint or export asks which one is open. What an IME composes there is
  moved to the text with the values in it (`composition_among_values`).
- **A text box is laid out for its page** (#1006): nothing flows behind it, so
  `field_layout::LiveStory` puts the values into its text first. The page's
  number is `PageDecor::number`, `None` in the code view. The other texts of a
  drawing (`DrawingBox::live`) are laid out again only where a value differs.
- **A note shows the page it stands on** (#1151): `reshape_note_fields` for both
  bands. A value that needs another line is `Wanted` with its `NoteAnchor`, and
  `LiveDoc` lays the note out again. F9 stores it, a save does not.
- **F9 stores what a text box shows, a save never does**: it must leave the
  bytes of a box nobody touched. A box in a header or footer stores the first
  page that shows it; the other texts of a drawing are only shown. The open box
  is followed by its turn (`text_box_after_update`), not by what it says.
- **A save stamps the number of a header or footer only in a part it writes
  anyway** (#1119, `FieldStory::is_untouched_part`): one number for all pages
  says nothing, and a file that was only opened keeps its bytes.
- **A value that does not fit where the stored one stood lays the document out
  again** (`live_fields.rs`, #1055 / #140): the box says which value it lacks
  (`LazyLayoutInfo::wanted`), the block gets it in its text, at most
  `MAX_ROUNDS` times, then the layout carries a `PageRefCap` note (a roman
  number can push itself over the break and back). The blocks laid out that
  way are kept by the `Arc` of the stored one, or every key would lay the
  document out in full.
- **A page number in a header or footer reads with the text in front of it**
  (#1289, `field_order.rs`, read off Word's own PDF): behind an Arabic word
  marked `<w:rtl/>` a `PAGE` / `NUMPAGES` whose runs say nothing stands on the
  word's left, in a left-to-right line too. In the body, and for every other
  field everywhere, it stands like typed digits without a mark: on the word's
  right (#852). Only the ORDER is taken over, for the layout alone: neither the
  look nor the file changes.
- **What a field stores after an update is the page it stands on**
  (`field_layout::stands_in`), not the first page of its paragraph. The caret
  stays behind the text it stood behind (`pos_after_update`).
- Behaviour: UX_BEHAVIOR_SPEC §X.4a. Specs: `page_numbers_tests.rs`,
  `page_number_commands_tests.rs`, `field_cell_tests.rs`,
  `live_field_tests.rs`, `box_field_tests.rs`, `open_band_number_tests.rs`, `note_field_tests.rs`,
  roundtrip step 317,
  `page-numbers.spec.ts`, `page-number-places.spec.ts`.

## What a page says of its text (STYLEREF, SECTION, SECTIONPAGES, issue #1317)

- **The finished pages tell it.** `engine/src/style_ref.rs` says what a code
  asks for and which texts of the body are in that style (`StyledTexts`);
  engine-wasm `page_texts.rs` finds what of it stands on which page and puts
  the answers into `PageDecor::texts`; `stamp_page_count` gives them to the
  fields of the page like the page count.
- **In a header or footer** a STYLEREF shows the first text in the style on the
  page (`\l`: the last one), else the last one in front of the page, else the
  first one behind it. In the text it is a reference (`reference_value`: the
  nearest one above), stored, updated by F9 alone. In a note its mark counts,
  in a text box its anchor. Microsoft's words, not measured.
- **A letter costs its own page.** The texts of a style are read again only
  where the blocks changed, and a page that is the last layout's has its
  headers laid out again only where they say something else now
  (`Asked::moves_text`). A header's longer title moves no text of the body.
- A style with no text in it shows Word's error text; a style the document does
  not have leaves the stored text.
- **"2-14" (#1194, `w:chapStyle` / `w:chapSep`):** `PageNumType::chapter` says
  the heading a chapter begins with and the sign, `PageTexts::chapter` the
  number and the sign of ONE page, `PageTexts::numbered` puts them in front of
  its number: PAGE wherever it stands, and `page_labels` (contents, PAGEREF).
  Which heading that is, is the rule of a STYLEREF in the header (not measured
  in Word); without one, or where it has no number, the page's number stands
  alone. A page that says its number in its TEXT is laid out again when its
  chapter gets another one.
- Insert > Field > Chapter Title writes `STYLEREF 1`: a heading by its number,
  because its name is another one in every language of Word.
- F9 stores the first page's text, a save stores nothing.
- Specs: `style_ref_tests.rs`, `page_texts_tests.rs`, `chapter_page_tests.rs`
  (engine-wasm, format-docx, format-doc), `chapter-headers.spec.ts`,
  `chapter-page-numbers.spec.ts`.
