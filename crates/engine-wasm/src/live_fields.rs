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

use engine::{Block, BlockPath, DocumentTree, NoteAnchor, PathStep};
use layout::PageBox;

use crate::{field_layout, float_host_path};

/// So often a document is laid out again for its live values.
pub(crate) const MAX_ROUNDS: u32 = 3;

/// A value the page asks for and the box does not show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// The note the paragraph is in; `None` in the body.
    pub(crate) note: Option<NoteAnchor>,
    /// The paragraph.
    pub(crate) path: BlockPath,
    /// Which of its overlays (`ParagraphBox::fields`).
    pub(crate) field: usize,
    pub(crate) value: String,
}

/// The values of one paragraph, by overlay.
pub(crate) type FieldValues = BTreeMap<usize, String>;

/// Those of a story, by paragraph.
type StoryValues = HashMap<BlockPath, FieldValues>;

/// Those of a block, by the place of the paragraph inside it.
type BlockValues = HashMap<Vec<PathStep>, FieldValues>;

/// A block of the body that is laid out with other text than it holds.
struct LiveBlock {
    stored: Arc<Block>,
    laid: Arc<Block>,
    values: BlockValues,
}

/// A note that is laid out with other text than it holds (issue #1151).
struct LiveNote {
    stored: Vec<Block>,
    laid: Vec<Block>,
    values: StoryValues,
}

#[derive(Default)]
pub(crate) struct LiveFields {
    /// The blocks that were laid out with live values, by [`address`]: an entry
    /// holds its stored block, so no other block can come to stand there.
    blocks: HashMap<usize, Arc<LiveBlock>>,
    notes: HashMap<NoteAnchor, Arc<LiveNote>>,
}

/// A document, and the one that is laid out for it.
#[derive(Clone)]
pub(crate) struct LiveDoc {
    pub(crate) stored: DocumentTree,
    pub(crate) laid: DocumentTree,
    /// The blocks in which they differ.
    blocks: BTreeMap<u32, Arc<LiveBlock>>,
    /// The notes in which they do.
    notes: HashMap<NoteAnchor, Arc<LiveNote>>,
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
            notes: HashMap::new(),
        }
    }

    /// The values the paragraph at `path` of the body, or of `note`, was laid
    /// out with, if any.
    pub(crate) fn values(
        &self,
        note: Option<NoteAnchor>,
        path: &BlockPath,
    ) -> Option<&FieldValues> {
        if let Some(note) = note {
            return self.notes.get(&note)?.values.get(path);
        }
        let (b, inner) = place(path)?;
        self.blocks.get(&b)?.values.get(inner)
    }

    /// Let the notes of `page` address the stored text.
    fn address_stored_notes(&self, page: &mut PageBox) {
        for band in [&mut page.footnotes, &mut page.endnotes] {
            for entry in &mut band.entries {
                let note = Some(NoteAnchor {
                    kind: entry.kind,
                    id: entry.id,
                });
                let blocks = field_layout::note_blocks(entry, &self.stored);
                for (block, (path, source)) in entry.blocks.iter_mut().zip(blocks) {
                    let paragraph = &mut |at: &BlockPath, sp: &_, pb: &mut _| {
                        if let Some(values) = self.values(note, at) {
                            field_layout::address_stored(pb, sp, values);
                        }
                    };
                    field_layout::for_each_placed_paragraph_mut(block, source, &path, paragraph);
                }
            }
        }
    }

    /// Let the boxes and the floats of `page` address the stored text.
    pub(crate) fn address_stored(&self, page: &mut PageBox, paths: &[BlockPath]) {
        if !self.notes.is_empty() {
            self.address_stored_notes(page);
        }
        if self.blocks.is_empty() {
            return;
        }
        for float in &mut page.floats {
            if let Some(path) = float_host_path(paths, float)
                && let Some(values) = self.values(None, &path)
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
                if let Some(values) = self.values(None, at) {
                    field_layout::address_stored(pb, sp, values);
                }
            });
        }
    }
}

impl LiveFields {
    /// `doc` and what is laid out for it.
    pub(crate) fn over(&self, doc: DocumentTree) -> LiveDoc {
        let mut out = LiveDoc::as_stored(doc);
        for (&note, live) in &self.notes {
            let story = out.stored.note_story(note);
            if let Some(story) = story.filter(|story| story.body == live.stored) {
                let (id, blocks) = (story.id, live.laid.clone());
                out.laid = out.laid.with_updated_note_story(note.kind, id, blocks);
                out.notes.insert(note, Arc::clone(live));
            }
        }
        if self.blocks.is_empty() {
            return out;
        }
        for (b, block) in (0u32..).zip(out.stored.blocks.iter_shared()) {
            if let Some(live) = self.blocks.get(&address(block)) {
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
        let mut by_note: HashMap<NoteAnchor, StoryValues> = HashMap::new();
        for wanted in wanted {
            let Wanted {
                note,
                path,
                field,
                value,
            } = wanted;
            if let Some(note) = note {
                let before = || live.notes.get(&note).map(|note| note.values.clone());
                let values = by_note
                    .entry(note)
                    .or_insert_with(|| before().unwrap_or_default());
                values.entry(path).or_default().insert(field, value);
            } else if let Some((b, inner)) = place(&path) {
                let before = || live.blocks.get(&b).map(|block| block.values.clone());
                let values = by_block
                    .entry(b)
                    .or_insert_with(|| before().unwrap_or_default());
                let paragraph = values.entry(inner.to_vec()).or_default();
                paragraph.insert(field, value);
            }
        }
        let mut changed = false;
        for (note, asked) in by_note {
            changed |= self.take_note(live, note, &asked);
        }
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
                self.blocks.remove(&address(stored));
                continue;
            }
            let block = LiveBlock {
                stored: Arc::clone(stored),
                laid,
                values,
            };
            self.blocks.insert(address(stored), Arc::new(block));
        }
        changed
    }

    /// [`Self::take`] for one note.
    fn take_note(&mut self, live: &LiveDoc, note: NoteAnchor, asked: &StoryValues) -> bool {
        let Some(story) = live.stored.note_story(note) else {
            return false;
        };
        let doc = DocumentTree::from_blocks(story.body.iter().cloned());
        let Some((laid, values)) = with_values(&doc, asked) else {
            return false;
        };
        let changed = match live.notes.get(&note) {
            Some(before) => before.values != values,
            None => !values.is_empty(),
        };
        if values.is_empty() {
            self.notes.remove(&note);
            return changed;
        }
        let next = LiveNote {
            stored: story.body.clone(),
            laid: laid.blocks.iter().cloned().collect(),
            values,
        };
        self.notes.insert(note, Arc::new(next));
        changed
    }

    /// Forget the blocks that `live`, what is on the screen, does not have.
    pub(crate) fn keep(&mut self, live: &LiveDoc) {
        let on_screen = live.blocks.values().map(|block| address(&block.stored));
        let on_screen: HashSet<usize> = on_screen.collect();
        self.blocks.retain(|address, _| on_screen.contains(address));
        self.notes.retain(|note, _| live.notes.contains_key(note));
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
    let asked = asked.iter().map(|(at, values)| (path(at), values.clone()));
    let (laid, values) = with_values(doc, &asked.collect())?;
    let inner = |at: BlockPath| at.steps.get(1..).unwrap_or_default().to_vec();
    let values = values.into_iter().map(|(at, values)| (inner(at), values));
    let laid = laid.blocks.shared(b as usize).cloned()?;
    Some((laid, values.collect()))
}

/// `doc`, the document or a note as one, with the values `asked` in its text,
/// and those of them the text does not hold already.
fn with_values(doc: &DocumentTree, asked: &StoryValues) -> Option<(DocumentTree, StoryValues)> {
    let paths: Vec<BlockPath> = asked.keys().cloned().collect();
    let mut values = StoryValues::new();
    let laid = doc.with_paragraphs(&paths, |path, paragraph| {
        if let Some(asked) = asked.get(path) {
            let (laid, used) = field_layout::laid_with(paragraph, asked);
            *paragraph = laid;
            if !used.is_empty() {
                values.insert(path.clone(), used);
            }
        }
    })?;
    Some((laid, values))
}
