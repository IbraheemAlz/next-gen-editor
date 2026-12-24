//! Issue #1117 — which notes something in the document refers to. A save
//! writes those and no other: a note is deleted with its last reference, and
//! its words must not travel in the file. A note that had no reference when
//! the file was read was not deleted here, and is no reason to write its part.

use crate::{Block, DocumentTree, InlineKind, NoteAnchor, NoteKind, NoteType, Shared};
use std::collections::HashSet;

impl InlineKind {
    /// The note this mark refers to.
    pub fn note_reference(&self) -> Option<NoteAnchor> {
        let (kind, id) = match self {
            InlineKind::FootnoteRef { id, .. } => (NoteKind::Footnote, *id),
            InlineKind::EndnoteRef { id, .. } => (NoteKind::Endnote, *id),
            _ => return None,
        };
        Some(NoteAnchor { kind, id })
    }
}

impl NoteAnchor {
    /// What a reference to the note `id` of `kind` says.
    pub fn to_note(kind: NoteKind, id: i32) -> Self {
        let id = id.max(0) as u32;
        Self { kind, id }
    }
}

/// [`crate::NotesDirty::orphans`] of nearly every document.
pub(crate) fn none(orphans: &Shared<HashSet<NoteAnchor>>) -> bool {
    orphans.is_empty()
}

impl DocumentTree {
    /// Issue #278 — every note something refers to, shown or not: in the
    /// body, in every header and footer (one that no page shows survives the
    /// save as well), in the texts of boxes and shapes, in hidden text (issue
    /// #857), and in a note that is referred to itself.
    pub fn all_note_reference_anchors(&self) -> HashSet<NoteAnchor> {
        let mut found = HashSet::new();
        let bands = self.headers.values().chain(self.footers.values());
        let mut open: Vec<&Block> = Vec::new();
        for top in self.blocks.iter().chain(bands.flatten()) {
            open.push(top);
            while let Some(block) = open.pop() {
                match block {
                    Block::Paragraph(p) => {
                        for object in &p.inline_objects {
                            open.extend(object.stories().flat_map(|story| &story.body));
                            if let Some(note) = object.kind.note_reference()
                                && found.insert(note)
                                && let Some(story) = self.note_story(note)
                            {
                                open.extend(&story.body);
                            }
                        }
                    }
                    Block::Table(t) => {
                        let cells = t.rows.iter().flat_map(|r| &r.cells);
                        open.extend(cells.flat_map(|c| &c.blocks));
                    }
                }
            }
        }
        found
    }

    /// The notes of `kind` with text of their own (no separator) that nothing
    /// refers to; `referred`: [`Self::all_note_reference_anchors`].
    fn unreferred_notes<'a>(
        &'a self,
        kind: NoteKind,
        referred: &'a HashSet<NoteAnchor>,
    ) -> impl Iterator<Item = NoteAnchor> + 'a {
        let notes = self.note_stories(kind).iter();
        let notes = notes.filter(|(_, s)| s.note_type == NoteType::Normal);
        let notes = notes.map(move |(id, _)| NoteAnchor::to_note(kind, *id));
        notes.filter(|note| !referred.contains(note))
    }

    /// The document says what its file says: remember the notes the file has
    /// without a reference.
    pub fn record_orphan_notes(&mut self) {
        if self.footnote_stories.is_empty() && self.endnote_stories.is_empty() {
            return;
        }
        let referred = self.all_note_reference_anchors();
        let kinds = [NoteKind::Footnote, NoteKind::Endnote].into_iter();
        let orphans = kinds.flat_map(|kind| self.unreferred_notes(kind, &referred));
        self.notes_dirty.orphans = orphans.collect();
    }

    /// Whether a note of `kind` was deleted since the file was read.
    pub fn lost_a_note(&self, kind: NoteKind, referred: &HashSet<NoteAnchor>) -> bool {
        let known = &self.notes_dirty.orphans;
        self.unreferred_notes(kind, referred)
            .any(|note| !known.contains(&note))
    }
}
