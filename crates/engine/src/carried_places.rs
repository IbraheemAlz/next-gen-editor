//! Issue #1249 — where places of a document stand after an edit that moves
//! its blocks or cells.
//!
//! Every such edit says where the ends of a comment go (`block_remap`,
//! `table_sort`). A place rides along as a comment without length that is on
//! board for this one edit, so there is no second book about where things
//! went.

use crate::{CommentRange, DocumentTree, LogicalPos};

/// The id of the `n`-th place on board.
fn id_of(n: usize) -> u32 {
    u32::MAX - n as u32
}

fn same(a: &[CommentRange], b: &[CommentRange]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.id == b.id && a.start == b.start && a.end == b.end)
}

impl DocumentTree {
    /// This tree with `places` on board, for an edit of it and
    /// [`Self::land_places`].
    pub fn with_places_aboard(&self, places: &[LogicalPos]) -> Self {
        let mut out = self.clone();
        /* A file can name any id it likes. */
        if places.is_empty()
            || self
                .comment_ranges
                .iter()
                .any(|r| r.id > id_of(places.len()))
        {
            return out;
        }
        let aboard = places.iter().enumerate().map(|(n, at)| CommentRange {
            id: id_of(n),
            start: at.clone(),
            end: at.clone(),
        });
        out.comment_ranges.extend(aboard);
        out
    }

    /// Where the `count` places of [`Self::with_places_aboard`] stand in this
    /// tree, which is without them afterwards. `None` when they did not come
    /// along. `before` is the tree they were put on.
    pub fn land_places(&mut self, count: usize, before: &Self) -> Option<Vec<LogicalPos>> {
        let own = self.comment_ranges.len().checked_sub(count)?;
        let aboard = &self.comment_ranges[own..];
        if count == 0 || !aboard.iter().enumerate().all(|(n, r)| r.id == id_of(n)) {
            return None;
        }
        let places = aboard.iter().map(|r| r.start.clone()).collect();
        if same(&self.comment_ranges[..own], &before.comment_ranges) {
            /* The same part, not one like it: what did not change is told by
            that (issue #922). */
            self.comment_ranges = before.comment_ranges.clone();
        } else {
            self.comment_ranges.truncate(own);
        }
        Some(places)
    }
}
