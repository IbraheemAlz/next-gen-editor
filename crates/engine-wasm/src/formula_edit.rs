//! Issue #898 — the caret in a formula, and what the keys do there.
//!
//! The engine holds it as a kind of selection ([`SelectionKind::Equation`]):
//! the range covers the formula's one character and the kind says where in the
//! formula the caret is. So a command that knows nothing of formulas (a
//! colour, a comment, a caption) sees the formula selected, what is put in
//! goes behind it, and undo, recovery and the review view carry the place
//! along like any selection. Any other selection leaves the formula.
//!
//! One edit opens the bytes of the formula (`format_docx::open_formula`), does
//! the key on the tree (`engine::math_edit`) and writes the bytes again, the
//! changed part of them only. A formula the tree does not hold whole is not
//! changed at all.
//!
//! Typing is one undo step like any typing. What it builds up is the next one
//! ([`Engine::build_up_typed`]), so the first Ctrl+Z gives the typed line back.

use super::*;
use crate::put_in_place::OBJECT;
use bridge::{EquationAlign, EquationPos, EquationState};
use engine::FORMULA_LEN;
use engine::math::{MathFormula, MathJustify};
use engine::math_edit::{MathDeletion, MathEditor, MathPos, MathSelection, MathTooLarge};
use unicode_segmentation::UnicodeSegmentation;

/// How far beside its ink a click still means the formula (CSS px).
const REACH: f32 = 4.0;

/// The formula the caret is in, and where in it.
#[derive(Clone)]
pub(super) struct EquationCaret {
    path: BridgeBlockPath,
    at: u32,
    selection: MathSelection,
}

/// What an edit made of a formula, before it is stored.
struct Edited<T> {
    outcome: T,
    place: EquationCaret,
    /// `None`: only the selection moved.
    object: Option<engine::InlineObject>,
}

/// A set formula on the page.
struct Frame<'a> {
    line: &'a LineGeom,
    math: &'a layout::math::MathBox,
    x: f32,
    /// Where its character starts in the paragraph.
    at: u32,
}

fn math_pos(pos: &EquationPos) -> MathPos {
    MathPos {
        path: pos.path.clone(),
        at: pos.at,
    }
}

fn wire_pos(pos: &MathPos) -> EquationPos {
    EquationPos {
        path: pos.path.clone(),
        at: pos.at,
    }
}

fn equation_kind(selection: &MathSelection) -> SelectionKind {
    SelectionKind::Equation {
        anchor: wire_pos(&selection.anchor),
        caret: wire_pos(&selection.caret),
    }
}

pub(super) fn justify_of(align: EquationAlign) -> MathJustify {
    match align {
        EquationAlign::CenterGroup => MathJustify::CenterGroup,
        EquationAlign::Center => MathJustify::Center,
        EquationAlign::Left => MathJustify::Left,
        EquationAlign::Right => MathJustify::Right,
    }
}

fn align_of(justify: MathJustify) -> EquationAlign {
    match justify {
        MathJustify::CenterGroup => EquationAlign::CenterGroup,
        MathJustify::Center => EquationAlign::Center,
        MathJustify::Left => EquationAlign::Left,
        MathJustify::Right => EquationAlign::Right,
    }
}

impl SelectionState {
    /// Nothing is selected: neither in the text nor, with the caret in a
    /// formula, there.
    pub(super) fn is_caret(&self) -> bool {
        match &self.kind {
            SelectionKind::Equation { anchor, caret } => anchor == caret,
            _ => self.anchor == self.caret,
        }
    }
}

impl EquationCaret {
    fn edge(&self, behind: bool) -> BridgeLogicalPos {
        BridgeLogicalPos {
            path: self.path.clone(),
            offset: self.at + if behind { FORMULA_LEN } else { 0 },
        }
    }

    fn state(&self) -> SelectionState {
        SelectionState {
            anchor: self.edge(false),
            caret: self.edge(true),
            ideal_x: None,
            kind: equation_kind(&self.selection),
        }
    }
}

/// Whether the formula the caret is in takes `cmd` itself. Of the others, what
/// puts something in puts it behind the formula.
pub(super) fn takes(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::InsertText { at: None, .. }
            | Command::SplitParagraph { .. }
            | Command::InsertEquation { .. }
            | Command::BeginComposition { at: None }
            | Command::PastePlain { .. }
            | Command::PasteHtml { .. }
    )
}

impl Engine {
    /* ---- the caret in a formula ---- */

    pub(super) fn equation_caret(&self) -> Option<EquationCaret> {
        let sel = self.selection.as_ref()?;
        let SelectionKind::Equation { anchor, caret } = &sel.kind else {
            return None;
        };
        let (start, _) = ordered(sel.anchor.clone(), sel.caret.clone());
        Some(EquationCaret {
            path: start.path,
            at: start.offset,
            selection: MathSelection {
                anchor: math_pos(anchor),
                caret: math_pos(caret),
            },
        })
    }

    pub(super) fn in_equation(&self) -> bool {
        let kind = self.selection.as_ref().map(|s| &s.kind);
        matches!(kind, Some(SelectionKind::Equation { .. }))
    }

    /// The tree of the formula at `at` of the paragraph at `path`.
    fn equation_tree(&self, path: &BridgeBlockPath, at: u32) -> Option<Arc<MathFormula>> {
        let path = bridge_to_engine_path(path.clone());
        self.with_selection_doc(|d| match &d.formula_at(&path, at)?.kind {
            engine::InlineKind::Math { formula } => Some(formula.clone()),
            _ => None,
        })
    }

    /// Put the caret (or a selected part) into a formula.
    fn enter_equation(&mut self, place: EquationCaret) {
        self.pending_format = None;
        self.caret_affinity = CaretAffinity::default();
        self.mark_selection = None;
        self.selection = Some(place.state());
    }

    /// Leave it: the caret in the text, behind the formula or in front of it.
    fn leave_equation(&mut self, place: &EquationCaret, behind: bool) {
        let at = place.edge(behind);
        self.caret_line_hint = match behind {
            true => LineHint::Preceding,
            false => LineHint::Following,
        };
        self.selection = Some(SelectionState {
            anchor: at.clone(),
            caret: at,
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
    }

    /// The selection is in a formula exactly while there is one, at a place it
    /// has.
    pub(super) fn check_equation(&mut self) {
        let Some(place) = self.equation_caret() else {
            return;
        };
        let settled = self
            .equation_tree(&place.path, place.at)
            .map(|f| MathEditor::open(&f, &place.selection).selection().clone());
        let Some(sel) = self.selection.as_mut() else {
            return;
        };
        match settled {
            Some(selection) => sel.kind = equation_kind(&selection),
            None => {
                sel.anchor = sel.caret.clone();
                sel.kind = SelectionKind::Linear;
            }
        }
    }

    /* ---- one edit ---- */

    fn equation_refused(command: &str, kind: bridge::ErrorKind, why: &str) -> Box<Event> {
        Box::new(Event::error_kind(kind, format!("{command}: {why}")))
    }

    /// Do `edit` on the formula at `place`, without storing it.
    fn edited_equation<T>(
        &self,
        command: &str,
        mut place: EquationCaret,
        edit: impl FnOnce(&mut MathEditor) -> Result<T, MathTooLarge>,
    ) -> Result<Edited<T>, Box<Event>> {
        use bridge::ErrorKind as K;
        let path = bridge_to_engine_path(place.path.clone());
        let bytes = self
            .with_selection_doc(|d| bytes_of(d, &path, place.at))
            .ok_or_else(|| {
                Self::equation_refused(command, K::NoSuchTarget, "there is no equation")
            })?;
        let open = format_docx::open_formula(&bytes).ok_or_else(|| {
            let why = "the equation holds something this editor cannot change";
            Self::equation_refused(command, K::EquationReadOnly, why)
        })?;
        let too_large = |_: MathTooLarge| {
            Self::equation_refused(command, K::OutOfRange, "the equation would be too large")
        };
        let mut editor = MathEditor::open(&open.formula, &place.selection);
        let outcome = edit(&mut editor).map_err(too_large)?;
        let (formula, selection) = editor.close().map_err(too_large)?;
        place.selection = selection;
        let object = (formula != open.formula)
            .then(|| format_docx::formula_from(place.at, open.write(&formula)));
        Ok(Edited {
            outcome,
            place,
            object,
        })
    }

    /// Store what an edit made, as one undo step, the caret in the formula.
    fn store_equation(
        &mut self,
        object: Option<engine::InlineObject>,
        place: EquationCaret,
    ) -> Event {
        let Some(object) = object else {
            self.enter_equation(place);
            return self.selection_changed();
        };
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let path = bridge_to_engine_path(place.path.clone());
        let changed =
            self.with_selection_doc(|d| d.with_formula_at(&path, place.at, object, review));
        match changed {
            Some((doc, at)) => {
                let state = EquationCaret { at, ..place }.state();
                self.commit_selecting(doc, state)
            }
            None => Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "the equation is no longer there",
            ),
        }
    }

    fn edit_equation<T>(
        &mut self,
        command: &str,
        place: EquationCaret,
        edit: impl FnOnce(&mut MathEditor) -> Result<T, MathTooLarge>,
    ) -> Event {
        match self.edited_equation(command, place, edit) {
            Ok(e) => self.store_equation(e.object, e.place),
            Err(e) => *e,
        }
    }

    /* ---- commands ---- */

    /// What `cmd` does while the caret is in a formula. `None`: the formula
    /// has nothing to do with it.
    pub(super) fn equation_command(&mut self, cmd: &Command) -> Option<Event> {
        let place = self.equation_caret()?;
        Some(match cmd {
            Command::InsertText { at: None, text } => self.type_in_equation(place, text),
            Command::DeleteAtCaret { forward, by_word } => {
                self.delete_in_equation(place, *forward, *by_word)
            }
            Command::MoveCaret { direction, extend } => {
                return self.move_in_equation(place, *direction, *extend);
            }
            Command::SplitParagraph { .. } => self.break_in_equation(place, false),
            Command::PastePlain { text } => {
                self.edit_equation("PastePlain", place, |e| e.insert_linear(text))
            }
            Command::PasteHtml { html, .. } => self.paste_html_in_equation(place, html),
            Command::GetSelectionAsClipboard { include_docx } => {
                self.copy_from_equation(&place, include_docx.unwrap_or(true))
            }
            _ => return None,
        })
    }

    /// Characters typed (or composed) at the caret. When they complete a
    /// structure they go in as they are, and [`Self::build_up_typed`] follows.
    pub(super) fn type_in_equation(&mut self, place: EquationCaret, text: &str) -> Event {
        if text == "\u{2028}" {
            return self.break_in_equation(place, true);
        }
        let edited = self.edited_equation("InsertText", place, |e| {
            let mut built = e.clone();
            if built.type_text(text)? {
                return Ok(Some((text.to_owned(), e.type_plain(text))));
            }
            *e = built;
            Ok(None)
        });
        match edited {
            Ok(e) => {
                self.equation_builds = e.outcome;
                self.store_equation(e.object, e.place)
            }
            Err(e) => *e,
        }
    }

    /// Issue #1230 — a composition begun at `began` was left for another place
    /// of the same formula, `live`, and its text is in it now, the caret behind
    /// that: back to `live`, past the text when that is in front of it in its
    /// row. `false`: `live` is not in that formula.
    pub(super) fn past_composed(&mut self, live: &SelectionState, began: &SelectionState) -> bool {
        use SelectionKind::Equation;
        let range = |s: &SelectionState| ordered(s.anchor.clone(), s.caret.clone());
        let Some(now) = self
            .selection
            .as_mut()
            .filter(|_| range(live) == range(began))
        else {
            return false;
        };
        let (
            Equation { anchor, caret },
            Equation {
                anchor: from,
                caret: to,
            },
            Equation { caret: behind, .. },
        ) = (&live.kind, &began.kind, &now.kind)
        else {
            return false;
        };
        let (row, end) = (&behind.path, from.at.max(to.at));
        let one_row = from.path == *row && to.path == *row;
        let past = |place: &EquationPos| {
            let mut place = place.clone();
            if one_row && place.path.starts_with(row) {
                let item = match place.path.get_mut(row.len()) {
                    Some(item) => item,
                    None => &mut place.at,
                };
                if *item >= end {
                    *item = item.saturating_add(behind.at).saturating_sub(end);
                }
            }
            place
        };
        now.kind = Equation {
            anchor: past(anchor),
            caret: past(caret),
        };
        self.check_equation();
        true
    }

    /// The structure that `text`, just typed as `count` characters, completes:
    /// an undo step of its own behind the typing that was answered with
    /// `typed`.
    pub(super) fn build_up_typed(&mut self, (text, count): (String, usize), typed: Event) -> Event {
        let Some(place) = self.equation_caret() else {
            return typed;
        };
        let edited = self.edited_equation("InsertText", place, |e| {
            e.select_before(count);
            e.type_text(&text)
        });
        let Ok(e) = edited else {
            return typed;
        };
        let was = self.before_step(&Command::RemoveLink);
        let mut evt = self.store_equation(e.object, e.place);
        self.record_undo_carets(was);
        self.mutation_seq += 1;
        if let Event::SelectionChanged { reveal_caret, .. } = &mut evt {
            *reveal_caret = true;
        }
        self.stamp_revisions(&mut evt);
        evt
    }

    fn delete_in_equation(&mut self, place: EquationCaret, forward: bool, word: bool) -> Event {
        let edited = self.edited_equation("DeleteAtCaret", place, |e| Ok(e.delete(forward, word)));
        match edited {
            Err(e) => *e,
            /* It is empty: the whole formula, by the way of any deletion. */
            Ok(e) if e.outcome == MathDeletion::Formula => {
                self.selection = Some(SelectionState {
                    kind: SelectionKind::Linear,
                    ..e.place.state()
                });
                self.do_delete_at_caret(forward, word)
            }
            Ok(e) => self.store_equation(e.object, e.place),
        }
    }

    /// Enter: a new row where the caret stands in rows, else the formula ends
    /// and a new paragraph begins behind it. `line`: Shift+Enter, a new line of
    /// the formula.
    fn break_in_equation(&mut self, place: EquationCaret, line: bool) -> Event {
        let command = if line { "InsertText" } else { "SplitParagraph" };
        let edited = self.edited_equation(command, place.clone(), |e| Ok(e.break_row(line)));
        match edited {
            Ok(e) if e.outcome => self.store_equation(e.object, e.place),
            Err(e) if line => *e,
            _ if line => self.selection_changed(),
            _ => {
                self.leave_equation(&place, true);
                self.do_split_paragraph(None)
            }
        }
    }

    /* ---- the arrow keys ---- */

    /// `None`: the formula has no place in that direction and the caret left
    /// it; the ordinary step goes on from there.
    fn move_in_equation(
        &mut self,
        place: EquationCaret,
        direction: MoveDirection,
        extend: bool,
    ) -> Option<Event> {
        use MoveDirection as D;
        let tree = self.equation_tree(&place.path, place.at)?;
        let rtl = self.paragraph_direction_at(&place.path) == ShapingDirection::Rtl;
        let mut editor = MathEditor::open(&tree, &place.selection);
        let moved = match direction {
            D::Left => editor.step(false, extend, false),
            D::Right => editor.step(true, extend, false),
            D::WordLeft => editor.step(false, extend, true),
            D::WordRight => editor.step(true, extend, true),
            D::NextCell => editor.next_slot(true),
            D::PrevCell => editor.next_slot(false),
            D::LineHome => editor.to_line_edge(false, extend),
            D::LineEnd => editor.to_line_edge(true, extend),
            D::Up | D::Down => self.row_beside(&place, &tree, &mut editor, direction, extend),
            _ => false,
        };
        if moved {
            let selection = editor.selection().clone();
            self.enter_equation(EquationCaret { selection, ..place });
            return Some(self.selection_changed());
        }
        /* The side of the formula the key points at, in the text's order. Only
        a key that points at one asks the page: a replay has none, and Escape
        counted as an edit it could not repeat. */
        let backwards = || self.reads_back(&place).unwrap_or(rtl);
        let behind = match direction {
            D::Left | D::WordLeft => backwards(),
            D::Right | D::WordRight => !backwards(),
            D::PrevCell | D::Up | D::LineHome => false,
            _ => true,
        };
        let steps_out = matches!(
            direction,
            D::Left | D::Right | D::WordLeft | D::WordRight | D::NextCell | D::PrevCell
        );
        if extend {
            /* The formula as a whole, and on from it. */
            self.pending_format = None;
            self.selection = Some(SelectionState {
                anchor: place.edge(!behind),
                caret: place.edge(behind),
                ideal_x: None,
                kind: SelectionKind::Linear,
            });
        } else {
            let to_a_line = matches!(direction, D::Up | D::Down);
            let x = to_a_line.then(|| self.caret_column(&place, &tree));
            self.leave_equation(&place, behind);
            if let (Some(x), Some(sel)) = (x, self.selection.as_mut()) {
                sel.ideal_x = x;
            }
        }
        (steps_out || direction == D::OutOfEquation).then(|| {
            self.caret_affinity = match direction {
                D::Right | D::WordRight => CaretAffinity::TrailingX,
                _ => CaretAffinity::LeadingX,
            };
            if !extend && matches!(direction, D::Left | D::Right) {
                self.rest_beside(&place, direction == D::Right);
            }
            self.selection_changed()
        })
    }

    /// Whether the text goes on to the left of the formula (issue #1227: in an
    /// Arabic line, but not among the Latin words of one).
    fn reads_back(&self, place: &EquationCaret) -> Option<bool> {
        let geom = self.geometry_at_caret(&place.edge(false)).ok()?;
        let line = frame_of(&geom, &place.path, place.at)?.line;
        let mut runs = line.runs.iter();
        runs.find(|r| r.src_start == place.at).map(|r| r.rtl)
    }

    /// The caret left the formula by its right or left side: on a line read
    /// both ways it rests where the arrow keys stop there.
    fn rest_beside(&mut self, place: &EquationCaret, right: bool) {
        let Ok(geom) = self.geometry_at_caret(&place.edge(false)) else {
            return;
        };
        let Some(frame) = frame_of(&geom, &place.path, place.at) else {
            return;
        };
        let x = frame.x + if right { frame.math.width } else { 0.0 };
        if let Some((pos, affinity)) = visual_walk::stop_at(frame.line, x)
            && let Some(sel) = self.selection.as_mut()
        {
            self.caret_affinity = affinity.unwrap_or(self.caret_affinity);
            (sel.anchor, sel.caret) = (pos.clone(), pos);
        }
    }

    /// Up or Down between the rows of the formula, and between the lines of
    /// one that was too wide for the column: to the place nearest to the
    /// caret's column.
    fn row_beside(
        &self,
        place: &EquationCaret,
        tree: &MathFormula,
        editor: &mut MathEditor,
        direction: MoveDirection,
        extend: bool,
    ) -> bool {
        let up = direction == MoveDirection::Up;
        let Ok(geom) = self.geometry_at_caret(&place.edge(false)) else {
            return false;
        };
        let Some(frame) = frame_of(&geom, &place.path, place.at) else {
            return false;
        };
        let caret = &editor.selection().caret;
        let Some(here) = tree
            .row_node(&caret.path)
            .and_then(|node| frame.math.place(node, caret.at))
        else {
            return false;
        };
        /* Out of the line of the formula only from the last line it goes
        over. */
        let line = caret.path.get(..1).unwrap_or_default();
        let over = |path: Option<Vec<u32>>| {
            let item = caret.path.get(1).copied().unwrap_or(caret.at);
            match path {
                Some(path) if path.starts_with(line) => Some((path, None)),
                other => tree
                    .row_node(line)
                    .and_then(|node| frame.math.line_beside(node, item, here.x, up))
                    .map(|at| (line.to_vec(), Some(at)))
                    .or(other.map(|path| (path, None))),
            }
        };
        let Some((path, at)) = over(editor.row_beside(up)) else {
            return false;
        };
        let nearest = || frame.math.nearest_in(tree.row_node(&path)?, here.x, here.y);
        let Some(at) = at.or_else(nearest) else {
            return false;
        };
        let caret = MathPos { path, at };
        let anchor = match extend {
            true => editor.selection().anchor.clone(),
            false => caret.clone(),
        };
        editor.select(MathSelection { anchor, caret });
        true
    }

    /// The caret's column on the page.
    fn caret_column(&self, place: &EquationCaret, tree: &MathFormula) -> Option<f32> {
        let geom = self.geometry_at_caret(&place.edge(false)).ok()?;
        let frame = frame_of(&geom, &place.path, place.at)?;
        let caret = &place.selection.caret;
        let at = frame.math.place(tree.row_node(&caret.path)?, caret.at)?;
        Some(frame.x + at.x)
    }

    /// After an ordinary step that went from `before` over a formula, or up or
    /// down onto one: the caret goes into it.
    pub(super) fn enter_crossed_equation(
        &mut self,
        before: Option<SelectionState>,
        direction: MoveDirection,
        evt: Event,
    ) -> Event {
        use MoveDirection as D;
        let place = match (direction, &self.selection, before) {
            (D::Left | D::Right | D::WordLeft | D::WordRight, Some(now), Some(before))
                if now.kind == SelectionKind::Linear
                    && now.anchor == now.caret
                    && before.anchor == before.caret
                    && before.caret.path == now.caret.path =>
            {
                self.crossed_equation(&before.caret, &now.caret, direction)
            }
            (D::Up | D::Down, Some(now), _)
                if now.kind == SelectionKind::Linear && now.anchor == now.caret =>
            {
                self.equation_under_column(now, direction == D::Down)
            }
            _ => None,
        };
        match place {
            Some(place) => {
                self.enter_equation(place);
                self.selection_changed()
            }
            None => evt,
        }
    }

    fn crossed_equation(
        &self,
        from: &BridgeLogicalPos,
        to: &BridgeLogicalPos,
        direction: MoveDirection,
    ) -> Option<EquationCaret> {
        let (lo, hi) = (from.offset.min(to.offset), from.offset.max(to.offset));
        let path = bridge_to_engine_path(from.path.clone());
        let arrow = matches!(direction, MoveDirection::Left | MoveDirection::Right);
        let at = if arrow && self.leaps(&path, lo, hi) {
            /* Issue #1227 — an arrow goes over one character of the page. On
            a line read both ways that can be a leap in the text: what was
            stepped over is what stands there. */
            let at = self.equation_beside_caret(to, direction == MoveDirection::Right)?;
            self.with_selection_doc(|d| can_be_entered(d, &path, at).then_some(at))?
        } else {
            self.with_selection_doc(|d| {
                let formulas = d.paragraph_at_path(&path)?.inline_objects.iter();
                let mut crossed = formulas.map(|o| o.at).filter(|&at| {
                    lo <= at && at + FORMULA_LEN <= hi && can_be_entered(d, &path, at)
                });
                match from.offset <= to.offset {
                    true => crossed.next(),
                    false => crossed.next_back(),
                }
            })?
        };
        let tree = self.equation_tree(&from.path, at)?;
        let first = matches!(direction, MoveDirection::Right | MoveDirection::WordRight);
        Some(EquationCaret {
            path: from.path.clone(),
            at,
            selection: at_edge(&tree, first),
        })
    }

    /// Whether more than one character a reader sees lies between two places
    /// of a paragraph that holds objects.
    fn leaps(&self, path: &EngineBlockPath, lo: u32, hi: u32) -> bool {
        self.with_selection_doc(|d| {
            let p = d.paragraph_at_path(path)?;
            let seen = CaretWalk::of(d)
                .steps(path)
                .filter(|_| !p.inline_objects.is_empty())?;
            let between = seen.to_visible(lo) as usize..seen.to_visible(hi) as usize;
            Some(seen.text.get(between)?.graphemes(true).nth(1).is_some())
        })
        .unwrap_or(false)
    }

    /// The formula a caret that came from its other side has reached the edge
    /// of.
    fn equation_beside_caret(&self, now: &BridgeLogicalPos, going_right: bool) -> Option<u32> {
        let geom = self.geometry_at_caret(now).ok()?;
        let line = caret_line(&geom, now, self.caret_line_hint)?;
        let x = slot_x_for_byte_with_affinity(line, now.offset, self.caret_affinity);
        let reached = |f: &Frame<'_>| {
            let side = f.x + if going_right { f.math.width } else { 0.0 };
            (side - x).abs() <= 0.5
        };
        frames(line).find(reached).map(|f| f.at)
    }

    /// The formula an Up or Down press landed on, `now` its place in the text.
    fn equation_under_column(&self, now: &SelectionState, down: bool) -> Option<EquationCaret> {
        let geom = self.geometry_at_caret(&now.caret).ok()?;
        let line = caret_line(&geom, &now.caret, self.caret_line_hint)?;
        let x = now.ideal_x?;
        let frame = frames(line).find(|f| {
            let alone = line.runs.len() == 1;
            alone || f.x <= x && x <= f.x + f.math.width
        })?;
        let y = match down {
            true => line.baseline - frame.math.ascent,
            false => line.baseline + frame.math.descent,
        };
        self.equation_place(line, &frame, BridgePoint { x, y })
    }

    /* ---- the pointer ---- */

    /// The place the point means in the formula under it.
    fn equation_at_point(&self, geom: &[LineGeom], point: BridgePoint) -> Option<EquationCaret> {
        let line = nearest_line(geom, point.x, point.y)?;
        let reach = REACH * self.scale();
        let frame = frames(line)
            .find(|f| f.x - reach <= point.x && point.x <= f.x + f.math.width + reach)?;
        self.equation_place(line, &frame, point)
    }

    fn equation_place(
        &self,
        line: &LineGeom,
        frame: &Frame<'_>,
        point: BridgePoint,
    ) -> Option<EquationCaret> {
        let path = bridge_to_engine_path(line.path.clone());
        if !self.with_selection_doc(|d| can_be_entered(d, &path, frame.at)) {
            return None;
        }
        let tree = self.equation_tree(&line.path, frame.at)?;
        let (x, y) = (point.x - frame.x, point.y - line.baseline);
        let (node, item) = frame.math.place_at(&tree, x, y)?;
        let caret = MathPos {
            path: tree.row_path(node)?,
            at: item,
        };
        let editor = MathEditor::open(&tree, &MathSelection::caret(caret));
        Some(EquationCaret {
            path: line.path.clone(),
            at: frame.at,
            selection: editor.selection().clone(),
        })
    }

    /// A press on a formula puts the caret in it.
    pub(super) fn press_in_equation(&mut self, geom: &[LineGeom], point: BridgePoint) -> bool {
        match self.equation_at_point(geom, point) {
            Some(place) => {
                self.enter_equation(place);
                true
            }
            None => false,
        }
    }

    /// The pointer dragged (or Shift+click) from a place in a formula: over
    /// the formula it selects a part of it, past it the whole formula and the
    /// text on the way. `None`: the selection is in no formula.
    pub(super) fn drag_in_equation(&mut self, page: u32, at: BridgePoint) -> Option<Event> {
        let place = self.equation_caret()?;
        let point = match self.page_point_to_document(page, at) {
            Ok(p) => p,
            Err(e) => return Some(*e),
        };
        let geom = match self.geometry_at_point(point) {
            Ok(g) => g,
            Err(e) => return Some(*e),
        };
        let over = self
            .equation_at_point(&geom, point)
            .filter(|p| p.path == place.path && p.at == place.at);
        if let Some(over) = over {
            let selection = MathSelection {
                anchor: place.selection.anchor.clone(),
                caret: over.selection.caret,
            };
            self.enter_equation(EquationCaret { selection, ..place });
            return Some(self.selection_changed());
        }
        let (to, ..) = match self.hit_test_in_page_hinted(page, at) {
            Ok(hit) => hit,
            Err(e) => return Some(*e),
        };
        let forward = ordered(place.edge(true), to.clone()).0 != to || to == place.edge(true);
        let anchor = place.edge(!forward);
        self.selection = Some(SelectionState {
            anchor: anchor.clone(),
            caret: anchor,
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        None
    }

    /// A double click in a formula: the word (the number, the name) there.
    pub(super) fn double_click_in_equation(
        &mut self,
        from: BridgePoint,
        to: BridgePoint,
    ) -> Option<Event> {
        let geom = self.geometry_at_point(from).ok()?;
        let place = self.equation_at_point(&geom, from)?;
        let end = self
            .geometry_at_point(to)
            .ok()
            .and_then(|geom| self.equation_at_point(&geom, to))
            .filter(|p| p.path == place.path && p.at == place.at)?;
        let tree = self.equation_tree(&place.path, place.at)?;
        let mut editor = MathEditor::open(&tree, &place.selection);
        editor.select_word();
        if end.selection != place.selection {
            let anchor = editor.selection().anchor.clone();
            editor.select(MathSelection {
                anchor,
                caret: end.selection.caret,
            });
        }
        let selection = editor.selection().clone();
        self.enter_equation(EquationCaret { selection, ..place });
        Some(self.selection_changed())
    }

    /* ---- the clipboard ---- */

    fn paste_html_in_equation(&mut self, place: EquationCaret, html: &str) -> Event {
        let doc = self.undo.current();
        let mut target =
            engine::html::HtmlTarget::new(doc).with_formula_reader(format_docx::pasted_formula);
        let blocks = engine::html::from_html_blocks_into(html, &mut target);
        let mut paragraphs = Vec::new();
        engine::fields::for_each_paragraph_deep(&blocks.into_iter().collect(), &mut |_, p| {
            paragraphs.push(p.clone());
        });
        self.edit_equation("PasteHtml", place, |e| {
            let mut first = true;
            for paragraph in &paragraphs {
                let text = &paragraph.text;
                if !first && !text.is_empty() {
                    e.insert_linear(" ")?;
                }
                first &= text.is_empty();
                let mut from = 0;
                for object in &paragraph.inline_objects {
                    let engine::InlineKind::Math { formula } = &object.kind else {
                        continue;
                    };
                    let at = object.at as usize;
                    e.insert_linear(text.get(from..at).unwrap_or(""))?;
                    e.insert_formula(formula);
                    from = at + FORMULA_LEN as usize;
                }
                e.insert_linear(text.get(from..).unwrap_or(""))?;
            }
            Ok(())
        })
    }

    /// The selected part of a formula as a formula of its own. Nothing is
    /// selected: nothing is copied.
    fn copy_from_equation(&self, place: &EquationCaret, include_docx: bool) -> Event {
        let part = self
            .equation_tree(&place.path, place.at)
            .and_then(|tree| MathEditor::open(&tree, &place.selection).selected());
        let blocks = part.as_ref().map(|formula| {
            let paragraph = engine::Paragraph {
                text: "\u{FFFC}".into(),
                inline_objects: vec![format_docx::formula_from(
                    0,
                    format_docx::new_formula(formula),
                )],
                dirty: true,
                ..self.undo.current().new_paragraph()
            };
            vec![engine::Block::Paragraph(paragraph)]
        });
        let (Some(part), Some(blocks)) = (part, blocks) else {
            return Event::ClipboardPayload {
                plain: String::new(),
                html: String::new(),
                docx_fragment: Vec::new(),
                media: Vec::new(),
                range: None,
                own_html: None,
                cut_html: None,
            };
        };
        let source = self.undo.current();
        let text = part.linear_text();
        self.clipboard_payload(source, text, (blocks, None), None, include_docx, false)
    }

    /* ---- what the shell is told ---- */

    /// The caret in the formula, on the page.
    pub(super) fn equation_caret_rect(&self, geom: &[LineGeom]) -> Option<BridgeRect> {
        let place = self.equation_caret()?;
        let tree = self.equation_tree(&place.path, place.at)?;
        let frame = frame_of(geom, &place.path, place.at)?;
        let caret = &place.selection.caret;
        let at = frame.math.place(tree.row_node(&caret.path)?, caret.at)?;
        Some(BridgeRect {
            x: frame.x + at.x,
            y: frame.line.baseline + at.y - at.ascent,
            w: CARET_WIDTH * self.scale(),
            h: at.ascent + at.descent,
        })
    }

    /// What of the formula is selected, on the page.
    pub(super) fn equation_rects(&self, geom: &[LineGeom]) -> Vec<BridgeRect> {
        let rects = || {
            let place = self.equation_caret()?;
            let tree = self.equation_tree(&place.path, place.at)?;
            let frame = frame_of(geom, &place.path, place.at)?;
            let range = MathEditor::open(&tree, &place.selection).selected_range()?;
            let line = |p: &MathPos| p.path.first().copied().unwrap_or(0);
            let (first, last) = (line(&range.anchor), line(&range.caret));
            let mut out = Vec::new();
            for l in first..=last {
                let path = match first == last {
                    true => range.anchor.path.clone(),
                    false => vec![l],
                };
                let from = if l == first { range.anchor.at } else { 0 };
                let to = if l == last { range.caret.at } else { u32::MAX };
                let Some(node) = tree.row_node(&path) else {
                    continue;
                };
                out.extend(frame.math.covered(node, from..to).into_iter().map(
                    |[left, top, w, h]| BridgeRect {
                        x: frame.x + left,
                        y: frame.line.baseline + top,
                        w,
                        h,
                    },
                ));
            }
            Some(out)
        };
        rects().unwrap_or_default()
    }

    /// `SelectionChanged.equation`.
    pub(super) fn equation_state(
        &self,
        geom: &[LineGeom],
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> Option<EquationState> {
        if start.path != end.path || end.offset != start.offset + FORMULA_LEN {
            return None;
        }
        let tree = self.equation_tree(&start.path, start.offset)?;
        let empty = MathEditor::open(&tree, &MathSelection::default()).is_empty();
        let frame = frame_of(geom, &start.path, start.offset);
        Some(EquationState {
            rects: frame
                .map(|f| {
                    let (above, below) = f.math.frame();
                    BridgeRect {
                        x: f.x,
                        y: f.line.baseline - above,
                        w: f.math.width,
                        h: above + below,
                    }
                })
                .into_iter()
                .collect(),
            text: if empty {
                String::new()
            } else {
                tree.linear_text()
            },
            display: tree.is_display(),
            align: align_of(tree.justify()),
        })
    }

    /* ---- a formula put in, and how one stands ---- */

    /// `Command::InsertEquation`.
    pub(super) fn do_insert_equation(&mut self, linear: &str, replace: bool) -> Event {
        if let Some(place) = self.equation_caret() {
            return self.edit_equation("InsertEquation", place, |e| {
                if replace {
                    e.select_all();
                }
                e.insert_linear(linear)
            });
        }
        let Some(sel) = self.selection.clone() else {
            return Event::error_kind(
                bridge::ErrorKind::NoSelection,
                "InsertEquation: no caret (set a selection first)",
            );
        };
        let (start, end) = match sel.kind {
            SelectionKind::TableCells { .. } => (sel.caret.clone(), sel.caret),
            _ => ordered(sel.anchor, sel.caret),
        };
        /* Word makes the selected words the equation. */
        let words = self.with_selection_doc(|d| selected_words(d, &start, &end));
        let (start, linear) = match (&words, linear.is_empty()) {
            _ if start == end => (start, linear.to_owned()),
            (Some(words), true) => (start, words.clone()),
            (_, true) => (end.clone(), String::new()),
            _ => (start, linear.to_owned()),
        };
        let doc = self.with_selection_doc(Clone::clone);
        let mut place = match self.cleared_place("InsertEquation", &doc, (&start, end), OBJECT) {
            Ok(place) => place,
            Err(e) => return *e,
        };
        let pos = to_engine_pos(place.at.clone());
        let look = place.look.take().map(|r| r.outside);
        let display = place
            .base
            .formula_has_the_line(&pos.path, pos.offset, pos.offset);
        let mut editor = MathEditor::new(display, MathJustify::default());
        let made = editor.insert_linear(&linear).and_then(|()| editor.close());
        let Ok((formula, selection)) = made else {
            return *Self::equation_refused(
                "InsertEquation",
                bridge::ErrorKind::OutOfRange,
                "the equation would be too large",
            );
        };
        let object = format_docx::formula_from(0, format_docx::new_formula(&formula));
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let Some((tree, behind)) = place.base.insert_formula_at(&pos, object, review) else {
            return Event::error_kind(
                bridge::ErrorKind::NotInParagraph,
                "InsertEquation: the caret is in no paragraph",
            );
        };
        let tree = place.in_its_control(tree, &doc, OBJECT.len());
        let doc = self.formula_as_typed(&place.base, &pos, look, tree, &behind);
        let place = EquationCaret {
            path: engine_to_bridge_path(behind.path),
            at: behind.offset - FORMULA_LEN,
            selection,
        };
        let before = self.undo.revision();
        let reply = self.commit_selecting(doc, place.state());
        self.said_when_changed(before, "Equation inserted", reply)
    }

    /// `doc` with the size and colour typed text would have there (issue
    /// #1027) over the formula just put in at `pos` of `base`, in front of
    /// `behind`: those of the text it replaced (`look`), or of the text it
    /// continues, and what is armed for typing over them.
    fn formula_as_typed(
        &self,
        base: &DocumentTree,
        pos: &engine::LogicalPos,
        look: Option<SpanStyle>,
        doc: DocumentTree,
        behind: &engine::LogicalPos,
    ) -> DocumentTree {
        let Some(p) = base.paragraph_at_path(&pos.path) else {
            return doc;
        };
        let hidden = base.hidden_on_screen();
        let continued = || hidden.typing_style(p, pos.offset, &base.char_styles);
        let front = engine::LogicalPos {
            offset: behind.offset - FORMULA_LEN,
            ..behind.clone()
        };
        let doc = doc.set_span_style(front.clone(), behind.offset, look.unwrap_or_else(continued));
        let start = BridgeLogicalPos {
            path: engine_to_bridge_path(front.path.clone()),
            offset: front.offset,
        };
        let armed = self.pending_format.clone();
        let doc = char_style::with_typing_format(doc, &start, FORMULA_LEN as usize, armed);
        /* All of it for the paragraph mark: text goes on with it. */
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let doc = match p.text.is_empty() {
            true => doc.mark_follows_text(&behind.path, review),
            false => doc,
        };
        let style = doc
            .paragraph_at_path(&front.path)
            .map(|p| p.style_at(front.offset).of_formula());
        doc.set_span_style(front, behind.offset, style.unwrap_or_default())
    }

    /// `Command::SetEquationLayout`.
    pub(super) fn do_set_equation_layout(&mut self, display: bool, align: EquationAlign) -> Event {
        let missing = || {
            Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "SetEquationLayout: the selection is on no equation",
            )
        };
        let Some(sel) = self.selection.clone() else {
            return missing();
        };
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let inside = self.equation_caret();
        let covers = start.path == end.path && end.offset == start.offset + FORMULA_LEN;
        let Some(tree) = self
            .equation_tree(&start.path, start.offset)
            .filter(|_| covers)
        else {
            return missing();
        };
        let formula = tree.placed(display, justify_of(align));
        if formula == *tree {
            return self.selection_changed();
        }
        let path = bridge_to_engine_path(start.path.clone());
        let bytes = self.with_selection_doc(|d| bytes_of(d, &path, start.offset));
        let Some(open) = bytes.as_deref().and_then(format_docx::open_formula) else {
            return *Self::equation_refused(
                "SetEquationLayout",
                bridge::ErrorKind::EquationReadOnly,
                "the equation holds something this editor cannot change",
            );
        };
        let formula = open.formula.placed(display, justify_of(align));
        let place = EquationCaret {
            path: start.path,
            at: start.offset,
            selection: inside.map_or_else(|| at_edge(&tree, false), |p| p.selection),
        };
        let object = format_docx::formula_from(place.at, open.write(&formula));
        let before = self.undo.revision();
        let reply = self.store_equation(Some(object), place);
        let said = match display {
            true => "Equation on a line of its own",
            false => "Equation in the line",
        };
        self.said_when_changed(before, said, reply)
    }
}

/// The bytes a save would write for the formula at `at`: what the span over
/// it says is in them, so what an edit adds has the size and colour of the
/// rest (issue #1027).
fn bytes_of(doc: &DocumentTree, path: &EngineBlockPath, at: u32) -> Option<Vec<u8>> {
    let object = doc.formula_at(path, at)?;
    let engine::InlineKind::Math { formula } = &object.kind else {
        return None;
    };
    let over = doc.paragraph_at_path(path)?.style_at(at);
    let made = object
        .source_xml
        .is_none()
        .then(|| format_docx::new_formula(formula));
    let source = object.source_xml.as_deref().or(made.as_deref());
    Some(format_docx::formula_xml(source, formula, &over).into_owned())
}

/// The selected text, when it can become an equation: words of one paragraph,
/// no picture, note or field among them. What was deleted in review mode is no
/// part of it, whether the page shows it or not.
fn selected_words(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
) -> Option<String> {
    let p = doc.paragraph_at_path(&bridge_to_engine_path(start.path.clone()))?;
    let (lo, hi) = (start.offset, end.offset);
    let plain = start.path == end.path
        && !p.inline_objects.iter().any(|o| lo <= o.at && o.at < hi)
        && !p.fields.iter().any(|f| f.start < hi && lo < f.end);
    let text = plain.then(|| p.live_text(lo, hi))?;
    (!text.is_empty()).then(|| text.trim().to_owned())
}

/// Whether a caret can go into the formula at `at`: one that is marked as
/// deleted is passed over as a whole.
fn can_be_entered(doc: &DocumentTree, path: &EngineBlockPath, at: u32) -> bool {
    doc.formula_at(path, at).is_some()
        && doc.paragraph_at_path(path).is_some_and(|p| {
            !p.revisions.iter().any(|r| {
                use engine::RevisionKind as K;
                matches!(r.kind, K::Delete | K::MoveFrom) && r.start <= at && at < r.end
            })
        })
}

/// The caret at the first or the last place of a formula.
fn at_edge(tree: &MathFormula, first: bool) -> MathSelection {
    let mut editor = MathEditor::open(tree, &MathSelection::default());
    let at = match first {
        true => editor.first_place(),
        false => editor.last_place(),
    };
    editor.select(MathSelection::caret(at));
    editor.selection().clone()
}

/// The formulas set on `line`.
fn frames(line: &LineGeom) -> impl Iterator<Item = Frame<'_>> {
    line.runs.iter().filter_map(move |run| {
        let (math, x) = run.formula.as_ref()?;
        Some(Frame {
            line,
            math,
            x: *x,
            at: run.src_start,
        })
    })
}

/// The formula at `at` of the paragraph at `path`, on the page.
fn frame_of<'a>(geom: &'a [LineGeom], path: &BridgeBlockPath, at: u32) -> Option<Frame<'a>> {
    geom.iter()
        .filter(|line| line.path == *path)
        .find_map(|line| frames(line).find(|f| f.at == at))
}
