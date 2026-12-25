//! Issue #1305 - Insert > Shapes (`Command::InsertShape`), and Enter on a
//! selected shape, which gives it a text (Word's "Add Text").
//!
//! What a new shape is, `format_docx::new_shape` says: Word's own markup, read
//! back for the page. Here is where it goes: in front of the text, held by the
//! paragraph of the caret, in the body, a cell, a header or a footer, recorded
//! in review mode, one undo step, and selected.

use super::*;
use crate::hidden_view::{OBJECT_LEN, shown_insertion};
use crate::object_selection::caret_at;
use bridge::{ErrorKind, ShapePreset};
use format_docx::new_shape::{self, NewShape};
use format_docx::shape_look::LookTheme;

/// Issue #1230 — the session a composition on a selected shape was begun in,
/// before the shape got a text for it.
#[derive(Clone)]
pub(super) struct ShapeWithoutText {
    undo: engine::UndoStack,
    carets: HashMap<u64, UndoCarets>,
    selection: Option<SelectionState>,
    story: StoryTarget,
    stash: Option<SelectionState>,
    /// The document's revision once it had one.
    pub(super) revision: u64,
}

fn to_new_shape(shape: ShapePreset) -> (NewShape, &'static str) {
    match shape {
        ShapePreset::Line => (NewShape::Line, "Line inserted"),
        ShapePreset::Arrow => (NewShape::Arrow, "Arrow inserted"),
        ShapePreset::Rectangle => (NewShape::Rectangle, "Rectangle inserted"),
        ShapePreset::RoundedRectangle => (NewShape::RoundedRectangle, "Rounded rectangle inserted"),
        ShapePreset::Ellipse => (NewShape::Ellipse, "Oval inserted"),
        ShapePreset::SpeechBubble => (NewShape::SpeechBubble, "Speech bubble inserted"),
    }
}

impl Engine {
    /// `Command::InsertShape`.
    pub(super) fn do_insert_shape(
        &mut self,
        at: BridgeLogicalPos,
        shape: ShapePreset,
        size: (i64, i64),
    ) -> Event {
        let refused = |kind, why: &str| Event::error_kind(kind, format!("Insert shape: {why}"));
        /* What floats is not laid out there (#137, #1100), and Word has no
        drawing in the text of one. */
        if !self.shapes_stand_here() {
            let why = "a note and a text box cannot hold one, close it first";
            return refused(ErrorKind::InStory, why);
        }
        if at.path.steps.len() > 3 {
            let why = "a table inside a table cannot hold one yet";
            return refused(ErrorKind::InTableCell, why);
        }
        let (new, said) = to_new_shape(shape);
        let doc = self.with_selection_page(DocumentTree::clone);
        let pos = to_engine_pos(at.clone());
        let theme = LookTheme::of(self.undo.current());
        let put = doc.paragraph_at_path(&pos.path).and_then(|_| {
            let anchor = doc.new_anchor_at(&pos.path);
            let object = new.object(size, anchor, doc.next_drawing_id(), &theme)?;
            doc.insert_object_at(&pos, object)
        });
        let Some((tree, placed)) = put else {
            let why = "the caret does not address a paragraph";
            return refused(ErrorKind::NotInParagraph, why);
        };
        let front = BridgeLogicalPos {
            path: at.path,
            offset: placed,
        };
        self.commit_new_object(tree, &doc, front, said)
    }

    /// `tree` is `before`, the document or the story that is edited, with a
    /// new object at `front`: recorded in review mode, one undo step, and the
    /// object is selected.
    pub(super) fn commit_new_object(
        &mut self,
        tree: DocumentTree,
        before: &DocumentTree,
        front: BridgeLogicalPos,
        said: &str,
    ) -> Event {
        let tree = self.recorded_insertion(tree, before, &front, OBJECT_LEN);
        let tree = shown_insertion(tree, &front, OBJECT_LEN);
        let behind = BridgeLogicalPos {
            offset: front.offset + OBJECT_LEN as u32,
            ..front
        };
        let edited = match self.active_story.part() {
            Some(part) => write_story(self.undo.current(), &part, &tree),
            None => tree,
        };
        /* Issue #862 - as after typing in a content control. */
        let (edited, _) = self.settle_live_story(edited, &behind);
        self.push_edit(edited);
        self.caret_affinity = CaretAffinity::default();
        self.pending_format = None;
        self.selection = Some(caret_at(behind.clone()));
        self.reclamp_selection();
        self.select_inserted_object(&behind);
        self.announce(AnnouncementPriority::Polite, said);
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// The body, a header or a footer is being edited.
    fn shapes_stand_here(&self) -> bool {
        !matches!(
            self.active_story,
            StoryTarget::Note { .. } | StoryTarget::TextBox { .. }
        )
    }

    /// The selected object, when it is a shape with room for a text.
    pub(super) fn selected_empty_shape(&self) -> Option<(EngineBlockPath, u32)> {
        if !self.object_is_selected() || !self.shapes_stand_here() {
            return None;
        }
        let sel = self.selection.as_ref()?;
        let at = sel.anchor.offset.min(sel.caret.offset);
        let path = bridge_to_engine_path(sel.anchor.path.clone());
        let takes = self.with_selection_doc(|d| {
            let mut objects = d.paragraph_at_path(&path)?.inline_objects.iter();
            objects.find(|io| io.at == at).map(new_shape::takes_text)
        });
        (takes == Some(true)).then_some((path, at))
    }

    /// A letter, or the start of a composed one, for a selected shape.
    pub(super) fn is_typed_on_shape(&self, cmd: &Command) -> bool {
        let typed = matches!(
            cmd,
            Command::InsertText { at: None, .. } | Command::BeginComposition { at: None }
        );
        typed && self.selected_empty_shape().is_some()
    }

    /// Issue #1230 — the session as it is, for [`Self::take_shape_text_back`]:
    /// nobody knows yet whether something will be composed.
    pub(super) fn shape_without_text(&self) -> ShapeWithoutText {
        ShapeWithoutText {
            undo: self.undo.clone(),
            carets: self.undo_carets.clone(),
            selection: self.selection.clone(),
            story: self.active_story.clone(),
            stash: self.stashed_body_selection.clone(),
            revision: self.undo.revision(),
        }
    }

    /// Issue #1230 — a composition on a selected shape came to nothing: the
    /// shape has no text and is selected again, and there is no step to undo.
    /// Unless something else was edited meanwhile.
    pub(super) fn take_shape_text_back(&mut self, was: ShapeWithoutText) {
        if self.undo.revision() != was.revision {
            return;
        }
        self.undo.go_back_to(was.undo);
        self.undo_carets = was.carets;
        self.active_story = was.story;
        self.stashed_body_selection = was.stash;
        self.selection = was.selection;
        self.caret_affinity = CaretAffinity::default();
        self.invalidate_layout_snapshot();
        self.dirty.invalidate(full_page_rect(self.scale()));
    }

    /// Enter on a selected shape: it is a text box from now on, its words in
    /// the middle as Word's "Add Text" has them, and the caret is in it.
    pub(super) fn do_give_shape_text(&mut self) -> Event {
        let doc = self.selection_doc();
        let centred = Some(engine::Alignment::Center);
        let mut words = doc.new_paragraph();
        words.props.alignment = centred;
        words.direct_overrides.alignment = centred;
        let tree = self.selected_empty_shape().and_then(|(path, at)| {
            doc.try_edit_picture_at(&path, at, |io| {
                let boxed = new_shape::with_text(io, words.clone());
                let made = boxed.is_some();
                if let Some(boxed) = boxed {
                    *io = boxed;
                }
                made
            })
        });
        let Some(tree) = tree else {
            return self.do_split_paragraph(None);
        };
        let edited = match self.active_story.part() {
            Some(part) => write_story(self.undo.current(), &part, &tree),
            None => tree,
        };
        self.push_edit(edited);
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.do_step_in()
    }
}
