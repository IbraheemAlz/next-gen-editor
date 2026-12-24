//! Issue #862 — content controls in the editor: what a key, a click and
//! [`bridge::Command::SetControlValue`] do to one, and what the shell is
//! told about the one the selection is in
//! (`SelectionChanged.control`). The model side — reading a control,
//! finding it, changing its bytes — is `engine::content_control`.
//!
//! The rules (Word for the web, 24 December 2026, unless said otherwise):
//!
//! - **A placeholder is one object.** A caret that lands in one selects it
//!   whole ([`widen_over_placeholders`]); the first character typed
//!   replaces it in the control's own look; an emptied control shows it
//!   again at once, in the same undo step ([`Engine::settle_controls`] —
//!   desktop Word's rule; the web waits until the caret leaves, but a
//!   selection move never edits the document here). Backspace on a
//!   selected placeholder leaves the control and deletes in front of it;
//!   Delete removes the control.
//! - **A check box** is selected whole by the arrows and by a click; Space
//!   ticks it. A click on it is reported (`ControlState::clicked`) and the
//!   shell sends the command.
//! - **Locks** and controls that take no typing refuse the edit with a
//!   typed error the shell shows ([`Engine::control_gate`], right behind
//!   the protection gate). Word says nothing there; a visible reason is
//!   the rule here.
//! - A **temporary** control goes with its first edit, the text stays.
//! - **The old form fields** (issues #275 / #448) — a check box and a list
//!   are one object of the text. Only where the document is protected for
//!   filling in forms do they take values (desktop Word's rule), and there
//!   they answer to the same click, Space, list and
//!   [`bridge::Command::SetControlValue`] as a control
//!   ([`Engine::form_field_between`]); Tab goes from one field or control
//!   to the next ([`Engine::next_form_stop`]).

use super::*;
use bridge::{
    ControlAppearance, ControlDay, ControlItem, ControlKind as BridgeControlKind, ControlState,
    ControlValue, ProtectionClass,
};
use engine::DateCalendar;
use engine::content_control::{
    self as cc, ControlContent, ControlKind, ControlRefusal, PlacedControl,
};
use engine::control_date::control_date_text;
use engine::form_field::{self, FormField, PlacedField};
use format_docx::parts::glossary;

use crate::protection_gate::{TextIntent, TextTarget};

/// The text of a control whose content lies in one paragraph.
fn control_text(doc: &DocumentTree, c: &PlacedControl) -> Option<String> {
    if !c.is_inline() {
        return None;
    }
    doc.paragraph_at_path(&c.start.path)?
        .text
        .get(c.start.offset as usize..c.end.offset as usize)
        .map(str::to_owned)
}

/// Whether a selection `[start, end]` that lies within the control's
/// content is IN it: at a run-level control's edge the caret is inside
/// only where typing would continue the content.
fn holds(c: &PlacedControl, start: &EnginePos, end: &EnginePos) -> bool {
    if start != end || c.is_empty() || !c.is_run_level() {
        return true;
    }
    c.start != *start && (c.end != *start || c.control.continues_at_end())
}

/// `[anchor, caret]` grown over every placeholder it touches; a collapsed
/// caret inside one becomes the whole placeholder.
pub(crate) fn widen_over_placeholders(
    doc: &DocumentTree,
    anchor: BridgeLogicalPos,
    caret: BridgeLogicalPos,
) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let (start, end) = ordered(anchor.clone(), caret.clone());
    match doc.widen_over_placeholders(&to_engine_pos(start.clone()), &to_engine_pos(end)) {
        None => (anchor, caret),
        Some((s, e)) => {
            let (s, e) = (to_bridge_pos(s), to_bridge_pos(e));
            if anchor == start { (s, e) } else { (e, s) }
        }
    }
}

/// The control `c` of `new` as it was in `old`.
fn earlier_form(
    old: &DocumentTree,
    new: &DocumentTree,
    c: &PlacedControl,
) -> Option<PlacedControl> {
    let after = new.content_controls();
    let i = after.iter().position(|n| n.site == c.site)?;
    earlier_among(&old.content_controls(), &after, i).cloned()
}

/// Which of the controls `before` an edit was the `i`-th of those `after` it:
/// the one with its id, else, of as many, the one in its place.
fn earlier_among<'a>(
    before: &'a [PlacedControl],
    after: &[PlacedControl],
    i: usize,
) -> Option<&'a PlacedControl> {
    if let Some(id) = after[i].control.id {
        let mut same = before.iter().filter(|o| o.control.id == Some(id));
        if let (Some(o), None) = (same.next(), same.next()) {
            return Some(o);
        }
    }
    before.get(i).filter(|_| before.len() == after.len())
}

/// Issue #1121 — where text goes in over a selection that review mode struck
/// from `start` to `end`: in front of the struck text, but never in front of
/// the control that text is in. There it goes behind it.
pub(crate) fn place_beside_struck(
    doc: &DocumentTree,
    start: EnginePos,
    end: EnginePos,
) -> EnginePos {
    let opens_control = start.path == end.path
        && start.offset < end.offset
        && doc
            .content_controls_at(&start, &end)
            .iter()
            .any(|c| c.is_run_level() && c.start == start);
    if opens_control { end } else { start }
}

/// A prompt that is back in a control a decision emptied.
pub(crate) struct PromptBack {
    /// The story, as the document before the decision names it.
    pub(crate) story: engine::StoryRef,
    /// The place in the decided document, before any prompt was put into it.
    pub(crate) at: EnginePos,
    pub(crate) len: u32,
}

impl PromptBack {
    /// `pos` of `story`, moved by the prompts `back` in front of it.
    pub(crate) fn shift(back: &[Self], story: &engine::StoryRef, mut pos: EnginePos) -> EnginePos {
        let from = pos.offset;
        for p in back {
            if p.story == *story && p.at.path == pos.path && p.at.offset < from {
                pos.offset += p.len;
            }
        }
        pos
    }
}

/// The look a control's own text takes.
fn control_style(c: &PlacedControl) -> SpanStyle {
    glossary::control_run_style(c.control.run_props.as_deref())
}

/// The look of text composed over `[start, end)` of `p` when that is a
/// prompt, as [`placeholder_replacement_style`] gives it to the commit.
pub(crate) fn prompt_text_style(p: &engine::Paragraph, start: u32, end: u32) -> Option<SpanStyle> {
    cc::prompt_control(p, start, end).map(|c| glossary::control_run_style(c.run_props.as_deref()))
}

/// The look of text that replaces the selected placeholder `[start, end)`.
pub(crate) fn placeholder_replacement_style(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
) -> Option<SpanStyle> {
    doc.placeholder_at(&to_engine_pos(start.clone()), &to_engine_pos(end.clone()))
        .map(|c| control_style(&c))
}

/// `doc` with the placeholder `[start, end)` taken out of its control, and
/// the position inside the now empty control: what is typed over a
/// placeholder goes there. `None` when the range is no placeholder.
pub(crate) fn clear_placeholder(
    doc: &DocumentTree,
    start: &BridgeLogicalPos,
    end: &BridgeLogicalPos,
) -> Option<(DocumentTree, BridgeLogicalPos)> {
    let c = doc.placeholder_at(&to_engine_pos(start.clone()), &to_engine_pos(end.clone()))?;
    let empty = ControlContent {
        text: String::new(),
        style: SpanStyle::default(),
        symbol: None,
    };
    let (out, at, _) =
        doc.with_control_content(&c, &empty, |xml| cc::with_placeholder_flag(xml, false))?;
    Some((out, to_bridge_pos(at)))
}

/// `rects`, a line's from left to right, with those that touch as one: a line
/// has one for each directional run, five for the date `15/07/1448` in
/// right-to-left text (issue #959).
fn joined(rects: Vec<BridgeRect>) -> Vec<BridgeRect> {
    let mut out: Vec<BridgeRect> = Vec::with_capacity(rects.len());
    for r in rects {
        match out.last_mut() {
            Some(last) if last.y == r.y && (last.x + last.w - r.x).abs() < 0.5 => {
                last.w = r.x + r.w - last.x;
            }
            _ => out.push(r),
        }
    }
    out
}

fn contains(r: &BridgeRect, p: BridgePoint) -> bool {
    p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h
}

fn items(entries: &[cc::ListEntry]) -> Vec<ControlItem> {
    entries
        .iter()
        .map(|e| ControlItem {
            text: e.display.clone(),
            value: e.value.clone(),
        })
        .collect()
}

/// Whether the edit puts anything in.
fn inserts(edit: &engine::FormEdit) -> bool {
    !matches!(edit, engine::FormEdit::Text { inserts: false })
}

impl Engine {
    /// The innermost control the selection is in.
    fn control_at_selection(&self) -> Option<PlacedControl> {
        let sel = self.selection.as_ref()?;
        if matches!(sel.kind, SelectionKind::TableCells { .. }) {
            return None;
        }
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let (start, end) = (to_engine_pos(start), to_engine_pos(end));
        self.with_selection_doc(|d| d.content_controls_at(&start, &end))
            .into_iter()
            .find(|c| holds(c, &start, &end))
    }

    /// Issue #448 — whether the old form fields take values: in a document
    /// protected for filling in forms, outside its unprotected sections.
    fn form_fields_live(&self, at: &EnginePos) -> bool {
        if self.protection_mode() != Some(engine::ProtectionEdit::Forms) {
            return false;
        }
        self.story_active()
            || !matches!(
                self.undo.current().form_region_for_edit(
                    at,
                    at,
                    engine::FormEdit::Text { inserts: true }
                ),
                Some(engine::FormRegion::UnprotectedSection)
            )
    }

    /// Issue #448 — the old check box or list that takes values and is
    /// exactly `[start, end)`.
    pub(crate) fn form_field_between(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> Option<PlacedField> {
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        let f = self.with_selection_doc(|d| d.form_field_at(&s))?;
        (f.end == e && self.form_fields_live(&s)).then_some(f)
    }

    /// `SelectionChanged.control` for a selected old form field: a control
    /// without a frame.
    fn form_field_state(&self, geom: &[LineGeom]) -> Option<ControlState> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let f = self.form_field_between(&start, &end)?;
        Some(ControlState {
            kind: match &f.field {
                FormField::CheckBox { checked, .. } => {
                    BridgeControlKind::CheckBox { checked: *checked }
                }
                FormField::DropDown { entries, selected } => BridgeControlKind::DropDownList {
                    items: entries
                        .iter()
                        .map(|e| ControlItem {
                            text: e.clone(),
                            value: e.clone(),
                        })
                        .collect(),
                    selected: Some(*selected),
                },
            },
            title: f.name,
            tag: String::new(),
            rects: self.control_rects(geom, &start, &end, false),
            rtl: self.paragraph_direction_at(&start.path) == ShapingDirection::Rtl,
            range: BridgeLogicalRange { start, end },
            block: false,
            placeholder: false,
            content_locked: !f.enabled,
            control_locked: true,
            appearance: ControlAppearance::Hidden,
            color: None,
            clicked: false,
        })
    }

    /// Issue #448 — what Tab selects in a protected form: the next field or
    /// control that takes a value, the first one again behind the last.
    /// `None` where Tab keeps its ordinary meaning.
    pub(crate) fn next_form_stop(&self, forward: bool) -> Option<BridgeLogicalRange> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        let (start, end) = (to_engine_pos(start), to_engine_pos(end));
        if self.story_active() || !self.form_fields_live(&end) {
            return None;
        }
        let stops = self.undo.current().form_stops();
        let cmp = |a: &EnginePos, b: &EnginePos| {
            a.path.cmp_doc_order(&b.path).then(a.offset.cmp(&b.offset))
        };
        /* In front of a field the caret is not in it yet. */
        let here = stops.iter().rposition(|(s, e)| {
            cmp(s, &start).is_le()
                && cmp(&end, e).is_le()
                && !(start == end && cmp(s, &start).is_eq() && s != e)
        });
        let i = match (here, forward) {
            (Some(i), true) => i + 1,
            (Some(i), false) => i.checked_sub(1).unwrap_or(stops.len() - 1),
            (None, true) => stops
                .iter()
                .position(|(s, _)| cmp(s, &end).is_ge())
                .unwrap_or(0),
            (None, false) => stops
                .iter()
                .rposition(|(s, _)| cmp(s, &start).is_lt())
                .unwrap_or(stops.len().saturating_sub(1)),
        };
        let (s, e) = stops.get(i).or(stops.first())?.clone();
        Some(BridgeLogicalRange {
            start: to_bridge_pos(s),
            end: to_bridge_pos(e),
        })
    }

    /// `SelectionChanged.control`.
    pub(crate) fn control_state(&self, geom: &[LineGeom]) -> Option<ControlState> {
        if let Some(field) = self.form_field_state(geom) {
            return Some(field);
        }
        let c = self.control_at_selection()?;
        let text = self.with_selection_doc(|d| control_text(d, &c));
        let shown = text.as_deref().filter(|_| !c.control.placeholder);
        let selected = |entries: &[cc::ListEntry]| {
            entries
                .iter()
                .position(|e| shown == Some(e.display.as_str()))
                .map(|i| i as u32)
        };
        let kind = match &c.control.kind {
            ControlKind::RichText => BridgeControlKind::RichText,
            ControlKind::PlainText { .. } => BridgeControlKind::PlainText,
            ControlKind::CheckBox { checked, .. } => {
                BridgeControlKind::CheckBox { checked: *checked }
            }
            ControlKind::DropDownList { items: list } => BridgeControlKind::DropDownList {
                items: items(list),
                selected: selected(list),
            },
            ControlKind::ComboBox { items: list } => BridgeControlKind::ComboBox {
                items: items(list),
                selected: selected(list),
            },
            ControlKind::Date(d) => BridgeControlKind::Date {
                day: d
                    .full_date
                    .map(|(year, month, day)| ControlDay { year, month, day }),
                hijri: matches!(d.calendar, DateCalendar::Hijri | DateCalendar::UmmAlQura),
                umm_al_qura: d.calendar == DateCalendar::UmmAlQura,
                language: d.language.clone(),
            },
            ControlKind::Picture => BridgeControlKind::Picture,
            ControlKind::RepeatingSection => BridgeControlKind::RepeatingSection,
            ControlKind::RepeatingSectionItem => BridgeControlKind::RepeatingSectionItem,
            ControlKind::Group | ControlKind::Other => BridgeControlKind::Other,
        };
        let (start, end) = (to_bridge_pos(c.start.clone()), to_bridge_pos(c.end.clone()));
        let block = !c.is_run_level();
        Some(ControlState {
            kind,
            title: c.control.title.clone(),
            tag: c.control.tag.clone(),
            rects: self.control_rects(geom, &start, &end, block),
            rtl: self.paragraph_direction_at(&start.path) == ShapingDirection::Rtl,
            range: BridgeLogicalRange { start, end },
            block,
            placeholder: c.control.placeholder,
            content_locked: c.control.content_locked,
            control_locked: c.control.control_locked,
            appearance: match c.control.appearance {
                cc::ControlAppearance::BoundingBox => ControlAppearance::Frame,
                cc::ControlAppearance::Tags => ControlAppearance::Tags,
                cc::ControlAppearance::Hidden => ControlAppearance::Hidden,
            },
            color: c
                .control
                .color
                .map(|[r, g, b]| bridge::Color { r, g, b, a: 255 }),
            clicked: false,
        })
    }

    /// The content's rectangles, one per line. Around whole paragraphs a
    /// line's rectangle runs from the text's start to the far margin.
    fn control_rects(
        &self,
        geom: &[LineGeom],
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
        block: bool,
    ) -> Vec<BridgeRect> {
        if block {
            let lines: Vec<&LineGeom> = geom
                .iter()
                .filter(|l| {
                    l.path.cmp_doc_order(&start.path).is_ge()
                        && l.path.cmp_doc_order(&end.path).is_le()
                })
                .collect();
            let edges = |l: &LineGeom| -> (f32, f32) {
                let xs = || l.slots.iter().map(|s| s.x).chain([l.start_x]);
                (
                    xs().fold(f32::INFINITY, f32::min),
                    xs().fold(f32::NEG_INFINITY, f32::max),
                )
            };
            let left = lines
                .iter()
                .map(|l| edges(l).0)
                .fold(f32::INFINITY, f32::min);
            let right = lines
                .iter()
                .map(|l| edges(l).1)
                .fold(f32::NEG_INFINITY, f32::max);
            return lines
                .iter()
                .map(|l| {
                    let (x0, x1) = if l.rtl {
                        (l.hit_left, right.max(l.hit_left))
                    } else {
                        (left, (l.hit_left + l.hit_width).max(left))
                    };
                    BridgeRect {
                        x: x0,
                        y: l.y_top,
                        w: x1 - x0,
                        h: l.height,
                    }
                })
                .collect();
        }
        if start != end {
            return joined(selection_rects_geom(geom, start, end));
        }
        vec![caret_rect_geom(
            geom,
            start,
            self.caret_fallback_rect(),
            0.0,
            CaretAffinity::default(),
            LineHint::Following,
            |path| self.caret_mark_extents(path),
        )]
    }

    /// The control a click at `point` (document pixels) that resolved to
    /// `pos` takes as a whole: a check box or a placeholder. Behind the
    /// text of a paragraph that ends with a placeholder the click means
    /// the placeholder too.
    pub(crate) fn clicked_object(
        &self,
        geom: &[LineGeom],
        pos: &BridgeLogicalPos,
        point: BridgePoint,
    ) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let at = to_engine_pos(pos.clone());
        let hit = |s: &EnginePos, e: &EnginePos| {
            selection_rects_geom(geom, &to_bridge_pos(s.clone()), &to_bridge_pos(e.clone()))
                .iter()
                .any(|r| contains(r, point))
        };
        /* Issue #448 — an old check box or list of a protected form. */
        let field = self
            .with_selection_doc(|d| d.form_fields_beside(&at))
            .into_iter()
            .find(|f| hit(&f.start, &f.end) && self.form_fields_live(&f.start));
        if let Some(f) = field {
            return Some((to_bridge_pos(f.start), to_bridge_pos(f.end)));
        }
        self.with_selection_doc(|d| {
            d.content_controls_at(&at, &at).into_iter().find(|c| {
                let object =
                    c.control.placeholder || matches!(c.control.kind, ControlKind::CheckBox { .. });
                if !object || c.is_empty() || !c.is_inline() {
                    return false;
                }
                let ends_paragraph = c.control.placeholder
                    && c.end == at
                    && d.paragraph_at_path(&at.path)
                        .is_some_and(|p| p.text.len() as u32 == at.offset);
                ends_paragraph || hit(&c.start, &c.end)
            })
        })
        .map(|c| (to_bridge_pos(c.start), to_bridge_pos(c.end)))
    }

    /// Whether a drag that selected a check box or a placeholder with its
    /// press is still on it.
    pub(crate) fn press_stays_on_object(
        &mut self,
        pos: &BridgeLogicalPos,
        page_idx: u32,
        at: BridgePoint,
    ) -> bool {
        let Ok(point) = self.page_point_to_document(page_idx, at) else {
            return false;
        };
        let Ok(geom) = self.document_geometry() else {
            return false;
        };
        let Some(object) = self.clicked_object(&geom, pos, point) else {
            return false;
        };
        self.selection
            .as_ref()
            .is_some_and(|s| ordered(s.anchor.clone(), s.caret.clone()) == object)
    }

    /// Say in the reply to a click whether it hit the control's content.
    pub(crate) fn mark_control_click(mut reply: Event, point: BridgePoint) -> Event {
        if let Event::SelectionChanged {
            control: Some(c), ..
        } = &mut reply
        {
            c.clicked = c.rects.iter().any(|r| contains(r, point));
        }
        reply
    }

    /// The check box (or the old field) an arrow step from `a` to `b`
    /// crosses: the caret stops ON it, so Space can tick it.
    pub(crate) fn check_box_between(
        &self,
        a: &BridgeLogicalPos,
        b: &BridgeLogicalPos,
    ) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let (lo, hi) = ordered(a.clone(), b.clone());
        (self.check_box_at(&lo, &hi).is_some() || self.form_field_between(&lo, &hi).is_some())
            .then_some((lo, hi))
    }

    /// Whether Space ticks `[start, end)`.
    pub(crate) fn space_ticks(&self, start: &BridgeLogicalPos, end: &BridgeLogicalPos) -> bool {
        self.check_box_at(start, end).is_some()
            || self
                .form_field_between(start, end)
                .is_some_and(|f| matches!(f.field, FormField::CheckBox { .. }))
    }

    /// The check box whose content is exactly `[start, end)`.
    fn check_box_at(
        &self,
        start: &BridgeLogicalPos,
        end: &BridgeLogicalPos,
    ) -> Option<PlacedControl> {
        if start == end {
            return None;
        }
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        self.with_selection_doc(|d| d.content_controls_at(&s, &e))
            .into_iter()
            .find(|c| {
                matches!(c.control.kind, ControlKind::CheckBox { .. }) && c.start == s && c.end == e
            })
    }

    /// The refusal of an edit a control does not take.
    pub(crate) fn refuse_control_edit(
        &mut self,
        name: &str,
        cmd: Option<&Command>,
        why: ControlRefusal,
    ) -> Event {
        let (kind, text) = match why {
            ControlRefusal::ContentLocked => (
                bridge::ErrorKind::ControlContentLocked,
                "the content of this control is locked",
            ),
            ControlRefusal::ControlLocked => (
                bridge::ErrorKind::ControlLocked,
                "this control cannot be deleted",
            ),
            ControlRefusal::ChooseFromList => (
                bridge::ErrorKind::ControlNotTypable,
                "an item is chosen from the list, not typed",
            ),
            ControlRefusal::NoTyping => (
                bridge::ErrorKind::ControlNotTypable,
                "nothing can be typed into this control",
            ),
        };
        /* A refused IME commit must not leave its preview painted. */
        if matches!(cmd, Some(Command::EndComposition { .. })) && self.take_composition().is_some()
        {
            let _ = self.render_document(None);
        }
        Event::Error {
            message: format!("{name}: {text}"),
            kind: Some(kind),
            command: None,
        }
    }

    /// Edits that meet a content control, before dispatch. `Some` = handled
    /// here (refused, or done the control's way).
    pub(crate) fn control_gate(&mut self, cmd: &Command) -> Option<Event> {
        /* Character formatting by another name. */
        let changes_characters = match cmd {
            Command::ChangeCase { .. } | Command::PasteFormatting => true,
            Command::ClearFormatting { scope } => *scope != bridge::ClearFormattingScope::Paragraph,
            _ => false,
        };
        match self.protection_class(cmd) {
            _ if matches!(cmd, Command::SetLink { .. } | Command::RemoveLink) => {
                self.control_link_gate(cmd)
            }
            class if changes_characters || class == ProtectionClass::Formatting => {
                let sel = self.selection.as_ref()?;
                let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
                self.locked_content(&start, &end).then(|| {
                    self.refuse_control_edit(
                        cmd.kind().name(),
                        Some(cmd),
                        ControlRefusal::ContentLocked,
                    )
                })
            }
            ProtectionClass::Text => self.control_text_gate(cmd),
            ProtectionClass::Recorded | ProtectionClass::Other => {
                let (start, end) = self.insertion_range(cmd)?;
                let why = self.with_selection_doc(|d| {
                    let at = |p| to_engine_pos(clamp_pos(d, p));
                    d.control_refusal(&at(start), &at(end), true)
                })?;
                Some(self.refuse_control_edit(cmd.kind().name(), Some(cmd), why))
            }
            _ => None,
        }
    }

    /// What a command that is no typing takes the place of when it puts
    /// something in: the selection, as typing does, or nothing (the range is
    /// empty). `None`: it puts nothing in. A command that names no place acts
    /// where `live_place` says.
    fn insertion_range(&self, cmd: &Command) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let selection = self.selection.as_ref();
        let selected = || selection.map(|s| ordered(s.anchor.clone(), s.caret.clone()));
        let at = match cmd {
            Command::InsertHorizontalLine
            | Command::InsertReference { .. }
            | Command::InsertColumnBreak => return selected(),
            Command::InsertPageBreak { at } => match (selected()?, at) {
                ((start, end), Some(at)) if start == end => at.clone(),
                (range, _) => return Some(range),
            },
            Command::InsertSectionBreak { at, .. } => match at {
                Some(at) => at.clone(),
                None => selected()?.0,
            },
            Command::InsertImage { at, .. } => {
                let at = self.caret_place(at)?;
                match selected() {
                    Some((start, end)) if start == at || end == at => return Some((start, end)),
                    _ => at,
                }
            }
            Command::InsertField { at, .. }
            | Command::SetFieldInstruction { at, .. }
            | Command::InsertFootnote { at }
            | Command::InsertEndnote { at }
            | Command::InsertTextBox { at, .. }
            | Command::InsertToc { at, .. } => self.caret_place(at)?,
            Command::InsertCaption {
                picture: Some(at), ..
            } => at.clone(),
            Command::SetDropCap { at, .. } => {
                at.clone().or_else(|| self.shown_paragraph_start())?
            }
            Command::InsertTable { .. }
            | Command::InsertTableAtCaret { .. }
            | Command::InsertCaption { .. }
            | Command::InsertTableOfFigures { .. } => selection?.caret.clone(),
            _ => return None,
        };
        Some((at.clone(), at))
    }

    /// Making, changing or removing a link acts on the link the caret
    /// touches, or on the selected text ([`Self::link_scope`]), which is what
    /// has to be free: it can lie in a control the caret stands beside.
    fn control_link_gate(&mut self, cmd: &Command) -> Option<Event> {
        use engine::LinkScope as S;
        let doc = self.selection_doc();
        let scope = self.link_scope(&doc)?;
        let types = match cmd {
            Command::RemoveLink => false,
            _ if self.selected_placeholder(&doc).is_some() => true,
            Command::SetLink { text: Some(t), .. } if !t.is_empty() => {
                doc.link_text(&scope).is_some_and(|shown| shown != *t)
            }
            _ => false,
        };
        let ranges: Vec<(&EngineBlockPath, u32, u32)> = match &scope {
            S::Link { path, link } => vec![(path, link.start, link.end)],
            S::Text { lo, hi, .. } if lo == hi && matches!(cmd, Command::RemoveLink) => {
                return None;
            }
            S::Text { path, lo, hi } => vec![(path, *lo, *hi)],
            S::Many(targets) => targets.iter().map(|t| (&t.path, t.lo, t.hi)).collect(),
        };
        let why = ranges.into_iter().find_map(|(path, lo, hi)| {
            let at = |offset| EnginePos {
                path: path.clone(),
                offset,
            };
            let inserts = types || lo == hi;
            doc.control_refusal(&at(lo), &at(hi), inserts)
                .filter(|why| inserts || *why == ControlRefusal::ContentLocked)
        })?;
        Some(self.refuse_control_edit(cmd.kind().name(), Some(cmd), why))
    }

    /// The placeholder the selection covers, in `doc`, the tree it addresses.
    pub(crate) fn selected_placeholder(
        &self,
        doc: &DocumentTree,
    ) -> Option<(BridgeLogicalPos, BridgeLogicalPos)> {
        let sel = self.selection.as_ref()?;
        let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
        doc.placeholder_at(&to_engine_pos(start.clone()), &to_engine_pos(end.clone()))
            .map(|_| (start, end))
    }

    /// [`Self::settle_controls`] for `new`, the whole document after an edit
    /// of the story the selection is in.
    pub(crate) fn settle_live_story(
        &self,
        new: DocumentTree,
        caret: &BridgeLogicalPos,
    ) -> (DocumentTree, Option<(BridgeLogicalPos, BridgeLogicalPos)>) {
        let old = self.selection_doc();
        let Some(part) = self.active_story.part() else {
            return self.settle_controls(&old, new, caret);
        };
        let Some(tree) = new.story_tree(&part) else {
            return (new, None);
        };
        let (tree, placed) = self.settle_controls(&old, tree, caret);
        (write_story(&new, &part, &tree), placed)
    }

    /// Text typed (committed, pasted) over the beginning of a run-level
    /// control's content stays in the control: text inserted AT the opener
    /// would land in front of it (the travel rule of issue #245), so it goes
    /// in behind the old text, which is then taken out. In review mode the
    /// old text stays: [`place_beside_struck`].
    fn replace_from_opener(
        &mut self,
        cmd: &Command,
        doc: &DocumentTree,
        target: &TextTarget,
    ) -> Option<Event> {
        let (start, end) = (&target.start, &target.end);
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        let from_opener = !self.tracking_changes
            && !target.text.is_empty()
            && !target.text.contains('\n')
            && s.path == e.path
            && s.offset < e.offset
            && doc
                .content_controls_at(&s, &e)
                .iter()
                .any(|c| c.is_run_level() && !c.control.placeholder && c.start == s && c.end != e);
        if !from_opener {
            return None;
        }
        let out = doc.insert_text(e.clone(), &target.text).delete_range(s, e);
        /* Issue #512 audit: `start` comes out of `text_intent`, which builds
        it from the live selection or a clamped position, never from a raw
        wire offset, so the add cannot wrap. */
        let caret = BridgeLogicalPos {
            path: start.path.clone(),
            offset: start.offset + target.text.len() as u32,
        };
        Some(self.perform_form_edit(cmd, |engine| {
            engine.commit_in_selection_doc(out, caret.clone(), caret)
        }))
    }

    /// Whether `[start, end]` reaches into locked content without covering
    /// its control whole.
    fn locked_content(&self, start: &BridgeLogicalPos, end: &BridgeLogicalPos) -> bool {
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        /* As an insertion at a caret: its edges are outside. */
        let inserts = start == end;
        self.with_selection_doc(|d| d.control_refusal(&s, &e, inserts))
            == Some(ControlRefusal::ContentLocked)
    }

    fn control_text_gate(&mut self, cmd: &Command) -> Option<Event> {
        if matches!(cmd, Command::SetControlValue { .. }) {
            return None;
        }
        let TextIntent::Edit(target) = self.text_intent(cmd) else {
            return None;
        };
        let (start, end) = (target.start.clone(), target.end.clone());
        let name = cmd.kind().name();
        let (s, e) = (to_engine_pos(start.clone()), to_engine_pos(end.clone()));
        let doc = self.selection_doc();
        let selected = self
            .selection
            .as_ref()
            .is_some_and(|sel| sel.anchor != sel.caret);
        match cmd {
            Command::InsertText { text, .. } if text == " " && self.space_ticks(&start, &end) => {
                return Some(
                    self.do_set_control_value(start, ControlValue::Check { checked: None }),
                );
            }
            Command::DeleteAtCaret { .. } if !selected => {
                /* A step that reaches a placeholder selects it. */
                let (ws, we) = doc
                    .widen_over_placeholders(&s, &e)
                    .unwrap_or((s.clone(), e.clone()));
                if doc.placeholder_at(&ws, &we).is_some() {
                    self.pending_format = None;
                    self.store_selection(to_bridge_pos(ws), to_bridge_pos(we), None);
                    return Some(self.selection_changed());
                }
            }
            Command::DeleteAtCaret { forward, by_word } => {
                if let Some(c) = doc.placeholder_at(&s, &e) {
                    return Some(self.delete_on_placeholder(name, &doc, &c, *forward, *by_word));
                }
                /* Both keys take a selected box away. */
                if let Some(c) = self.check_box_at(&start, &end) {
                    return Some(self.delete_on_placeholder(name, &doc, &c, true, *by_word));
                }
            }
            Command::SplitParagraph { .. } => {
                /* These hold one line of text; Word's Enter does nothing
                in them, and breaks the line where the control allows
                several. */
                let inside = doc
                    .content_controls_at(&s, &e)
                    .into_iter()
                    .find(|c| c.is_run_level() && holds(c, &s, &e));
                match inside.map(|c| (c.control.kind, c.control.content_locked)) {
                    Some((ControlKind::PlainText { multi_line: true }, false)) => {
                        return Some(self.do_insert_text_interactive(start, "\u{2028}".to_owned()));
                    }
                    Some((
                        ControlKind::PlainText { .. }
                        | ControlKind::ComboBox { .. }
                        | ControlKind::Date(_),
                        false,
                    )) => return Some(self.selection_changed()),
                    _ => {}
                }
            }
            _ => {}
        }
        match doc.control_refusal(&s, &e, inserts(&target.edit)) {
            Some(why) => Some(self.refuse_control_edit(name, Some(cmd), why)),
            None => self.replace_from_opener(cmd, &doc, &target),
        }
    }

    /// Backspace / Delete on the selected placeholder (or box) of `c`.
    fn delete_on_placeholder(
        &mut self,
        name: &str,
        doc: &DocumentTree,
        c: &PlacedControl,
        forward: bool,
        by_word: bool,
    ) -> Event {
        if c.control.control_locked {
            return self.refuse_control_edit(name, None, ControlRefusal::ControlLocked);
        }
        /* The controls of a protected form stay where they are. */
        if self.protection_mode().is_some() {
            return self.selection_changed();
        }
        let start = to_bridge_pos(c.start.clone());
        if forward {
            let Some(freed) = doc.without_control(c) else {
                return self.selection_changed();
            };
            let out = freed.delete_range(c.start.clone(), c.end.clone());
            return self.commit_in_selection_doc(out, start.clone(), start);
        }
        if c.start.offset == 0 && !c.is_run_level() {
            return self.selection_changed();
        }
        self.pending_format = None;
        self.store_selection(start.clone(), start, None);
        let step = Command::DeleteAtCaret { forward, by_word };
        match self.control_gate(&step) {
            Some(handled) => handled,
            None => self.do_delete_at_caret(forward, by_word),
        }
    }

    /// Commit `doc` — the body or the active story, whichever the selection
    /// addresses — as one undo step and select `[anchor, caret]`.
    fn commit_in_selection_doc(
        &mut self,
        doc: DocumentTree,
        anchor: BridgeLogicalPos,
        caret: BridgeLogicalPos,
    ) -> Event {
        if self.story_active() {
            self.commit_story_edit_at(&doc, anchor, caret)
        } else {
            self.commit_edit_at(doc, anchor, caret)
        }
    }

    /// What the emptied control `c` shows: the glossary entry it names,
    /// else what it showed when the document was opened, else Word's text
    /// for its kind.
    fn placeholder_content(&self, c: &PlacedControl) -> ControlContent {
        let package = self.undo.current().source_package.as_deref();
        let named = c.control.placeholder_part.as_deref().and_then(|name| {
            glossary::placeholder_text(package?.entry(glossary::GLOSSARY_PART)?, name)
        });
        ControlContent {
            text: named
                .or_else(|| c.placeholder_text.clone())
                .unwrap_or_else(|| c.control.default_placeholder().to_owned()),
            style: glossary::placeholder_style(package.and_then(|p| p.entry("word/styles.xml"))),
            symbol: None,
        }
    }

    /// `doc` with the placeholder back in the control `c`.
    fn with_placeholder(
        &self,
        doc: &DocumentTree,
        c: &PlacedControl,
    ) -> Option<(DocumentTree, EnginePos, EnginePos)> {
        doc.with_control_content(c, &self.placeholder_content(c), |xml| {
            let xml = cc::with_full_date(xml, None).unwrap_or_else(|| xml.to_vec());
            cc::with_placeholder_flag(&xml, true)
        })
    }

    /// What a text edit leaves to do for the control the caret is in now
    /// (`old` → `new`): an emptied one shows its placeholder again (and it
    /// is selected: the answer's range), a temporary one goes, a date typed
    /// by hand is no longer the stored one.
    pub(crate) fn settle_controls(
        &self,
        old: &DocumentTree,
        new: DocumentTree,
        caret: &BridgeLogicalPos,
    ) -> (DocumentTree, Option<(BridgeLogicalPos, BridgeLogicalPos)>) {
        let at = to_engine_pos(clamp_pos(&new, caret.clone()));
        let here = new.content_controls_at(&at, &at);
        for c in here {
            if c.control.placeholder || (c.is_run_level() && c.start == at && !c.is_empty()) {
                continue;
            }
            let Some(before) = earlier_form(old, &new, &c) else {
                continue;
            };
            if c.is_empty() {
                if before.is_empty() || !c.control.has_placeholder() {
                    continue;
                }
                if let Some((out, s, e)) = self.with_placeholder(&new, &c) {
                    return (out, Some((to_bridge_pos(s), to_bridge_pos(e))));
                }
                continue;
            }
            let text = control_text(&new, &c);
            if text.is_none() || text == control_text(old, &before) && !before.control.placeholder {
                continue;
            }
            if c.control.temporary {
                if let Some(out) = new.without_control(&c) {
                    return (out, None);
                }
            }
            if let ControlKind::Date(d) = &c.control.kind
                && let Some(day) = d.full_date
                && control_date_text(d, day) != text
                && let Some(out) = new.with_control_bytes(&c, |xml| cc::with_full_date(xml, None))
            {
                return (out, None);
            }
        }
        (new, None)
    }

    /// Issue #1121 — `new`, what a decision about tracked changes made of
    /// `old`: every control it emptied shows its prompt again, in every story,
    /// wherever the caret is.
    pub(crate) fn with_prompts_back(
        &self,
        old: &DocumentTree,
        new: &DocumentTree,
        map: &engine::ResolveMap,
    ) -> (DocumentTree, Vec<PromptBack>) {
        let mut out = new.clone();
        let mut back = Vec::new();
        let tree = |doc: &DocumentTree, at: &engine::StoryRef| match at.is_body() {
            true => Some(doc.clone()),
            false => doc.story_tree(at),
        };
        for (was, is) in map.changed_stories(new) {
            let (Some(before), Some(mut story)) = (tree(old, &was), tree(&out, &is)) else {
                continue;
            };
            let before = before.content_controls();
            let mut after = story.content_controls();
            let put = back.len();
            /* From the end, so that the places in front stay; read again after
            each: a control around another one is not empty any more. */
            for i in (0..after.len()).rev() {
                let c = &after[i];
                if !c.is_empty() || c.control.placeholder || !c.control.has_placeholder() {
                    continue;
                }
                if earlier_among(&before, &after, i).is_none_or(|c| c.is_empty()) {
                    continue;
                }
                let Some((filled, start, end)) = self.with_placeholder(&story, c) else {
                    continue;
                };
                back.push(PromptBack {
                    story: was.clone(),
                    len: end.offset.saturating_sub(start.offset),
                    at: start,
                });
                story = filled;
                after = story.content_controls();
            }
            if back.len() > put {
                out = match is.is_body() {
                    true => story,
                    false => write_story(&out, &is, &story),
                };
            }
        }
        (out, back)
    }

    /// Issue #448 — tick an old check box or choose an entry of an old list.
    fn set_form_field(
        &mut self,
        doc: &DocumentTree,
        f: PlacedField,
        value: &ControlValue,
    ) -> Event {
        const NAME: &str = "SetControlValue";
        if !f.enabled {
            return self.refuse_control_edit(NAME, None, ControlRefusal::ContentLocked);
        }
        let changed = match (&f.field, value) {
            (FormField::CheckBox { checked, .. }, ControlValue::Check { checked: want }) => {
                let want = want.unwrap_or(!*checked);
                if want == *checked {
                    return self.selection_changed();
                }
                doc.with_form_field(&f.start, |xml| form_field::with_checked(xml, want))
            }
            (FormField::DropDown { entries, selected }, ControlValue::Item { index }) => {
                if *index as usize >= entries.len() {
                    return Event::error_kind(
                        bridge::ErrorKind::InvalidArgument,
                        format!("{NAME}: the list has no item {index}"),
                    );
                }
                if index == selected {
                    return self.selection_changed();
                }
                doc.with_form_field(&f.start, |xml| form_field::with_selected(xml, *index))
            }
            _ => None,
        };
        match changed {
            Some(out) => {
                self.pending_format = None;
                self.commit_in_selection_doc(out, to_bridge_pos(f.start), to_bridge_pos(f.end))
            }
            None => Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                format!("{NAME}: the field takes no such value"),
            ),
        }
    }

    /// `Command::SetControlValue`.
    pub(crate) fn do_set_control_value(
        &mut self,
        at: BridgeLogicalPos,
        value: ControlValue,
    ) -> Event {
        const NAME: &str = "SetControlValue";
        let doc = self.selection_doc();
        let pos = to_engine_pos(clamp_pos(&doc, at));
        if let Some(f) = doc.form_field_at(&pos)
            && self.form_fields_live(&pos)
        {
            return self.set_form_field(&doc, f, &value);
        }
        let fits = |k: &ControlKind| {
            matches!(
                (k, &value),
                (ControlKind::CheckBox { .. }, ControlValue::Check { .. })
                    | (
                        ControlKind::DropDownList { .. } | ControlKind::ComboBox { .. },
                        ControlValue::Item { .. }
                    )
                    | (ControlKind::Date(_), ControlValue::Date { .. })
            )
        };
        let Some(c) = doc
            .content_controls_at(&pos, &pos)
            .into_iter()
            .find(|c| fits(&c.control.kind))
        else {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                format!("{NAME}: no control takes this value there"),
            );
        };
        if c.control.content_locked {
            return self.refuse_control_edit(NAME, None, ControlRefusal::ContentLocked);
        }
        let text_now = control_text(&doc, &c);
        let Some(text_now) = text_now else {
            return Event::error_kind(
                bridge::ErrorKind::UnsupportedHere,
                format!("{NAME}: the control holds more than one paragraph"),
            );
        };
        let own_text = !c.control.placeholder && !c.is_empty();
        let style = if own_text {
            doc.paragraph_at_path(&c.start.path)
                .map(|p| p.style_at(c.start.offset))
                .unwrap_or_default()
        } else {
            control_style(&c)
        };
        let shown = |text: String| ControlContent {
            text,
            style: style.clone(),
            symbol: None,
        };
        let filled = match (&c.control.kind, &value) {
            (ControlKind::CheckBox { checked, on, off }, ControlValue::Check { checked: want }) => {
                let want = want.unwrap_or(!*checked);
                if want == *checked && own_text {
                    return self.selection_changed();
                }
                let (glyph, other) = if want { (on, off) } else { (off, on) };
                let mut content = shown(String::new());
                if text_pipeline::SymbolFont::of_family(&glyph.font).is_some() {
                    let code = if glyph.code < 0x100 {
                        0xF000 + glyph.code
                    } else {
                        glyph.code
                    };
                    content.symbol = Some((glyph.font.clone(), code));
                } else {
                    content.text = char::from_u32(glyph.code)
                        .map(String::from)
                        .unwrap_or_default();
                    if glyph.font != other.font || !own_text {
                        content.style.font_family = parse_font_family(&glyph.font);
                    }
                }
                doc.with_control_content(&c, &content, |xml| {
                    let xml = cc::with_checked(xml, want)?;
                    cc::with_placeholder_flag(&xml, false)
                })
            }
            (
                ControlKind::DropDownList { items } | ControlKind::ComboBox { items },
                ControlValue::Item { index },
            ) => {
                let Some(item) = items.get(*index as usize) else {
                    return Event::error_kind(
                        bridge::ErrorKind::InvalidArgument,
                        format!("{NAME}: the list has no item {index}"),
                    );
                };
                /* The first entry Word gives a new list says what the
                placeholder says and brings it back. */
                let nothing =
                    item.value.is_empty() || item.display == self.placeholder_content(&c).text;
                if nothing {
                    if c.control.placeholder {
                        return self.selection_changed();
                    }
                    self.with_placeholder(&doc, &c)
                } else {
                    if own_text && text_now == item.display {
                        return self.selection_changed();
                    }
                    doc.with_control_content(&c, &shown(item.display.clone()), |xml| {
                        let xml =
                            cc::with_last_value(xml, &item.value).unwrap_or_else(|| xml.to_vec());
                        cc::with_placeholder_flag(&xml, false)
                    })
                }
            }
            (ControlKind::Date(spec), ControlValue::Date { year, month, day }) => {
                let date = (*year, *month, *day);
                let Some(text) = control_date_text(spec, date) else {
                    return Event::error_kind(
                        bridge::ErrorKind::InvalidArgument,
                        format!("{NAME}: {year}-{month}-{day} is not a day"),
                    );
                };
                if own_text && text == text_now && spec.full_date == Some(date) {
                    return self.selection_changed();
                }
                doc.with_control_content(&c, &shown(text), |xml| {
                    let xml = cc::with_full_date(xml, Some(date))?;
                    cc::with_placeholder_flag(&xml, false)
                })
            }
            _ => None,
        };
        let Some((mut out, s, e)) = filled else {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                format!("{NAME}: the control is gone"),
            );
        };
        let again = out
            .content_controls_at(&s, &e)
            .into_iter()
            .find(|n| n.start == s && n.end == e && fits(&n.control.kind));
        let whole = again
            .as_ref()
            .is_some_and(|n| n.control.placeholder || !n.control.typable());
        if let Some(n) = again.filter(|n| n.control.temporary && !n.control.placeholder)
            && let Some(freed) = out.without_control(&n)
        {
            out = freed;
        }
        let (s, e) = (to_bridge_pos(s), to_bridge_pos(e));
        self.pending_format = None;
        /* A box, a placeholder or a list's item stays selected as the one
        object it is; behind a date or a combo box's text the caret waits
        inside the control. */
        let anchor = if whole { s } else { e.clone() };
        self.commit_in_selection_doc(out, anchor, e)
    }
}
