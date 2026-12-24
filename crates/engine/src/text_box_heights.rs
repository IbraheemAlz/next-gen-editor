//! Issue #163 - the text boxes that are as high as their text: Word's "Resize
//! shape to fit text", `<a:spAutoFit/>` or VML's `mso-fit-shape-to-text:t`.
//!
//! The height is a result of the layout, so no command writes it: the model
//! keeps what the file said, the layout measures the box (engine-wasm
//! `text_box_fit`), and a save puts what it measured into the copy it writes.

use crate::nesting::for_each_paragraph_nested;
use crate::{Block, DocumentTree, InlineKind, InlineObject, Paragraph, TableRow};

/// What gives a box its height: the box, and how many boxes it stands in.
pub type MeasureBox<'a> = &'a mut dyn FnMut(&InlineObject, u32) -> Option<i64>;

impl InlineObject {
    /// `true` for a text box whose height follows its text. One of several
    /// shapes of a drawing does not: the drawing has a height of its own.
    pub fn fits_its_text(&self) -> bool {
        let several = |d: &crate::drawing::Drawing| d.shapes.len() > 1;
        matches!(&self.kind, InlineKind::TextBox { story, .. } if story.auto_fit)
            && !self.drawing.as_deref().is_some_and(several)
    }
}

impl DocumentTree {
    /// This document with the height `measure` answers for every box that fits
    /// its text and was changed here; the others keep what the file says.
    /// `None` when no height changes. The paragraphs around them keep their
    /// source bytes: the writer sees the new height by itself.
    pub fn with_text_box_heights(&self, measure: MeasureBox<'_>) -> Option<Self> {
        let mut out = self.clone();
        let mut changed = false;
        for (i, block) in self.blocks.iter().enumerate() {
            if holds_changed_box(block) {
                let mut block = block.clone();
                if settle(std::slice::from_mut(&mut block), 0, measure) {
                    out.blocks.set(i, block);
                    changed = true;
                }
            }
        }
        for (part, blocks) in [
            (&mut out.headers, &self.headers),
            (&mut out.footers, &self.footers),
        ] {
            for (rid, _) in blocks
                .iter()
                .filter(|(_, b)| b.iter().any(holds_changed_box))
            {
                if let Some(blocks) = part.get_mut(rid) {
                    changed |= settle(blocks, 0, measure);
                }
            }
        }
        for (notes, stories) in [
            (&mut out.footnote_stories, &self.footnote_stories),
            (&mut out.endnote_stories, &self.endnote_stories),
        ] {
            let holds = |s: &crate::NoteStory| s.body.iter().any(holds_changed_box);
            for (id, _) in stories.iter().filter(|(_, s)| holds(s)) {
                if let Some(story) = notes.get_mut(id) {
                    changed |= settle(&mut story.body, 0, measure);
                }
            }
        }
        changed.then_some(out)
    }
}

/// `true` when a box that was changed here stands in `block`. A change of a
/// nested box is one of every box around it.
fn holds_changed_box(block: &Block) -> bool {
    let mut found = false;
    for_each_paragraph_nested(std::iter::once(block), &mut |_, p| {
        found |= p.inline_objects.iter().any(changed_box);
    });
    found
}

fn changed_box(io: &InlineObject) -> bool {
    matches!(&io.kind, InlineKind::TextBox { story, .. } if story.dirty)
}

/// As deep as tables and boxes nest in the model (`crate::nesting`).
fn settle(blocks: &mut [Block], level: u32, measure: MeasureBox<'_>) -> bool {
    let mut changed = false;
    for block in blocks {
        match block {
            Block::Paragraph(p) => changed |= settle_paragraph(p, level, measure),
            Block::Table(t) => {
                /* A row taken to be changed is copied: only those that hold a
                changed box. */
                let holds = |r: &TableRow| {
                    r.cells
                        .iter()
                        .flat_map(|c| &c.blocks)
                        .any(holds_changed_box)
                };
                let rows = t.rows.iter().enumerate().filter(|(_, r)| holds(r));
                for i in rows.map(|(i, _)| i).collect::<Vec<_>>() {
                    for cell in t.rows.get_mut(i).into_iter().flat_map(|r| &mut r.cells) {
                        changed |= settle(&mut cell.blocks, level, measure);
                    }
                }
            }
        }
    }
    changed
}

fn settle_paragraph(p: &mut Paragraph, level: u32, measure: MeasureBox<'_>) -> bool {
    let mut changed = false;
    for io in p.inline_objects.iter_mut().filter(|io| changed_box(io)) {
        if let InlineKind::TextBox { story, .. } = &mut io.kind {
            changed |= settle(&mut story.body, level + 1, measure);
        }
        let shown = io.fits_its_text().then(|| measure(io, level)).flatten();
        if let (Some(shown), InlineKind::TextBox { height_emu, .. }) = (shown, &mut io.kind)
            && *height_emu != shown
        {
            *height_emu = shown;
            changed = true;
        }
    }
    changed
}
