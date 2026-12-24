//! Issues #861 / #763 — tell the shell which characters no loaded face draws.
//!
//! The symbols and emoji faces are not loaded at boot. The layout names
//! every character it had to paint as the visible stand-in
//! (`layout::take_missing_text`); the worker drains the new ones after each
//! command and broadcasts them as `Event::MissingGlyphs`. The shell's font
//! registry then loads the manifest face that declares them and repaints, or
//! tells the user that no font has them.
//!
//! A character is reported ONCE per set of loaded faces and per document: a
//! paragraph re-shaped on every keystroke must not repeat it, a face that
//! arrived without the glyph must (the shell then tries its next candidate),
//! and so must the next document.

use crate::Engine;
use bridge::Event;

impl Engine {
    /// A face arrived: the next [`Self::missing_glyphs_event`] names all the
    /// document is still missing, so a shell never keeps saying what a face
    /// has settled.
    pub(crate) fn forget_reported_glyphs(&mut self) {
        let _ = layout::take_missing_text();
        self.reported_missing = layout::MissingText::default();
        self.document_unread = true;
    }

    /// Another document is about to replace this one: it is read whole at the
    /// next [`Self::missing_glyphs_event`]. The layout cache is keyed by
    /// content, so a paragraph both documents hold would not be shaped (and
    /// named) again: it goes when it holds such a paragraph.
    pub(crate) fn begin_document_glyphs(&mut self) {
        if !self.reported_missing.is_empty() {
            self.layout_cache.get_mut().clear();
        }
        self.forget_reported_glyphs();
    }

    /// A paste can reach far below the pages that will be laid out for it.
    pub(crate) fn expect_far_glyphs(&mut self) {
        self.document_unread = true;
    }

    /// Name what the open document needs beyond the pages laid out so far.
    fn read_document_glyphs(&mut self) {
        if self.fonts.is_empty() || !std::mem::take(&mut self.document_unread) {
            return;
        }
        let primary = self.layout_cfg.as_ref().map_or("", |c| c.font_id.as_str());
        let stack = self.font_stack(primary);
        let mut seen = std::collections::HashSet::new();
        crate::font_substitution::visit_document(self.undo.current(), &mut |para, _| {
            let shown = para.displayed_slice_with_symbols(0, para.text.len(), false);
            /* Issue #862 — a check box is drawn, whatever faces there are. */
            layout::note_unseen_text(&layout::without_drawn_boxes(&shown), &stack, &mut seen);
            if let Some(marker) = &para.resolved_marker {
                layout::note_unseen_text(marker, &stack, &mut seen);
            }
        });
    }

    /// The characters named since the last call that were not reported yet.
    pub(crate) fn missing_glyphs_event(&mut self) -> Option<Event> {
        self.read_document_glyphs();
        let named = layout::take_missing_text();
        let mut fresh = |named: std::collections::BTreeSet<char>, emoji: bool| -> String {
            let reported = if emoji {
                &mut self.reported_missing.emoji
            } else {
                &mut self.reported_missing.text
            };
            named.into_iter().filter(|&c| reported.insert(c)).collect()
        };
        let text = fresh(named.text, false);
        let emoji = fresh(named.emoji, true);
        (!text.is_empty() || !emoji.is_empty()).then_some(Event::MissingGlyphs { text, emoji })
    }
}
