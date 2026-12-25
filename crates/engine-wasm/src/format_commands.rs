//! Issues #847 / #848 — Word's everyday formatting tools: Clear All
//! Formatting, the Format Painter, Change Case, and what the formatting
//! keys do ([`bridge::SelectionFormat`]).
//!
//! Every one acts on the engine's LIVE selection (a key pressed right after
//! typing never reads the shell's lagging mirror), resolves it once — a
//! linear range or a cell rectangle, in the body or the edited story — and
//! ends in [`Engine::commit_format`]: one undo step, or none when the model
//! answers that nothing changed. The rules are the model's
//! (`engine::{clear_format, format_painter, change_case, format_steps}`).

use engine::{AlignTo, CopiedFormat, FontSizeStep, LetterCase, RangeTarget, ReviewStamp};

use super::*;

pub(crate) type Span = (BridgeLogicalPos, BridgeLogicalPos);

pub(crate) fn no_selection(command: &str) -> Event {
    Event::error_kind(
        bridge::ErrorKind::NoSelection,
        format!("{command}: no active selection"),
    )
}

impl Engine {
    /// The live selection's ends, in document order.
    pub(crate) fn live_span(&self) -> Option<Span> {
        let sel = self.selection.as_ref()?;
        Some(ordered(sel.anchor.clone(), sel.caret.clone()))
    }

    /// The tree the selection addresses, owned: the body or the edited
    /// story's. `None` when that story is gone.
    pub(crate) fn format_doc(&self) -> Option<DocumentTree> {
        if self.story_active() {
            self.story_doc()
        } else {
            Some(self.undo.current().clone())
        }
    }

    /// Run `edit` with who records what it changes: `None` with review mode
    /// off.
    pub(crate) fn with_review<R>(&self, edit: impl FnOnce(Option<ReviewStamp<'_>>) -> R) -> R {
        let date = self.tracking_changes.then(|| self.current_review_date());
        edit(self.review_stamp(date.as_deref()))
    }

    /// What layout falls back to for text no level sizes or names a font
    /// for. During a recovery's replay there is no layout config: the
    /// shell's own, which is what it boots with.
    pub(crate) fn default_text_look(&self) -> SpanStyle {
        let (id, size) = match &self.layout_cfg {
            Some(cfg) => (cfg.font_id.as_str(), cfg.px_size),
            None => (SHELL_SEED_FONT_ID, SHELL_PX_SIZE),
        };
        let font = self.picked_family(id);
        SpanStyle {
            font_size: Some(size),
            font_size_cs: Some(size),
            font_family: font.clone(),
            font_family_cs: font,
            ..SpanStyle::default()
        }
    }

    /// Commit `changed` (over [`Self::format_doc`]) as one undo step, the
    /// selection kept; `None`: nothing changed, nothing happens.
    pub(crate) fn commit_format(
        &mut self,
        changed: Option<DocumentTree>,
        announcement: &str,
    ) -> Event {
        if self.story_active() {
            let Some(caret) = self.selection.as_ref().map(|s| s.caret.clone()) else {
                return no_selection("format");
            };
            let before = self.undo.revision();
            let reply = self.story_mutate_changed(move |_| changed, caret, true);
            return self.said_when_changed(before, announcement, reply);
        }
        if !self.push_edit_if_changed(changed) {
            return self.selection_changed();
        }
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.announce(AnnouncementPriority::Polite, announcement);
        self.selection_changed()
    }

    /// The `reply` of a command, and `what` it did said aloud: when the document
    /// is another one than at the revision `before`, and nothing went wrong.
    pub(crate) fn said_when_changed(&mut self, before: u64, what: &str, reply: Event) -> Event {
        if self.undo.revision() != before && !matches!(reply, Event::Error { .. }) {
            self.announce(AnnouncementPriority::Polite, what);
        }
        reply
    }

    /// Arm `patch` for the text typed next at the bare caret.
    fn arm_format(&mut self, patch: SpanStyle) -> Event {
        self.arm_typing_format(patch);
        self.selection_changed()
    }

    /// `Command::ClearFormatting`. A bare caret (issue #905, Word for the
    /// web): the button resets its paragraph, and of the characters the word
    /// it touches; Ctrl+Q resets the paragraph; Ctrl+Space, and the button
    /// too, let what is typed next start plain.
    pub(crate) fn do_clear_formatting(&mut self, scope: bridge::ClearFormattingScope) -> Event {
        use bridge::ClearFormattingScope as S;
        let Some((start, end)) = self.live_span() else {
            return no_selection("ClearFormatting");
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let collapsed = start == end && !self.holds_mark_alone(&start, &end);
        if collapsed && scope != S::Paragraph {
            self.arm_plain_typing(&start);
        }
        let Some(targets) = self.cleared_targets(&doc, scope) else {
            return no_selection("ClearFormatting");
        };
        let (scope, said) = match scope {
            S::All => (engine::ClearScope::All, "Formatting cleared"),
            S::Character => (
                engine::ClearScope::Character,
                "Character formatting cleared",
            ),
            S::Paragraph => (engine::ClearScope::Paragraph, "Paragraph formatting reset"),
        };
        let changed = self.with_review(|review| doc.try_clear_formatting(&targets, scope, review));
        self.commit_format(changed, said)
    }

    /// Clearing at the bare caret `at`: what is typed next starts from
    /// nothing (issue #902). Where typing already does, nothing is armed.
    fn arm_plain_typing(&mut self, at: &BridgeLogicalPos) {
        let own = self.caret_style(at, true).direct;
        let mut armed = self.pending_format.clone().unwrap_or_default();
        armed.arm_plain();
        let before = self.pending_format.replace(armed);
        if self.caret_style(at, true).direct == own {
            self.pending_format = before;
        }
    }

    /// `Command::CopyFormatting`.
    pub(crate) fn do_copy_formatting(&mut self) -> Event {
        let Some((start, end)) = self.live_span() else {
            return no_selection("CopyFormatting");
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let defaults = self.default_text_look();
        let copied = if start == end {
            let own = self.caret_style(&start, true).direct;
            doc.copy_caret_formatting(&to_engine_pos(start), own, &defaults)
        } else {
            doc.copy_formatting(&self.format_targets_in(&doc, &start, &end), &defaults)
        };
        if copied.is_some() {
            self.copied_format = copied;
            self.announce(AnnouncementPriority::Polite, "Formatting copied");
        }
        self.selection_changed()
    }

    /// `Command::PasteFormatting`.
    pub(crate) fn do_paste_formatting(&mut self) -> Event {
        if self.selection.is_none() {
            return no_selection("PasteFormatting");
        }
        let Some(copied) = self.copied_format.clone() else {
            return self.selection_changed();
        };
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let Some(targets) = self.painted_targets(&doc, &copied) else {
            return no_selection("PasteFormatting");
        };
        let defaults = self.default_text_look();
        let changed = self
            .with_review(|review| doc.try_paste_formatting(&targets, &copied, &defaults, review));
        self.commit_format(changed, "Formatting applied")
    }

    /// Does painting change paragraphs (the copied format has a paragraph's
    /// half)? The protection gate's question.
    pub(crate) fn paints_paragraphs(&self) -> bool {
        self.copied_format
            .as_ref()
            .is_some_and(CopiedFormat::has_paragraph)
    }

    /// The text of `doc` (the story being edited) `Command::ClearFormatting`
    /// is about: what is selected; at a bare caret its paragraph, of the
    /// characters the word there, and none for the characters alone.
    pub(crate) fn cleared_targets(
        &self,
        doc: &DocumentTree,
        scope: bridge::ClearFormattingScope,
    ) -> Option<Vec<RangeTarget>> {
        use bridge::ClearFormattingScope as S;
        let (start, end) = self.live_span()?;
        let collapsed = start == end && !self.holds_mark_alone(&start, &end);
        Some(match scope {
            _ if !collapsed => self.format_targets_in(doc, &start, &end),
            S::Character => Vec::new(),
            S::All => paragraph_with_word(doc, &start),
            S::Paragraph => whole_paragraph(doc, &start),
        })
    }

    /// The text of `doc` (the story being edited) `Command::PasteFormatting`
    /// gives the look of `copied`.
    pub(crate) fn painted_targets(
        &self,
        doc: &DocumentTree,
        copied: &CopiedFormat,
    ) -> Option<Vec<RangeTarget>> {
        let (start, end) = self.live_span()?;
        Some(if start == end {
            painted_at_caret(doc, &start, copied)
        } else {
            self.format_targets_in(doc, &start, &end)
        })
    }

    /// The text of `doc` (the story being edited) `Command::ChangeCase` is
    /// about: what is selected, else the word at the caret.
    pub(crate) fn case_targets(&self, doc: &DocumentTree) -> Option<Vec<RangeTarget>> {
        let (start, end) = self.live_span()?;
        Some(if start == end {
            word_at_caret(doc, &start).into_iter().collect()
        } else {
            self.format_targets_in(doc, &start, &end)
        })
    }

    /// `Command::ChangeCase`. The selection stays on the same letters,
    /// whatever length they changed to.
    pub(crate) fn do_change_case(&mut self, to: bridge::LetterCaseChange) -> Event {
        use bridge::LetterCaseChange as L;
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let Some(targets) = self.case_targets(&doc) else {
            return no_selection("ChangeCase");
        };
        let case = match to {
            L::Cycle => doc.next_letter_case(&targets),
            L::Sentence => Some(LetterCase::Sentence),
            L::Lower => Some(LetterCase::Lower),
            L::Upper => Some(LetterCase::Upper),
            L::EachWord => Some(LetterCase::EachWord),
            L::Toggle => Some(LetterCase::Toggle),
        };
        let changed = case.and_then(|case| {
            self.with_review(|review| doc.try_change_case(&targets, case, review))
        });
        let (Some(change), Some(sel)) = (changed, self.selection.clone()) else {
            return self.selection_changed();
        };
        let moved = |p: BridgeLogicalPos| to_bridge_pos(change.map(&to_engine_pos(p)));
        let marked = self.live_mark_selection().is_some();
        self.selection = Some(SelectionState {
            anchor: moved(sel.anchor),
            caret: moved(sel.caret),
            ..sel
        });
        if marked {
            self.note_selection_includes_its_mark();
        }
        self.commit_format(Some(change.doc), "Case changed")
    }

    /// `Command::FormatSelection`.
    pub(crate) fn do_format_selection(&mut self, op: bridge::SelectionFormat) -> Event {
        use bridge::SelectionFormat as F;
        use engine::numbering::ListSynthesisKind as Kind;
        let Some(span) = self.live_span() else {
            return no_selection("FormatSelection");
        };
        let space = |lines: f32| move |d: &DocumentTree, s, e| d.try_space_lines(s, e, lines);
        match op {
            F::AlignLeft => self.key_align(span, AlignTo::Left, "Aligned left"),
            F::AlignCenter => self.key_align(span, AlignTo::Center, "Centered"),
            F::AlignRight => self.key_align(span, AlignTo::Right, "Aligned right"),
            F::AlignJustify => self.key_align(span, AlignTo::Justify, "Justified"),
            F::IndentMore => self.key_indent(span, true, "Indent increased"),
            F::IndentLess => self.key_indent(span, false, "Indent decreased"),
            F::SpacingSingle => self.format_paragraphs(span, "Single spacing", space(1.0)),
            F::SpacingOneAndHalf => self.format_paragraphs(span, "1.5 line spacing", space(1.5)),
            F::SpacingDouble => self.format_paragraphs(span, "Double spacing", space(2.0)),
            F::BulletList => self.key_list(span, Kind::Bullet, "Bullet list"),
            F::NumberedList => self.key_list(span, Kind::Number, "Numbered list"),
            F::FontLarger => self.step_font_size(span, FontSizeStep::Larger),
            F::FontSmaller => self.step_font_size(span, FontSizeStep::Smaller),
            F::FontPointUp => self.step_font_size(span, FontSizeStep::PointUp),
            F::FontPointDown => self.step_font_size(span, FontSizeStep::PointDown),
        }
    }

    /// Fold the paragraph command `f` over the pieces of `span` (a cell
    /// rectangle's cells, else the range) and commit it.
    pub(crate) fn format_paragraphs(
        &mut self,
        (start, end): Span,
        said: &str,
        f: impl FnMut(&DocumentTree, EnginePos, EnginePos) -> Option<DocumentTree>,
    ) -> Event {
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let changed = self.fold_pieces_in(&doc, &start, &end, f);
        self.commit_format(changed, said)
    }

    /// An indent key. A caret in the first item of a list moves all of it, as
    /// Tab does. That changes what the list says of its levels, which nothing
    /// records: with review mode on the item itself goes a level on.
    fn key_indent(&mut self, span: Span, more: bool, said: &str) -> Event {
        let lists_move = span.0 == span.1 && !self.tracking_changes;
        self.format_paragraphs(span, said, |d, s, e| {
            match lists_move && d.step_moves_list(&s.path, more) {
                true => d.try_step_indent(s.clone(), s, more),
                false => d.try_step_items(s, e, more),
            }
        })
    }

    /// What a key that switches asks of the selection, on the page: a line
    /// there may be several paragraphs of the document, whose marks are
    /// struck, and looks like the first of them.
    fn asked_of_selection<T>(
        &mut self,
        ask: impl FnOnce(&DocumentTree, &[RangeTarget]) -> Option<T>,
    ) -> Option<T> {
        self.decide_on_page(
            |e| {
                let (start, end) = e.live_span()?;
                e.with_selection_doc(|d| ask(d, &e.format_targets_in(d, &start, &end)))
            },
            |_, _, answer| answer,
        )
    }

    /// An alignment key: aligned to `to`, or — every paragraph is already —
    /// back (`DocumentTree::align_key_back`). Asked once for the whole
    /// selection, so the cells of a rectangle change together.
    fn key_align(&mut self, span: Span, to: AlignTo, said: &str) -> Event {
        let back = self.asked_of_selection(|d, targets| d.align_key_back(targets, to));
        let Some(align) = back else {
            return self.format_paragraphs(span, said, |d, s, e| d.try_align_to(s, e, to));
        };
        let said = match align {
            engine::Alignment::Justify => "Justified",
            _ => "Aligned start",
        };
        self.format_paragraphs(span, said, |d, s, e| d.try_set_alignment(s, e, align))
    }

    /// A list key: the list on, or — every paragraph shows it already — off;
    /// below the first level of a list, that level of it (issue #1478).
    /// A rectangle's cells make one list (issue #689).
    fn key_list(
        &mut self,
        span: Span,
        kind: engine::numbering::ListSynthesisKind,
        said: &str,
    ) -> Event {
        if self.asked_of_selection(|d, targets| Some(d.shows_list(targets, kind))) == Some(true) {
            return self.format_paragraphs(span, "List cleared", |d, s, e| {
                d.try_clear_list_item_on_range(s, e)
            });
        }
        if let Some(reply) = self.list_button_below(&span, kind) {
            return reply;
        }
        let mut list = None;
        self.format_paragraphs(span, said, |d, s, e| {
            let (doc, num) = d.toggle_list_on_range_joining(s, e, kind, list);
            list = list.or(num);
            doc
        })
    }

    /// One size step; at a bare caret it is armed for the text typed next.
    fn step_font_size(&mut self, (start, end): Span, step: FontSizeStep) -> Event {
        let defaults = self.default_text_look();
        if start == end && !self.holds_mark_alone(&start, &end) {
            let look = self.caret_style(&start, true).full;
            let patch = step.sizes(&look, &defaults);
            return if patch == SpanStyle::default() {
                self.selection_changed()
            } else {
                self.arm_format(patch)
            };
        }
        let Some(doc) = self.format_doc() else {
            return self.story_vanished();
        };
        let targets = self.format_targets_in(&doc, &start, &end);
        let changed =
            self.with_review(|review| doc.try_step_font_size(&targets, step, &defaults, review));
        self.commit_format(changed, "Font size changed")
    }
}

/// The paragraph `at` stands in, whole.
pub(crate) fn whole_paragraph(doc: &DocumentTree, at: &BridgeLogicalPos) -> Vec<RangeTarget> {
    let path = bridge_to_engine_path(at.path.clone());
    doc.paragraph_at_path(&path)
        .map(|p| p.text.len() as u32)
        .map(|hi| RangeTarget {
            path,
            lo: 0,
            hi,
            mark: true,
        })
        .into_iter()
        .collect()
}

/// The word a bare caret at `at` stands in or touches: a word a reader sees,
/// the hidden text at its ends left out.
pub(crate) fn word_at_caret(doc: &DocumentTree, at: &BridgeLogicalPos) -> Option<RangeTarget> {
    let path = bridge_to_engine_path(at.path.clone());
    let para = doc.paragraph_at_path(&path)?;
    let seen = doc.hidden_on_screen().visible_at(doc, &path, para);
    let (lo, hi) = engine::words::bare_word_at(&seen.text, seen.to_visible(at.offset) as usize)?;
    let (lo, hi) = (
        seen.to_stored(lo as u32, SeamSide::After),
        seen.to_stored(hi as u32, SeamSide::Before),
    );
    Some(RangeTarget {
        path,
        lo,
        hi,
        mark: false,
    })
}

/// What Clear All Formatting is about at a bare caret (issue #905): the
/// paragraph, through its mark, and of its characters the word there.
fn paragraph_with_word(doc: &DocumentTree, at: &BridgeLogicalPos) -> Vec<RangeTarget> {
    let word = word_at_caret(doc, at).map_or((at.offset, at.offset), |w| (w.lo, w.hi));
    let mut paragraph = whole_paragraph(doc, at);
    for target in &mut paragraph {
        (target.lo, target.hi) = word;
    }
    paragraph
}

/// What a bare caret paints: its word; between words the paragraph, when
/// one was copied; an empty paragraph through its mark.
fn painted_at_caret(
    doc: &DocumentTree,
    at: &BridgeLogicalPos,
    copied: &CopiedFormat,
) -> Vec<RangeTarget> {
    if let Some(word) = word_at_caret(doc, at) {
        return vec![word];
    }
    let mut whole = whole_paragraph(doc, at);
    whole.retain_mut(|t| {
        let empty = t.hi == 0;
        (t.lo, t.hi, t.mark) = (at.offset, at.offset, empty);
        empty || copied.has_paragraph()
    });
    whole
}
