//! What is put in at the caret takes the place of what is selected (issue
//! #1046): one rule for typed text, a field, a reference, a picture, a line,
//! a chart and an equation, in the body and in every story, with review mode
//! on or off.
//!
//! An edit asks [`Engine::cleared_place`] for the document without what is
//! replaced, puts its content in at [`Place::at`], and gives the result to
//! [`Engine::settled_in_place`]. Two of its rules nobody may leave out: over
//! the first words of a content control it is the control's content, not
//! something in front of the control (issue #1120), and it has the look of
//! what it replaces, over a prompt that of the control's own text.
//!
//! What goes BEHIND the selection does not come here: the number of a note
//! refers to the words, a text box and a shape float beside them.

use super::*;

/// A document, or the tree of a story, ready for what takes the place of
/// `[from, to)` of it.
pub(crate) struct Place {
    /// Without the replaced text; in review mode it is struck there.
    pub(crate) base: DocumentTree,
    /// Where in `base` the new content goes.
    pub(crate) at: BridgeLogicalPos,
    /// The replaced range, in the document before.
    pub(crate) from: EnginePos,
    pub(crate) to: EnginePos,
    /// The look of the first replaced character; `None`: the new content goes
    /// on like the text beside it.
    pub(crate) look: Option<ReplacedStyle>,
    /// Text comes into a paragraph of `base` that has none: the paragraph's
    /// mark follows it.
    first_text: bool,
}

/// An object as [`Engine::cleared_place`] reads it.
pub(crate) const OBJECT: &str = "\u{FFFC}";

impl Place {
    /// `after`, the base with `len` bytes put in at its place: they are the
    /// content of the control whose text they begin in `before`.
    pub(crate) fn in_its_control(
        &self,
        after: DocumentTree,
        before: &DocumentTree,
        len: usize,
    ) -> DocumentTree {
        let at = to_engine_pos(self.at.clone());
        before.text_in_its_control(after, (&self.from, &self.to), &at, len as u32)
    }
}

impl Engine {
    /// What goes when something is put in at `at`, and whether that is at the
    /// caret: the whole selection when `at` is one end of it, else nothing.
    pub(crate) fn replaced_at(
        &self,
        at: BridgeLogicalPos,
    ) -> ((BridgeLogicalPos, BridgeLogicalPos), bool) {
        match self.settled_selection().map(|s| ordered(s.anchor, s.caret)) {
            Some((start, end)) if at == start || at == end => ((start, end), true),
            _ => ((at.clone(), at), false),
        }
    }

    /// `doc`, the body or the tree of the story that is edited, without
    /// `[start, end)`, for something that reads `put` as text (an object is
    /// U+FFFC).
    pub(crate) fn cleared_place(
        &self,
        cmd: &str,
        doc: &DocumentTree,
        (start, end): (&BridgeLogicalPos, BridgeLogicalPos),
        put: &str,
    ) -> Result<Place, Box<Event>> {
        let end = self.typing_replace_end(doc, start, end, put);
        let replaced = replaced_text_style(doc, start, &end);
        let (from, to) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        let (base, at) = self.replace_base(cmd, doc, start, end)?;
        let on_page = || self.typing_look_on_page(&base, &to_engine_pos(at.clone()));
        Ok(Place {
            look: replaced.or_else(|| Some(on_page()?.into())),
            first_text: put != OBJECT && paragraph_is_empty(&base, &at),
            base,
            at,
            from,
            to,
        })
    }

    /// `after`, the base of `place` with `len` bytes put in at its place, as
    /// what stood there in `before`: in its control and with its look, what is
    /// `armed` for typing over that.
    pub(crate) fn settled_in_place(
        &self,
        after: DocumentTree,
        before: &DocumentTree,
        place: Place,
        len: usize,
        armed: Option<TypingFormat>,
    ) -> DocumentTree {
        let doc = place.in_its_control(after, before, len);
        let doc = restyle_replacement(doc, place.look, &place.at, len);
        /* Sticky formatting (Backlog #11, issue #296): the style armed at the
        caret goes over the inserted run. Typing does NOT disarm it — it
        stays armed across consecutive keystrokes so a whole typed run shares
        the style, and is dropped only when the caret moves. */
        let doc = char_style::with_typing_format(doc, &place.at, len, armed);
        if !place.first_text {
            return doc;
        }
        /* Issue #293 — text that goes into an empty paragraph formats its
        mark. Beside an object it says how text looks (issue #1238). */
        let date = self.tracking_changes.then(|| self.current_review_date());
        let paragraph = bridge_to_engine_path(place.at.path);
        doc.mark_follows_text(&paragraph, self.review_stamp(date.as_deref()))
    }
}
