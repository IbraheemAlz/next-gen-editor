//! Issue #1148 — answers about a whole document that are asked for after
//! every key (does it hold a tracked change, how many pictures), kept from one
//! state of it to the next: only the blocks the two states do not share are
//! read ([`Vector::common_ends`]).

use std::collections::HashMap;

use crate::revisions::block_has_revisions;
use crate::{Block, DocumentTree, NoteStory, Shared, Vector, inline_images_in};

/// A number summed over the blocks of a body.
pub struct BlockTally {
    of: fn(&Block) -> u32,
    /// What `sum` is of. Held, so that a block in it keeps its identity.
    blocks: Vector<Block>,
    sum: u32,
}

impl BlockTally {
    pub fn new(of: fn(&Block) -> u32) -> Self {
        BlockTally {
            of,
            blocks: Vector::new(),
            sum: 0,
        }
    }

    /// [`DocumentTree::count_inline_images`].
    pub fn of_pictures() -> Self {
        Self::new(inline_images_in)
    }

    pub fn sum(&mut self, blocks: &Vector<Block>) -> u32 {
        if self.blocks.ptr_eq(blocks) {
            return self.sum;
        }
        let (front, back) = self.blocks.common_ends(blocks);
        let back = back.min(self.blocks.len().min(blocks.len()) - front);
        let between = |list: &Vector<Block>| {
            let changed = list.iter_from(front).take(list.len() - front - back);
            changed.map(self.of).fold(0, u32::saturating_add)
        };
        self.sum = (self.sum - between(&self.blocks)).saturating_add(between(blocks));
        self.blocks = blocks.clone();
        self.sum
    }
}

/// Whether a document holds a tracked change
/// ([`DocumentTree::has_revisions`]).
pub struct ChangeTally {
    body: BlockTally,
    beside: Option<(Beside, bool)>,
}

/// The parts beside the body: headers, footers, footnotes, endnotes.
type Beside = (
    [Shared<HashMap<String, Vec<Block>>>; 2],
    [Shared<HashMap<i32, NoteStory>>; 2],
);

impl Default for ChangeTally {
    fn default() -> Self {
        ChangeTally {
            body: BlockTally::new(|b| u32::from(block_has_revisions(b))),
            beside: None,
        }
    }
}

impl ChangeTally {
    pub fn holds(&mut self, doc: &DocumentTree) -> bool {
        if self.body.sum(&doc.blocks) > 0 || doc.body_section.change.is_some() {
            return true;
        }
        let bands = [&doc.headers, &doc.footers];
        let notes = [&doc.footnote_stories, &doc.endnote_stories];
        let known = self.beside.as_ref().filter(|((b, n), _)| {
            b.iter().zip(bands).all(|(a, b)| a.same(b))
                && n.iter().zip(notes).all(|(a, b)| a.same(b))
        });
        let any = match known {
            Some((_, any)) => *any,
            None => {
                let any = bands.iter().any(|b| b.values().any(|b| changed(b)))
                    || notes.iter().any(|n| n.values().any(|n| changed(&n.body)));
                self.beside = Some(((bands.map(Shared::clone), notes.map(Shared::clone)), any));
                any
            }
        };
        /* Which of them have a page is for the body to say. */
        any && doc.has_revisions()
    }
}

fn changed(blocks: &[Block]) -> bool {
    blocks.iter().any(block_has_revisions)
}
