//! Issue #1064 — Word's "Delete Rows" and "Delete Columns": every row or
//! column the selection touches goes, as one change
//! ([`DocumentTree::delete_table_lines`]).

use std::collections::HashSet;

use crate::block_remap::CellMove;
use crate::bookmarks::CellBookmarkEnd;
use crate::range_delete::child;
use crate::{
    BlockPath, DocumentTree, LogicalPos, PathStep, ReviewStamp, Table, VMergeRole,
    is_content_free_placeholder, row_extents,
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

/// The cells of `t` that go, for the bookmarks in them
/// ([`DocumentTree::lift_cell_bookmarks`]): `goes` is asked with a cell's row,
/// first grid column and width; the number is how many cells that stay stand
/// in front of it.
pub(crate) fn cells_that_go(
    t: &Table,
    goes: impl Fn(usize, usize, usize) -> bool,
) -> Vec<Vec<Option<u32>>> {
    let mut stay = 0;
    let mut out = Vec::with_capacity(t.rows.len());
    for (r, row) in t.rows.iter().enumerate() {
        let cells = row_extents(row).map(|(_, start, span)| {
            let goes = goes(r, start, span);
            stay += u32::from(!goes);
            goes.then_some(stay)
        });
        out.push(cells.collect());
    }
    out
}

/// [`cells_that_go`] with the rows `from ..= to`: but for a merged cell that
/// runs on below them, which hands its text down.
pub(crate) fn cells_of_rows(t: &Table, (from, to): (usize, usize)) -> Vec<Vec<Option<u32>>> {
    let mut gone = cells_that_go(t, |r, _, _| (from..=to).contains(&r));
    let owners = t.merge_owners();
    /* The first cells of the merges that go on in the row below. */
    let below = owners.get(to + 1).into_iter().flatten();
    let run_on: HashSet<(u32, usize)> = below.copied().collect();
    for (cells, owners) in gone.iter_mut().zip(&owners).take(to + 1).skip(from) {
        for (cell, owner) in cells.iter_mut().zip(owners) {
            if run_on.contains(owner) {
                *cell = None;
            }
        }
    }
    gone
}

impl DocumentTree {
    /// What `delete` makes of this tree when it takes the cells `gone`
    /// ([`cells_that_go`]) out of the table at `table`: a bookmark that begins
    /// or ends in one of them and marks something besides stays, as in Word.
    pub(crate) fn around_cells_left(
        &self,
        table: &BlockPath,
        gone: &[Vec<Option<u32>>],
        delete: impl FnOnce(&Self) -> Self,
    ) -> Self {
        match self.lift_cell_bookmarks(table, gone) {
            Some((free, ends)) => delete(&free).with_cell_bookmarks(table, ends),
            None => delete(self),
        }
    }

    /// The bookmarks whose `ends` were in cells that are gone from the table at
    /// `table`, around what is left: one begins in the next cell, or behind the
    /// table, and ends in the one before, or in front of the table.
    pub(crate) fn with_cell_bookmarks(self, table: &BlockPath, ends: Vec<CellBookmarkEnd>) -> Self {
        /* `None` for a cell another one is merged over: no place in it. */
        let mut cells: Vec<Option<BlockPath>> = Vec::new();
        let rows = self.table_at_path(table).into_iter().flat_map(|t| &t.rows);
        for (row, r) in (0..).zip(rows) {
            for (col, cell) in (0..).zip(&r.cells) {
                let shown = cell.props.v_merge != VMergeRole::Continue;
                cells.push(shown.then(|| table.clone().push(PathStep::Cell { row, col })));
            }
        }
        self.set_down_cell_bookmarks(ends, |doc, end| {
            let (before, behind) = cells.split_at((end.place as usize).min(cells.len()));
            let next = || {
                let first = |cell| Some(doc.cell_paragraph_bounds(cell)?.0);
                let first = behind.iter().flatten().find_map(first)?;
                Some(LogicalPos::new(first, 0))
            };
            let last = || {
                let last = |cell| Some(doc.cell_paragraph_bounds(cell)?.1);
                let last = before.iter().rev().flatten().find_map(last)?;
                Some(doc.end_position_of(&last))
            };
            let (in_front, behind) = match table.steps.split_last()? {
                (PathStep::Block(i), c) => (i.checked_sub(1).map(|i| child(c, i)), child(c, i + 1)),
                _ => return None,
            };
            if end.is_start {
                return next()
                    .or_else(|| doc.first_position_in(&behind))
                    .or_else(last);
            }
            let in_front = || doc.last_position_in(in_front.as_ref()?);
            last().or_else(in_front).or_else(next)
        })
    }

    /// Delete `lines` of the table at `table`, and say where the caret goes
    /// (issue #1104, Word for the web and Google Docs, 2026-12-24): to the
    /// first cell of the column that took the place of deleted ones, else of
    /// the last one; into the row that took the place of deleted ones, at
    /// column `col`, where the selection began (Word: its first cell, Google
    /// Docs: the row above); with no row below, to the end of the row above
    /// (Google Docs: Word puts an empty paragraph under the table); behind a
    /// table that went whole (both). With `review` the rows are recorded as
    /// deleted — columns cannot be yet (#488), so they are the caller's to
    /// refuse. `None`, nothing changed, when the table or the first of the
    /// lines does not exist.
    pub fn delete_table_lines(
        &self,
        table: &BlockPath,
        lines: TableLines,
        col: u32,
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
        let below = |t: &Table| (from as usize) < t.rows.len();
        let caret = match lines {
            TableLines::Columns(..) => doc.caret_in_grid(table, (0, from)),
            TableLines::Rows(..) if doc.table_at_path(table).is_some_and(below) => {
                doc.caret_in_grid(table, (from, col))
            }
            TableLines::Rows(..) => doc
                .paragraphs_in_grid(table, (u32::MAX, u32::MAX))
                .and_then(|(_, last)| {
                    let end = doc.paragraph_at_path(&last)?.text.len() as u32;
                    Some(LogicalPos::new(last, end))
                })
                .unwrap_or_else(|| doc.caret_in_grid(table, (from, col))),
        };
        Some((doc, caret))
    }

    /// The first and the last paragraph of the cell at grid `(row, col)` of
    /// the table at `table`, each held inside it.
    fn paragraphs_in_grid(
        &self,
        table: &BlockPath,
        (row, col): (u32, u32),
    ) -> Option<(BlockPath, BlockPath)> {
        let t = self.table_at_path(table)?;
        let row = row.min((t.rows.len() as u32).checked_sub(1)?);
        let col = col.min((t.grid_width() as u32).checked_sub(1)?);
        let (row, cell) = t.owner_at_grid(row, col)?;
        let cell = table.clone().push(PathStep::Cell {
            row,
            col: cell as u32,
        });
        self.cell_paragraph_bounds(&cell)
    }

    /// The start of the cell at grid `(row, col)` of the table at `table`,
    /// each held inside it: where a command that changes the table's rows or
    /// columns puts the caret.
    pub fn caret_in_grid(&self, table: &BlockPath, at: (u32, u32)) -> LogicalPos {
        self.paragraphs_in_grid(table, at)
            .map(|(first, _)| LogicalPos::new(first, 0))
            .or_else(|| self.first_position_in(table))
            .unwrap_or_else(|| LogicalPos::new(table.clone(), 0))
    }
}
