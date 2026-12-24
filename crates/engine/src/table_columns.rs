//! What the cells of a table say about the widths of its grid columns.
//!
//! [`Table::asked_widths`] is the ONE reading of `<w:tcW>` / `<w:wBefore>` /
//! `<w:wAfter>` per column, for both layouts: an autofit table weighs it
//! against its content (engine-wasm `table_widths`), a fixed one is laid out
//! from it when its grid is of no use ([`Table::fixed_columns`]).
//!
//! Issue #924 — in a file Word wrote the grid of a fixed table and its
//! cells' widths say the same, and the grid is taken as it is. A generator's
//! grid may have too few columns or none, or say something else than the
//! cells: then Word lays the rows out by the cells (probe `nge-5-breaks` B6,
//! a grid of one 250 pt column over two cells of 125 pt).

use std::borrow::Cow;

use crate::table_props::{MIN_SHARED_COLUMN_TWIPS, even_columns, grid_sum};
use crate::{CellWidth, MAX_POINT_FIELD_TWIPS, Table, TableLayout};

/// What the cells of one grid column ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AskedWidth {
    /// No width is stated at all.
    Nothing,
    /// `w:type="auto"`: as wide as the content.
    Content,
    Width(f32),
}

/// How far a cell's width may be from its grid columns and still say the
/// same: 1 pt. Word rounds the one to whole twips, the other to 1/50 %.
const SAME_WIDTH_TWIPS: i32 = 20;

impl Table {
    /// `(stated width, first grid column, span)` of every cell and of the
    /// columns every row skips (issue #986).
    fn stated_widths(&self) -> impl Iterator<Item = (Option<CellWidth>, usize, usize)> + '_ {
        self.rows
            .iter()
            .flat_map(|row| {
                let gaps = [
                    (row.props.width_before, 0, row.props.grid_before),
                    (row.props.width_after, row.cells_end(), row.props.grid_after),
                ];
                row.grid_extents()
                    .map(|(i, start, span)| (row.cells[i].props.width, start, span))
                    .chain(gaps.map(|(width, start, n)| (width, start, usize::from(n))))
            })
            .filter(|&(.., span)| span > 0)
    }

    /// What each of the `n` grid columns' cells ask for, the widest of them,
    /// in the unit `unit` turns twips into; a percentage is of `whole`. A
    /// cell over several columns speaks for the ones none of whose own cells
    /// do, in proportion to `hint`.
    pub fn asked_widths(
        &self,
        n: usize,
        whole: f32,
        unit: impl Fn(i32) -> f32,
        hint: impl Fn(usize) -> f32,
    ) -> Vec<AskedWidth> {
        let mut asked = vec![AskedWidth::Nothing; n];
        let mut spanning: Vec<(usize, usize, f32)> = Vec::new();
        for (width, start, span) in self.stated_widths() {
            let width = match width {
                Some(CellWidth::Dxa(w)) if w > 0 => unit(w),
                Some(CellWidth::Pct(p)) if p > 0 => whole * f32::from(p) / 5000.0,
                Some(CellWidth::Auto) => {
                    for a in asked.iter_mut().skip(start).take(span) {
                        if *a == AskedWidth::Nothing {
                            *a = AskedWidth::Content;
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            if span == 1 {
                if let Some(a) = asked.get_mut(start) {
                    *a = AskedWidth::Width(match *a {
                        AskedWidth::Width(w) => w.max(width),
                        _ => width,
                    });
                }
            } else {
                spanning.push((start, span, width));
            }
        }
        for (start, span, width) in spanning {
            let cols = start.min(n)..(start + span).min(n);
            let known: f32 = asked[cols.clone()]
                .iter()
                .map(|a| {
                    if let AskedWidth::Width(w) = a {
                        *w
                    } else {
                        0.0
                    }
                })
                .sum();
            let open: Vec<usize> = cols
                .filter(|&i| !matches!(asked[i], AskedWidth::Width(_)))
                .collect();
            let rest = width - known;
            if open.is_empty() || rest <= 0.0 {
                continue;
            }
            let hints: f32 = open.iter().map(|&i| hint(i)).sum();
            for &i in &open {
                let share = if hints > 0.0 {
                    hint(i) / hints
                } else {
                    1.0 / open.len() as f32
                };
                if share > 0.0 {
                    asked[i] = AskedWidth::Width(rest * share);
                }
            }
        }
        asked
    }

    /// The grid columns the rows take, or the grid has: the more of them.
    pub fn laid_out_columns(&self) -> usize {
        let rows = self.rows.iter().map(crate::TableRow::grid_columns);
        self.grid.len().max(rows.max().unwrap_or(0))
    }

    /// The column widths, in twips, a fixed-layout table is laid out with in
    /// `room` twips: its grid, or what its cells state when the grid does not
    /// fit them. Columns nobody gave a width share what is left of the table.
    pub fn fixed_columns(&self, room: i32) -> Cow<'_, [i32]> {
        let whole = self.preferred_twips(room).unwrap_or(room);
        let Some((mut columns, open)) = self.corrected_columns(whole) else {
            return Cow::Borrowed(&self.grid);
        };
        if !open.is_empty() {
            let left = whole.saturating_sub(grid_sum(&columns, 0, columns.len()));
            let shares = even_columns(left.max(0), open.len());
            for (&c, share) in open.iter().zip(shares) {
                columns[c] = share.max(MIN_SHARED_COLUMN_TWIPS);
            }
        }
        Cow::Owned(columns)
    }

    /// Whether anything says how wide a column is: the grid or a cell.
    pub fn states_columns(&self) -> bool {
        let states = |w: Option<CellWidth>| {
            matches!(w, Some(CellWidth::Dxa(w)) if w > 0)
                || matches!(w, Some(CellWidth::Pct(p)) if p > 0)
        };
        self.grid.iter().any(|&w| w > 0) || self.stated_widths().any(|(w, ..)| states(w))
    }

    /// An edited table gets the grid it is shown with, so that a command that
    /// counts its columns finds them all and the saved file says it too.
    pub(crate) fn adopt_fixed_columns(&mut self) {
        if self.props.layout == TableLayout::Fixed
            && let Some((columns, open)) = self.corrected_columns(0)
            && open.is_empty()
        {
            self.grid = columns;
        }
    }

    /// The columns as the cells state them, and the ones a cell stands in
    /// that nobody gave a width (`0`). `None`: the grid is right.
    fn corrected_columns(&self, whole: i32) -> Option<(Vec<i32>, Vec<usize>)> {
        let n = self.laid_out_columns();
        let of_grid = |start: usize, span: usize| grid_sum(&self.grid, start, span);
        let wrong = n > self.grid.len()
            || (n > 0 && self.grid.iter().all(|&w| w <= 0))
            || self.stated_widths().any(|(width, start, span)| {
                let grid = of_grid(start, span);
                match width {
                    Some(CellWidth::Dxa(w)) if w > 0 => (w - grid).abs() > SAME_WIDTH_TWIPS,
                    Some(CellWidth::Pct(p)) if p > 0 => grid == 0,
                    _ => false,
                }
            });
        if !wrong {
            return None;
        }
        let hint = |i: usize| self.grid.get(i).copied().unwrap_or(0).max(0);
        let columns: Vec<i32> = self
            .asked_widths(n, whole.max(0) as f32, |w| w as f32, |i| hint(i) as f32)
            .into_iter()
            .enumerate()
            .map(|(i, asked)| match asked {
                AskedWidth::Width(w) => (w.round() as i32).clamp(0, MAX_POINT_FIELD_TWIPS),
                _ => hint(i),
            })
            .collect();
        let mut open: Vec<usize> = self
            .stated_widths()
            .filter(|&(_, start, span)| grid_sum(&columns, start, span) == 0)
            .map(|(_, start, _)| start)
            .collect();
        open.sort_unstable();
        open.dedup();
        Some((columns, open))
    }
}
