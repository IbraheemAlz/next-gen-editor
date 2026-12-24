//! Issue #986 — the grid columns a row SKIPS: `<w:gridBefore>` in front of
//! its first cell and `<w:gridAfter>` behind its last one (ECMA-376 §17.4.15
//! / §17.4.14). Word writes them when the edge of single rows was dragged:
//! such a row begins further in or ends earlier than its table.
//!
//! [`TableRow::grid_extents`] is THE walk that turns a row's cells into grid
//! columns, the skipped ones in front counted. The layout, the table
//! commands, the selection, the clipboard and the exports read it; a sum of
//! `gridSpan`s of one's own is wrong by the skipped columns.
//!
//! What the structure commands do to the skipped columns is here too: a
//! column inserted between them is skipped as well, a deleted one is one
//! less, a merge that reaches over them takes them into the merged cell, and
//! a new row begins and ends where the row it was made from does.
//! `<w:wBefore>` / `<w:wAfter>` — how wide the skipped part is — follow the
//! grid like a cell's `<w:tcW>` does.

use crate::table_props::{grid_sum, states_grid_width};
use crate::{CellWidth, RowProperties, TableRow, cell_span};

/// One of the two runs of grid columns a row skips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gap {
    Before,
    After,
}

impl RowProperties {
    /// The columns skipped at `gap` and how wide they are said to be.
    fn gap_mut(&mut self, gap: Gap) -> (&mut u8, &mut Option<CellWidth>) {
        match gap {
            Gap::Before => (&mut self.grid_before, &mut self.width_before),
            Gap::After => (&mut self.grid_after, &mut self.width_after),
        }
    }

    /// The properties of a new row beside this one: it skips the same
    /// columns, stands where this one does and looks like it (issue #1062).
    pub(crate) fn of_new_row(&self) -> RowProperties {
        let mut props = RowProperties {
            grid_before: self.grid_before,
            grid_after: self.grid_after,
            width_before: self.width_before,
            width_after: self.width_after,
            exceptions: self.exceptions.clone(),
            ..RowProperties::default()
        };
        props.align_like(self);
        props
    }
}

impl TableRow {
    /// `(cell index, first grid column, span)` of each cell, in order.
    pub fn grid_extents(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        let mut start = usize::from(self.props.grid_before);
        self.cells.iter().enumerate().map(move |(i, cell)| {
            let first = start;
            let span = cell_span(cell);
            start += span;
            (i, first, span)
        })
    }

    /// The grid column behind the row's last cell.
    pub fn cells_end(&self) -> usize {
        usize::from(self.props.grid_before) + self.cells.iter().map(cell_span).sum::<usize>()
    }

    /// How many grid columns the row takes, the skipped ones counted.
    pub fn grid_columns(&self) -> usize {
        self.cells_end() + usize::from(self.props.grid_after)
    }

    /// The gap grid column `col` lies in, if the row skips that column.
    pub(crate) fn gap_at(&self, col: usize) -> Option<Gap> {
        if col < usize::from(self.props.grid_before) {
            Some(Gap::Before)
        } else if (self.cells_end()..self.grid_columns()).contains(&col) {
            Some(Gap::After)
        } else {
            None
        }
    }

    /// A column more is skipped at `gap`.
    pub(crate) fn widen_gap(&mut self, gap: Gap) {
        let (columns, _) = self.props.gap_mut(gap);
        *columns = columns.saturating_add(1);
    }

    /// A column less is skipped at `gap`; `grid` is the grid without it.
    pub(crate) fn narrow_gap(&mut self, gap: Gap, grid: &[i32]) {
        let (columns, width) = self.props.gap_mut(gap);
        *columns = columns.saturating_sub(1);
        if *columns == 0 {
            *width = None;
        }
        self.restate_gap_widths(grid);
    }

    /// The cell at index `cell` — the first or the last of the row — takes
    /// the skipped columns that lie in `first ..= last`.
    pub(crate) fn absorb_gaps(&mut self, cell: usize, first: usize, last: usize) {
        let end = self.cells_end();
        let mut taken = 0usize;
        if cell == 0 && first < usize::from(self.props.grid_before) {
            taken += usize::from(self.props.grid_before) - first;
            self.props.grid_before = first as u8;
            self.props.width_before = None;
        }
        if cell + 1 == self.cells.len() && last >= end {
            let after = usize::from(self.props.grid_after);
            let more = (last + 1 - end).min(after);
            if more > 0 {
                taken += more;
                self.props.grid_after = (after - more) as u8;
                self.props.width_after = None;
            }
        }
        if taken > 0
            && let Some(cell) = self.cells.get_mut(cell)
        {
            let span = cell_span(cell) + taken;
            cell.props.grid_span = u8::try_from(span).unwrap_or(u8::MAX);
        }
    }

    /// Bring `<w:wBefore>` / `<w:wAfter>` in step with the grid. A share or
    /// an "auto" is the author's own and stays, as on a cell.
    pub(crate) fn restate_gap_widths(&mut self, grid: &[i32]) {
        let end = self.cells_end();
        for (gap, start) in [(Gap::Before, 0), (Gap::After, end)] {
            let (columns, width) = self.props.gap_mut(gap);
            let columns = usize::from(*columns);
            if columns > 0 && states_grid_width(*width, grid, start, columns) {
                *width = Some(CellWidth::Dxa(grid_sum(grid, start, columns)));
            }
        }
    }
}
