//! Issue #294 — the paragraph that Enter at the end of a heading begins.
//!
//! A style may name the style of the paragraph behind it (`<w:next>`:
//! "Heading 1" is followed by "Normal"). Enter at the very END of such a
//! paragraph begins the new one in that style, and NOTHING the heading says
//! for itself goes along (measured in Word for the web and in Google Docs,
//! 2026-12-24): no alignment, indent, spacing, line spacing, border, shading
//! or tab stop, and of its letters no size, weight, colour, highlight or
//! character style. What stays is no look of the heading's:
//!
//! - the DIRECTION the heading was given itself: behind a right-to-left
//!   heading the text goes on from right to left (both editors);
//! - the list the heading was put into itself: the new paragraph is its next
//!   item, as in Google Docs (Word drops the number). A list only the
//!   heading's STYLE gives stays behind with the style (issue #630);
//! - the language and direction of its letters, and what is attached to its
//!   mark: a recorded change, the frame it stands in.
//!
//! A paragraph whose style names no other one (body text, "List Paragraph")
//! goes on as it was, formatting and all, and so do both halves of a split
//! anywhere but at the end.

use crate::hidden_text::VisibleText;
use crate::{DocumentTree, LogicalPos, ParaProperties, Paragraph, SpanStyle, StyleCascade};

impl DocumentTree {
    /// The style of the paragraph that Enter at `at` begins, when that is
    /// not the one of the paragraph it leaves: `at` is the end of what a
    /// reader sees of it (issue #857) and its style names another one that
    /// this document defines. `None`: the formatting goes on.
    pub fn next_style_at(&self, at: &LogicalPos) -> Option<String> {
        let p = self.paragraph_at_path(&at.path)?;
        let seen = self.hidden_on_screen().visible_at(self, &at.path, p);
        self.next_style_in(p, &seen, at.offset)
    }

    /// [`Self::next_style_at`] of byte `offset` in `p`, whose reader sees
    /// `seen`.
    pub(crate) fn next_style_in(
        &self,
        p: &Paragraph,
        seen: &VisibleText,
        offset: u32,
    ) -> Option<String> {
        if seen.past_hidden_tail(p.snap_offset(offset)) as usize != p.text.len() {
            return None;
        }
        self.next_style_after(p.style_id.as_deref())
    }
}

impl Paragraph {
    /// The new paragraph of a split, begun in the style `next` (module
    /// docs). With `unmodeled` the children only its mark's recorded
    /// `<w:rPr>` spells go as well ([`Self::clear_unmodeled_mark`]). The
    /// caller re-stamps the list markers.
    pub(crate) fn begin_in_style(
        &mut self,
        next: String,
        cascade: &StyleCascade<'_>,
        defaults: &ParaProperties,
        unmodeled: bool,
    ) {
        let in_a_list = self
            .direct_list_binding()
            .filter(|n| n.num_id.is_some_and(|id| id != 0));
        let own = self.attached_to(ParaProperties {
            direction: self.direct_overrides.direction,
            list_item: in_a_list,
            ..ParaProperties::default()
        });
        self.take_properties(cascade, defaults, Some(next), own);
        if let Some(mark) = &mut self.mark_style {
            **mark = SpanStyle {
                highlight: None,
                bg_color: None,
                ..crate::clear_format::cleared_run(mark)
            };
        }
        if unmodeled {
            self.clear_unmodeled_mark();
        }
    }
}
