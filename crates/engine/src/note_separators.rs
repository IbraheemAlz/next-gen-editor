//! The separators over the notes: which one shows, and what ours looks like.
//!
//! In a file they are stories of the notes part (`w:type="separator"`), and
//! `settings.xml` names the ones that count: over the notes of a file that
//! names none Word draws a line of its own, whatever its part holds (issue
//! #1263, measured). A document without separators gets a pair of ours with
//! its first save, and names it.

use crate::{DocumentSettings, DocumentTree, LineHeight, NoteKind, NoteStory, NoteType, Paragraph};
use serde::{Deserialize, Serialize};

/// What the settings say about the separators over the notes of one kind.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SeparatorSettings {
    /// The `w:id`s in `<w:footnotePr>` / `<w:endnotePr>` of `settings.xml`.
    pub named: Vec<i32>,
}

impl SeparatorSettings {
    pub(crate) fn says_nothing(&self) -> bool {
        *self == Self::default()
    }
}

impl DocumentSettings {
    pub fn separators(&self, kind: NoteKind) -> &SeparatorSettings {
        match kind {
            NoteKind::Footnote => &self.footnote_separators,
            NoteKind::Endnote => &self.endnote_separators,
        }
    }
}

impl DocumentTree {
    /// The document's special story of `note_type` for `kind` (separator,
    /// continuation separator, continuation notice), if it shows one of its
    /// own: a story of the file counts when the settings name it.
    pub fn special_note(&self, kind: NoteKind, note_type: NoteType) -> Option<&NoteStory> {
        let named = &self.settings.separators(kind).named;
        self.note_stories(kind)
            .values()
            .filter(|s| s.note_type == note_type)
            .filter(|s| s.source_xml.is_none() || named.contains(&s.id))
            .min_by_key(|s| s.id)
    }

    /// The paragraph of a separator over notes of `kind` that the document has
    /// no story for, as a save spells it (`format_docx`, `build_notes_xml`):
    /// the page looks the same before and after.
    pub fn own_separator(&self, _kind: NoteKind) -> Paragraph {
        let mut p = self.new_paragraph();
        p.direct_overrides.spacing_zero.after = true;
        p.direct_overrides.line_height = Some(LineHeight::Auto { twips: 240 });
        self.style_cascade().recompute(&mut p, &self.style_defaults);
        p
    }
}

#[cfg(test)]
#[path = "note_separators_tests.rs"]
mod tests;
