//! Issue #801 — the CHARACTER style commands: `Command::ApplyCharacterStyle`,
//! `Command::ApplyStyle` over part of a paragraph (a linked style acts through
//! its character half) and `Command::ModifyStyle` on a character style.
//!
//! A character style on text is run formatting: a patch that sets nothing but
//! `SpanStyle::char_style` (`SpanStyle::char_style_patch`), put there by the
//! path of every formatting command (`Engine::format_text`: cells, a
//! rectangle, paragraph marks, stories, review mode, a caret's typing style,
//! one undo step). Only its DEFINITION is special: text names a style, and the
//! document has to define it ([`defined_for`]).

use std::borrow::Cow;

use super::*;

/// `doc` — the body, or a story's tree — able to take the formatting `patch`:
/// when the patch names a character style `doc` does not define and Word
/// knows, the tree with that definition, the patch then naming it by the id
/// the document has for it. Every place that puts formatting on text or reads
/// what armed formatting will look like goes through here, so a built-in style
/// enters the document exactly when text takes it.
pub(crate) fn defined_for<'a>(
    doc: &'a DocumentTree,
    patch: &mut SpanStyle,
) -> Cow<'a, DocumentTree> {
    let Some(id) = patch.char_style.as_deref().filter(|id| !id.is_empty()) else {
        return Cow::Borrowed(doc);
    };
    if doc.char_styles.contains_key(id) {
        return Cow::Borrowed(doc);
    }
    let (defined, id) = doc.with_char_style_for(id);
    if !defined.char_styles.contains_key(&id) {
        return Cow::Borrowed(doc);
    }
    patch.char_style = Some(id);
    Cow::Owned(defined)
}

impl Engine {
    /// `Command::ApplyCharacterStyle` — see the module docs. The document's
    /// default character style is "none": no text names it.
    pub(crate) fn do_apply_character_style(
        &mut self,
        range: Option<BridgeLogicalRange>,
        style_id: Option<String>,
    ) -> Event {
        let (id, label) = match style_id.as_deref() {
            None => (None, None),
            Some(wanted) => {
                let (defined, id) = self.undo.current().with_char_style_for(wanted);
                let Some(style) = defined.char_styles.get(&id) else {
                    return Event::error_kind(
                        bridge::ErrorKind::NoSuchTarget,
                        format!("ApplyCharacterStyle: unknown character style id {wanted}"),
                    );
                };
                if style.is_default {
                    (None, None)
                } else {
                    let name = engine::style_display_name(&id, &style.name);
                    (Some(id), Some(name))
                }
            }
        };
        let reply = self.apply_char_style("ApplyCharacterStyle", range, id.as_deref());
        if !matches!(reply, Event::Error { .. }) {
            let message = label.map_or_else(
                || "Cleared character style".to_owned(),
                |name| format!("Applied style {name}"),
            );
            self.announce(AnnouncementPriority::Polite, message);
        }
        reply
    }

    /// Put the text of `range` (`None`: the live selection) in the character
    /// style `id`, or in none.
    fn apply_char_style(
        &mut self,
        cmd: &str,
        range: Option<BridgeLogicalRange>,
        id: Option<&str>,
    ) -> Event {
        let default_size = self.layout_cfg.as_ref().map_or(16.0, |c| c.px_size);
        self.format_text(cmd, range, SpanStyle::char_style_patch(id), |range| {
            Event::FormattingChanged {
                range,
                attrs: resolved_attrs(&TextAttrsPatch::default(), default_size),
            }
        })
    }

    /// Whether `[start, end)` is a part of one paragraph's text: no caret, no
    /// picture alone (issue #903), no whole paragraph and no cells.
    pub(crate) fn part_of_paragraph(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> bool {
        start.path == end.path
            && self.cell_rect_for(start, end).is_none()
            && self
                .with_selection_doc(|doc| {
                    let p = doc.paragraph_at_path(&bridge_to_engine_path(start.path.clone()))?;
                    let (lo, hi) = (p.snap_offset(start.offset), p.snap_offset(end.offset));
                    let whole = lo == 0 && hi as usize == p.text.len();
                    Some(lo < hi && !whole && !object_selection::is_one_object(doc, start, end))
                })
                .unwrap_or(false)
    }

    /// Word's rule for a LINKED paragraph style (`<w:link>`: every heading)
    /// applied to part of one paragraph's text: it formats just that text,
    /// through its character half. In a paragraph that already is in the style
    /// the text needs no half of it — it goes back to the paragraph's look.
    /// `None`: `[start, end)` is no part of a paragraph, or the style has no
    /// character half — the paragraphs take the style.
    pub(crate) fn apply_linked_half(
        &mut self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        style_id: Option<&str>,
    ) -> Option<Event> {
        let style_id = style_id?;
        if !self.part_of_paragraph(start, end) {
            return None;
        }
        let half = self.with_selection_doc(|doc| {
            let p = doc.paragraph_at_path(&bridge_to_engine_path(start.path.clone()))?;
            let (defined, half) = doc.with_character_half(style_id)?;
            let in_it = p.style_id.is_some() && defined.char_styles[&half].link == p.style_id;
            Some((!in_it).then_some(half))
        })?;
        let range = BridgeLogicalRange {
            start: start.clone(),
            end: end.clone(),
        };
        let reply = self.apply_char_style("ApplyStyle", Some(range), half.as_deref());
        if !matches!(reply, Event::Error { .. }) {
            self.announce(
                AnnouncementPriority::Polite,
                format!("Applied style {style_id}"),
            );
        }
        Some(reply)
    }

    /// Formatting armed for typing (Backlog #11): `patch` over what is already
    /// armed at the caret.
    pub(crate) fn arm_typing_format(&mut self, patch: SpanStyle) {
        self.pending_format.get_or_insert_default().arm(patch);
    }
}

/// Sticky formatting (Backlog #11, issue #296): `armed` over the `len` bytes
/// of text just put in at `start` of `doc`, the body or a story's tree.
pub(crate) fn with_typing_format(
    doc: DocumentTree,
    start: &BridgeLogicalPos,
    len: usize,
    armed: Option<TypingFormat>,
) -> DocumentTree {
    let Some(mut armed) = armed else {
        return doc;
    };
    let from = to_engine_pos(start.clone());
    /* Issue #512 audit: `start` is the live selection's start (every selection
    store is clamped) or a `clamp_pos`'d position, never a raw wire offset, so
    the add cannot wrap. */
    let end = from.offset + len as u32;
    defined_for(&doc, &mut armed.patch).with_typing_format(&from, end, &armed)
}
