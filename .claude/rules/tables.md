---
description: How a table is measured, placed, cut and drawn.
paths:
  - "crates/layout/src/table_*.rs"
  - "crates/layout/src/border_paint.rs"
  - "crates/engine/src/table_*.rs"
  - "crates/engine-wasm/src/table_*.rs"
  - "crates/format-docx/src/parts/table.rs"
  - "crates/format-docx/src/schema/ct_tbl.rs"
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
- **Lines across a cell (#988)** are its `CellBorders::{tl2br, tr2bl}`, drawn by the border routine in a turned system, clipped to the box; left and right are the page's.
- **A line is at most 12 pt (#926, measured):** `MAX_BORDER_EIGHTH_PT`, the one bound of reader, commands and dialog.
- **Lines and fills cover whole device pixels (#989, #953):** `BorderUnits::screen` rounds a stroke's bands and its place as ONE, `BorderUnits::fill` sends a fill's edge to the same pixels. The layout, the room of a line and the PDF stay exact, so a scene test compares within a pixel or lays out at a scale where the numbers are whole.
- **What a file can ask for is bounded (#1020):** the painter keeps the lines the cells name (`table_border::Grid`), never rows x columns, and one `PatternBudget` per page cuts dashes and waves; past it a line is solid and the paint says `BORDER_PATTERN_CAPPED`.
- **Saving.** A child of `tblPr` / `trPr` / `tcPr` that becomes modelled is added to `ct_tbl::*_child_is_modeled` AND written through `PrChildren`; a set the user changed keeps the source bytes of its other lines (`adopt_container`).
- **On the clipboard** (`engine/src/html_table.rs`) what a table says itself and what its style gave it travel apart (`data-nge-…` keys, `style-…` ones): a paste that knows the style states only the first. The columns a row skips are Word's placeholder cells.
