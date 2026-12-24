//! Issue #1379 — the blocks of a header or footer, laid out when they are read.
//!
//! A header with the number of the page in it is another one on every page, so
//! a letter typed into it changes them all, and only the two or three on the
//! screen are looked at before the next letter. A page may therefore hold how
//! its header is laid out; that is done when somebody reads the blocks: to
//! paint them, to find what was clicked, to compare them.

use crate::boxes::LayoutBlock;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

type Lay = dyn Fn() -> Vec<LayoutBlock> + Send + Sync;

/// The blocks of a [`crate::HeaderFooterBox`], to be read like the `Vec` they
/// are.
#[derive(Clone)]
pub struct BandBlocks {
    laid: OnceLock<Vec<LayoutBlock>>,
    /// What lays them out. `None`: they were given, or changed since.
    lay: Option<Arc<Lay>>,
}

impl BandBlocks {
    /// Those that `lay` makes, once they are read.
    pub fn later(lay: impl Fn() -> Vec<LayoutBlock> + Send + Sync + 'static) -> Self {
        Self {
            laid: OnceLock::new(),
            lay: Some(Arc::new(lay)),
        }
    }

    pub fn into_vec(self) -> Vec<LayoutBlock> {
        let _ = &*self;
        self.laid.into_inner().unwrap_or_default()
    }
}

impl From<Vec<LayoutBlock>> for BandBlocks {
    fn from(blocks: Vec<LayoutBlock>) -> Self {
        Self {
            laid: OnceLock::from(blocks),
            lay: None,
        }
    }
}

impl Deref for BandBlocks {
    type Target = Vec<LayoutBlock>;

    fn deref(&self) -> &Vec<LayoutBlock> {
        self.laid
            .get_or_init(|| self.lay.as_ref().map_or_else(Vec::new, |lay| lay()))
    }
}

impl DerefMut for BandBlocks {
    fn deref_mut(&mut self) -> &mut Vec<LayoutBlock> {
        let _ = &**self;
        self.lay = None;
        self.laid.get_mut().expect("laid out in the line above")
    }
}

impl<'a> IntoIterator for &'a BandBlocks {
    type Item = &'a LayoutBlock;
    type IntoIter = std::slice::Iter<'a, LayoutBlock>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for BandBlocks {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl fmt::Debug for BandBlocks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

#[cfg(test)]
#[path = "band_blocks_tests.rs"]
mod tests;
