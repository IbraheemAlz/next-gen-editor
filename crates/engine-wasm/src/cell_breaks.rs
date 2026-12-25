//! Issue #256 — a page break inside a table cell does nothing, as on Word's
//! page: `before`, a page break, `after` stand on one line as `beforeafter`.
//!
//! The stored text keeps the break (U+000C), so it saves back as it was and
//! works again in a paragraph outside a table. What SHOWS a cell paragraph
//! reads its text through this module: the layout
//! (`StyleContext::cell_paragraph`, so the paragraph and table caches key it
//! too), the column widths and the accessibility tree.
//!
//! Issue #930 — in a header, a footer, a note and a text box ([`in_story`]) it
//! ends its line, as measured in Word: `before` / `after`, and the page goes on.

use crate::A11ySentinelMark;
use bridge::A11yObjectKind;
use engine::text_input::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK};
use std::borrow::Cow;

/// A place with no next page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// A table cell, wherever its table stands.
    Cell,
    /// A header, a footer, a note, a text box.
    Story,
}

/// `text` as `place` lays it out: a page break is [`layout::INERT_BREAK`] in a
/// cell and ends its line in a story, as a column break (issue #871) does in
/// both, each at the same byte. `None` when there is none.
pub(crate) fn laid_out(text: &str, place: Place) -> Option<String> {
    let as_laid = |c: char| match c {
        PAGE_BREAK if place == Place::Cell => layout::INERT_BREAK,
        PAGE_BREAK | COLUMN_BREAK => engine::run_content::CARRIAGE_RETURN,
        c => c,
    };
    text.contains([PAGE_BREAK, COLUMN_BREAK])
        .then(|| text.chars().map(as_laid).collect())
}

/// `para` of a header, a footer, a note or a text box as it is laid out.
pub(crate) fn in_story(para: &engine::Paragraph) -> Cow<'_, engine::Paragraph> {
    match laid_out(&para.text, Place::Story) {
        None => Cow::Borrowed(para),
        Some(text) => Cow::Owned(engine::Paragraph {
            text,
            ..para.clone()
        }),
    }
}

/// Issue #871 — the page and column breaks of `text` for a screen reader,
/// which says what they are: the characters themselves say nothing and join the
/// words on both sides.
pub(crate) fn marks(text: &str) -> impl Iterator<Item = A11ySentinelMark> + '_ {
    text.match_indices([PAGE_BREAK, COLUMN_BREAK])
        .map(|(at, c)| A11ySentinelMark {
            at: at as u32,
            text: String::new(),
            note_ref: None,
            object: Some(bridge::A11yObjectRef {
                kind: if c.starts_with(PAGE_BREAK) {
                    A11yObjectKind::PageBreak
                } else {
                    A11yObjectKind::ColumnBreak
                },
                id: String::new(),
                alt: None,
            }),
        })
}

/// The accessibility `nodes` of `place`: a page break in a cell is not there,
/// so the text on both sides of it is one run again; every other break is the
/// end of a line.
pub(crate) fn read_nodes(nodes: &mut [bridge::A11yNode], place: Place) {
    for node in nodes {
        let bridge::A11yNode::Paragraph(p) = node else {
            continue;
        };
        let mut runs: Vec<bridge::A11yRun> = Vec::with_capacity(p.runs.len());
        let mut behind_break = false;
        for mut run in std::mem::take(&mut p.runs) {
            match run.object.as_ref().map(|o| o.kind) {
                Some(A11yObjectKind::PageBreak) if place == Place::Cell => {
                    behind_break = true;
                    continue;
                }
                Some(A11yObjectKind::PageBreak | A11yObjectKind::ColumnBreak) => {
                    run.object = None;
                    run.text = LINE_BREAK.to_string();
                }
                _ => {}
            }
            match runs.last_mut() {
                Some(last) if behind_break && reads_on(last, &run) => last.text += &run.text,
                _ => runs.push(run),
            }
            behind_break = false;
        }
        p.runs = runs;
    }
}

/// Whether `b` is text that looks like the text `a`.
fn reads_on(a: &bridge::A11yRun, b: &bridge::A11yRun) -> bool {
    let is_text = |r: &bridge::A11yRun| r.object.is_none() && r.note_ref.is_none();
    let look = |r: &bridge::A11yRun| (r.bold, r.italic, r.underline);
    let facts = |r: &bridge::A11yRun| (r.link.clone(), r.change.clone(), r.comments.clone());
    let same = look(a) == look(b) && facts(a) == facts(b) && a.guide == b.guide;
    is_text(a) && is_text(b) && same
}
