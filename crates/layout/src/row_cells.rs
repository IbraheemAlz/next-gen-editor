//! Issue #1071 — the cells of a laid-out table row, shared between everybody
//! who holds the row.
//!
//! A key typed in a table of thousands of rows changes one of them. The
//! others stand in the last layout, on a page and in the layout being made:
//! they are shared like the glyphs of a line ([`crate::LineRuns`]), and copied
//! by the one who changes them (a row cut at a page end, a field's value).

use crate::boxes::TableCellBox;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A `Vec<TableCellBox>` that is cheap to clone. Writing through it copies
/// the cells first when someone else holds them too: a pass over a whole
/// table looks before it writes.
#[derive(Debug, Clone, Default)]
pub struct RowCells(Arc<Vec<TableCellBox>>);

impl RowCells {
    /// Whether the two are the very same cells, not merely equal ones.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The same cells, or cells that are equal box by box.
impl PartialEq for RowCells {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}

impl Deref for RowCells {
    type Target = Vec<TableCellBox>;
    fn deref(&self) -> &Vec<TableCellBox> {
        &self.0
    }
}

impl DerefMut for RowCells {
    fn deref_mut(&mut self) -> &mut Vec<TableCellBox> {
        Arc::make_mut(&mut self.0)
    }
}

impl From<Vec<TableCellBox>> for RowCells {
    fn from(cells: Vec<TableCellBox>) -> Self {
        Self(Arc::new(cells))
    }
}

impl FromIterator<TableCellBox> for RowCells {
    fn from_iter<I: IntoIterator<Item = TableCellBox>>(cells: I) -> Self {
        cells.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a> IntoIterator for &'a RowCells {
    type Item = &'a TableCellBox;
    type IntoIter = std::slice::Iter<'a, TableCellBox>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut RowCells {
    type Item = &'a mut TableCellBox;
    type IntoIter = std::slice::IterMut<'a, TableCellBox>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
