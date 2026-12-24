//! Issues #1055 / #140 — paragraphs whose live values change their lines.
//!
//! What a `PAGE` field says is known once its line stands on a page, and a
//! paragraph has its lines before that. A value that needs no more room than
//! the stored one is swapped into the finished box
//! (`field_layout::reshape_placed_paragraph`). Where that cannot be — the
//! value moves a word to another line, a page break cuts the paragraph, a
//! float stands beside it — the document is laid out again with the value in
//! its text, so the lines, the pages and all that follows come out as if the
//! file said so. That can move the number itself to another page, so the
//! pages are asked again, at most [`MAX_ROUNDS`] times.
//!
//! The blocks laid out that way are kept: as long as a stored block is the
//! same `Arc`, so is the one laid out in its place, and the next layout can
//! still be made from the last one (`incremental_layout`). Beyond the layout
//! nobody sees them: the finished boxes address the stored text again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use engine::{Block, BlockPath, DocumentTree, PathStep};
use layout::PageBox;

use crate::{field_layout, float_host_path};

/// So often a document is laid out again for its live values.
pub(crate) const MAX_ROUNDS: u32 = 3;

/// A value the page asks for and the box does not show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// The paragraph.
    pub(crate) path: BlockPath,
    /// Which of its overlays (`ParagraphBox::fields`).
    pub(crate) field: usize,
    pub(crate) value: String,
}

/// The values of one paragraph, by overlay.
pub(crate) type FieldValues = BTreeMap<usize, String>;

/// Those of a block, by the place of the paragraph inside it.
type BlockValues = HashMap<Vec<PathStep>, FieldValues>;

/// A block of the body that is laid out with other text than it holds.
struct LiveBlock {
    stored: Arc<Block>,
    laid: Arc<Block>,
    values: BlockValues,
}

/// The blocks that were laid out with live values, by [`address`]: an entry
/// holds its stored block, so no other block can come to stand there.
#[derive(Default)]
pub(crate) struct LiveFields(HashMap<usize, Arc<LiveBlock>>);

/// A document, and the one that is laid out for it.
#[derive(Clone)]
pub(crate) struct LiveDoc {
    pub(crate) stored: DocumentTree,
    pub(crate) laid: DocumentTree,
    /// The blocks in which they differ.
    blocks: BTreeMap<u32, Arc<LiveBlock>>,
}

fn address(block: &Arc<Block>) -> usize {
    Arc::as_ptr(block) as usize
}

/// A paragraph's top-level block, and its place inside that.
fn place(path: &BlockPath) -> Option<(u32, &[PathStep])> {
    match path.steps.split_first()? {
        (PathStep::Block(b), inner) => Some((*b, inner)),
        (PathStep::Cell { .. }, _) => None,
    }
}

impl LiveDoc {
    pub(crate) fn as_stored(doc: DocumentTree) -> Self {
        Self {
            laid: doc.clone(),
            stored: doc,
            blocks: BTreeMap::new(),
        }
    }

    /// The values the paragraph at `path` was laid out with, if any.
    pub(crate) fn values(&self, path: &BlockPath) -> Option<&FieldValues> {
        let (b, inner) = place(path)?;
        self.blocks.get(&b)?.values.get(inner)
    }

    /// Let the boxes and the floats of `page` address the stored text.
    pub(crate) fn address_stored(&self, page: &mut PageBox, paths: &[BlockPath]) {
        if self.blocks.is_empty() {
            return;
        }
        for float in &mut page.floats {
            if let Some(path) = float_host_path(paths, float)
                && let Some(values) = self.values(&path)
                && let Some(stored) = self.stored.paragraph_at_path(&path)
            {
                float.at = field_layout::stored_offset(stored, values, float.at);
            }
        }
        for (block, path) in page.blocks.iter_mut().zip(paths) {
            let live = place(path).and_then(|(b, _)| self.blocks.get(&b));
            let Some(source) = live.map(|live| &*live.stored) else {
                continue;
            };
            field_layout::for_each_placed_paragraph_mut(block, source, path, &mut |at, sp, pb| {
                if let Some(values) = self.values(at) {
                    field_layout::address_stored(pb, sp, values);
                }
            });
        }
    }
}

impl LiveFields {
    /// `doc` and what is laid out for it. The block `composed` shows a live
    /// composition: it is laid out as it is stored, and says no values.
    pub(crate) fn over(&self, doc: DocumentTree, composed: Option<u32>) -> LiveDoc {
        let mut out = LiveDoc::as_stored(doc);
        if self.0.is_empty() {
            return out;
        }
        for (b, block) in (0u32..).zip(out.stored.blocks.iter_shared()) {
            let live = self.0.get(&address(block));
            if let Some(live) = live.filter(|_| composed != Some(b)) {
                out.laid.blocks.share(b as usize, Arc::clone(&live.laid));
                out.blocks.insert(b, Arc::clone(live));
            }
        }
        out
    }

    /// Lay the paragraphs `wanted` names out with these values from now on.
    /// Whether that is something else than what `live` was.
    pub(crate) fn take(&mut self, live: &LiveDoc, wanted: Vec<Wanted>) -> bool {
        let mut by_block: BTreeMap<u32, BlockValues> = BTreeMap::new();
        for Wanted { path, field, value } in wanted {
            if let Some((b, inner)) = place(&path) {
                let before = || live.blocks.get(&b).map(|block| block.values.clone());
                let values = by_block
                    .entry(b)
                    .or_insert_with(|| before().unwrap_or_default());
                let paragraph = values.entry(inner.to_vec()).or_default();
                paragraph.insert(field, value);
            }
        }
        let mut changed = false;
        for (b, asked) in by_block {
            let Some(stored) = live.stored.blocks.shared(b as usize) else {
                continue;
            };
            let Some((laid, values)) = laid_out_with(&live.stored, b, &asked) else {
                continue;
            };
            changed |= match live.blocks.get(&b) {
                Some(before) => before.values != values,
                None => !values.is_empty(),
            };
            if values.is_empty() {
                self.0.remove(&address(stored));
                continue;
            }
            let block = LiveBlock {
                stored: Arc::clone(stored),
                laid,
                values,
            };
            self.0.insert(address(stored), Arc::new(block));
        }
        changed
    }

    /// Forget the blocks that `live`, what is on the screen, does not have.
    pub(crate) fn keep(&mut self, live: &LiveDoc) {
        let on_screen = live.blocks.values().map(|block| address(&block.stored));
        let on_screen: HashSet<usize> = on_screen.collect();
        self.0.retain(|address, _| on_screen.contains(address));
    }
}

/// Block `b` of `doc` with the values `asked` in its text, and those of them
/// the text does not hold already.
fn laid_out_with(
    doc: &DocumentTree,
    b: u32,
    asked: &BlockValues,
) -> Option<(Arc<Block>, BlockValues)> {
    let path = |inner: &Vec<PathStep>| BlockPath {
        steps: [&[PathStep::Block(b)], inner.as_slice()].concat(),
    };
    let paths: Vec<BlockPath> = asked.keys().map(path).collect();
    let mut values = BlockValues::new();
    let laid = doc.with_paragraphs(&paths, |path, paragraph| {
        let inner = path.steps.get(1..).unwrap_or_default();
        if let Some(asked) = asked.get(inner) {
            let (laid, used) = field_layout::laid_with(paragraph, asked);
            *paragraph = laid;
            if !used.is_empty() {
                values.insert(inner.to_vec(), used);
            }
        }
    })?;
    Some((laid.blocks.shared(b as usize).cloned()?, values))
}
