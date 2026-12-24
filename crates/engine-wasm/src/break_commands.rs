//! Layout > Breaks by command: Word's page break (`Ctrl+Enter`), column break
//! (`Ctrl+Shift+Enter`), text wrapping break and section breaks. All but the
//! last are characters of the text (`engine::text_input`): they replace what
//! is selected, are recorded in review mode, and are one undo step.
//!
//! Body only, but for the text wrapping break, which goes where Shift+Enter
//! goes: a break in a table cell does nothing on Word's page (issue #256), and
//! Word for the web puts none there. The Breaks menu greys the entries in a
//! table; the refusals here are what a key press gets. Header / footer, note
//! and text-box stories are refused before, by `story_gate`.

use crate::{BridgeLogicalPos, Engine, SplitParagraph, clamp_pos, ordered, to_engine_pos};
use crate::{bridge_to_engine_path, engine_to_bridge_path};
use bridge::{AnnouncementPriority, ErrorKind, Event, SectionBreakKind};
use engine::text_input::{COLUMN_BREAK, LINE_BREAK};

impl Engine {
    /// What a break replaces, in document order: the selection, else the
    /// (empty) place an explicit `at` names, else the caret.
    fn break_range(
        &self,
        command: &str,
        at: Option<BridgeLogicalPos>,
    ) -> Result<(BridgeLogicalPos, BridgeLogicalPos), Box<Event>> {
        match (self.settled_selection(), at) {
            (Some(sel), _) if sel.anchor != sel.caret => Ok(ordered(sel.anchor, sel.caret)),
            (_, Some(at)) => {
                let at = self.with_selection_doc(|d| clamp_pos(d, at));
                Ok((at.clone(), at))
            }
            (Some(sel), None) => Ok((sel.anchor, sel.caret)),
            (None, None) => Err(Box::new(Event::error_kind(
                ErrorKind::NoSelection,
                format!("{command}: no caret (pass `at` or set a selection first)"),
            ))),
        }
    }

    /// [`Self::break_range`] in the body's text.
    fn body_break_range(
        &self,
        command: &str,
        at: Option<BridgeLogicalPos>,
    ) -> Result<(BridgeLogicalPos, BridgeLogicalPos), Box<Event>> {
        let (start, end) = self.break_range(command, at)?;
        if start.path.steps.len() != 1 {
            return Err(Box::new(Event::error_kind(
                ErrorKind::InTableCell,
                format!("{command}: a break inside a table cell is not supported"),
            )));
        }
        Ok((start, end))
    }

    /// `Command::InsertPageBreak` (issue #1041, Word's rule): Enter at the
    /// caret, and a paragraph that holds only the break between the halves
    /// ([`engine::DocumentTree::insert_page_break_behind`]). So formatting the
    /// new page leaves the old one alone.
    pub(crate) fn do_insert_page_break(&mut self, at: Option<BridgeLogicalPos>) -> Event {
        let evt = match self.page_broken(at) {
            Ok(split) => self.commit_split(split),
            Err(e) => *e,
        };
        self.break_inserted(evt, "Page break inserted")
    }

    /// The paragraph split, the page break in front of its second half.
    fn page_broken(&self, at: Option<BridgeLogicalPos>) -> Result<SplitParagraph, Box<Event>> {
        let (start, end) = self.body_break_range("InsertPageBreak", at)?;
        let (base, at) = self.paste_base("InsertPageBreak", &start, end)?;
        let split = self.split_paragraph_of(&base, &at);
        let head = bridge_to_engine_path(at.path);
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        Ok(SplitParagraph {
            doc: split.doc.insert_page_break_behind(&head, review),
            tail: engine::bump_last_block_index(&split.tail),
            ..split
        })
    }

    /// `Command::InsertColumnBreak` (issue #871): typed like a character, the
    /// text behind it goes on in the next column, in the same paragraph.
    pub(crate) fn do_insert_column_break(&mut self) -> Event {
        let text = String::from(COLUMN_BREAK);
        let armed = self.pending_format.clone();
        let typed = self
            .body_break_range("InsertColumnBreak", None)
            .and_then(|(start, end)| {
                self.typed_over(self.undo.current(), &start, end, &text, armed)
            });
        let evt = match typed {
            Ok((doc, at)) => {
                let behind = BridgeLogicalPos {
                    offset: at.offset + text.len() as u32,
                    path: at.path,
                };
                self.commit_edit(doc, behind)
            }
            Err(e) => *e,
        };
        self.break_inserted(evt, "Column break inserted")
    }

    /// `Command::InsertTextWrappingBreak` (issue #1077): Shift+Enter, and the
    /// text behind it goes on below the floating objects beside the line.
    pub(crate) fn do_insert_text_wrapping_break(&mut self) -> Event {
        let Some(caret) = self.settled_selection().map(|s| s.caret) else {
            return Event::error_kind(
                ErrorKind::NoSelection,
                "InsertTextWrappingBreak: no caret (set a selection first)",
            );
        };
        let text = String::from(LINE_BREAK);
        let evt = if self.equation_caret().is_some() {
            /* Nothing stands beside the lines of a formula. */
            self.do_insert_text_interactive(caret, text)
        } else {
            self.put_over_selection(caret, &|engine, doc, start, end| {
                let armed = engine.pending_format.clone();
                let (doc, at) = engine.typed_over(doc, start, end, &text, armed)?;
                let doc = doc.with_text_wrapping_break(&to_engine_pos(at.clone()));
                let offset = at.offset + text.len() as u32;
                Ok((doc, BridgeLogicalPos { offset, ..at }))
            })
        };
        self.break_inserted(evt, "Text wrapping break inserted")
    }

    fn break_inserted(&mut self, evt: Event, said: &str) -> Event {
        if !matches!(evt, Event::Error { .. }) {
            self.announce(AnnouncementPriority::Polite, said);
        }
        evt
    }

    /// `Command::InsertSectionBreak` (#40): the paragraph is split into two
    /// sections ([`engine::DocumentTree::insert_section_break_at`]); the caret
    /// lands at the start of the second one's first paragraph. With text
    /// selected the break goes in front of it and replaces nothing (Word's
    /// `Selection.InsertBreak`).
    pub(crate) fn do_insert_section_break(
        &mut self,
        at: Option<BridgeLogicalPos>,
        kind: SectionBreakKind,
    ) -> Event {
        let live = self.settled_selection();
        let live = live.map(|s| ordered(s.anchor, s.caret).0);
        let Some(at) = at.or(live) else {
            return Event::error_kind(
                ErrorKind::NoSelection,
                "InsertSectionBreak: no caret (pass `at` or set a selection first)",
            );
        };
        if at.path.steps.len() != 1 {
            return Event::error_kind(
                ErrorKind::InTableCell,
                "InsertSectionBreak: section breaks inside table cells are not supported",
            );
        }
        /* Issue #512 (found by the position audit) - the same shape as
        `InsertField`: `insert_section_break_at` returns the tree unchanged
        for a block that is not there, and the caret below bumps the RAW
        wire block index (`u32::MAX + 1` wrapped). The position goes through
        the shared boundary first: a missing block is refused
        `NotInParagraph` with nothing applied, the offset is snapped. */
        let at = match Self::resolve_edit_pos_in(self.undo.current(), "InsertSectionBreak", at) {
            Ok(p) => p,
            Err(e) => return *e,
        };
        let engine_kind = match kind {
            SectionBreakKind::NextPage => engine::SectionType::NextPage,
            SectionBreakKind::Continuous => engine::SectionType::Continuous,
            /* Issue #74 — authorable now: the paginator emits a blank
            filler page when the incoming page's parity mismatches. */
            SectionBreakKind::EvenPage => engine::SectionType::EvenPage,
            SectionBreakKind::OddPage => engine::SectionType::OddPage,
        };
        /* Issue #442 — with review mode on the new mark (the one carrying
        the break) is recorded as inserted. */
        let new_doc = if self.tracking_changes {
            self.undo.current().tracked_insert_section_break_at(
                to_engine_pos(at.clone()),
                engine_kind,
                &self.review_author,
                &self.current_review_date(),
            )
        } else {
            self.undo
                .current()
                .insert_section_break_at(to_engine_pos(at.clone()), engine_kind)
        };
        let next_path = engine::bump_last_block_index(&bridge_to_engine_path(at.path));
        let caret = BridgeLogicalPos {
            path: engine_to_bridge_path(next_path),
            offset: 0,
        };
        self.announce(
            AnnouncementPriority::Polite,
            match kind {
                SectionBreakKind::NextPage => "Section break (next page) inserted",
                SectionBreakKind::Continuous => "Section break (continuous) inserted",
                SectionBreakKind::EvenPage => "Section break (even page) inserted",
                SectionBreakKind::OddPage => "Section break (odd page) inserted",
            },
        );
        self.commit_edit(new_doc, caret)
    }
}
