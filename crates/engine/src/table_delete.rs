//! Issue #1064 — Word's "Delete Rows" and "Delete Columns": every row or
//! column the selection touches goes, as one change
//! ([`DocumentTree::delete_table_lines`]).

use crate::block_remap::CellMove;
use crate::{
    BlockPath, DocumentTree, LogicalPos, PathStep, ReviewStamp, Table, is_content_free_placeholder,
    row_extents,
};

/// A run of a table's rows, or of its grid columns; both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableLines {
    Rows(u32, u32),
    Columns(u32, u32),
}

/// Where the anchors in and below a row go when it is deleted (issue #253):
/// those in it to the start of the neighbouring row's first cell (the row
/// below, else the one above), rows below shift up. Issue #634 — a merged
/// cell handed down keeps its anchors: the merged content leads the
/// continuation's cell, the continuation's own content follows it.
pub(crate) struct RowGone {
    row: u32,
    /// How many rows the table had with it.
    rows: u32,
    /// (cell in `row`, its continuation in `row + 1`, blocks in front of the
    /// continuation's own, continuation content kept).
    handed: Vec<(u32, u32, u32, bool)>,
}

impl RowGone {
    /// Asked of the table that still has the row.
    pub(crate) fn of(t: &Table, row: u32) -> Self {
        let r = row as usize;
        Self {
            row,
            rows: t.rows.len() as u32,
            handed: t
                .merges_starting_in_row(r)
                .into_iter()
                .map(|(i, j)| {
                    let merged = t.rows[r].cells[i].blocks.len() as u32;
                    let kept = !is_content_free_placeholder(&t.rows[r + 1].cells[j]);
                    (i as u32, j as u32, merged, kept)
                })
                .collect(),
        }
    }

    pub(crate) fn moves(&self, r: u32, col: u32) -> CellMove {
        let row = self.row;
        let handed = &self.handed;
        if r < row {
            CellMove::Keep
        } else if r == row + 1
            && let Some(&(_, j, merged, kept)) = handed.iter().find(|h| h.1 == col)
        {
            if kept {
                CellMove::Absorbed {
                    row,
                    col: j,
                    block_offset: merged,
                }
            } else {
                CellMove::Collapse {
                    row,
                    col: j,
                    at_end: true,
                }
            }
        } else if r > row {
            CellMove::To { row: r - 1, col }
        } else if let Some(&(_, j, ..)) = handed.iter().find(|h| h.0 == col) {
            CellMove::To { row, col: j }
        } else if row + 1 < self.rows {
            CellMove::Collapse {
                row,
                col: 0,
                at_end: false,
            }
        } else {
            /* The last row went: the row above (`row - 1`); with no row left
            at all the collapse falls back past the table. */
            CellMove::Collapse {
                row: row.saturating_sub(1),
                col: 0,
                at_end: row == 0,
            }
        }
    }
}

impl DocumentTree {
    /// Delete `lines` of the table at `table`, and say where the caret goes:
    /// into the row or column that took their place (else the one before),
    /// beside where the selection began (`beside`: its first column for rows,
    /// its first row for columns); behind a table that went whole. With
    /// `review` the rows are recorded as deleted — columns cannot be yet
    /// (#488), so they are the caller's to refuse. `None`, nothing changed,
    /// when the table or the first of the lines does not exist.
    pub fn delete_table_lines(
        &self,
        table: &BlockPath,
        lines: TableLines,
        beside: u32,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let t = self.table_at_path(table)?;
        let (from, to, count) = match lines {
            TableLines::Rows(a, b) => (a.min(b), a.max(b), t.rows.len()),
            TableLines::Columns(a, b) => (a.min(b), a.max(b), t.grid_width()),
        };
        if from as usize >= count {
            return None;
        }
        let whole = match lines {
            TableLines::Rows(..) => from == 0 && to as usize + 1 >= count,
            TableLines::Columns(..) => !t
                .rows
                .iter()
                .flat_map(row_extents)
                .any(|(_, start, span)| start < from as usize || start + span > to as usize + 1),
        };
        if whole {
            return match review {
                Some(r) => self
                    .tracked_delete_whole_table(table, r.author, r.date)
                    .map(|gone| (gone.doc, gone.start)),
                None => self.delete_whole_table(table),
            };
        }
        let doc = match (lines, review) {
            (TableLines::Rows(..), Some(r)) => {
                self.tracked_delete_rows(table.clone(), (from, to), r.author, r.date)
            }
            (TableLines::Rows(..), None) => self.delete_rows(table.clone(), (from, to)),
            (TableLines::Columns(..), _) => self.delete_columns(table.clone(), (from, to)),
        };
        let caret = doc.caret_in_grid(
            table,
            match lines {
                TableLines::Rows(..) => (from, beside),
                TableLines::Columns(..) => (beside, from),
            },
        );
        Some((doc, caret))
    }

    /// The start of the cell at grid `(row, col)` of the table at `table`,
    /// each held inside it: where a command that changes the table's rows or
    /// columns puts the caret.
    pub fn caret_in_grid(&self, table: &BlockPath, (row, col): (u32, u32)) -> LogicalPos {
        self.table_at_path(table)
            .and_then(|t| {
                let row = row.min((t.rows.len() as u32).checked_sub(1)?);
                let col = col.min((t.grid_width() as u32).checked_sub(1)?);
                let (row, cell) = t.owner_at_grid(row, col)?;
                let cell = table.clone().push(PathStep::Cell {
                    row,
                    col: cell as u32,
                });
                let (first, _) = self.cell_paragraph_bounds(&cell)?;
                Some(LogicalPos::new(first, 0))
            })
            .or_else(|| self.first_position_in(table))
            .unwrap_or_else(|| LogicalPos::new(table.clone(), 0))
    }
}
