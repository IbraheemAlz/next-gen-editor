//! Issue #1175 — a line of a table is dragged with the mouse.
//!
//! A drag starts from what is on the page, so the widths come in measured:
//! the grid of a file may say something else. Measured in Word for the web: a
//! line between two columns gives one what it takes from the other and nothing
//! else moves; the last line makes the last column and the table wider; the
//! line under a row makes that row higher.

use crate::table_props::{MIN_SHARED_COLUMN_TWIPS, grid_sum, restate_gaps, set};
use crate::{
    BlockPath, CellWidth, DocumentTree, MAX_POINT_FIELD_TWIPS, RowHeight, Table, row_extents,
};

impl Table {
    /// How far the line behind column `col` can go of the `by` twips it is
    /// dragged: neither of the two columns beside it gets narrower than a
    /// letter needs (one that is already does not get narrower still).
    /// `widths`: what the columns are laid out with.
    pub fn column_line_reach(widths: &[i32], col: usize, by: i32) -> i32 {
        let spare = |w: i32| (w - w.min(MIN_SHARED_COLUMN_TWIPS)).max(0);
        let Some(&here) = widths.get(col) else {
            return 0;
        };
        let most = match widths.get(col + 1) {
            Some(&next) => spare(next),
            None => (MAX_POINT_FIELD_TWIPS - here).max(0),
        };
        by.clamp(-spare(here), most)
    }
}

impl DocumentTree {
    /// The line behind grid column `col` moves by `by` twips in reading
    /// direction; `measured` are the laid-out widths of all columns. From then
    /// on every cell states its width, or the columns nobody touched would
    /// move too. What the table says about its own width stays, unless its end
    /// moved: then it is as wide as its columns.
    pub fn try_move_column_line(
        &self,
        table_path: &BlockPath,
        col: u32,
        by: i32,
        measured: &[i32],
    ) -> Option<Self> {
        let room = self.table_room(table_path);
        self.try_mutate_table(table_path.clone(), |t| {
            let (col, n) = (col as usize, t.grid_width());
            if col >= n {
                return false;
            }
            let was = t.grid.clone();
            t.adopt_measured(measured, room, &mut false);
            let by = Table::column_line_reach(&t.grid, col, by);
            t.grid[col] += by;
            match t.grid.get_mut(col + 1) {
                Some(next) => *next -= by,
                None => {
                    if let Some(CellWidth::Dxa(_) | CellWidth::Pct(_)) = t.props.width {
                        t.props.width = Some(CellWidth::Dxa(grid_sum(&t.grid, 0, n)));
                    }
                }
            }
            let mut changed = t.grid != was;
            let grid = &t.grid;
            for row in &mut t.rows {
                changed |= restate_gaps(grid, row);
                let extents: Vec<(usize, usize, usize)> = row_extents(row).collect();
                for (i, start, span) in extents {
                    let width = Some(CellWidth::Dxa(grid_sum(grid, start, span)));
                    set(&mut row.cells[i].props.width, width, &mut changed);
                }
            }
            changed
        })
    }

    /// The line under row `row` moved: the row is `twips` high now, or as high
    /// as its text. One that is held to an exact height stays held to one.
    pub fn try_set_row_height(&self, table_path: &BlockPath, row: u32, twips: i32) -> Option<Self> {
        let row = row as usize;
        let held = self
            .table_format(self.table_at_path(table_path)?)
            .row(row)
            .height;
        let twips = twips.clamp(1, MAX_POINT_FIELD_TWIPS);
        let height = match held {
            Some(RowHeight::Exact { .. }) => RowHeight::Exact { twips },
            _ => RowHeight::AtLeast { twips },
        };
        self.try_mutate_table(table_path.clone(), |t| {
            let mut changed = false;
            if let Some(row) = t.rows.get_mut(row) {
                set(&mut row.props.height, Some(height), &mut changed);
            }
            changed
        })
    }
}
