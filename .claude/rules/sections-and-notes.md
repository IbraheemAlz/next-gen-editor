---
description: Page and column breaks, page setup of several sections, sections that share a page, balanced columns, the footnote area.
paths:
  - "crates/engine/src/{page_breaks,page_part,section_scope,page_setup}*.rs"
  - "crates/engine-wasm/src/{break_commands,page_setup_commands,block_paths,note_separators}*.rs"
  - "crates/layout/src/{column_balance,column_refill_tests,note_separator,note_columns_tests,shared_page_tests}*.rs"
  - "crates/layout/src/paginate/**"
  - "crates/format-docx/src/schema/{breaks,ct_sectpr}.rs"
  - "packages/ui/src/{LayoutControls,OrientationMenu,SizeMenu,pageSizes}*"
---

# Breaks, sections, notes

- **A break is a character** (U+000C page, U+000E column), so typing, deleting, copying, undo and review
  need no rule of their own. The keys and the menu are `engine/src/page_breaks.rs`: a page break is a
  paragraph of its own (#1041, measured), a column break only the character (#871). In a cell, a note or a
  band neither is offered.
- **Which sections a page-setup command is for has ONE reading, `engine::SectionScope`** (#998): the position
  named, every section the live selection touches, or all. A new one goes through `Engine::section_scope`.
  Turning the page turns its margins, top to side (#974); "exactly" stays with top and bottom.
- **Pages of their own for a part of the text (#1076; not measured in Word): `engine/src/page_part.rs`.** "This point
  forward" reaches to the end of the document. `try_set_page_setup_of` puts next-page breaks in only where no section
  begins AND the pages on the two sides will differ, then the change is `try_set_page_setup_at` over whole sections.
  Inside a paragraph the break splits it as Layout > Breaks does, elsewhere it is an empty paragraph of its own; a table
  goes along whole.
- **Sections that share a page (#1003).** The page keeps the size, bands, vertical margins and number of the
  section at its top. The next one stands `section_shift()` further in, in its own columns; its geometry
  waits (`next_geometry`) for the next page. A continuous section on other paper starts a page.
- **Where the text of a page stands (#1080, `<w:vAlign>`): `layout/src/paginate/page_valign.rs`.** `turn_page` moves
  the finished page's blocks (`align_text`), before columns, footnotes or endnotes read where they stand. Sections that
  share a page and differ leave it at the top ([MS-OI29500] 2.1.561); "Justified" (`both`) is for a page the text fills:
  one that a break, the next section or the end of the document cuts short stays at the top. A page that is not full yet
  is provisional (`Paginator::text_can_move` -> `open_from_page`). Not measured in Word: how it shares the room out for
  "Justified" (here: evenly between the blocks of a column).
- **Balanced columns are a trial flow (#1056), `column_balance.rs`:** the same paginator in columns of the
  least height that holds the text. A rule of the flow (widows, keep-with-next, header rows) is never written
  a second time for it.
- **The text of a page in columns ends above the notes of ALL of them (#1056, measured, `paginate/column_refill.rs`).**
  A note met in a later column rises over the end of an earlier one, so `turn_page` fills such a page again above the
  notes whose references it still reaches then. The first line it does not opens the next page with its note, whole,
  and the columns stay as high as without it. What loses its place is `moved_on`: `Paginator::flow` puts it in front
  of everything that waits.
  Whoever turns a page by hand uses `close_page`. A cut block's tail travels in `moved_on` too (`takes_tail`):
  whoever holds it lets go of it. Text behind a column break by hand, and a block of more than four pages, stay as
  the flow placed them, with a `ColumnBalanceFallback`. The page in progress is provisional (`text_can_move`).
- **Block paths are read off the finished pages** (`block_paths.rs`, by paragraph id), never predicted while
  blocks are pushed.
- **The separator over the notes is a paragraph of the document (#928, `note_separators.rs`):** its formatting
  is the room, the side and the indent of the line. 2 inches, 3.9 pt above the end of its paragraph.
- **Notes stand in the columns of the section they are referred to from (#722, `paginate/note_columns.rs`).**
  The notes of a page with the same columns are ONE text, set by the balance's trial flow. `set_notes`
  depends on its arguments alone, so what the fitter reserved is what the finished page shows: never position
  a note anywhere else. Nothing stands below a note that goes on. One `FootnoteEntry` per note and column;
  whoever needs a note's place reads `origin.x` and `width`, never the page's text area. Notes of a section in
  one column take the older loops, bit for bit.
- **Notes of table rows (#131, #160; not measured in Word).** A note stands on the page that shows the line of its
  reference. How deep a row is cut is SEARCHED (`table_split::CutNotes`, over `cut_depths`): the deepest cut whose
  notes still fit; a row that must not be cut moves on whole. Only a page of the row's own may cut a note. The notes of
  a repeated header row stand once, with the row itself (`TableRowBox::repeated`). A note that finds no room waits for
  the next page (`FitPlan::leaves_a_note_out`), it is never dropped or clipped.
- **A new header, footer or note opens in Word's style for it (#1069):** `DocumentTree::with_paragraph_styled`, the one
  place, at every door that makes one.
- **From a reference to its note and back (#133): `note_nav.rs`, one command, `GoToNote`** (Ctrl+F8, a double-click on
  either mark, Escape, Close); back means behind the reference, never the caret of before. The double-click is followed
  on `dblclick`, not on the second press, or a drag from a mark could not select. The tip over a reference is
  `LINK_TARGET.note`.
- **What a reference shows outside the page (copy, export, tip) is `Engine::painted_note_markers`** (#238), handed to
  the model as `NoteLabels`; document order only without a layout.
- **A page break in a band, a note or a text box ends its line (#930, measured in Word),** nothing more; in a table
  cell it does nothing (#256): `cell_breaks::{in_story, Place}`.
- A new field of `Paginator`, `PendingNote` or `NoteCarry` that changes the layout is part of a `FlowPoint`
  (`paginate/flow_point.rs`), or the incremental layout joins pages that differ.
