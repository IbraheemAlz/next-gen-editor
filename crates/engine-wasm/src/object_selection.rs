//! Issues #1024 / #903 — a picture, shape, chart or line selected as an object.
//!
//! The engine holds it as a kind of selection ([`SelectionKind::Object`]) whose
//! range is exactly the object's character. So no button or key hands a picture
//! over: what is typed or put in goes behind it ([`bridge::CommandMeta::inserts`]),
//! and everything else — formatting, a delete, a copy, a link, a caption — reads
//! the one selection there is.

use super::*;
use bridge::{CommandKind, HeaderFooterArea};

/// What the shell shows handles on ([`Engine::image_geometry`]).
pub(super) fn is_object(kind: &engine::InlineKind) -> bool {
    matches!(
        kind,
        engine::InlineKind::Image { .. } | engine::InlineKind::HorizontalLine(_)
    )
}

/// One object and no text lies between the two ends.
pub(super) fn is_one_object(
    doc: &DocumentTree,
    a: &BridgeLogicalPos,
    b: &BridgeLogicalPos,
) -> bool {
    let at = a.offset.min(b.offset);
    a.path == b.path
        && a.offset.max(b.offset) - at == OBJECT_LEN as u32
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

/// The object `at` selected; `inserted`: because it was just put in.
fn object_selection(path: BridgeBlockPath, at: u32, inserted: bool) -> SelectionState {
    let edge = |offset| BridgeLogicalPos {
        path: path.clone(),
        offset,
    };
    SelectionState {
        anchor: edge(at),
        caret: edge(at.saturating_add(OBJECT_LEN as u32)),
        ideal_x: None,
        kind: SelectionKind::Object { inserted },
    }
}

/// The object selected before a command ([`Engine::object_before`]).
pub(super) struct ObjectBefore {
    selected: Option<SelectionState>,
    /// The caret went behind it for the command.
    left: bool,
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
        let sel = object_selection(path, at, false);
        let edited = self.bridge_story_ref().map(|s| (s.area, s.rid));
        if edited != story || !self.with_selection_doc(|d| covers_object(d, &sel)) {
            return Event::error_kind(
                bridge::ErrorKind::NoSuchTarget,
                "SelectObject: no picture at that place in the story being edited",
            );
        }
        self.pending_format = None;
        self.caret_affinity = CaretAffinity::default();
        self.selection = Some(sel);
        self.selection_changed()
    }

    /// Select the object that ends at `behind`, where the command that put it
    /// in has left the caret (issue #506: as if it had been clicked).
    pub(super) fn select_inserted_object(&mut self, behind: &BridgeLogicalPos) {
        let at_caret = |s: &SelectionState| s.anchor == *behind && s.caret == *behind;
        if self.selection.as_ref().is_some_and(at_caret) {
            let at = behind.offset - OBJECT_LEN as u32;
            self.selection = Some(object_selection(behind.path.clone(), at, true));
        }
    }

    pub(super) fn object_is_selected(&self) -> bool {
        let kind = self.selection.as_ref().map(|s| &s.kind);
        matches!(kind, Some(SelectionKind::Object { .. }))
    }

    /// The selection says it is an object, and covers none.
    pub(super) fn object_is_gone(&self) -> bool {
        self.object_is_selected()
            && !self
                .selection
                .as_ref()
                .is_some_and(|s| self.with_selection_doc(|d| covers_object(d, s)))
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
    /// caret goes there before anything asks where the command will act. So
    /// does a paste, when the object is selected only because it was just put
    /// in (issue #789: two pictures pasted in a row are two pictures).
    pub(super) fn object_before(&mut self, cmd: &Command) -> ObjectBefore {
        /* Issue #898 — so is the formula the caret is in, of what it does not
        take itself. */
        let object = self.object_is_selected() || self.in_equation() && !formula_edit::takes(cmd);
        let selected = self.selection.clone().filter(|_| object);
        let pastes = matches!(cmd, Command::PastePlain { .. } | Command::PasteHtml { .. });
        let goes_behind = |s: &SelectionState| {
            cmd.meta().inserts || pastes && s.kind == SelectionKind::Object { inserted: true }
        };
        let left = selected.as_ref().is_some_and(goes_behind);
        if left && let Some(s) = &selected {
            let (_, behind) = ordered(s.anchor.clone(), s.caret.clone());
            self.selection = Some(SelectionState {
                anchor: behind.clone(),
                caret: behind,
                ideal_x: None,
                kind: SelectionKind::Linear,
            });
        }
        ObjectBefore {
            selected,
            left,
            document: (self.undo.revision(), self.mutation_seq),
        }
    }

    /// After it: an object the command was to go behind is selected again when
    /// nothing was put in, a refusal above all; one that was formatted, linked
    /// or moved by an edit elsewhere stays selected; and the Undo or Redo that
    /// goes back to exactly an object selects it. A command that selects says
    /// itself what is selected.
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
        if let Some(sel) = self.selection.as_mut() {
            sel.kind = match (&sel.kind, kept) {
                (SelectionKind::TableCells { .. } | SelectionKind::Equation { .. }, _) => {
                    sel.kind.clone()
                }
                _ if undone => SelectionKind::Object { inserted: false },
                (SelectionKind::Linear, Some(kept)) => kept,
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
            ..
        } = evt
            && let Some(sel) = &self.selection
            && sel.kind != *selection_kind
        {
            *selection_kind = sel.kind.clone();
            if matches!(sel.kind, SelectionKind::Object { .. }) {
                rects.clear();
                *selection_words = None;
            }
            if self.in_equation() {
                *evt = self.selection_changed();
            }
        }
    }
}
