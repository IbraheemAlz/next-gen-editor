//! The separators over the notes: which one shows, and what ours looks like.
//!
//! In a file they are stories of the notes part (`w:type="separator"`), and
//! `settings.xml` names the ones that count: over the notes of a file that
//! names none Word draws a line of its own, whatever its part holds (issue
//! #1263, measured). A document without separators gets a pair of ours with
//! its first save, and names it.
//!
//! On which side ours stand the document's first note decides (issue #1269):
//! over notes that begin at the right margin the line begins there too. Not
//! measured; in Word one turns that paragraph by hand (View > Draft).

use crate::nesting::for_each_paragraph_nested;
use crate::{
    DocumentSettings, DocumentTree, LineHeight, NoteKind, NoteStory, NoteType, Paragraph,
    TextDirection,
};
use serde::{Deserialize, Serialize};

/// What the settings say about the separators over the notes of one kind.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SeparatorSettings {
    /// The `w:id`s in `<w:footnotePr>` / `<w:endnotePr>` of `settings.xml`.
    pub named: Vec<i32>,
    /// The pair that a document without one is saved with is right-to-left.
    pub on_the_right: bool,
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
    pub fn own_separator(&self, kind: NoteKind) -> Paragraph {
        let mut p = self.new_paragraph();
        p.direct_overrides.spacing_zero.after = true;
        p.direct_overrides.line_height = Some(LineHeight::Auto { twips: 240 });
        if self.settings.separators(kind).on_the_right {
            p.direct_overrides.direction = Some(TextDirection::Rtl);
        }
        self.style_cascade().recompute(&mut p, &self.style_defaults);
        p
    }

    /// This tree, an edit of `before`. A note that is the first of its kind
    /// takes the line over the notes to the side its paragraph begins on.
    /// Separators the file brought along stay as they are.
    pub fn with_side_of_first_notes(mut self, before: &Self) -> Self {
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let stories = self.note_stories(kind);
            /* Asked after every edit: a new note brings its text along. */
            if stories.len() <= before.note_stories(kind).len()
                || stories.values().any(NoteStory::is_separator)
                || before.first_paragraph_with_note(kind).is_some()
            {
                continue;
            }
            let Some(first) = self.first_paragraph_with_note(kind) else {
                continue;
            };
            let rtl = first.props.direction == Some(TextDirection::Rtl);
            let own = match kind {
                NoteKind::Footnote => &mut self.settings.footnote_separators,
                NoteKind::Endnote => &mut self.settings.endnote_separators,
            };
            own.on_the_right = rtl;
        }
        self
    }

    /// The first paragraph of the text, cells included, that refers to a note
    /// of `kind`.
    fn first_paragraph_with_note(&self, kind: NoteKind) -> Option<&Paragraph> {
        let mut first = None;
        for_each_paragraph_nested(self.blocks.iter(), &mut |_, p| {
            let mut notes = p.inline_objects.iter().map(|o| o.kind.note_reference());
            if first.is_none() && notes.any(|note| note.is_some_and(|n| n.kind == kind)) {
                first = Some(p);
            }
        });
        first
    }
}

impl NoteStory {
    /// The line over a note, or over one that goes on.
    fn is_separator(&self) -> bool {
        matches!(
            self.note_type,
            NoteType::Separator | NoteType::ContinuationSeparator
        )
    }
}

#[cfg(test)]
#[path = "note_separators_tests.rs"]
mod tests;
