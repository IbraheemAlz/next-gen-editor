---
description: How a table is measured, placed, cut and drawn.
paths:
  - "crates/layout/src/table_*.rs"
  - "crates/layout/src/border_paint.rs"
  - "crates/engine/src/table_*.rs"
  - "crates/engine-wasm/src/table_*.rs"
  - "crates/format-docx/src/parts/table.rs"
  - "crates/format-docx/src/schema/ct_tbl.rs"
  - "crates/engine/src/table*"
  - "crates/engine-wasm/src/table*"
  - "crates/layout/src/table*"
  - "packages/ui/src/*Table*"
  - "packages/ui/src/createTableTools*"
  - "ts/e2e/*table*"
---

# Table rules

"Measured" = read off Word's own page rendering. Borders in general: `render.md`.

- **What a table, a row or a cell HAS is asked of `engine::resolve_table_format`** (`TableFormat`: its own properties, else the table style's with its conditional parts, #726), never of `props`. An explicit "off" beats the style and stays in the file.
- **Where a cell stands in the grid is `TableRow::grid_extents()`** (`w:gridBefore` / `gridAfter`, #986). A box carries it (`TableCellBox::grid_col`); `TableRowBox::source_cell` gives its model cell. Never count cells.
- **Widths.** What the cells of a column ask for is `Table::asked_widths`; a fixed table whose grid does not fit its cells stands on them (`Table::fixed_columns`, #924, measured). The longest word is measured as formatted (`paragraph_widths`, the one measure, #883), and columns with room give way to it before the table leaves the page (#820).
- **Cell margins end at none (#925, measured).** Word's 5.4 pt come from its "Normal Table" style; a table made here states them.
- **Place (#183, #939, #182, measured).** Mode 15 puts the OUTER side of the frame at the margin; older modes (a document without a mode too) put the TEXT there, so the grid begins one cell margin outside. `left` / `right` of `w:jc` are the start and the end of the table's direction. A percent or `auto` indent counts as none.
- **Cells that stand apart (#877, measured)** have a box each with four lines inside it, the table's outer borders frame them all. Between two cells lie two spacings, between a cell and the frame one more.
- **A page cut (#923, measured)** closes with the table's bottom border and opens with its top one, each with its room (`TableRowBox::{close, stand_under}`); a cell's own border stays, under a repeated header row the inner line does.
- **Merged cells: `layout::table_merge` (#1053).** The LAST row of the merge takes what the text needs beyond its rows; vertical alignment is over all of them; the part below a cut goes on with the start's look.
- **Where a table breaks at the end of a page is `layout/src/paginate/table_cut.rs`.** The first unit without room (a row, or the rows a merged cell ties together: #168) is cut inside where every cell keeps a line above; rows whose first paragraph keeps with the next one (#156, `TableRowBox::keep_next`) go on with it as long as a page holds them together (less what a high header or footer takes: `next_column_height`). Where the LAST row keeps, it is the text below the table ("Source: ...") that they go along with (#1310): `paginate/keep_chain.rs` is the one chain of paragraphs and tables, takes such rows off a finished page again and asks for the lines the text may begin a page with (not measured in Word). A picture beside the text of a merged cell is not cut: the rows fill the page, the text breaks above the line of the picture, be it that nothing of the cell stays above (`table_merge::split_merged`, measured in Word, #1359). A row that fits only without the copies of the heading rows gets a page without them (#157), a table in a cell is cut like one of the body, without copies (#159, `split_nested`). A row "at least" so high keeps that height over the break: `TableRowBox::at_least`, the part below has what the one above left of it (#1357, not measured in Word). No page shows a table part without a line to read (`table_rest_tests::shows_its_rows`).
- **The copies of a heading row are a picture of it (#1072).** `TableBox::own_rows` are the rows without them: whoever builds a place out of the boxes (caret lines, cell boxes, pictures, controls, page facts) walks those, painters walk `rows`. A click on a copy lands in the row below it. Word locks the copies too; where its caret goes on such a click is not measured.
- **Below a cut stands text of rows that are not on the page:** of the merged cells that go on there (`TableCellBox::content_of`). Which rows a part shows is `page_facts::rows_shown`, never the numbers of its rows.
- **Lines across a cell (#988)** are its `CellBorders::{tl2br, tr2bl}`, drawn by the border routine in a turned system, clipped to the box; left and right are the page's.
- **A line is at most 12 pt (#926, measured):** `MAX_BORDER_EIGHTH_PT`, the one bound of reader, commands and dialog.
- **Lines and fills cover whole device pixels (#989, #953):** `BorderUnits::screen` rounds a stroke's bands and its place as ONE, `BorderUnits::fill` sends a fill's edge to the same pixels. The layout, the room of a line and the PDF stay exact, so a scene test compares within a pixel or lays out at a scale where the numbers are whole.
- **What a file can ask for is bounded (#1020):** the painter keeps the lines the cells name (`table_border::Grid`), never rows x columns, and one `PatternBudget` per page cuts dashes and waves; past it a line is solid and the paint says `BORDER_PATTERN_CAPPED`.
- **Saving.** A child of `tblPr` / `trPr` / `tcPr` that becomes modelled is added to `ct_tbl::*_child_is_modeled` AND written through `PrChildren`; a set the user changed keeps the source bytes of its other lines (`adopt_container`).
- **On the clipboard** (`engine/src/html_table.rs`) what a table says itself and what its style gave it travel apart (`data-nge-…` keys, `style-…` ones): a paste that knows the style states only the first. The columns a row skips are Word's placeholder cells.

- **The pointer at a table (#1175).** Where its lines are says the engine, `GET_TABLE_FRAMES { page }`
  (`engine-wasm/src/table_frames.rs`): the boxes of that page alone, a table in a cell behind its host, only of the text
  being edited. The shell asks once per page and layout, when the pointer moves there (`ts/src/state/table-frames.ts`),
  never per move and never behind a key. What is under the pointer is decided in `table-lines.ts` beside it (pure).
  - A press ON a line decides nothing (`ts/src/input/table-pointer.ts` keeps it): across the line it drags, along it it
    marks text from where it came down, let go it is the press it would have been. One command when the button comes up.
  - A line between two columns gives one what it takes from the other, the last one changes the table's width, both as in
    Word for the web (`engine/src/table_lines.rs`). Then every cell states its width; AutoFit stays as it was, so a
    column that fits its contents stops at its longest word, which a trial layout says (`column_drag`). A row is never
    lower than its text. The sizes come off the page: journalled resolved.
  - A heading shown again names the real row: its lines move it, but it is no row to pick. Of a row that a page cuts the
    line under its LAST part is dragged (`TableFrameRow::cut`: the row goes on behind this part, #1357). How high it is
    then is read off the pages, all parts together (`row_on_pages`): laid out in one piece it is lower. In a review view
    the sizes are the view's (`drag_on_page`).
  - A drag is formatting like any other: recorded in review mode (`apply_table_format`). Where the document may not be
    changed (protection, the Original view) no line is there for the pointer (`TableFrames.fixed`); picking always works.
  - `SELECT_TABLE_LINES` is about the stored document, rows a review view hides included; `to` past the end is the end. It
    states the rectangle itself: where rows skip columns, the two corners would say less.
  - A picture or a text box over the table and the brush of the Format Painter come first, a finger scrolls. No lines in a
    text box and in turned cells (#1358). e2e: `table-mouse.spec.ts`.

## Tables beside the text (#185)

A table with `<w:tblpPr>` (`TableProperties::position`, a read-only view: the bytes stay in the grab bag) stands where the
file puts it, whole on one page, and the text runs around it as around a picture.

- **It belongs to the paragraph BEHIND it (§17.4.57).** The body's loop hands it to the paginator with that paragraph's id
  (`stand_beside`); it waits (`paginate/side_tables.rs`, part of a `FlowPoint`) until the page on which the paragraph begins
  is closed, and is then a block of that page right in front of it. So painting, clicks, PDF, mirror and fields need no rule
  for it. Never put one into `page.floats` as well: it would be painted twice.
- **`PageDecor::beside` says which blocks they are** and what each takes from the text; `wrap::objects` gives them to the
  wrap loop with the floats. A walk that asks what stands above or below a block leaves them out (`page_hit_claims`).
- **What cannot stand beside text is in the flow, box for box as before:** the ONE list is the head of `engine-wasm`
  `floating_table.rs` (#1364). One the wrap loop cannot hold still goes there too (`WrapCutout::TABLES_IN_FLOW`).
- One measured from its paragraph goes to the next page with it when it ends below the text; one measured from the page or
  its margins stays on the sheet. A table of the flow begins below it. `w:jc` and `w:tblInd` do not move it.
- **One table made two (Split Table, rows made text): the first part keeps the place, the one behind stands in the flow
  (`Table::into_flow`, #1391).** With one place they would lie one over the other; in the flow what is written between them
  is between them on the page too. The place goes out of the bag, the bytes of the file and what a tracked change says of
  before. Not measured in Word.
- **Keys:** where the sticky x is over it, Up, Down and the page keys go into it past the lines at its side, and through it
  to its end; elsewhere they stay in the text (`line_columns.rs`: `BesideText`, `TablesBeside`). Left and Right follow the
  document.
- What decides about it reaches past its own block (its paragraph can be several blocks further on): such a table ends no
  neighbour's search in `incremental_layout.rs` (`holds`).
- Not measured in Word: #1364 lists what.

## Rules that stood in CLAUDE.md until 2026-12-24

- **Insert Table goes where the ENGINE's caret is (issues #600 / #754 / #771 / #779 / #759, oracle epic #733).** The toolbar sends `Command::InsertTableAtCaret { rows, cols }` (no position: the shell's mirror lagged a click); `InsertTable { at }` stays the explicit block-position form. `DocumentTree::insert_table_at_caret` (`engine/src/table_insert.rs`): a caret inside a paragraph's text splits it around the table, at a paragraph's start the table goes above it, at its end (an empty paragraph included — Google Docs keeps it, owner rule) below it; a section-ending paragraph keeps the table in its section. Every new table's grid divides `text_area_at` (the section column, or the cell a nested table lands in — never the old 6 765-twip constant), its paragraphs take a `TableSeed` (the insertion point's typing formatting on their marks; a right-to-left insertion paragraph by the layout's resolved direction → `<w:bidiVisual/>` + `<w:bidi/>` cells), and a cell minted into an existing table (Tab row, Insert Row / Column, split) takes the seed of its donor cell's end (`TableSeed::like_cell_end`, inside `cell_formatted_like`). Enter at the very start of the first cell of a table with no paragraph in front of it in its container inserts an empty paragraph above the table (`paragraph_above_leading_table`, hooked in `do_split_paragraph`). Native: `table_insert_tests.rs`, `insert_table_at_caret_tests.rs`; e2e: `insert-table-at-caret.spec.ts` (`burst` `{ click }` pins the click-then-toolbar race).
- **Cells are split by ONE module, `engine/src/table_split_cells.rs` (#1355):** `SplitCells`, any cell or every cell of a
  selection, joined first when asked. It works out a plan on the table as it is (which cells, which rows come in, which lines
  the grid lacks), so `check_split` and the split never differ. Columns share the width evenly on lines that are there or new
  ones, the cells across a new line span it and keep their widths; a merged cell in as many columns as it covers gets its own
  lines back. New rows stand below the cell's own, its neighbours are merged over them; a cell over several rows shares these
  (a divisor of them, as Word asks). `SplitCell` stays as the plain undo of a merge for hosts; the interface sends `SplitCells`.
  Which cells change with it, the locks ask `Table::touched_by_split`; joined first, the caret goes where a merge sends it.
  Not measured in Word: where several paragraphs of a cell go (here: all stay in the first part), heights, what the dialog
  starts with for a merged cell.
- **A merge brings the paragraphs of the cells together, an empty cell brings none (#1460):** `brings_nothing` (one empty
  paragraph without a mark on it) is asked by `merge_rect` and by the plan of its anchors alike. The first cell keeps its
  own, empty or not, so empty cells alone leave one (Word for the web, 2026-12-25). Pasted cells do the same (`table_paste.rs`).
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
  first row hands the merged cell down, with the control around it (`Table::inserted_row_cells` /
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
  comments and bookmarks go with their rows, and one over several covers them
  afterwards too. Where rows or columns are deleted or cells pasted over, both
  stay around what is left (`set_down_cell_bookmarks`, `around_cells_left`,
  #1134); one that lay wholly inside goes. In review mode all of it is recorded
  (#660, `review.md`). e2e: `table-tools.spec.ts`, `tracked-table-format.spec.ts`.
- **Selected cells are highlighted whole (#1130):** `CellBoxes` gives each cell's box once per page, in whole device
  pixels, for a cell rectangle and for a table the selection crosses alike. Never a union of its lines.
- **A split and a sort end in `Engine::reshape_table` (#1249)**, in every story: the ends of the selection travel with
  their letters like the ends of a comment (`DocumentTree::with_places_aboard`), so the next letter replaces nothing that
  was not selected. A command that adds, joins or takes cells names the caret's place (#1104, below); one that only
  formats ends in `apply_table_edit`. Proof: `table_selection_tests` types a letter after every command.
- **Rows and columns go by the selection (#1064):** `DeleteTableSelection` takes
  every row or column the live selection touches, in one step; the shell passes
  no index. **Cells pasted over cells take their places** (#833,
  `engine/src/table_paste.rs`, asked by `Engine::paste_over_cells` before the
  ordinary paste): only a fragment that is one table and nothing beside it.
  **Cell Properties is one `TableCellsPatch`**, margins included (#1023, #919).
- **A command that adds or takes cells says where the caret goes (#1104):**
  `Engine::commit_table_edit(table, doc, place)`, in the body and every story.
  `place` comes from the model (`caret_in_grid`: the new row, the new column, the
  merged cell; `delete_table_lines`: what took the place of the deleted lines).
  Never let the selection fall back: a merge once left everything from the table
  to the end of the document selected. The fallback of a lost position is the
  nearest one (`DocumentTree::nearest_position`, asked by `clamp_pos`), never the
  end of the document. Every deletion (`DeleteTable`, `DeleteRow`, `DeleteColumn`
  too) runs through `Engine::delete_table_lines`; a section that held only the
  table keeps an empty paragraph. Deleted columns send the caret to the first
  row and leave the view alone (`deletes_columns`). e2e: `table-caret-place.spec.ts`.
- **Text a row of an exact height has no room for (#255)** is laid out below the
  cell and not painted. `cut_lines` marks its lines (`LineGeom::cut_by`): no
  click, vertical key or selection rectangle meets them, and a caret on one is
  drawn at the end of the last line that shows (`caret_line`). Left, Right and
  typing still walk that text. e2e: `exact-row-caret.spec.ts`.
- **The fill and the lines of cells are ONE module, `engine/src/cell_look.rs`
  (#954 / #955 / #1067)**, whichever command asks. The line between two cells
  belongs to both, so a changed side is written on the facing side of the cells
  across it as well; a merged cell that reaches past the changed ones keeps its
  line, cells that stand apart (`tblCellSpacing`) are on their own. What already
  looks right is not stored; a line switched off is an explicit removal (#432),
  "No Color" (`NO_COLOR`, `w:fill="auto"`) only where a style would paint. In
  `TableCellsPatch.borders` an absent line stays, in the older
  `SET_CELL_BORDERS` an absent side is no line. Left and right in the dialog
  and the menu are the PAGE's (`turned()` in `cellPropertiesForm.ts`).
- **Turned, unwrapped and fitted text (#1061)** is laid out upright and turned
  (`engine-wasm/src/cell_flow.rs`). Whoever reads a `LineGeom` asks its methods
  (`turned_lines.rs`), never `y_top` / `start_x`: the line may run up or down.
- **A row may differ from its table (#1062)**: table < `<w:tblPrEx>` / `<w:jc>`
  of the row (`engine/src/row_exceptions.rs`) < regions of the style < cell.
- **A row nothing of which shows (#915)** is left out of the layout
  (`HiddenText::shown_table`): find a row by `TableRowBox::source_row`, never by
  the place of its box. A head (or last) row that its table style hides takes
  that part of the look along, or the next row would be hidden in turn (#1039).
- **Sort of paragraphs and of rows share `table_sort.rs` (#921);**
  `paragraph_run.rs` says which paragraphs a selection reaches and what their
  fields are. Whether a table has a heading row is asked of what its style draws
  (`draws_heading_row`), never of the style's name. In review mode a sort of rows
  is recorded; one of paragraphs and a change of the columns are refused (#488).
- **Text made a table, and back (#920, `engine/src/table_convert.rs`; not measured in Word for the web).** The fields are
  those of `paragraph_run.rs`, the table is Insert Table's (`fresh_table`). A cell keeps the formatting of the paragraph it
  came from, list number included; only the separators go. The rows beside the converted ones stay tables. A content
  control that would be cut is refused, custom XML (nobody sees it) grows around the table. Review mode refuses both.
  Every dialog takes its separator from `SeparatorSelect`.
- **Rows and paragraphs past what stands beside them (issue #1240,
  `engine/src/block_move.rs`).** Alt+Shift+Up / Down post `MoveParagraphs`:
  with both ends of the selection in one table its rows go, else the blocks of
  the selection. `pass` says for both what goes past what: a table, the blocks
  inside a content control the selection is not in, a field over several
  paragraphs, a drop cap and its text, rows with a cell merged over them are
  ONE neighbour; the edge of a control the selection is in is a wall; at the
  ends nothing happens. The new order goes through what Sort uses
  (`blocks_in_order`, `rows_in_order`, `tracked_rows_in_order`): comments,
  bookmarks, envelopes and numbers follow there and nowhere else. A story that
  would end in a table gets a paragraph.
  Review mode records the rows one takes (`took`), never their neighbour, so a
  second press leaves no second trace; paragraphs are refused (#1367).
- **Split Table (issue #1356, `table_split.rs`)** cuts above the first
  selected row; an empty paragraph stands between, at the first row above the
  table. `Table::with_rows` makes the parts, for Convert to Text too. The
  key is Word's column break: `resolve_break_in_table` makes the one command
  the other before any gate reads it (a note has no column break, but
  tables). Heading rows stay with the first part; refused in review mode.
