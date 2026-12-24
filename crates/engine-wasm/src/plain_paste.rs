//! `Command::PastePlain` — text without formatting, in the body and in every
//! story (issues #1094 / #309 / #1124).
//!
//! One line is typed text. Several lines are paragraphs like the one they go
//! into, and all of them look like text typed at the place they are pasted at,
//! formatting armed for typing included: Word's "Keep Text Only" as it is
//! documented.

use super::*;

/// What an edit makes of a document with something in the place of its range
/// `[start, end)`, and where the caret stands then.
pub(crate) type PutOver<'a> = &'a dyn Fn(
    &Engine,
    &DocumentTree,
    &BridgeLogicalPos,
    BridgeLogicalPos,
) -> Result<(DocumentTree, BridgeLogicalPos), Box<Event>>;

impl Engine {
    /// Insert clipboard text at the caret, in place of a selection. A line end
    /// makes a paragraph.
    pub(crate) fn do_paste_plain(&mut self, text: String) -> Event {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = self.lines_for_control(text);
        /* Issue #789 — nothing to put in (every character was one a document
        cannot hold, and the door dropped it): the document and the selection
        stay, as for a rich paste without content. Going on would replace the
        selection by nothing, which deletes a selected picture. */
        if text.is_empty() {
            return self.selection_changed();
        }
        let at = self
            .selection
            .as_ref()
            .map_or_else(|| bpos_top(0, 0), |s| s.caret.clone());
        if !text.contains('\n') {
            return self.do_insert_text_interactive(at, text);
        }
        self.put_over_selection(at, &|e, doc, start, end| {
            e.lines_over(doc, start, end, &text)
        })
    }

    /// `doc` (the body, or the tree of the story being edited) with the lines
    /// of `text` in place of its range `[start, end)`, and the caret behind
    /// them.
    fn lines_over(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: BridgeLogicalPos,
        text: &str,
    ) -> Result<(DocumentTree, BridgeLogicalPos), Box<Event>> {
        /* Issue #605 — a double-clicked word's trailing separators stay
        before the next word, as for typing (`a\nb` over `two ` in
        `one two three` gives `one a` / `b three`). */
        let end = self.typing_replace_end(doc, start, end, text);
        let (from, to) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        /* Issue #561 — pasted where the range's start landed. */
        let (base, first) = self.replace_base("PastePlain", doc, start, end.clone())?;
        let mut look = self.look_of_typed(doc, start, end)?;
        let base = char_style::defined_for(&base, &mut look);
        /* Issue #731 — the lines decide their paragraphs' direction as if
        typed with Enter between them. */
        let direction = multiline_typed_direction(&base, &first, text);
        /* Issues #366 / #368 — with review mode on, every line is a tracked
        insertion and every line end an inserted paragraph mark. */
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let at = to_engine_pos(first.clone());
        let (pasted, caret) = base.paste_lines(at.clone(), text, Some(look), review);
        /* Issue #1120 — the first line belongs to the control it begins. */
        let len = text.split('\n').next().map_or(0, str::len);
        let pasted = doc.text_in_its_control(pasted, (&from, &to), &at, len as u32);
        let caret = to_bridge_pos(caret);
        let Some((line, direction)) = direction else {
            return Ok((pasted, caret));
        };
        /* Issue #662 — with review mode on the stamp is recorded. */
        let from = block_path_plus(&first.path, line);
        let turned = with_typed_direction(pasted, &from, &caret.path, Some(direction), review);
        Ok((turned, caret))
    }

    /// How text typed over `[start, end)` of `doc` looks: asked of the edit
    /// that typing is ([`Self::typed_over`]), so that a paste never differs
    /// from it. In a link that is the look of the text beside the link, which
    /// lines cut in two.
    fn look_of_typed(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: BridgeLogicalPos,
    ) -> Result<SpanStyle, Box<Event>> {
        let armed = self.pending_format.clone();
        let (typed, at) = self.typed_over(doc, start, end, "x", armed)?;
        let at = to_engine_pos(at);
        let look = typed
            .paragraph_at_path(&at.path)
            .map(|p| p.unlinked_style_at(at.offset, &typed.char_styles));
        Ok(look.unwrap_or_default())
    }
}
