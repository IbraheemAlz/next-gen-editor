//! Issue #1102 — what leaves the document holds no struck text.
//!
//! All Markup shows what a tracked change took out, struck through: a note to
//! the other authors, no text of the document. Who copies a passage, or saves
//! the document as a web page or as plain text, takes along what stays when
//! every change is accepted. The other views show a document like that
//! themselves (`review_view`): what leaves them is what one sees, in Original
//! the text as it was.
//!
//! What a change does to a document only the one resolver knows, for every
//! story: a struck row is no row, a struck paragraph mark parts no lines, a
//! moved passage stands in its new place, a struck note is no note.

use super::note_numbers::NoteNumbers;
use super::review_view::StateKey;
use super::*;
use engine::{RangeTarget, ReviewLens, ReviewView, StoryRef};

/// The last document that was taken along, and what it was made of: a
/// selection is copied ahead of the key that asks for it, so the same one is
/// asked for many times.
pub(crate) type LastTaken = RefCell<Option<(TakenOf, Option<Arc<ReviewLens>>)>>;

/// A state of the stored document, and the story of it (the whole of it).
type TakenOf = (StateKey, Option<StoryRef>);

/// What is selected, as it is taken along.
pub(crate) struct Taken {
    pub(crate) doc: DocumentTree,
    pub(crate) targets: Vec<RangeTarget>,
    /// Struck text was left out, and nothing is left of what was selected but
    /// ends of lines.
    pub(crate) nothing_left: bool,
}

impl Engine {
    /// Nothing is struck in the document in front.
    fn is_as_taken(&self) -> bool {
        self.viewing() || !self.has_changes()
    }

    /// `doc` with every change accepted. `None`: it is like that already.
    fn accepted(&self, doc: &DocumentTree) -> Option<Arc<ReviewLens>> {
        if self.is_as_taken() {
            return None;
        }
        ReviewLens::new(doc, ReviewView::NoMarkup).map(Arc::new)
    }

    /// [`Self::accepted`] of the document in front, or of its story `story`.
    fn taken_along(&self, doc: &DocumentTree, story: Option<StoryRef>) -> Option<Arc<ReviewLens>> {
        if self.is_as_taken() {
            return None;
        }
        let of = (self.state_key(), story);
        let mut last = self.review.taken.borrow_mut();
        if let Some((known, lens)) = &*last
            && *known == of
        {
            return lens.clone();
        }
        let lens = self.accepted(doc);
        *last = Some((of, lens.clone()));
        lens
    }

    /// The parts `targets` of `doc`: the tree the selection stands in, or, not
    /// `whole`, what a copy made of it first (`floating_delete`).
    pub(crate) fn taken_from(
        &self,
        doc: DocumentTree,
        whole: bool,
        targets: Vec<RangeTarget>,
    ) -> Taken {
        let lens = match whole {
            true => self.taken_along(&doc, self.active_story.part()),
            false => self.accepted(&doc),
        };
        let Some(lens) = lens else {
            return Taken {
                doc,
                targets,
                nothing_left: false,
            };
        };
        /* The tree of a story is a body of its own. */
        let left = lens.shown_targets(&StoryRef::body(), &targets);
        let holds = |targets: &[RangeTarget]| targets.iter().any(|t| t.lo < t.hi);
        let nothing_left = !holds(&left) && (holds(&targets) || left.len() < 2);
        Taken {
            doc: DocumentTree::clone(lens.shown()),
            targets: left,
            nothing_left,
        }
    }

    /// The whole document as a file of another kind has it; `true`: nothing
    /// was left out, and it reads as the page does.
    pub(crate) fn taken_whole(&self) -> (DocumentTree, bool) {
        let doc = self.undo.current();
        let (taken, whole) = match self.taken_along(doc, None) {
            Some(lens) => (DocumentTree::clone(lens.shown()), false),
            None => (doc.clone(), !doc.hidden_shown),
        };
        (taken.as_printed(), whole)
    }

    /// [`Self::taken_whole`] for a file: its fields say what the page shows
    /// (issue #854).
    pub(crate) fn taken_as_file(&self) -> DocumentTree {
        let Some(shown) = self.as_shown(self.undo.current(), None, None) else {
            return self.taken_whole().0;
        };
        match self.accepted(&shown) {
            Some(lens) => DocumentTree::clone(lens.shown()),
            None => shown,
        }
    }

    /// The number of every note of [`Self::taken_whole`]: as the page shows it,
    /// or, where a struck note or one of hidden text is left out, as the rest
    /// are counted then.
    pub(super) fn taken_note_numbers(&self) -> Rc<NoteNumbers> {
        let (doc, as_on_page) = self.taken_whole();
        let here = self.undo.current();
        let counted = NoteNumbers::of_text(&doc);
        if as_on_page || counted.markers == NoteNumbers::of_text(here).markers {
            return self.painted_note_numbers(here);
        }
        Rc::new(counted)
    }

    pub(crate) fn taken_note_markers(&self) -> HashMap<engine::NoteAnchor, String> {
        self.taken_note_numbers().markers.clone()
    }
}
