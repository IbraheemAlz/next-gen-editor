//! Issue #893 — a typed web or mail address becomes a link when the keystroke
//! behind it ends it ([`engine::DocumentTree::address_ended_at`] is the rule).
//!
//! The keystroke is one undo step (or part of its typing burst) and the link
//! the next, so one Ctrl+Z gives the plain text back. Both follow from the
//! command and the document alone, so a replay of the event log makes them
//! again. A paste is no typing: only one typed character, or Enter, asks.

use super::*;

/// An address about to be ended, in the story the caret is in.
pub(crate) struct EndedAddress {
    scope: engine::LinkScope,
    url: String,
    /// Its text, to know it again once the keystroke is in.
    text: String,
}

impl Engine {
    /// The address `cmd` ends. Asked before `cmd` runs, about what stands in
    /// front of the caret (or of the text it types over): that part of the
    /// paragraph keeps its place.
    pub(crate) fn address_ended_by(&self, cmd: &Command) -> Option<EndedAddress> {
        let typed = match cmd {
            Command::SplitParagraph { .. } => '\n',
            Command::InsertText { text, .. } => {
                let mut chars = text.chars();
                chars.next().filter(|_| chars.next().is_none())?
            }
            _ => return None,
        };
        let selection = self
            .selection
            .as_ref()
            .filter(|s| s.kind == SelectionKind::Linear)?;
        let (start, _) = ordered(selection.anchor.clone(), selection.caret.clone());
        let reviewer = self.tracking_changes.then_some(self.review_author.as_str());
        let (scope, found, text) = self.with_selection_doc(|doc| {
            let at = to_engine_pos(start);
            let (scope, found) = doc.address_ended_at(&at, typed, reviewer)?;
            let text = doc.link_text(&scope)?;
            Some((scope, found, text))
        })?;
        Some(EndedAddress {
            scope,
            url: found.url,
            text,
        })
    }

    /// Make `address` a link, behind the keystroke that was answered with
    /// `typed`.
    pub(crate) fn link_typed_address(&mut self, address: EndedAddress, typed: Event) -> Event {
        let EndedAddress { scope, url, text } = address;
        let base = self.undo.current().clone();
        let tree = self.selection_doc();
        let edit = engine::LinkEdit {
            address: Some(&url),
            ..Default::default()
        };
        /* In review mode the address is this reviewer's own insertion, so the
        insertion is all there is to record. */
        let linked = (tree.link_text(&scope).as_ref() == Some(&text))
            .then(|| tree.try_set_link(&scope, edit, None))
            .flatten();
        let Some((linked, _)) = linked else {
            return typed;
        };
        let was = self.before_step(&Command::RemoveLink);
        let mut evt = self.commit_link_edit(&base, linked, None);
        self.record_undo_carets(was);
        self.mutation_seq += 1;
        if let Event::SelectionChanged { reveal_caret, .. } = &mut evt {
            *reveal_caret = true;
        }
        self.stamp_revisions(&mut evt);
        evt
    }
}
