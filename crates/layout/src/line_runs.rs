//! Issue #922 — the runs of a line, shared between everybody who holds the
//! line.
//!
//! A laid-out paragraph is kept in the paragraph cache and stands on a page,
//! and a layout that reuses it copies it once more. Nearly all of it is
//! glyphs, and nobody changes them behind the composer: they are shared, and
//! copied by the rare one that does (a fixture, a field's own glyphs).

use crate::boxes::VisualRun;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A `Vec<VisualRun>` that is cheap to clone. Writing through it (`push`,
/// `iter_mut`, …) copies the runs first when someone else holds them too.
#[derive(Debug, Clone, Default)]
pub struct LineRuns(Arc<Vec<VisualRun>>);

impl LineRuns {
    /// Whether the two are the very same runs, not merely equal ones.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The same runs, or runs that are equal glyph by glyph.
impl PartialEq for LineRuns {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}

impl Deref for LineRuns {
    type Target = Vec<VisualRun>;
    fn deref(&self) -> &Vec<VisualRun> {
        &self.0
    }
}

impl DerefMut for LineRuns {
    fn deref_mut(&mut self) -> &mut Vec<VisualRun> {
        Arc::make_mut(&mut self.0)
    }
}

impl From<Vec<VisualRun>> for LineRuns {
    fn from(runs: Vec<VisualRun>) -> Self {
        Self(Arc::new(runs))
    }
}

impl<'a> IntoIterator for &'a LineRuns {
    type Item = &'a VisualRun;
    type IntoIter = std::slice::Iter<'a, VisualRun>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut LineRuns {
    type Item = &'a mut VisualRun;
    type IntoIter = std::slice::IterMut<'a, VisualRun>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
