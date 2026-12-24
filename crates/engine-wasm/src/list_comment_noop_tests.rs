//! Issues #690 / #672 — a list or comment command that changes nothing
//! must not take an undo step: the redo branch survives, the history
//! depth stays, and the next Ctrl+Z undoes something real. A comment id
//! the document does not know is a typed `NoSuchTarget` error (nothing
//! applied, issue #341), like `ReplyToComment` already answered.
//!
//! Issue #689 — `ToggleList` over a cell rectangle numbers the selected
//! cells as ONE list.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::ListKind;

fn range(block: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(block, 0),
        end: bpos_top(block, 0),
    }
}

fn bullet_doc(texts: &[&str]) -> DocumentTree {
    let d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    d.toggle_list_on_range(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        engine::numbering::ListSynthesisKind::Bullet,
    )
}

/// Type a character and undo it, so a redo is available. Returns the
/// current undo step (a push mints a new one).
fn with_redo(e: &mut Engine) -> Option<u64> {
    let typed = apply(
        e,
        Command::InsertText {
            at: None,
            text: "x".into(),
        },
    );
    assert!(matches!(typed, Event::SelectionChanged { .. }), "{typed:?}");
    apply(e, Command::Undo);
    assert!(e.undo.can_redo(), "setup: a redo must be available");
    e.undo.current_step()
}

/// The command changed nothing: no undo step, the redo survives, and the
/// reply is the plain selection (no error).
fn assert_no_step(e: &Engine, step: Option<u64>, evt: &Event, what: &str) {
    assert!(
        matches!(evt, Event::SelectionChanged { .. }),
        "{what}: reply {evt:?}"
    );
    assert_eq!(
        e.undo.current_step(),
        step,
        "{what}: an undo step was pushed"
    );
    assert!(e.undo.can_redo(), "{what}: the redo branch was discarded");
}

fn ilvl(e: &Engine, block: usize) -> Option<u8> {
    e.undo.current().blocks[block]
        .as_paragraph()
        .and_then(|p| p.list_item)
        .map(|i| i.ilvl)
}

#[test]
fn shift_tab_on_a_top_level_item_takes_no_undo_step() {
    let mut e = engine_with(bullet_doc(&["alpha"]));
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(0)),
            delta: -1,
        },
    );
    assert_no_step(&e, step, &evt, "Shift+Tab at level 0");
    assert_eq!(ilvl(&e, 0), Some(0));
    /* The next Ctrl+Y still redoes the typing. */
    apply(&mut e, Command::Redo);
    assert_eq!(e.undo.current().to_plain_text(), "xalpha");
}

#[test]
fn tab_at_the_deepest_level_takes_no_undo_step() {
    let mut e = engine_with(bullet_doc(&["alpha"]));
    for _ in 0..8 {
        apply(
            &mut e,
            Command::ChangeListLevel {
                range: Some(range(0)),
                delta: 1,
            },
        );
    }
    assert_eq!(ilvl(&e, 0), Some(8));
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(0)),
            delta: 1,
        },
    );
    assert_no_step(&e, step, &evt, "Tab at level 8");
}

#[test]
fn a_level_change_on_plain_text_takes_no_undo_step() {
    let mut e = engine_with(DocumentTree::from_text("alpha"));
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(0)),
            delta: 1,
        },
    );
    assert_no_step(&e, step, &evt, "Tab level change on plain text");
}

#[test]
fn a_real_level_change_still_takes_one_step() {
    let mut e = engine_with(bullet_doc(&["alpha"]));
    let depth = e.undo.depth();
    apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(0)),
            delta: 1,
        },
    );
    assert_eq!(ilvl(&e, 0), Some(1));
    assert_eq!(
        e.undo.depth(),
        depth + 1,
        "no redo branch: one more snapshot"
    );
}

#[test]
fn toggle_list_off_on_plain_text_takes_no_undo_step() {
    let mut e = engine_with(DocumentTree::from_text("alpha"));
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(0)),
            kind: ListKind::Off,
        },
    );
    assert_no_step(&e, step, &evt, "ToggleList Off on plain text");
}

#[test]
fn toggle_list_on_items_already_in_that_list_takes_no_undo_step() {
    let mut e = engine_with(bullet_doc(&["alpha"]));
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(0)),
            kind: ListKind::Bullet,
        },
    );
    assert_no_step(&e, step, &evt, "ToggleList Bullet on a bullet item");
}

/// The story twin (`story_mutate`): Shift+Tab on a top-level item of a
/// header list.
#[test]
fn shift_tab_on_a_header_list_item_takes_no_undo_step() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    let entered = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(
        matches!(entered, Event::SelectionChanged { .. }),
        "{entered:?}"
    );
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(0)),
            kind: ListKind::Bullet,
        },
    );
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(0)),
            delta: -1,
        },
    );
    assert_no_step(&e, step, &evt, "Shift+Tab on a header list item");
}

fn commented() -> (Engine, u32) {
    let mut e = engine_with(DocumentTree::from_text("hello world"));
    apply(
        &mut e,
        Command::InsertComment {
            range: Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 5),
            }),
            text: "note".into(),
            author: "A".into(),
        },
    );
    let id = *e
        .undo
        .current()
        .comment_defs
        .keys()
        .next()
        .expect("comment");
    (e, id)
}

fn assert_no_such_target(e: &Engine, step: Option<u64>, evt: &Event, what: &str) {
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{what}: expected a NoSuchTarget error, got {evt:?}"
    );
    assert_eq!(
        e.undo.current_step(),
        step,
        "{what}: an undo step was pushed"
    );
    assert!(e.undo.can_redo(), "{what}: the redo branch was discarded");
}

#[test]
fn delete_comment_with_an_unknown_id_is_a_typed_error() {
    let (mut e, id) = commented();
    let step = with_redo(&mut e);
    let evt = apply(&mut e, Command::DeleteComment { id: id + 999 });
    assert_no_such_target(&e, step, &evt, "DeleteComment unknown id");
    /* A second Delete of the same comment (a double click) is unknown too. */
    apply(&mut e, Command::DeleteComment { id });
    let step = e.undo.current_step();
    let evt = apply(&mut e, Command::DeleteComment { id });
    assert!(
        matches!(
            evt,
            Event::Error {
                kind: Some(bridge::ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo.current_step(), step);
}

#[test]
fn resolve_comment_with_an_unknown_id_is_a_typed_error() {
    let (mut e, id) = commented();
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ResolveComment {
            id: id + 999,
            resolved: true,
        },
    );
    assert_no_such_target(&e, step, &evt, "ResolveComment unknown id");
}

#[test]
fn resolve_comment_to_its_current_state_takes_no_undo_step() {
    let (mut e, id) = commented();
    let step = with_redo(&mut e);
    let evt = apply(
        &mut e,
        Command::ResolveComment {
            id,
            resolved: false,
        },
    );
    assert_no_step(&e, step, &evt, "ResolveComment to the current state");
    /* A real change still takes its step. */
    apply(&mut e, Command::ResolveComment { id, resolved: true });
    assert_ne!(e.undo.current_step(), step);
    assert!(!e.undo.can_redo());
    assert!(e.undo.current().comment_defs[&id].resolved);
}

/// Issue #689 — a `TABLE_CELLS` selection down one column: the cells are
/// numbered as one list (1. 2. 3.), not one new list per cell.
#[test]
fn a_numbered_cell_rectangle_is_one_list() {
    let doc = DocumentTree::from_text("head").insert_table(engine::BlockPath::top(1), 3, 1);
    let mut e = engine_with(doc);
    let cell = |row: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col: 0 },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    for row in 0..3 {
        apply(
            &mut e,
            Command::InsertText {
                at: Some(cell(row)),
                text: format!("r{row}"),
            },
        );
    }
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: cell(0),
                end: cell(2),
            },
            caret: cell(2),
        },
    );
    assert!(
        matches!(
            e.selection.as_ref().map(|s| &s.kind),
            Some(SelectionKind::TableCells { .. })
        ),
        "setup: a cell selection"
    );
    let range = BridgeLogicalRange {
        start: cell(0),
        end: cell(2),
    };
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range),
            kind: ListKind::Number,
        },
    );
    let markers: Vec<Option<String>> = (0..3)
        .map(|row| {
            e.undo
                .current()
                .paragraph_at_path(&bridge_to_engine_path(cell(row).path))
                .and_then(|p| p.resolved_marker.clone())
        })
        .collect();
    assert_eq!(
        markers,
        [Some("1.".into()), Some("2.".into()), Some("3.".into())]
    );
}

/// Issue #689 — the case observed live in Word for the web (the owner's
/// behaviour reference, 2026-12-23): numbering on, `n1`, Enter, `n2`,
/// Enter twice (the second Enter, in the empty item, leaves the list),
/// `Plain`, Enter, numbering on, `n3` -> `n3` shows `1.`: its neighbour is
/// a plain paragraph, so it starts a NEW list instead of continuing at 3.
#[test]
fn numbering_after_a_plain_paragraph_starts_again_at_one() {
    let mut e = engine_with(DocumentTree::from_text(""));
    let numbering_on = |e: &mut Engine| {
        let caret = e.selection.as_ref().expect("selection").caret.clone();
        let evt = apply(
            e,
            Command::ToggleList {
                range: Some(BridgeLogicalRange {
                    start: caret.clone(),
                    end: caret,
                }),
                kind: ListKind::Number,
            },
        );
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    };
    let typed = |e: &mut Engine, text: &str| {
        apply(
            e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
    };
    let enter = |e: &mut Engine| {
        apply(e, Command::SplitParagraph { at: None });
    };
    numbering_on(&mut e);
    typed(&mut e, "n1");
    enter(&mut e);
    typed(&mut e, "n2");
    enter(&mut e);
    enter(&mut e);
    typed(&mut e, "Plain");
    enter(&mut e);
    numbering_on(&mut e);
    typed(&mut e, "n3");
    let doc = e.undo.current();
    let shown: Vec<(String, Option<String>)> = doc
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph())
        .map(|p| (p.text.clone(), p.resolved_marker.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("n1".to_string(), Some("1.".to_string())),
            ("n2".to_string(), Some("2.".to_string())),
            ("Plain".to_string(), None),
            ("n3".to_string(), Some("1.".to_string())),
        ]
    );
}
