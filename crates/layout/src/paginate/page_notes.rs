//! Issue #235 — the notes of a page are as wide as the section it begins with.
//!
//! Where sections of different margins share a page, all notes on it and the
//! line over them stand in the margins of the first one, whatever section
//! refers to them (measured in Word for the web). So a section that joins a
//! page has its notes laid out twice: for that page, and for its own ones
//! behind it. A note that goes on there does so at the width of that page,
//! from the word it was cut at (not measured).

use super::*;
use crate::column_flow::{fragment_range, refit_with};

/// The notes of a document laid out at one width, and what stands below one
/// that goes on.
pub(super) type NoteTexts = (Arc<HashMap<NoteAnchor, NoteBody>>, Option<Arc<NoteBody>>);

/// Both as they are handed over.
type GivenNotes = (Arc<HashMap<NoteAnchor, NoteBody>>, Option<NoteBody>);

/// A notice with something in it.
pub(super) fn shown_notice(notice: Option<NoteBody>) -> Option<Arc<NoteBody>> {
    notice.filter(|n| !n.is_empty()).map(Arc::new)
}

impl Paginator<'_> {
    /// How wide the text area of the page being filled is.
    pub fn page_text_width(&self) -> f32 {
        let g = &self.geometry;
        g.width - g.margins.left - g.margins.right
    }

    /// The notes of the active section laid out for its own pages, from the
    /// next one on. `None`: the ones it has ([`Self::set_note_bodies`]) are as
    /// wide.
    pub fn set_own_note_bodies(&mut self, own: Option<GivenNotes>) {
        self.next_notes = own.map(|(bodies, notice)| (bodies, shown_notice(notice)));
    }

    /// The page being opened is the active section's own, and so are its
    /// notes, with those that wait for it.
    pub(super) fn take_own_notes(&mut self) {
        let Some((bodies, notice)) = self.next_notes.take() else {
            return;
        };
        self.note_bodies = bodies;
        self.continuation_notice = notice;
        let mut waiting = std::mem::take(&mut self.footnote_carry);
        for note in &mut waiting {
            if let Some(blocks) = self.laid_out_anew(note) {
                note.blocks = blocks;
                note.columns = self.own_note_columns();
            }
        }
        self.footnote_carry = waiting;
    }

    /// What is left of `note` at the width of the notes in force. `None` when
    /// it goes on inside a table, whose rows stay as they are.
    fn laid_out_anew(&self, note: &NoteCarry) -> Option<Vec<LayoutBlock>> {
        let whole = self.note_bodies.get(&note.anchor)?;
        if !note.continued {
            return Some(whole.clone());
        }
        let at = note.first_block_index;
        let mut blocks = whole.get(at as usize..)?.to_vec();
        let (Some(LayoutBlock::Paragraph(rest)), Some(LayoutBlock::Paragraph(all))) =
            (note.blocks.first(), blocks.first_mut())
        else {
            return None;
        };
        if fragment_range(rest) != fragment_range(all) {
            let (reflow, width) = (self.reflow?, all.size.width);
            let lay = |range| reflow.relayout_note(note.anchor, at, range, width);
            *all = refit_with(rest, width, lay)?;
        }
        restack_blocks(&mut blocks, self.gap_rule);
        Some(blocks)
    }
}
