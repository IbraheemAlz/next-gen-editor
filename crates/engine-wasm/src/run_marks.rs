//! Issue #852 — how an edit gets onto the undo stack.
//!
//! [`Engine::push_edit`] is the ONE way (undo, redo, a recovery, a file that
//! is opened and resolved revisions aside): it marks the direction of the text
//! the edit brought in on its runs, whatever command made it, through the one
//! rule of the model ([`DocumentTree::with_run_marks`]). So no command has to
//! know about it, and none can forget it. Likewise the data parts behind the
//! content controls follow the words ([`Engine::follow_bound_data`], #1190).
//!
//! Issue #1177 — nor about a field over several paragraphs that lost one of
//! its ends ([`DocumentTree::with_whole_fields`]); resolved revisions come
//! without one. Issue #1269 — nor about the line over the notes, which the
//! first of them takes to its side ([`DocumentTree::with_side_of_first_notes`]).

use super::*;

impl Engine {
    /// `doc`, an edit of the current document, as the next undo step.
    pub(crate) fn push_edit(&mut self, doc: DocumentTree) {
        self.push_edit_if_changed(Some(doc));
    }

    /// [`Self::push_edit`] of an edit that may have changed nothing (`None`:
    /// no step). Answers whether there was one.
    pub(crate) fn push_edit_if_changed(&mut self, doc: Option<DocumentTree>) -> bool {
        let before = self.undo.current();
        let doc = doc.map(|doc| {
            let doc = self.follow_bound_data(before, doc.with_whole_fields(before));
            self.with_run_marks(before, doc)
                .with_side_of_first_notes(before)
        });
        let changed = self.undo.push_if_changed(doc);
        self.reclamp_stashed_selection();
        changed
    }

    /// `edited`, an edit of `before` (the body or a story's tree), as it is
    /// stored. In review mode a new mark on text that was there is recorded.
    pub(crate) fn with_run_marks(
        &self,
        before: &DocumentTree,
        edited: DocumentTree,
    ) -> DocumentTree {
        let date = self.tracking_changes.then(|| self.current_review_date());
        edited.with_run_marks(before, self.review_stamp(date.as_deref()))
    }
}

/// `doc`, text that is all new here and said nothing about its runs (the page
/// a session starts with, a `.txt` or an `.html` file).
pub(crate) fn as_typed(doc: DocumentTree) -> DocumentTree {
    let nothing = DocumentTree::default();
    doc.with_run_marks(&nothing, None)
        .with_side_of_first_notes(&nothing)
}
