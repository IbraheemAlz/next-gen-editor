//! Issue #875 — the room a table's borders take in its layout, resolved
//! once per table from the strokes its cells paint
//! (`engine::resolve_table_format`). What a border takes and where it
//! stands is `layout::table_border`'s; this module finds, for every edge,
//! the strokes of the two cells it separates and keeps the thicker one, as
//! the painter does.

use std::collections::HashMap;

use engine::{CellBorders, TableFormat, VMergeRole};

use crate::twips_to_layout_px;

/// A table's resolved cell formatting and the room of its borders.
pub(crate) struct StyledTable {
    pub format: TableFormat,
    pub rooms: TableRooms,
}

/// What stands between a cell's edges (the grid lines at its sides, the top
/// and bottom of its row) and its content, in layout units: its margins and
/// its borders' room. `start` / `end` are logical.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellPadding {
    pub top: f32,
    pub bottom: f32,
    pub start: f32,
    pub end: f32,
}

#[derive(Default)]
struct RowRooms {
    /// The thickness of the row's top border.
    above: f32,
    /// The thickness of its bottom border.
    below: f32,
    /// Per cell, the thickness of the lines at its start and its end.
    sides: Vec<[f32; 2]>,
}

/// The room every border of one table takes. All zero for a table without
/// borders.
#[derive(Default)]
pub(crate) struct TableRooms {
    rows: Vec<RowRooms>,
    outside: [f32; 2],
}

impl StyledTable {
    pub(crate) fn new(
        table: &engine::Table,
        styles: &HashMap<String, engine::TableStyle>,
        scale: f32,
    ) -> StyledTable {
        let format = engine::resolve_table_format(table, styles);
        let rooms = TableRooms::new(table, &format, scale);
        StyledTable { format, rooms }
    }
}

impl TableRooms {
    fn new(table: &engine::Table, format: &TableFormat, scale: f32) -> TableRooms {
        let plain = |b: &CellBorders| {
            b.top.is_none() && b.left.is_none() && b.bottom.is_none() && b.right.is_none()
        };
        if format.rows.iter().flatten().all(|c| plain(&c.borders)) {
            return TableRooms::default();
        }
        let none = CellBorders::default();
        let room = |edge| layout::border_room(edge, scale);
        let mut out = TableRooms::default();
        let last_col = table.rows.iter().map(|r| r.cells_end()).max();
        /* The row above, per grid column: the borders of the cell there (a
        vertical merge has those of the cell that starts it). */
        let mut above: Vec<&CellBorders> = Vec::new();
        for (ri, row) in table.rows.iter().enumerate() {
            let mut rooms = RowRooms::default();
            /* Issue #986 — nothing stands on the columns a row skips. */
            let mut here: Vec<&CellBorders> = vec![&none; usize::from(row.props.grid_before)];
            let mut owners: Vec<&CellBorders> = Vec::with_capacity(row.cells.len());
            for (ci, cell) in row.cells.iter().enumerate() {
                let col = here.len();
                let continues = matches!(cell.props.v_merge, VMergeRole::Continue);
                let own = if continues {
                    above.get(col).copied().unwrap_or(&none)
                } else {
                    format.cell(ri, ci).map_or(&none, |f| &f.borders)
                };
                here.resize(col + usize::from(cell.props.grid_span.max(1)), own);
                if !continues {
                    rooms.above = rooms.above.max(room(&own.top));
                    for up in above.iter().take(here.len()).skip(col) {
                        rooms.above = rooms.above.max(room(&up.bottom));
                    }
                }
                rooms.below = rooms.below.max(room(&own.bottom));
                owners.push(own);
            }
            for (ci, own) in owners.iter().enumerate() {
                let before = ci.checked_sub(1).map_or(0.0, |p| room(&owners[p].right));
                let after = owners.get(ci + 1).map_or(0.0, |n| room(&n.left));
                rooms
                    .sides
                    .push([room(&own.left).max(before), room(&own.right).max(after)]);
            }
            /* Only a row that begins with the table has its first line at
            the table's side. */
            if let Some(first) = rooms.sides.first().filter(|_| row.props.grid_before == 0) {
                out.outside[0] = out.outside[0].max(first[0] / 2.0);
            }
            if let Some(last) = rooms.sides.last().filter(|_| last_col == Some(here.len())) {
                out.outside[1] = out.outside[1].max(last[1] / 2.0);
            }
            out.rows.push(rooms);
            above = here;
        }
        out
    }

    /// The room of row `row`'s top border.
    pub(crate) fn above(&self, row: usize) -> f32 {
        self.rows.get(row).map_or(0.0, |r| r.above)
    }

    /// The room of row `row`'s bottom border.
    pub(crate) fn below(&self, row: usize) -> f32 {
        self.rows.get(row).map_or(0.0, |r| r.below)
    }

    /// How far the outermost borders stand outside the grid, at the start
    /// and at the end.
    pub(crate) fn outside(&self) -> [f32; 2] {
        self.outside
    }

    /// Both sides of [`Self::outside`].
    pub(crate) fn outside_width(&self) -> f32 {
        self.outside[0] + self.outside[1]
    }

    /// How wide the grid of a table that fills `band` is: from outer edge
    /// to outer edge it is as wide as the band.
    pub(crate) fn inside(&self, band: f32) -> f32 {
        (band - self.outside_width()).max(0.0)
    }

    /// The padding of `table`'s cell `(row, cell)`: per-edge margins
    /// resolved cell override (`<w:tcMar>`) → table default
    /// (`<w:tblCellMar>`) → Word stock (0/108/0/108 twips), with the room
    /// of its borders.
    pub(crate) fn padding(
        &self,
        table: &engine::Table,
        (row, cell): (usize, usize),
        scale: f32,
    ) -> CellPadding {
        let own = table
            .rows
            .get(row)
            .and_then(|r| r.cells.get(cell))
            .and_then(|c| c.props.cell_margins.as_ref());
        let eff = engine::CellMargins::resolve_edges(own, &table.props.cell_margins);
        let px = |twips| twips_to_layout_px(twips, scale);
        let [start, end] = self
            .rows
            .get(row)
            .and_then(|r| r.sides.get(cell))
            .copied()
            .unwrap_or_default();
        CellPadding {
            top: self.above(row) + px(eff.top_twips),
            bottom: px(eff.bottom_twips),
            start: layout::cell_inset(px(eff.left_twips), start),
            end: layout::cell_inset(px(eff.right_twips), end),
        }
    }
}
