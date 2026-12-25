//! Issue #1337 — an edit in a story beside the body.
//!
//! A footnote is part of the page its reference is on, a header of the pages
//! that show it. Both stand in tables beside the blocks (`engine::Shared`),
//! so a letter in one makes the whole table another one. Which of them read
//! differently is asked here, once for the layout (`incremental_layout`) and
//! once for the screen reader's mirror (`a11y_memory`): each lays out or reads
//! what shows them, and nothing else.

use super::*;
use engine::{NoteAnchor, NoteContainer, NoteKind, NoteReference, NoteType};

/// The stories beside the body that read differently in two documents.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ChangedStories {
    pub(super) notes: Vec<NoteAnchor>,
    /// The parts of headers (`true`) and footers, by relationship id.
    pub(super) parts: Vec<(bool, String)>,
}

impl ChangedStories {
    /// `None` when one came or went, or when it is none of a reader's: the
    /// separators over the notes are on every page that has any.
    pub(super) fn between(old: &DocumentTree, new: &DocumentTree) -> Option<Self> {
        let mut out = Self::default();
        for (header, was, now) in [
            (true, &old.headers, &new.headers),
            (false, &old.footers, &new.footers),
        ] {
            if was.len() != now.len() {
                return None;
            }
            for (rid, before, blocks) in now.written_since(was) {
                if before? != blocks {
                    out.parts.push((header, rid.clone()));
                }
            }
        }
        for (kind, was, now) in [
            (
                NoteKind::Footnote,
                &old.footnote_stories,
                &new.footnote_stories,
            ),
            (
                NoteKind::Endnote,
                &old.endnote_stories,
                &new.endnote_stories,
            ),
        ] {
            if was.len() != now.len() {
                return None;
            }
            for (id, before, story) in now.written_since(was) {
                let before = before?;
                if before.note_type == story.note_type && before.body == story.body {
                    continue;
                }
                let text = [before, story]
                    .iter()
                    .all(|s| s.note_type == NoteType::Normal);
                let id = u32::try_from(*id).ok().filter(|_| text)?;
                out.notes.push(NoteAnchor { kind, id });
            }
        }
        Some(out)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.parts.is_empty()
    }

    pub(super) fn join(&mut self, more: Self) {
        self.notes.extend(more.notes);
        self.parts.extend(more.parts);
    }
}

/// Whether the reference stands in a header or a footer: its note is on every
/// page that shows the part, or on the first of them.
pub(super) fn in_a_band(reference: &NoteReference) -> bool {
    matches!(
        reference.container,
        NoteContainer::Header | NoteContainer::Footer
    )
}
