//! Issue #650 — the shell's asynchronous cut copies the selection
//! (`GetSelectionAsClipboard`), awaits the system clipboard write, then
//! deletes. A click between the two moved the engine's selection, so the
//! old `DeleteAtCaret` removed whatever was selected THEN (a collapsed
//! caret lost the character before it) and left the copied text in place.
//! The payload now names the range it was copied from
//! (`Event::ClipboardPayload.range`), and the shell deletes exactly that
//! range with `DeleteRange` when the selection moved but the document did
//! not change. These tests pin the engine half: which selections report a
//! range, and that deleting the reported range after the selection moved
//! removes exactly the copied text. The real-UI twin is
//! `ts/e2e/cut-selection-race.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;

fn pos(block: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath::top(block),
        offset,
    }
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let (start, end) = ordered(anchor, caret.clone());
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange { start, end },
            caret,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// `(plain, range)` of a `GetSelectionAsClipboard` reply.
fn copy(e: &mut Engine) -> (String, Option<BridgeLogicalRange>) {
    match apply(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) {
        Event::ClipboardPayload { plain, range, .. } => (plain, range),
        other => panic!("expected ClipboardPayload, got {other:?}"),
    }
}

fn body_text(e: &Engine) -> String {
    e.undo.current().to_plain_text()
}

#[test]
fn a_linear_body_copy_reports_its_ordered_range() {
    let mut e = engine_with(DocumentTree::from_paragraphs([
        "alpha bravo charlie".to_string(),
        "delta echo".to_string(),
    ]));
    /* A backward selection (anchor after caret) still reports start < end. */
    select(&mut e, pos(0, 11), pos(0, 6));
    let (plain, range) = copy(&mut e);
    assert_eq!(plain, "bravo");
    assert_eq!(
        range,
        Some(BridgeLogicalRange {
            start: pos(0, 6),
            end: pos(0, 11),
        })
    );
    /* Across paragraphs. */
    select(&mut e, pos(0, 12), pos(1, 5));
    let (plain, range) = copy(&mut e);
    assert_eq!(plain, "charlie\ndelta");
    assert_eq!(
        range,
        Some(BridgeLogicalRange {
            start: pos(0, 12),
            end: pos(1, 5),
        })
    );
}

#[test]
fn an_empty_selection_reports_no_range() {
    let mut e = engine_with(DocumentTree::from_text("alpha bravo"));
    select(&mut e, pos(0, 3), pos(0, 3));
    assert_eq!(copy(&mut e), (String::new(), None));
}

/// The #650 sequence: copy "bravo", a click collapses the caret elsewhere,
/// then the cut's delete. Deleting the REPORTED range removes exactly the
/// copied text and leaves the clicked text whole; the live-selection delete
/// the shell used to send removes the character before the click instead.
#[test]
fn deleting_the_reported_range_after_a_click_removes_exactly_the_copied_text() {
    /* Copy "bravo", then the click: a caret at the end of "charlie". */
    let copied_then_clicked = || {
        let mut e = engine_with(DocumentTree::from_text("alpha bravo charlie"));
        select(&mut e, pos(0, 6), pos(0, 11));
        let (plain, range) = copy(&mut e);
        assert_eq!(plain, "bravo");
        select(&mut e, pos(0, 19), pos(0, 19));
        (e, range.expect("a linear body selection reports its range"))
    };

    let (mut e, range) = copied_then_clicked();
    let evt = apply(&mut e, Command::DeleteRange { range });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(body_text(&e), "alpha  charlie");

    /* What the pre-#650 shell did: delete against the LIVE selection. */
    let (mut stale, _) = copied_then_clicked();
    let evt = apply(
        &mut stale,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(
        body_text(&stale),
        "alpha bravo charli",
        "the live-selection delete eats the clicked text and keeps the copied one"
    );
}

#[test]
fn a_cell_rectangle_reports_no_range() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    let evt = apply(
        &mut e,
        Command::InsertTable {
            at: BridgeBlockPath::top(0),
            rows: 2,
            cols: 2,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let table = e
        .undo
        .current()
        .blocks
        .iter()
        .position(|b| matches!(b, engine::Block::Table(_)))
        .expect("a table") as u32;
    let cell = |row: u32, col: u32, offset: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: table },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    for (row, col, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
        select(&mut e, cell(row, col, 0), cell(row, col, 0));
        let evt = apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    }
    select(&mut e, cell(0, 0, 0), cell(1, 1, 1));
    assert!(
        matches!(
            e.selection.as_ref().map(|s| &s.kind),
            Some(SelectionKind::TableCells { .. })
        ),
        "a drag across cells is a cell rectangle"
    );
    let (plain, range) = copy(&mut e);
    assert!(!plain.is_empty());
    assert_eq!(range, None, "DeleteRange cannot address a cell rectangle");
}

#[test]
fn a_story_selection_reports_no_range() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    let evt = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let evt = apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "head words".into(),
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    select(&mut e, pos(0, 0), pos(0, 4));
    let (plain, range) = copy(&mut e);
    assert_eq!(plain, "head");
    assert_eq!(range, None, "DeleteRange is body-only");
}
