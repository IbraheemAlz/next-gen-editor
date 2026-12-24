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

use std::collections::BTreeMap;
use std::sync::Arc;

use engine::{BlockPath, DocumentTree};
use layout::PageBox;

use crate::{field_layout, float_host_path};

/// So often a document is laid out again for its live values.
pub(crate) const MAX_ROUNDS: u32 = 3;

/// A value the page asks for and the box does not show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// The paragraph.
    pub(crate) path: BlockPath,
    /// Which of its overlays ([`field_layout::layout_fields`]).
    pub(crate) field: usize,
    pub(crate) value: String,
}

/// A block of the body that is laid out with other text than it holds.
#[derive(Clone)]
struct LiveBlock {
    stored: Arc<engine::Block>,
    laid: Arc<engine::Block>,
    /// The paths are the block's place when it was made; only what follows
    /// the first step counts.
    values: Vec<Wanted>,
}

/// The blocks that were laid out with live values.
#[derive(Default)]
pub(crate) struct LiveFields(Vec<LiveBlock>);

/// A document, and the one that is laid out for it.
#[derive(Clone)]
pub(crate) struct LiveDoc {
    pub(crate) stored: DocumentTree,
    pub(crate) laid: DocumentTree,
    /// The blocks in which they differ.
    blocks: BTreeMap<u32, LiveBlock>,
}

/// A paragraph's place inside its top-level block.
fn inner(path: &BlockPath) -> &[engine::PathStep] {
    path.steps.get(1..).unwrap_or_default()
}

impl LiveDoc {
    pub(crate) fn as_stored(doc: DocumentTree) -> Self {
        Self {
            laid: doc.clone(),
            stored: doc,
            blocks: BTreeMap::new(),
        }
    }

    /// The values the paragraph at `path` was laid out with.
    pub(crate) fn values(&self, path: &BlockPath) -> Vec<(usize, &str)> {
        let block = path.steps.first().and_then(|step| match step {
            engine::PathStep::Block(b) => self.blocks.get(b),
            engine::PathStep::Cell { .. } => None,
        });
        let values = block.map_or(&[][..], |b| &b.values);
        let mine = values.iter().filter(|v| inner(&v.path) == inner(path));
        mine.map(|v| (v.field, v.value.as_str())).collect()
    }

    /// Let the boxes and the floats of `page` address the stored text.
    pub(crate) fn address_stored(&self, page: &mut PageBox, paths: &[BlockPath]) {
        if self.blocks.is_empty() {
            return;
        }
        for float in &mut page.floats {
            if let Some(path) = float_host_path(paths, float)
                && let values = self.values(&path)
                && !values.is_empty()
                && let Some(stored) = self.stored.paragraph_at_path(&path)
            {
                float.at = field_layout::stored_offset(stored, &values, float.at);
            }
        }
        for (block, path) in page.blocks.iter_mut().zip(paths) {
            let Some(engine::PathStep::Block(b)) = path.steps.first() else {
                continue;
            };
            let Some(source) = self.blocks.get(b).map(|live| &*live.stored) else {
                continue;
            };
            field_layout::for_each_placed_paragraph_mut(block, source, path, &mut |at, sp, pb| {
                let values = self.values(at);
                if !values.is_empty() {
                    field_layout::address_stored(pb, sp, &values);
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
            let live = self.0.iter().find(|live| Arc::ptr_eq(&live.stored, block));
            if let Some(live) = live.filter(|_| composed != Some(b)) {
                out.laid.blocks.share(b as usize, Arc::clone(&live.laid));
                out.blocks.insert(b, live.clone());
            }
        }
        out
    }

    /// Lay the paragraphs `wanted` names out with these values from now on.
    /// Whether that is something else than what `live` was.
    pub(crate) fn take(&mut self, live: &LiveDoc, wanted: Vec<Wanted>) -> bool {
        let mut by_block: BTreeMap<u32, Vec<Wanted>> = BTreeMap::new();
        for w in wanted {
            if let Some(&engine::PathStep::Block(b)) = w.path.steps.first() {
                by_block.entry(b).or_default().push(w);
            }
        }
        let mut changed = false;
        for (b, wanted) in by_block {
            let Some(stored) = live.stored.blocks.shared(b as usize) else {
                continue;
            };
            let before = live.blocks.get(&b).map_or(&[][..], |block| &block.values);
            let mut values = before.to_vec();
            for w in wanted {
                values.retain(|v| (inner(&v.path), v.field) != (inner(&w.path), w.field));
                values.push(w);
            }
            let Some(laid) = laid_out_with(live, b, &mut values) else {
                continue;
            };
            changed |= values != before;
            self.0.retain(|block| !Arc::ptr_eq(&block.stored, stored));
            if !values.is_empty() {
                self.0.push(LiveBlock {
                    stored: Arc::clone(stored),
                    laid,
                    values,
                });
            }
        }
        changed
    }

    /// Forget the blocks that `live`, what is on the screen, does not have.
    pub(crate) fn keep(&mut self, live: &LiveDoc) {
        self.0.retain(|block| {
            let mut kept = live.blocks.values();
            kept.any(|b| Arc::ptr_eq(&b.stored, &block.stored))
        });
    }
}

/// Block `b` of `live` with `values` in its text; those the text holds
/// already are taken out of the list.
fn laid_out_with(live: &LiveDoc, b: u32, values: &mut Vec<Wanted>) -> Option<Arc<engine::Block>> {
    let mut doc = live.stored.clone();
    let mut kept: Vec<Wanted> = Vec::new();
    let mut paths: Vec<BlockPath> = values.iter().map(|v| v.path.clone()).collect();
    paths.sort_by(BlockPath::cmp_doc_order);
    paths.dedup();
    for path in paths {
        let of: Vec<(usize, &str)> = values
            .iter()
            .filter(|v| v.path == path)
            .map(|v| (v.field, v.value.as_str()))
            .collect();
        let stored = doc.paragraph_at_path(&path)?;
        let (text, used) = field_layout::laid_with(stored, &of);
        let used = used.into_iter().map(|(field, value)| Wanted {
            path: path.clone(),
            field,
            value: value.to_owned(),
        });
        kept.extend(used);
        doc = doc.with_paragraph(&path, |p| *p = text)?;
    }
    *values = kept;
    doc.blocks.shared(b as usize).cloned()
}
