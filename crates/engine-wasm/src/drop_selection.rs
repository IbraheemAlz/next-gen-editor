//! Issue #1239 — the selected text is dragged to another place with the mouse.
//!
//! It is a cut and a paste, in one step to undo: what Ctrl+X takes away goes,
//! what Ctrl+V makes of it comes, so comments, linked pictures, lists, notes
//! and content controls fare as they do there, in every story and in review
//! mode. Only the order is its own: the target is asked before anything is
//! taken, so one that refuses leaves the text where it is.

use super::*;

const COMMAND: &str = "DropSelection";

impl Engine {
    /// `Command::HitTestInPage` — pixel → logical position with the point in
    /// the page's LOCAL device pixels, and the caret a press there would place.
    pub(super) fn do_hit_test_in_page(&mut self, page: u32, at: BridgePoint) -> Event {
        let (pos, hint, side) = match self.hit_test_in_page_hinted(page, at) {
            Ok(hit) => hit,
            Err(e) => return *e,
        };
        let (place, hint) = self.in_front_of_page_break(pos.clone(), hint);
        let side = match place == pos {
            true => side,
            false => CaretAffinity::default(),
        };
        let lines = self.page_point_to_document(page, at);
        let caret = lines
            .and_then(|at| self.geometry_at_point(at))
            .ok()
            .map(|geom| {
                let drawn =
                    self.with_selection_doc(|d| CaretWalk::of(d).drawn(&geom, &place, side, hint));
                caret_rect_geom(
                    &geom,
                    &drawn,
                    self.caret_fallback_rect(),
                    CARET_WIDTH * self.scale(),
                    side,
                    hint,
                    |path| self.caret_mark_extents(path),
                )
            });
        Event::HitResult { pos, caret }
    }

    /// Where text let go at a point of the page goes in, a place of the stored
    /// document: where a press there puts the caret of the open story.
    fn drop_place(&mut self, page: u32, at: BridgePoint) -> Result<BridgeLogicalPos, Box<Event>> {
        let found = self.in_view_event(|e| match e.hit_test_in_page_hinted(page, at) {
            Ok((pos, hint, _)) => {
                let (pos, _) = e.in_front_of_page_break(pos, hint);
                Event::HitResult { pos, caret: None }
            }
            Err(e) => *e,
        });
        match found {
            Event::HitResult { pos, .. } => Ok(pos),
            refused => Err(Box::new(refused)),
        }
    }

    /// The ends of the selected text, in order. `None`: what is selected is no
    /// text to drag (cells, a picture, a part of a formula, the prompt or the
    /// box of a content control).
    fn dragged_text(&self) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let sel = self.selection.as_ref()?;
        if sel.kind != SelectionKind::Linear || self.composition.is_some() {
            return None;
        }
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let of_a_control = self.selected_placeholder(&self.selection_doc()).is_some()
            || self.check_box_at(&start, &end).is_some();
        (start != end && !of_a_control).then_some((start, end))
    }

    /// The lock that keeps the text of `[start, end]` where it is (nothing goes
    /// with `copy`), or keeps it out of `to`.
    fn drop_refusal(
        &self,
        (start, end): (&BridgeLogicalPos, &BridgeLogicalPos),
        to: &BridgeLogicalPos,
        copy: bool,
    ) -> Option<engine::content_control::ControlRefusal> {
        let doc = self.selection_doc();
        /* What a prompt is dropped on goes in its place. */
        let (lo, hi) = content_controls::widen_over_placeholders(&doc, to.clone(), to.clone());
        let ask = |lo: &BridgeLogicalPos, hi: &BridgeLogicalPos, inserts: bool| {
            let at = |p: &BridgeLogicalPos| to_engine_pos(p.clone());
            doc.control_refusal(&at(lo), &at(hi), inserts)
        };
        ask(&lo, &hi, true).or_else(|| if copy { None } else { ask(start, end, false) })
    }

    /// `Command::DropSelection`.
    pub(super) fn do_drop_selection(
        &mut self,
        page: u32,
        at: BridgePoint,
        copy: bool,
        to: Option<BridgeLogicalPos>,
    ) -> Event {
        self.dropped_at = None;
        let to = match to {
            Some(to) => self.with_selection_doc(|d| clamp_pos(d, to)),
            None => match self.drop_place(page, at) {
                Ok(to) => to,
                Err(e) => return *e,
            },
        };
        let Some((start, end)) = self.dragged_text() else {
            return self.selection_changed();
        };
        let doc = self.selection_doc();
        /* Behind the mark that goes along is no other place either. */
        let behind = self.end_with_mark(&doc, &start, &end);
        let not_after = |a: &BridgeLogicalPos, b: &BridgeLogicalPos| {
            let (first, _) = ordered(a.clone(), b.clone());
            first == *a
        };
        let touches = not_after(&start, &to) && not_after(&to, &behind);
        let at_an_edge = [&start, &end, &behind].contains(&&to);
        if touches && !(copy && at_an_edge) {
            return self.selection_changed();
        }
        /* The very text a cut takes along, with the mark, hidden text and the
        comments on it, and what its fields have stored. */
        let taken = self.in_view_event(|e| e.selection_payload(false, false));
        let Event::ClipboardPayload {
            html,
            own_html,
            cut_html,
            ..
        } = taken
        else {
            return taken;
        };
        let by_paragraphs = cut_html.is_some();
        let html = cut_html.or(own_html).unwrap_or(html);
        if html.is_empty() {
            return self.selection_changed();
        }
        if let Some(why) = self.drop_refusal((&start, &end), &to, copy) {
            return self.refuse_control_edit(COMMAND, None, why);
        }
        let before = (self.undo.clone(), self.selection.clone());
        let landed = match copy {
            true => to.clone(),
            false => match self.take_dragged(&doc, (&start, &end), &to) {
                Ok(landed) => landed,
                Err(e) => return *e,
            },
        };
        let taken_at = self.undo.revision();
        if !copy {
            /* The same step. */
            self.undo.coalesce_next_push();
        }
        self.store_selection(landed.clone(), landed, None);
        let from = self.selection.as_ref().map(|s| {
            let (from, _) = ordered(s.anchor.clone(), s.caret.clone());
            from
        });
        let reply = self.do_paste_html(html, Vec::new());
        if self.undo.revision() == taken_at {
            /* Nothing came in: nothing has gone. */
            let (undo, selection) = before;
            if !copy {
                self.undo.go_back_to(undo);
                self.dirty.invalidate(full_page_rect(self.scale()));
                let _ = self.maybe_repaint_result();
            }
            self.selection = selection;
            return match reply {
                Event::Error { .. } => reply,
                _ => self.selection_changed(),
            };
        }
        self.dropped_at = Some(to);
        if let Some(from) = from {
            self.select_dropped(from, by_paragraphs);
        }
        let skipped = match reply {
            Event::SelectionChanged {
                pictures_not_pasted,
                ..
            } => pictures_not_pasted,
            _ => Vec::new(),
        };
        with_pictures_not_pasted(self.selection_changed(), skipped)
    }

    /// Take the text of `[start, end]` out of `doc`, the open story, as a cut
    /// does, and answer where `to` is then.
    fn take_dragged(
        &mut self,
        doc: &DocumentTree,
        (start, end): (&BridgeLogicalPos, &BridgeLogicalPos),
        to: &BridgeLogicalPos,
    ) -> Result<BridgeLogicalPos, Box<Event>> {
        let aboard = doc.with_places_aboard(&[to_engine_pos(to.clone())]);
        let (cut, caret) = self.delete_selection_or_mark(&aboard, start, end, false)?;
        let (mut cut, placed) = self.settle_controls(doc, cut, &caret);
        let Some(landed) = cut.land_places(1, doc).and_then(|at| at.into_iter().next()) else {
            return Err(Box::new(self.selection_changed()));
        };
        let (anchor, caret) = placed.unwrap_or_else(|| (caret.clone(), caret));
        let before = self.undo.revision();
        let reply = self.commit_in_selection_doc(cut, anchor, caret);
        /* A replay has no page to answer with. */
        match self.undo.revision() == before {
            true => Err(Box::new(reply)),
            false => Ok(to_bridge_pos(landed)),
        }
    }

    /// Select what was put in at `from` with the caret behind it now.
    fn select_dropped(&mut self, from: BridgeLogicalPos, by_paragraphs: bool) {
        let Some(caret) = self.selection.as_ref().map(|s| s.caret.clone()) else {
            return;
        };
        let (from, whole) = self.with_selection_doc(|d| {
            let from = clamp_pos(d, from);
            /* Whole paragraphs, in front of another one: to the end of the
            last of them, their mark with it. */
            let last = (by_paragraphs && from.offset == 0 && caret.offset == 0)
                .then(|| end_in_front_of(d, &caret))
                .flatten();
            (from, last)
        });
        let by_paragraphs = whole.is_some();
        self.store_selection(from, whole.unwrap_or(caret), None);
        if by_paragraphs {
            self.note_mark(true);
        }
    }

    /// The journal's entry of a drop: with the place it found, which a replay
    /// has no page to look for.
    pub(crate) fn drop_journal_entry(&self, cmd: &Command) -> Option<Command> {
        let Command::DropSelection { page, at, copy, .. } = cmd else {
            return None;
        };
        Some(Command::DropSelection {
            page: *page,
            at: *at,
            copy: *copy,
            to: Some(self.dropped_at.clone()?),
        })
    }
}

/// The end of the paragraph in front of the one `at` is in, in one container.
fn end_in_front_of(doc: &DocumentTree, at: &BridgeLogicalPos) -> Option<BridgeLogicalPos> {
    let mut path = bridge_to_engine_path(at.path.clone());
    let Some(EnginePathStep::Block(n)) = path.steps.last_mut() else {
        return None;
    };
    *n = n.checked_sub(1)?;
    let end = doc.paragraph_at_path(&path)?.text.len() as u32;
    Some(to_bridge_pos(EnginePos::new(path, end)))
}
