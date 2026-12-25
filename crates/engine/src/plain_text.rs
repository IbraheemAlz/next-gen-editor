//! The document as plain text.
//!
//! [`DocumentTree::to_plain_text_file`] is what a `.txt` file holds: all the
//! page says that letters can say. A list item starts with its number or
//! bullet and a tab (issue #977); a note's reference is its number in
//! brackets, and the notes stand behind the text, the footnotes before the
//! endnotes, each with its number (issue #1091); the text of a box has lines
//! of its own behind the paragraph the box is anchored to; a picture has no
//! words and leaves none, as in a copy. Footnotes are numbered through the
//! document, also where a page starts over: the file has no pages, and two
//! notes with one number would be nobody's.
//!
//! [`DocumentTree::to_plain_text`] is the short reading of tests and tools: an
//! object is the name of its kind.
//!
//! Both give the text a reader sees (issue #857): no hidden text.

use std::collections::{HashMap, HashSet};

use crate::text_input::PAGE_BREAK;
use crate::{
    Block, DocumentTree, HiddenText, InlineKind, InlineObject, NoteAnchor, NoteKind, ObjectText,
    Paragraph, Table, VMergeRole, html_text, run_content, snap_offset,
};

impl DocumentTree {
    /// The document's text. Paragraphs are lines; a table has one line per
    /// row, its cells with tabs between them in their visual order.
    pub fn to_plain_text(&self) -> String {
        let shown = self.without_hidden_text();
        let look = self.hidden_text();
        lines(shown.blocks.iter(), Reading { look, file: None })
    }

    /// The text of a `.txt` file (module docs).
    pub fn to_plain_text_file(&self) -> String {
        let numbers = self.note_markers();
        let shown = self.without_hidden_text();
        let look = self.hidden_text();
        let file = |own| {
            let numbers = &numbers;
            let file = Some(TextFile { numbers, own });
            Reading { look, file }
        };
        let mut out = lines(shown.blocks.iter(), file(""));
        let references = self.note_references();
        for kind in [NoteKind::Footnote, NoteKind::Endnote] {
            let mut seen = HashSet::new();
            let mut gap = "\n\n";
            for anchor in references.iter().map(|r| r.anchor) {
                if anchor.kind != kind || !seen.insert(anchor) {
                    continue;
                }
                let Some(story) = shown.note_story(anchor) else {
                    continue;
                };
                /* Empty: the mark is the author's own and part of the text. */
                let own = numbers.get(&anchor).map_or("", String::as_str);
                out.push_str(std::mem::replace(&mut gap, "\n"));
                if !own.is_empty() && !story.body.iter().any(says_its_number) {
                    out.push_str(&format!("[{own}] "));
                }
                out.push_str(&lines(story.body.iter(), file(own)));
            }
        }
        out
    }
}

/// Whether the note's own number stands in `block` of its text.
fn says_its_number(block: &Block) -> bool {
    let own = |o: &InlineObject| matches!(o.kind, InlineKind::NoteSelfRef { .. });
    let paragraph = block.as_paragraph();
    paragraph.is_some_and(|p| p.inline_objects.iter().any(own))
}

/// What a text file says that the short reading does not.
#[derive(Clone, Copy)]
struct TextFile<'a> {
    /// The number of every note.
    numbers: &'a HashMap<NoteAnchor, String>,
    /// Inside a note: its own.
    own: &'a str,
}

/// How the text is read.
#[derive(Clone, Copy)]
struct Reading<'a> {
    /// Issue #766 — what its characters show, in the place it stands in.
    look: HiddenText<'a>,
    file: Option<TextFile<'a>>,
}

/// `blocks`, each paragraph and each row a line.
fn lines<'b>(blocks: impl Iterator<Item = &'b Block>, reading: Reading<'_>) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                push_paragraph(p, reading, &mut out);
                out.push('\n');
            }
            Block::Table(t) => push_table(t, reading, &mut out),
        }
    }
    /* The last line ends with the text. */
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

/// A paragraph without a line end behind it, behind its number in a file.
fn push_paragraph(p: &Paragraph, reading: Reading<'_>, out: &mut String) {
    let Reading { look, file } = reading;
    let marker = p.resolved_marker.as_deref().filter(|m| !m.is_empty());
    if let Some(marker) = marker.filter(|_| file.is_some()) {
        out.push_str(marker);
        out.push('\t');
    }
    let line = out.len();
    /* Issue #1038 — a line break is a new line. */
    let push = |lo: usize, hi: usize, out: &mut String| {
        let text = look.displayed(p, lo, hi);
        out.extend(text.chars().map(html_text::plain_char));
    };
    let mut boxes = Vec::new();
    /* The style of a table does not reach into a box in one of its cells. */
    let in_box = Reading {
        look: look.in_table_cell(None),
        file,
    };
    let mut cursor: usize = 0;
    for obj in &p.inline_objects {
        let at = snap_offset(&p.text, obj.at) as usize;
        if at > cursor {
            push(cursor, at, out);
        }
        /* Skip the 3-byte U+FFFC sentinel. Snapped (issue #115): an
        object offset that does not sit on its sentinel must not leave the
        cursor mid-scalar; never step backwards past `cursor` either. */
        cursor = cursor.max(snap_offset(&p.text, (at as u32).saturating_add(3)) as usize);
        match (&obj.kind, file) {
            (InlineKind::Image { .. }, None) if obj.stories().next().is_none() => {
                out.push_str("[image]");
            }
            (InlineKind::FootnoteRef { .. } | InlineKind::EndnoteRef { .. }, Some(file)) => {
                let number = ObjectText::Notes(file.numbers).of(&obj.kind);
                out.push_str(&number.unwrap_or_default());
            }
            (InlineKind::FootnoteRef { .. }, None) => out.push_str("[footnote]"),
            (InlineKind::EndnoteRef { .. }, None) => out.push_str("[endnote]"),
            (InlineKind::NoteSelfRef { .. }, Some(file)) if !file.own.is_empty() => {
                out.push_str(&format!("[{}]", file.own));
                if p.text[cursor..].starts_with(|c: char| !c.is_whitespace()) {
                    out.push(' ');
                }
            }
            (InlineKind::NoteSelfRef { .. }, _) => {}
            /* Issue #83 — a copy never loses the content of a text box; nor
            the texts of a drawing (#856). */
            (InlineKind::TextBox { .. } | InlineKind::Image { .. }, Some(_)) => {
                boxes.extend(obj.stories());
            }
            (InlineKind::TextBox { .. } | InlineKind::Image { .. }, None) => {
                for (i, b) in obj.stories().flat_map(|s| &s.body).enumerate() {
                    if let Block::Paragraph(sp) = b {
                        if i > 0 {
                            out.push('\n');
                        }
                        push_paragraph(sp, in_box, out);
                    }
                }
            }
            /* Issue #357 — a symbol flattens to its Unicode equivalent, a
            positional tab to a tab. */
            (InlineKind::Symbol { font, char }, _) => {
                out.push(run_content::symbol_char(font, char))
            }
            (InlineKind::PositionalTab { .. }, _) => out.push('\t'),
            (InlineKind::FormField { field }, _) => out.push_str(&field.shown_text()),
            (InlineKind::Math { formula }, _) => out.push_str(&formula.linear_text()),
            /* Issue #860 — decoration: no words of the text. */
            (InlineKind::Watermark(_) | InlineKind::HorizontalLine(_), _) => {}
        }
    }
    if cursor < p.text.len() {
        push(cursor, p.text.len(), out);
    }
    for story in boxes {
        if out.len() > line {
            out.push('\n');
        }
        out.push_str(&lines(story.body.iter(), in_box));
    }
}

/// A table: one line per row, its cells with tabs between them, on lines of
/// its own. `VMergeRole::Continue` cells give an empty column so the row width
/// matches the document grid.
fn push_table(t: &Table, reading: Reading<'_>, out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    let layers = reading.look.reading_layers(t);
    for (r, row) in t.rows.iter().enumerate() {
        for (i, cell) in row.cells.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            if cell.props.v_merge == VMergeRole::Continue {
                continue;
            }
            let layer = layers.as_ref().and_then(|l| l.layer(r, i));
            let here = Reading {
                look: reading.look.in_table_cell(layer),
                file: reading.file,
            };
            let mut text = String::new();
            for (i, b) in cell.blocks.iter().enumerate() {
                match b {
                    Block::Paragraph(p) => {
                        if i > 0 {
                            text.push('\n');
                        }
                        push_paragraph(p, here, &mut text);
                    }
                    Block::Table(inner) => push_table(inner, here, &mut text),
                }
            }
            /* Within a cell, breaks + tabs would break the row layout —
            collapse them to spaces. */
            out.extend(text.chars().map(|ch| match ch {
                '\n' | '\r' | '\t' | PAGE_BREAK => ' ',
                other => other,
            }));
        }
        out.push('\n');
    }
}
