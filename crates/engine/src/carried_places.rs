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
    /// Whether no comment of the document has the id of one of `count` places:
    /// a file can name any it likes.
    fn has_room_for(&self, count: usize) -> bool {
        count > 0 && self.comment_ranges.iter().all(|r| r.id <= id_of(count))
    }

    /// This tree with `places` on board, for an edit of it and
    /// [`Self::land_places`].
    pub fn with_places_aboard(&self, places: &[LogicalPos]) -> Self {
        let mut out = self.clone();
        if !self.has_room_for(places.len()) {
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
        let theirs = |(n, r): (usize, &CommentRange)| r.id == id_of(n);
        if !before.has_room_for(count) || !aboard.iter().enumerate().all(theirs) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockPath, PathStep};

    fn cell(row: u32, col: u32, offset: u32) -> LogicalPos {
        let path = BlockPath::top(0).push(PathStep::Cell { row, col });
        LogicalPos::new(path.push(PathStep::Block(0)), offset)
    }

    /// `a1 b1 / a2 b2`, with a comment on `b2`.
    fn commented_table(id: u32) -> DocumentTree {
        let mut d = DocumentTree::from_text("").insert_table(BlockPath::top(0), 2, 2);
        for (row, col, text) in [(0, 0, "a1"), (0, 1, "b1"), (1, 0, "a2"), (1, 1, "b2")] {
            d = d.insert_text(cell(row, col, 0), text);
        }
        d.comment_ranges.push(CommentRange {
            id,
            start: cell(1, 1, 0),
            end: cell(1, 1, 2),
        });
        d
    }

    #[test]
    fn places_go_with_their_letters_and_the_comments_are_as_without_them() {
        let d = commented_table(7);
        let join = |d: &DocumentTree| d.merge_cells(BlockPath::top(0), 0, 1, 1, 1);
        let mut joined = join(&d.with_places_aboard(&[cell(1, 1, 1), cell(1, 0, 2)]));
        let landed = joined.land_places(2, &d).expect("they came along");
        let text = |at: &LogicalPos| joined.paragraph_at_path(&at.path).map(|p| p.text.as_str());
        assert_eq!((text(&landed[0]), landed[0].offset), (Some("b2"), 1));
        assert_eq!(landed[1], cell(1, 0, 2));
        assert!(same(&joined.comment_ranges, &join(&d).comment_ranges));
        /* What the edit left alone is the very same part. */
        let mut untouched = d.with_places_aboard(&[cell(0, 0, 1)]);
        untouched.land_places(1, &d).expect("they are there");
        assert!(untouched.comment_ranges.same(&d.comment_ranges));
    }

    /// Such a file's own comments are not taken for the places.
    #[test]
    fn a_file_may_use_the_ids_of_the_places() {
        for id in [u32::MAX, u32::MAX - 1] {
            let d = commented_table(id);
            for places in [&[cell(0, 0, 1)][..], &[cell(0, 0, 1), cell(1, 0, 0)][..]] {
                let mut edited = d.with_places_aboard(places);
                let landed = edited.land_places(places.len(), &d);
                assert_eq!(landed.is_some(), id == u32::MAX - 1 && places.len() == 1);
                assert!(same(&edited.comment_ranges, &d.comment_ranges));
            }
        }
    }
}
