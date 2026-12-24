//! Issue #866 — cross-references through the real dispatcher.

use super::super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::Command;
use engine::DocumentTree;

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: from,
                end: to.clone(),
            },
            caret: to,
        },
    );
}

fn caret_at(e: &mut Engine, block: u32, offset: u32) {
    select(e, bpos_top(block, offset), bpos_top(block, offset));
}

fn text(e: &Engine, block: u32) -> String {
    let at = EngineBlockPath::top(block);
    let doc = e.undo.current();
    doc.paragraph_at_path(&at)
        .expect("a paragraph")
        .text
        .clone()
}

fn insert(at: BridgeLogicalPos, content: Content) -> Command {
    Command::InsertReference {
        bookmark: None,
        at: Some(at),
        content,
        link: true,
    }
}

fn doc() -> DocumentTree {
    DocumentTree::from_paragraphs(["see .".into(), "target".into(), "end".into()])
}

#[test]
fn a_reference_replaces_the_selection_in_one_step() {
    let mut e = engine_with(doc());
    select(&mut e, bpos_top(0, 0), bpos_top(0, 3));
    let steps = e.undo.depth();
    apply(&mut e, insert(bpos_top(1, 0), Content::Text));
    assert_eq!(text(&e, 0), "target .");
    assert_eq!(e.undo.depth(), steps + 1);
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    assert_eq!(caret, bpos_top(0, 6));

    /* The target edited: a field update follows, a save does not. */
    caret_at(&mut e, 1, 0);
    apply(
        &mut e,
        Command::InsertText {
            at: Some(bpos_top(1, 0)),
            text: "a ".into(),
        },
    );
    assert!(!e.restamped_document(false).1);
    apply(&mut e, Command::UpdateFields);
    assert_eq!(text(&e, 0), "a target .");
    apply(&mut e, Command::Undo);
    assert_eq!(text(&e, 0), "target .");
}

#[test]
fn a_page_reference_shows_the_page_and_moves_with_it() {
    let mut e = engine_with(doc());
    caret_at(&mut e, 0, 4);
    apply(&mut e, insert(bpos_top(2, 0), Content::Page));
    assert_eq!(text(&e, 0), "see 1.");
    caret_at(&mut e, 1, 6);
    apply(
        &mut e,
        Command::PastePlain {
            text: "\n".repeat(40),
        },
    );
    apply(&mut e, Command::UpdateFields);
    let page: u32 = text(&e, 0)[4..5].parse().expect("a page");
    assert!(page > 1, "it moved to page {page}");
}

#[test]
fn a_header_refers_to_the_body() {
    let mut e = engine_with(doc());
    caret_at(&mut e, 0, 0);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let steps = e.undo.depth();
    apply(&mut e, insert(bpos_top(1, 0), Content::Text));
    assert_eq!(e.undo.depth(), steps + 1);
    let header = |e: &Engine| {
        let story = e.story_doc().expect("the header");
        let at = EngineBlockPath::top(0);
        story.paragraph_at_path(&at).expect("a line").text.clone()
    };
    assert_eq!(header(&e), "target");
    assert_eq!(
        e.undo.current().bookmarks().len(),
        1,
        "the target is marked"
    );

    apply(&mut e, Command::ExitHeaderFooter);
    caret_at(&mut e, 1, 0);
    apply(
        &mut e,
        Command::InsertText {
            at: Some(bpos_top(1, 0)),
            text: "a ".into(),
        },
    );
    apply(&mut e, Command::UpdateFields);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert_eq!(header(&e), "a target");
}

#[test]
fn review_mode_records_a_reference() {
    let mut e = engine_with(doc());
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_at(&mut e, 0, 4);
    apply(&mut e, insert(bpos_top(1, 0), Content::Text));
    assert_eq!(text(&e, 0), "see target.");
    let back = e.undo.current().resolve_all_revisions(false);
    e.undo.push(back);
    assert_eq!(text(&e, 0), "see .");
}

#[test]
fn what_is_not_there_is_refused_and_changes_nothing() {
    let mut e = engine_with(doc());
    caret_at(&mut e, 0, 4);
    let before = e.undo.depth();
    for cmd in [
        insert(bpos_top(9, 0), Content::Text),
        insert(bpos_top(1, 0), Content::NoteNumber),
        insert(bpos_top(1, 0), Content::LabelAndNumber),
        Command::InsertReference {
            bookmark: Some("Nowhere".into()),
            at: None,
            content: Content::Text,
            link: true,
        },
    ] {
        let Event::Error { kind, .. } = apply(&mut e, cmd) else {
            panic!("nothing to refer to")
        };
        assert_eq!(kind, Some(ErrorKind::OutOfRange));
    }
    assert_eq!(e.undo.depth(), before);
    assert!(e.undo.current().bookmarks().is_empty());
}
