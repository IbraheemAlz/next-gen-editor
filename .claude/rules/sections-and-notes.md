---
description: Page and column breaks, page setup of several sections, sections that share a page, balanced columns, the footnote area.
paths:
  - "crates/engine/src/{page_breaks,page_part,section_copy,section_scope,page_setup,note_marks,note_options,note_orphans,note_separators,note_convert}*.rs"
  - "crates/engine-wasm/src/{break_commands,page_setup_commands,block_paths,note_}*.rs"
  - "crates/layout/src/{column_balance,column_refill_tests,note_separator,note_columns_tests,band_note_tests,shared_page}*.rs"
  - "crates/layout/src/paginate/**"
  - "crates/format-docx/src/schema/{breaks,ct_sectpr}.rs"
  - "crates/format-docx/src/{gone_parts,moved_notes,writer_note_tests}.rs"
  - "packages/ui/src/{LayoutControls,NoteOptions,ConvertNotes,NoteButtons,OrientationMenu,SizeMenu,noteOptions,pageSizes}*"
---

# Breaks, sections, notes

- **A break is a character** (U+000C page, U+000E column), so typing, deleting, copying, undo and review
  need no rule of their own. The keys and the menu are `engine/src/page_breaks.rs`: a page break is a
  paragraph of its own (#1041, measured), a column break only the character (#871). In a cell, a note or a
  text box neither is offered; Ctrl+Shift+Enter in a table splits it (#1356). In an open header or footer both are
  one character of its text and start a line, no page, as Word for the web offers them there (#1302).
- **The "Text Wrapping" break is a line break that says more (#1077, measured):** U+2028 and its source marker
  (`<w:br w:clear>`, `engine::BreakClear`), so everything a line break can it can too, in a cell and in every story;
  what types over it or takes it away takes the marker along. `ParagraphConfig::breaks.clearing` hands the places to
  layout, the paragraph cache hashes them. Only a line that an object cuts asks (`layout/src/clear_break.rs`): `all`
  goes on below the deepest object that touches the next line, again until none does; `left` / `right` count one
  side, turned round in right-to-left text; of a line cut into parts `left` takes the next part (ECMA-376 §17.18.3,
  not measured). Behind it nothing is cut: an ordinary line break.
- **Which sections a page-setup command is for has ONE reading, `engine::SectionScope`** (#998): the position
  named, every section the live selection touches, or all. A new one goes through `Engine::section_scope`.
  Turning the page turns its margins, top to side (#974); "exactly" stays with top and bottom.
- **Page setup works in an open header or footer (#1113, measured):** for the section of its page, and the header
  stays open. Such a command is `StoryPolicy::BodyAndBands` and ends in `Engine::commit_page_setup`, which finds the
  page the header stands on now. A position sent with it would be one in the header and is not read.
- **A document's first header belongs to the section where the chain begins (#1220), `engine::band_home`:** sections
  are linked before there is any header, so what is typed on a later page stands on all of them.
- **Pages of their own for a part of the text (#1076; not measured in Word): `engine/src/page_part.rs`.** "This point
  forward" reaches to the end of the document. `try_set_page_setup_of` puts next-page breaks in only where no section
  begins AND the pages on the two sides will differ, then the change is `try_set_page_setup_at` over whole sections.
  Inside a paragraph the break splits it as Layout > Breaks does, elsewhere it is an empty paragraph of its own; a table
  goes along whole.
- **A section break is copied with the text it ends (#1207; not measured in Word): `engine/src/section_copy.rs`.** It stands in
  the HTML as an empty `<span data-nge-section>` behind that text: the `<w:sectPr>` through an allow-list
  (`format-docx/src/clipboard/section.rs`) and the headers and footers it SHOWS, each written once. In a fragment the last
  paragraph says how the text behind the last break begins. Pasted (`paste_fragment`): the text in front of the first break
  gets that break's page and begins as it did, the text behind the last one keeps the section it lands in, its headers
  included. Over a selection with a break in it both sides keep what they had (`paste_fragment_over`, which gets the document
  with that selection too). Only the text of the document takes a break, not a cell, a band, a note or a text box.
  A header of another document comes in as a part of its own (`with_pasted_bands`), one of this document is shared where it
  is not in the text any more, else copied. Refused in review mode, `link_bands_again` links what the paste had parted.
- **Sections that share a page (#1003).** The page keeps the size, bands, vertical margins and number of the
  section at its top. The next one stands `section_shift()` further in, in its own columns; its geometry
  waits (`next_geometry`) for the next page. A continuous section on other paper starts a page.
- **Where the text of a page stands (#1080, `<w:vAlign>`): `layout/src/paginate/page_valign.rs`.** `turn_page` moves
  the finished page's blocks (`align_text`), before columns, footnotes or endnotes read where they stand. "Justified"
  (`both`) puts the same room between any two blocks of a page the text fills; one that a break or the end of the
  document cuts short stays at the top. The space below the last paragraph counts for all three (#1452, measured: a
  text with 6 pt behind it stands 3 pt above the middle). Sections that share a page and differ leave it at the top ([MS-OI29500]
  2.1.561), but one "Justified" among them spreads all of its text as one, full or not (#1327, measured; with columns
  or endnotes it stays, not measured). An object placed on the PAGE goes down with centred text (#1327, measured):
  `PageDecor::text_down`, read where a float gets its place. A page that is not full yet is provisional
  (`Paginator::text_can_move` -> `open_from_page`).
- **The space above a paragraph that opens a further column (#1275, measured).** Nothing is left of it on top of a page.
  In columns that begin below other text it stands as it would under the paragraph in front of it: less that one's space
  below (`GapRule::added_before`). One place says so, `Paginator::opening_space`, for the flow, for balanced columns
  (`ColumnText::lower`) and behind a column break (`space_behind_column_break`).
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
  At the page's end this comes BEFORE `place_footer_notes`: the notes of the text are put back at the end of the band,
  and the footer's stand behind them; the room those may need is part of the band by then. Endnotes ask first too
  (`leave_columns`): what the columns above them have no room for goes on, and the endnotes stand below it there.
- **Block paths are read off the finished pages** (`block_paths.rs`, by paragraph id), never predicted while
  blocks are pushed.
- **The separator over the notes is a paragraph of the document (#928, `note_separators.rs`):** its formatting
  is the room, the side and the indent of the line. 2 inches long, a fixed way above the baseline of its paragraph
  (`layout::note_rule_rise`). The space in front of the first note counts whole, below the separator's own (#931).
- **A file's own separator counts only when `settings.xml` names it (#1263, measured);** else the page shows ours,
  `DocumentTree::own_separator`, and that is what a save writes and names. The side of ours is said by the FIRST note of
  its kind (#1269; not measured, in Word one turns that paragraph by hand): `push_edit` takes the direction of its
  paragraph, no later note and no later change of direction moves it.
- **Endnotes stand below the text of their section, `paginate/endnote_bands.rs` (#1183).** Text in columns above them is
  evened out first, whatever break follows (measured), and a page laid out only so far there is provisional. Where
  sections share a page a band opens wherever text stands above the next note: one `NoteBand`, the later separators in
  `NoteBand::reopened`; painters read `separator_rules`. Footnotes "below the text" stand below the endnotes of the
  page (that order is not measured).
- **Notes stand in the columns of the section they are referred to from (#722, `paginate/note_columns.rs`),** or in as
  many as it gives its footnotes itself (#929, `<w15:footnoteColumns>`): `Section::footnote_columns`, always 36 pt
  apart. Endnotes stand in the columns of the text, evened out like it. One separator, over all the columns. Measured
  for files of Word 2013 and later; older ones put a note under the column of its reference (#1074, open).
  The notes of a page with the same columns are ONE text, set by the balance's trial flow. `set_notes`
  depends on its arguments alone, so what the fitter reserved is what the finished page shows: never position
  a note anywhere else. Nothing stands below a note that goes on. One `FootnoteEntry` per note and column;
  whoever needs a note's place reads `origin.x` and `width`, never the page's text area. Notes of a section in
  one column take the older loops, bit for bit.
- **All footnotes of a page stand in the margins of the section it begins with (#235, measured), `paginate/page_notes.rs`.**
  A section that joins a page has its notes laid out twice, for that page (`set_note_bodies`) and for its own ones
  behind it (`set_own_note_bodies`). What goes on or waits is laid out anew there, from the word it was cut at (not
  measured); a note cut inside a table keeps its rows. Endnotes keep to the text of their own section.
- **How wide a note is says `Section::note_width`** (`note_width_over`, where the page is another section's): the layout
  asks it, and whoever puts a picture or a table into a note (`story_page`, #1176; not yet about a page that is shared).
- **A note that goes on has the page to itself (#1079, measured):** `turn_page` closes a page whose first notes go on
  again without a line of text, even where one is free; the text begins again on the page where the note ends. What finds
  no room below that end goes on to the next page (`page_is_fresh`), it is never clipped there. The last two lines of a
  note's paragraph stay together, as in text (`note_lines_above_cut`).
- **Notes of table rows (#131, #160; not measured in Word).** A note stands on the page that shows the line of its
  reference. How deep a row is cut is SEARCHED (`table_split::CutNotes`, over `cut_depths`): the deepest cut whose
  notes still fit; a row that must not be cut moves on whole. Only a page of the row's own may cut a note. The notes of
  a repeated header row stand once, with the row itself (`TableRowBox::repeated`). A note that finds no room waits for
  the next page (`FitPlan::leaves_a_note_out`), it is never dropped or clipped.
- **The mark of a note is text (#1115):** as large and as high as its run says, on the page, in the PDF and in the file.
  What makes it small and raised is Word's character style, `NoteKind::mark_style`; every door that makes a mark puts it
  there, without the height of the text beside it. A mark whose run says nothing stands on the line. Never give marks a
  size of their own again.
- **The number in front of a note is no text for a delete key (#1191, Word):** `Paragraph::step_beside_own_number`; only
  a selection over it takes it. Ctrl+A in a note is no such selection (`Engine::whole_story`, `note_text_start`): in
  Word it is, and a note written anew there has lost its number. What is typed over the number looks like the text.
- **A note goes with its last reference (#1117), and that is decided by the SAVE.** The story stays in the model, so
  that Undo is whole; `writer::written_notes` writes the notes something refers to
  (`DocumentTree::all_note_reference_anchors`: struck and hidden text and a header no page shows count), and what only
  a deleted one named leaves the package with it: picture, chart with its workbook, link rows, relationships part,
  content type (`format-docx/src/gone_parts.rs`). A note the FILE had without a reference (`NotesDirty::orphans`) was
  not deleted: its part stays byte for byte until something else writes it anew. Not measured in Word.
- **A footnote becomes an endnote, or back, in ONE place, `engine/src/note_convert.rs` (#1340; not measured in Word):**
  the mark in the text, the number in front of the note, the map of the story and Word's four styles for them change
  together; a style of one's own stays. The note gets an id above all of the other kind, so swapping both never meets
  itself. `Command::ConvertNotes` names no position: the open note, else the reference beside the caret, else all of a
  kind; an open note stays open as what it is now. In review mode the old mark is struck and the new one stands behind
  it, both with their note until it is decided, and a cross-reference reaches over both; a mark one put in oneself
  changes in place, a struck one stays. A mark in locked content stays, and its note with it.
- **The markup of a converted note still names rows of the part it was READ from** (`NotesDirty::moved`). Whoever
  resolves an id in a note asks `DocumentTree::note_rows(note)`, never the note's kind: the save
  (`format-docx/src/moved_notes.rs`: the rows such bytes name go into the other part, under a free id of the same
  length where theirs is taken), the clipboard, the parts a fragment brings.
- **A new header, footer or note opens in Word's style for it (#1069):** `DocumentTree::with_paragraph_styled`, the one
  place, at every door that makes one.
- **From a reference to its note and back (#133): `note_nav.rs`, one command, `GoToNote`** (Ctrl+F8, a double-click on
  either mark, Escape, Close); back means behind the reference, never the caret of before. The double-click is followed
  on `dblclick`, not on the second press, or a drag from a mark could not select; the view goes along (`reveal_caret`,
  said by the handler: a pointer's command does not ask for it). The tip over a reference is `LINK_TARGET.note`.
- **What a reference shows outside the page (copy, export, tip) is `Engine::painted_note_markers`** (#238), handed to
  the model as `NoteLabels`; document order only without a layout.
- **Notes count as a reader meets them (#319; not measured: Word offers no note in a band):** each page from its header
  through its text to its footer. One note has one number and stands once, on the page of its first reference
  (`notes_asked_for_again`, an input of the incremental layout). Whoever lists notes takes
  `DocumentTree::notes_in_order`, never the references. A page that sections share has the header of the first.
- **Where a header or a footer refers to a note, or footnotes count anew on each page, only the pages say the numbers**
  (`engine-wasm/src/note_numbers.rs`): the layout is made with those of the last pages and checked, so typing costs one
  (#236). Notes on pages not laid out yet have the number the text says; laying these out is no edit, so the worker asks
  `mirror_is_behind` after a repaint and the screen reader's mirror follows (#237).
- **How notes are numbered (#1339): `engine/src/note_options.rs`, one command, `SetNoteNumbering`.** A section's own
  `NoteProps` stand before the document's, and what neither says is Word's; a choice writes only what differs from what
  shows. The whole document says it in every section AND in `settings.xml`; in review mode in the sections alone, since
  only they have a record to reject. Arabic digits are the pattern of a `custom` format (`num_pattern`) with 1, 2, 3 as
  the fallback of a program that knows no patterns: format and pattern are ONE field. The dialog sends a first number
  only for a count that goes on ([MS-DOC] 2.6.4), and offers endnotes no count by the page.
- **Room for a footer's notes is kept from the top of its page** (`paginate/band_notes.rs`), they are placed when it is
  turned; one that finds a note going on in front of it waits for the next page.
- **A page break in a band, a note or a text box ends its line (#930, measured in Word),** nothing more; in a table
  cell it does nothing (#256): `cell_breaks::{in_story, Place}`.
- A new field of `Paginator`, `PendingNote` or `NoteCarry` that changes the layout is part of a `FlowPoint`
  (`paginate/flow_point.rs`), or the incremental layout joins pages that differ.
