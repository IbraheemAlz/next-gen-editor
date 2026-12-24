//! Issue #1195 — whole paragraphs, selected as such, go with the mark of the
//! last one.
//!
//! Measured in Word for the web and in Google Docs on 2026-12-24: after a
//! triple-click, Delete and Backspace leave no empty line; one Ctrl+Z brings
//! the paragraph back, selected; what is typed over it keeps its mark; the
//! last paragraph of a document has nothing to go into and stays, empty.
//! After Home, Shift+End and Delete the two differ: Google Docs leaves the
//! empty line, and so do we ([`MarkSelection::by_paragraphs`] tells a
//! selection of paragraphs from one that only reaches the mark).

use super::*;

/// What a deletion does with the mark of the last paragraph selected.
enum LastMark {
    /// Its paragraph stays, empty.
    Stays,
    /// It goes with its paragraph: up to here, where the next one starts.
    UpTo(BridgeLogicalPos),
    /// It goes with its paragraph, from in front of a table.
    AboveTable,
}

impl Engine {
    fn last_mark(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> LastMark {
        let last = bridge_to_engine_path(end.path.clone());
        let Some((EnginePathStep::Block(at), container)) = last.steps.split_last() else {
            return LastMark::Stays;
        };
        let by_paragraphs = self
            .live_mark()
            .is_some_and(|m| m.by_paragraphs && m.ends.0 == *start && m.ends.1 == *end);
        /* Not measured: a mark that ends a section, or a content control. It
        stays, and with it what hangs on it. */
        let hangs = |p: &engine::Paragraph| {
            let closes = |f: &engine::BodyFragment| matches!(f, engine::BodyFragment::Close { .. });
            p.section_end.is_some() || p.body_xml.iter().flat_map(|b| &b.after).any(closes)
        };
        if !by_paragraphs
            || self.cell_rect_for(start, end).is_some()
            || content_controls::clear_placeholder(doc, start, end).is_some()
            || doc.paragraph_at_path(&last).is_none_or(hangs)
        {
            return LastMark::Stays;
        }
        let beside = |n: u32| {
            let mut steps = container.to_vec();
            steps.push(EnginePathStep::Block(n));
            EngineBlockPath { steps }
        };
        let next = beside(at.saturating_add(1));
        let first = bridge_to_engine_path(start.path.clone());
        if doc.paragraph_at_path(&next).is_some() {
            LastMark::UpTo(to_bridge_pos(EnginePos::new(next, 0)))
        } else if start.offset == 0
            && first
                .steps
                .split_last()
                .is_some_and(|(_, c)| c == container)
            && doc.next_table_first_paragraph(&last).is_some()
        {
            LastMark::AboveTable
        } else {
            LastMark::Stays
        }
    }

    /// Whether Delete, Backspace and Cut over `[start, end]` of `doc` take the
    /// last paragraph's mark along.
    pub(super) fn takes_last_mark(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> bool {
        !matches!(self.last_mark(doc, start, end), LastMark::Stays)
    }

    /// How far what Cut takes with `[start, end]` goes: to the next paragraph
    /// where the last mark goes along.
    pub(super) fn end_with_mark(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> BridgeLogicalPos {
        match self.last_mark(doc, start, end) {
            LastMark::UpTo(next) => next,
            LastMark::Stays | LastMark::AboveTable => end.clone(),
        }
    }

    /// [`Self::delete_range_or_mark`], and the last paragraph's mark with it
    /// where whole paragraphs are selected: what Delete (`forward`),
    /// Backspace and Cut do with the selection `[start, end]` (ordered) of
    /// `doc`, the body or the active story. What REPLACES the selection never
    /// comes here: the mark stays then.
    pub(super) fn delete_selection_or_mark(
        &self,
        doc: &DocumentTree,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        forward: bool,
    ) -> Result<(DocumentTree, BridgeLogicalPos), Box<Event>> {
        match self.last_mark(doc, start, end) {
            LastMark::Stays => self.delete_range_or_mark(doc, start, end, forward),
            LastMark::UpTo(next) => self.delete_range_or_mark(doc, start, &next, forward),
            LastMark::AboveTable => {
                let (doc, caret) = self.delete_range_or_mark(doc, start, end, forward)?;
                Ok(self
                    .without_mark_above_table(&doc, &caret)
                    .unwrap_or((doc, caret)))
            }
        }
    }

    /// The emptied paragraph the caret is in, right above a table, goes; in
    /// review mode its struck text stays to be seen, and its mark is struck
    /// too.
    fn without_mark_above_table(
        &self,
        doc: &DocumentTree,
        caret: &BridgeLogicalPos,
    ) -> Option<(DocumentTree, BridgeLogicalPos)> {
        let para = bridge_to_engine_path(caret.path.clone());
        if let Some(gone) = self.remove_paragraph_above_table(doc, &para) {
            return Some(gone);
        }
        let struck = |r: &engine::Revision| {
            matches!(
                r.kind,
                engine::RevisionKind::Delete | engine::RevisionKind::MoveFrom
            )
        };
        if doc
            .paragraph_at_path(&para)?
            .mark_revisions
            .iter()
            .any(struck)
        {
            return None;
        }
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref())?;
        Some((
            doc.with_mark_recorded_deleted(&para, review)?,
            caret.clone(),
        ))
    }
}
