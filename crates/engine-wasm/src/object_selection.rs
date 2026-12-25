//! Issues #1024 / #903 — a picture, shape, chart or line selected as an object.
//!
//! The engine holds it as a kind of selection ([`SelectionKind::Object`]) whose
//! range is exactly the object's character. So no button or key hands a picture
//! over: what is typed or put in goes behind it ([`bridge::CommandMeta::inserts`]),
//! another picture takes its place, and everything else — formatting, a delete, a
//! copy, a link, a caption — reads the one selection there is.
//!
//! Issue #1388 — it is that kind whoever made it: a selection that is exactly one
//! object is the object ([`Engine::object_after`]), so Shift and an arrow reach
//! what a click reaches. What the next arrow does is decided here too
//! ([`Engine::face_object`]): the page may not have heard yet what is selected.

use super::*;
use bridge::{CommandKind, HeaderFooterArea};

/// What the shell shows handles on ([`Engine::image_geometry`]).
pub(super) fn is_object(kind: &engine::InlineKind) -> bool {
    kind.has_frame()
}

/// As far apart as the two sides of an object.
fn is_object_long(a: &BridgeLogicalPos, b: &BridgeLogicalPos) -> bool {
    a.offset.abs_diff(b.offset) == OBJECT_LEN as u32 && a.path == b.path
}

/// One object and no text lies between the two ends.
pub(super) fn is_one_object(
    doc: &DocumentTree,
    a: &BridgeLogicalPos,
    b: &BridgeLogicalPos,
) -> bool {
    let at = a.offset.min(b.offset);
    is_object_long(a, b)
        && doc
            .paragraph_at_path(&bridge_to_engine_path(a.path.clone()))
            .is_some_and(|p| {
                let mut objects = p.inline_objects.iter();
                objects.any(|io| io.at == at && is_object(&io.kind))
            })
}

fn covers_object(doc: &DocumentTree, sel: &SelectionState) -> bool {
    is_one_object(doc, &sel.anchor, &sel.caret)
}

/// `sel`, or behind the object it is, or the formula it is in.
pub(super) fn behind(sel: SelectionState) -> SelectionState {
    if !matches!(
        sel.kind,
        SelectionKind::Object { .. } | SelectionKind::Equation { .. }
    ) {
        return sel;
    }
    let (_, behind) = ordered(sel.anchor, sel.caret);
    caret_at(behind)
}

pub(super) fn caret_at(pos: BridgeLogicalPos) -> SelectionState {
    SelectionState {
        anchor: pos.clone(),
        caret: pos,
        ideal_x: None,
        kind: SelectionKind::Linear,
    }
}

/// The object `at` selected, as a whole.
pub(super) fn object_selection(path: BridgeBlockPath, at: u32) -> SelectionState {
    let edge = |offset| BridgeLogicalPos {
        path: path.clone(),
        offset,
    };
    SelectionState {
        anchor: edge(at),
        caret: edge(at.saturating_add(OBJECT_LEN as u32)),
        ideal_x: None,
        kind: SelectionKind::Object { marked: false },
    }
}

/// Whether what `cmd` selects stays text, one object or not: Tab takes the
/// content of a cell, and the next Tab the next cell's; a selection out of the
/// journal is what it was.
fn selects_text(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::RestoreSelection { .. }
            | Command::MoveCaret {
                direction: MoveDirection::NextCell | MoveDirection::PrevCell,
                ..
            }
    )
}

/// The object selected before a command ([`Engine::object_before`]).
pub(super) struct ObjectBefore {
    selected: Option<SelectionState>,
    /// The caret went behind it for the command, or into it.
    left: bool,
    /// Into the text of a selected text box: the session it left.
    entered: Option<text_box_object::Outside>,
    /// [`selects_text`].
    text: bool,
    document: (u64, u64),
}

impl Engine {
    /// `Command::SelectObject`.
    pub(super) fn do_select_object(
        &mut self,
        path: BridgeBlockPath,
        at: u32,
        story: Option<(HeaderFooterArea, String)>,
    ) -> Event {
        let sel = object_selection(path, at);
        let edited = self.bridge_story_ref().map(|s| (s.area, s.rid));
        /* Issue #167 — the border of a text box whose text is being edited
        is an object of the story around it: the way there leads out. */
        let around = match edited == story {
            true => None,
            false => self.story_around(story.as_ref()),
        };
        let there = match &around {
            Some(outer) => covers_object(&self.doc_of_story(outer), &sel),
            None => edited == story && self.with_selection_doc(|d| covers_object(d, &sel)),
        };
        if !there {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "SelectObject: no object at that place in the story being edited",
            );
        }
        if let Some(outer) = around {
            self.flush_composition_for_story_switch();
            self.go_out_to(outer);
        }
        self.pending_format = None;
        self.caret_affinity = CaretAffinity::default();
        self.selection = Some(sel);
        self.announce_box("Text box selected");
        self.selection_changed()
    }

    /// Select the object that ends at `behind`, where the command that put it
    /// in has left the caret (issue #506: as if it had been clicked).
    pub(super) fn select_inserted_object(&mut self, behind: &BridgeLogicalPos) {
        let at_caret = |s: &SelectionState| s.anchor == *behind && s.caret == *behind;
        if self.selection.as_ref().is_some_and(at_caret) {
            let at = behind.offset - OBJECT_LEN as u32;
            self.selection = Some(object_selection(behind.path.clone(), at));
        }
    }

    pub(super) fn object_is_selected(&self) -> bool {
        let kind = self.selection.as_ref().map(|s| &s.kind);
        matches!(kind, Some(SelectionKind::Object { .. }))
    }

    /// One is selected that stands in its line like a letter, and is `what`.
    pub(super) fn one_in_the_line_is_selected(
        &self,
        what: fn(&engine::InlineObject) -> bool,
    ) -> bool {
        let Some(sel) = self.selection.as_ref() else {
            return false;
        };
        let at = sel.anchor.offset.min(sel.caret.offset);
        let path = bridge_to_engine_path(sel.anchor.path.clone());
        let is = |o: &engine::InlineObject| o.at == at && !o.is_floating() && what(o);
        self.object_is_selected()
            && self.with_selection_doc(|d| {
                d.paragraph_at_path(&path)
                    .is_some_and(|p| p.inline_objects.iter().any(is))
            })
    }

    /// The selection says it is an object, and covers none.
    pub(super) fn object_is_gone(&self) -> bool {
        self.object_is_selected()
            && !self
                .selection
                .as_ref()
                .is_some_and(|s| self.with_selection_doc(|d| covers_object(d, s)))
    }

    /// Issue #1388 — the selection is exactly one object, and not the mark of
    /// its paragraph too.
    fn is_exactly_an_object(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| {
            is_object_long(&s.anchor, &s.caret)
                && self.live_mark_selection().is_none()
                && self.with_selection_doc(|d| covers_object(d, s))
        })
    }

    /// Whether Right (else Left) leads from in front of an object over it. An
    /// object of a right-to-left run lies the other way round than its
    /// paragraph may say; one that floats stands in no line.
    pub(super) fn leads_over(
        &self,
        front: &BridgeLogicalPos,
        behind: &BridgeLogicalPos,
        going_right: bool,
    ) -> bool {
        let geom = self.geometry_at_caret(front).unwrap_or_default();
        let (affinity, hint) = (CaretAffinity::default(), LineHint::Following);
        let over = |right| {
            let step = visual_walk::step(&geom, front, affinity, hint, right);
            self.end_of_step(front, &geom, step, right).0 == *behind
        };
        let rtl = self.paragraph_direction_at(&front.path) == ShapingDirection::Rtl;
        over(going_right) || !over(!going_right) && going_right != rtl
    }

    /// Issue #1388 — the ends of `sel`, a selected object, for a key that moves
    /// the caret. With Shift an object that was marked from the text keeps
    /// them, as marked text does. One taken as a whole has no moving end yet:
    /// it grows to the side of the key. Without Shift the caret starts on the
    /// object's own line, on that side of it; Left and Right alone end there
    /// and do not come here.
    pub(super) fn face_object(
        &mut self,
        sel: &mut SelectionState,
        direction: MoveDirection,
        extend: bool,
    ) {
        use MoveDirection as D;
        match sel.kind {
            SelectionKind::Object { marked, .. } if !(marked && extend) => {}
            _ => return,
        }
        let (front, behind) = ordered(sel.anchor.clone(), sel.caret.clone());
        let rtl = self.paragraph_direction_at(&front.path) == ShapingDirection::Rtl;
        let ahead = match direction {
            D::Left | D::Right => self.leads_over(&front, &behind, direction == D::Right),
            D::WordLeft | D::WordRight => (direction == D::WordRight) != rtl,
            D::Down | D::PageDown | D::ParagraphDown | D::DocEnd => true,
            D::LineEnd => extend,
            _ => false,
        };
        self.caret_affinity = CaretAffinity::default();
        self.caret_line_hint = if ahead {
            LineHint::Preceding
        } else {
            LineHint::Following
        };
        let (anchor, caret) = if ahead {
            (front, behind)
        } else {
            (behind, front)
        };
        sel.anchor = if extend { anchor } else { caret.clone() };
        sel.caret = caret;
    }

    /// Where a selection that grows to `to` begins (Shift + click) while an
    /// object that was taken as a whole is selected: it stays in it.
    pub(super) fn object_anchor(&self, to: &BridgeLogicalPos) -> Option<BridgeLogicalPos> {
        let sel = self.selection.as_ref()?;
        let whole = matches!(sel.kind, SelectionKind::Object { marked: false, .. });
        let (front, behind) = ordered(sel.anchor.clone(), sel.caret.clone());
        let back = ordered(to.clone(), front.clone()).0 == *to;
        whole.then_some(if back { behind } else { front })
    }

    /// The selection is an object's exactly while it covers one.
    pub(super) fn check_object(&mut self) {
        if self.object_is_gone()
            && let Some(sel) = self.selection.as_mut()
        {
            sel.kind = SelectionKind::Linear;
        }
    }

    /// Before a command: what is put in goes behind a selected object, so the
    /// caret goes there before anything asks where the command will act. Only
    /// what comes off the clipboard takes the object's place, and a picture that
    /// of a picture in the line, one just put in too (issues #789 / #965, Word
    /// for the web). What is typed over a text box goes into its text (#167).
    pub(super) fn object_before(&mut self, cmd: &Command) -> ObjectBefore {
        let document = (self.undo.revision(), self.mutation_seq);
        /* Issue #898 — so is the formula the caret is in, of what it does not
        take itself. */
        let object = self.object_is_selected() || self.in_equation() && !formula_edit::takes(cmd);
        let selected = self.selection.clone().filter(|_| object);
        let replaces = match cmd {
            Command::PastePlain { .. } | Command::PasteHtml { .. } => true,
            Command::InsertImage {
                at: None, pasted, ..
            } => *pasted || self.one_in_the_line_is_selected(engine::InlineObject::is_picture),
            _ => false,
        };
        let goes_behind = cmd.meta().inserts && !replaces;
        let entered = match cmd {
            Command::InsertText { at: None, .. } | Command::BeginComposition { at: None } => {
                self.go_into_box()
            }
            _ => None,
        };
        /* Issue #1305 — Enter on a shape is about the shape: it gets a text. */
        let stays = matches!(cmd, Command::SplitParagraph { at: None })
            && self.selected_empty_shape().is_some();
        let left = entered.is_some() || !stays && goes_behind && selected.is_some();
        if left && entered.is_none() {
            self.selection = selected.clone().map(behind);
        }
        ObjectBefore {
            selected,
            left,
            entered,
            text: selects_text(cmd),
            document,
        }
    }

    /// After it: an object the command was to go behind is selected again when
    /// nothing was put in, a refusal above all; one that was formatted, linked
    /// or moved by an edit elsewhere stays selected; and what selects exactly
    /// an object selects it as one, whichever command it is (issue #1388), an
    /// Undo or Redo that goes back to it too.
    pub(super) fn object_after(
        &mut self,
        was: ObjectBefore,
        command: CommandKind,
        evt: &mut Event,
    ) {
        let changed = (self.undo.revision(), self.mutation_seq) != was.document;
        let composes =
            command == CommandKind::BeginComposition && !matches!(evt, Event::Error { .. });
        if was.left && !changed && !composes {
            if let Some(outside) = was.entered {
                self.go_back_to(outside);
            }
            self.selection = was.selected;
            if let Event::SelectionChanged {
                pictures_not_pasted,
                ..
            } = evt
            {
                let notes = std::mem::take(pictures_not_pasted);
                *evt = with_pictures_not_pasted(self.selection_changed(), notes);
            }
            return;
        }
        let meta = command.meta();
        let undone = changed && matches!(command, CommandKind::Undo | CommandKind::Redo);
        let kept = was.selected.map(|s| s.kind);
        let kept = kept.filter(|_| meta.mutates_doc || !meta.moves_selection);
        let made = undone || meta.moves_selection && !was.text;
        let made = made && self.is_exactly_an_object();
        if let Some(sel) = self.selection.as_mut() {
            sel.kind = match (&sel.kind, kept) {
                (SelectionKind::TableCells { .. } | SelectionKind::Equation { .. }, _) => {
                    sel.kind.clone()
                }
                _ if undone && made => SelectionKind::Object { marked: false },
                (SelectionKind::Linear, Some(kept)) => kept,
                (SelectionKind::Linear, None) if made => SelectionKind::Object { marked: true },
                _ => sel.kind.clone(),
            };
        }
        self.check_object();
        self.check_equation();
        /* The reply described the selection as the handler left it. */
        if let Event::SelectionChanged {
            selection_kind,
            rects,
            selection_words,
            link_at_caret,
            ..
        } = evt
            && let Some(sel) = &self.selection
            && sel.kind != *selection_kind
        {
            *selection_kind = sel.kind.clone();
            if matches!(sel.kind, SelectionKind::Object { .. }) {
                rects.clear();
                *selection_words = None;
                *link_at_caret = self.link_at_caret(&[], sel);
            }
            if self.in_equation() {
                *evt = self.selection_changed();
            }
        }
    }
}
