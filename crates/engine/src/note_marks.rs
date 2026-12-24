//! Issue #1115 — the marks of footnotes and endnotes, in the text and in front
//! of the note, are text in a character style of Word's, and the style alone
//! makes them small and raises them. A mark looks as its run says, everywhere:
//! one whose author took the style away stands on the line, as in Word.

use crate::{
    Block, DocumentTree, InlineKind, InlineObject, NoteKind, Paragraph, SpanStyle,
    for_each_paragraph_nested, mutate_paragraph_in_top,
};

impl NoteKind {
    /// Word's paragraph style for the text of a note.
    pub fn text_style(self) -> &'static str {
        match self {
            NoteKind::Footnote => "FootnoteText",
            NoteKind::Endnote => "EndnoteText",
        }
    }

    /// Word's character style for its marks.
    pub fn mark_style(self) -> &'static str {
        match self {
            NoteKind::Footnote => "FootnoteReference",
            NoteKind::Endnote => "EndnoteReference",
        }
    }
}

/// Where the marks of `kind` in `p` stand whose runs say nothing of how they
/// look.
fn plain_marks(p: &Paragraph, kind: NoteKind) -> Vec<u32> {
    let is_mark = |o: &&InlineObject| match (&o.kind, kind) {
        (InlineKind::FootnoteRef { .. }, NoteKind::Footnote)
        | (InlineKind::EndnoteRef { .. }, NoteKind::Endnote) => true,
        (InlineKind::NoteSelfRef { kind: of }, _) => *of == kind,
        _ => false,
    };
    let says = |s: SpanStyle| s.char_style.is_some() || s.vert_align.is_some();
    let marks = p.inline_objects.iter().filter(is_mark).map(|o| o.at);
    marks.filter(|at| !says(p.style_at(*at))).collect()
}

/// Put those marks into the character style `name`.
fn raise(p: &mut Paragraph, kind: NoteKind, name: &str) {
    for at in plain_marks(p, kind) {
        let style = SpanStyle {
            char_style: Some(name.to_owned()),
            ..p.style_at(at)
        };
        *p = p.set_style(at, at + '\u{FFFC}'.len_utf8() as u32, style);
    }
}

impl DocumentTree {
    /// Complete a document of a build that drew every mark small and raised
    /// whatever its run said: the marks it made say nothing, and get their
    /// style now.
    pub fn complete_note_marks(&mut self) {
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            /* A mark the editor made stands in text it changed. */
            let mut paths = Vec::new();
            for_each_paragraph_nested(&self.blocks, &mut |path, p| {
                if p.dirty && !plain_marks(p, kind).is_empty() {
                    paths.push(path);
                }
            });
            let plain = |b: &Block| {
                b.as_paragraph()
                    .is_some_and(|p| !plain_marks(p, kind).is_empty())
            };
            let notes = self.note_stories(kind).values();
            let notes = notes.filter(|s| s.dirty && s.body.iter().any(plain));
            let notes: Vec<i32> = notes.map(|s| s.id).collect();
            if paths.is_empty() && notes.is_empty() {
                continue;
            }
            let (defined, name) = self.with_char_style_for(kind.mark_style());
            *self = defined;
            for path in paths {
                let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| raise(p, kind, &name));
            }
            for id in notes {
                let Some(story) = self.note_stories_mut(kind).get_mut(&id) else {
                    continue;
                };
                for block in &mut story.body {
                    if let Block::Paragraph(p) = block {
                        raise(p, kind, &name);
                    }
                }
            }
        }
    }
}
