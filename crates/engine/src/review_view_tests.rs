//! Issues #47 / #67 — what the four views show, and that a document on show
//! stands in front of the stored one without touching it.

use std::sync::Arc;

use crate::{
    BlockPath, DocumentTree, LogicalPos, Reach, ReviewLens, ReviewView, StoryRef, UndoStack,
};

const DATE: &str = "2026-12-24T00:00:00Z";

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `one [del: two ]three[ins:!]`, and a second paragraph.
fn reviewed() -> DocumentTree {
    DocumentTree::from_paragraphs(["one two three".into(), "next".into()])
        .tracked_delete_range(pos(0, 4), pos(0, 8), "A".into(), DATE.into())
        .tracked_insert_text(pos(0, 13), "!", "A".into(), DATE.into())
}

#[test]
fn each_view_shows_its_document() {
    let d = reviewed();
    let shown = |view| ReviewLens::new(&d, view).map(|l| l.shown().to_plain_text());
    assert_eq!(shown(ReviewView::AllMarkup), None, "the document itself");
    assert_eq!(
        shown(ReviewView::NoMarkup).as_deref(),
        Some("one three!\nnext")
    );
    assert_eq!(shown(ReviewView::SimpleMarkup), shown(ReviewView::NoMarkup));
    assert_eq!(
        shown(ReviewView::Original).as_deref(),
        Some("one two three\nnext")
    );
    let clean = DocumentTree::from_paragraphs(["a".into()]);
    for view in [ReviewView::NoMarkup, ReviewView::Original] {
        assert!(ReviewLens::new(&clean, view).is_none(), "nothing to hide");
    }
}

#[test]
fn a_position_goes_through_the_lens_and_back() {
    let d = reviewed();
    let lens = ReviewLens::new(&d, ReviewView::NoMarkup).expect("changes");
    let body = StoryRef::body();
    assert_eq!(lens.shown_pos(&body, &pos(0, 10)).pos, pos(0, 6));
    assert_eq!(lens.stored_pos(&body, &pos(0, 6), Reach::Caret), pos(0, 10));
    assert_eq!(lens.story_shown(&body), Some(body.clone()));
    assert_eq!(lens.story_stored(&body), body);
}

#[test]
fn a_document_on_show_stands_in_front_of_the_stored_one() {
    let mut undo = UndoStack::new(reviewed(), 10);
    undo.push(reviewed().insert_text(pos(1, 4), "!"));
    let revision = undo.revision();
    let stored = undo.stored().clone();
    let lens = ReviewLens::new(&stored, ReviewView::NoMarkup).expect("changes");
    undo.show(Arc::clone(lens.shown()), 1);
    assert_eq!(undo.current().to_plain_text(), "one three!\nnext!");
    assert_eq!(undo.stored().to_plain_text(), stored.to_plain_text());
    assert_ne!(
        undo.revision(),
        revision,
        "a memo of one is none of the other"
    );
    let first = undo.revision();
    undo.show(Arc::clone(lens.shown()), 2);
    assert_ne!(undo.revision(), first);
    undo.hide();
    assert_eq!(undo.revision(), revision);
    assert_eq!(undo.current().to_plain_text(), stored.to_plain_text());
    assert!(undo.undo());
    assert_eq!(
        undo.current().to_plain_text(),
        stored.to_plain_text().replace("next!", "next")
    );
}
