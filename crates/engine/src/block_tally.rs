//! Issue #1148 — answers about a whole document that are asked for after
//! every key (does it hold a tracked change, how many pictures), kept from one
//! state of it to the next: only what the two do not share is read, blocks and
//! the rows of a table ([`Vector::changed_since`]).

use std::collections::HashMap;
use std::ops::Range;

use crate::revisions::{block_has_revisions, changes_in};
use crate::{Block, DocumentTree, NoteStory, Shared, Table, Vector, framed_objects_in};

/// A number summed over the blocks of a body, that of a table over its rows.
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

    /// [`DocumentTree::count_framed_objects`].
    pub fn of_pictures() -> Self {
        Self::new(framed_objects_in)
    }

    pub fn sum(&mut self, blocks: &Vector<Block>) -> u32 {
        let (new, old) = blocks.changed_since(&self.blocks);
        let twins = new.len() == old.len();
        let count = |sum: u32, block: &Block| sum.saturating_add((self.of)(block));
        let (mut gone, mut come) = (0, 0);
        if twins {
            for (old, new) in self.blocks.range(old).zip(blocks.range(new)) {
                if let (Block::Table(t), Block::Table(u)) = (old, new) {
                    let (new, old) = u.rows.changed_since(&t.rows);
                    gone = count(gone, &rows_of(t, old));
                    come = count(come, &rows_of(u, new));
                } else {
                    gone = count(gone, old);
                    come = count(come, new);
                }
            }
        } else {
            gone = self.blocks.range(old).fold(gone, count);
            come = blocks.range(new).fold(come, count);
        }
        self.sum = (self.sum - gone).saturating_add(come);
        self.blocks = blocks.clone();
        self.sum
    }
}

/// `t` with these rows alone. How it is set stays on it: a change of that is
/// one of the table (issue #660).
fn rows_of(t: &Table, rows: Range<usize>) -> Block {
    Block::Table(Table {
        rows: t.rows.part(rows),
        props: t.props.clone(),
        ..Table::default()
    })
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
            body: BlockTally::new(changes_in),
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
