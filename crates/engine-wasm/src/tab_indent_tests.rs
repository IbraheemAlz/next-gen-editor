//! Issue #1109 — Tab / Shift+Tab over selected paragraphs move them one
//! indent step; the text they hold stays. Inside one paragraph Tab goes on
//! typing its character.

use super::review_record_tests::{A4, check, open, p};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use format_docx::test_fixtures as fx;

const STEP: i32 = 720;

fn ok(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

fn tab(e: &mut Engine, shift: bool) {
    ok(e, Command::TabKey { shift });
}

fn select(e: &mut Engine, anchor: (u32, u32), caret: (u32, u32)) {
    let [anchor, caret] = [anchor, caret].map(|(block, offset)| bpos_top(block, offset));
    let (start, end) = ordered(anchor, caret.clone());
    let range = BridgeLogicalRange { start, end };
    ok(e, Command::SetSelection { range, caret });
}

fn three() -> Engine {
    let texts = ["First", "Second", "Third"].map(str::to_string);
    engine_with(DocumentTree::from_paragraphs(texts))
}

fn starts(e: &Engine) -> Vec<i32> {
    let blocks = e.undo.current().blocks.iter();
    let paragraphs = blocks.filter_map(engine::Block::as_paragraph);
    paragraphs.map(|p| p.props.indent.start_twips).collect()
}

const TEXT: &str = "First\nSecond\nThird";

#[test]
fn tab_moves_the_selected_paragraphs_and_shift_tab_moves_them_back() {
    /* Dragged down, and up. */
    for (anchor, caret) in [((0, 0), (1, 6)), ((1, 3), (0, 2))] {
        let mut e = three();
        select(&mut e, anchor, caret);
        let before = e.selection.clone().map(|s| (s.anchor, s.caret));
        let depth = e.undo.depth();
        tab(&mut e, false);
        assert_eq!(e.undo.current().to_plain_text(), TEXT);
        assert_eq!(starts(&e), [STEP, STEP, 0]);
        assert_eq!(e.undo.depth(), depth + 1);
        assert_eq!(e.selection.clone().map(|s| (s.anchor, s.caret)), before);
        tab(&mut e, false);
        assert_eq!(starts(&e), [2 * STEP, 2 * STEP, 0]);
        tab(&mut e, true);
        tab(&mut e, true);
        assert_eq!(starts(&e), [0, 0, 0]);
        let depth = e.undo.depth();
        tab(&mut e, true);
        assert_eq!(e.undo.depth(), depth, "at the margin nothing moves");
        assert_eq!(e.undo.current().to_plain_text(), TEXT);
    }
}

/// Issue #901 — a paragraph the selection only ends at the start of.
#[test]
fn the_paragraph_behind_the_selection_stays() {
    let mut e = three();
    select(&mut e, (0, 0), (1, 0));
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), TEXT);
    assert_eq!(starts(&e), [STEP, 0, 0]);
}

/// A triple-click selects the paragraph with its mark: it moves. Its text
/// alone is text, and the character takes its place.
#[test]
fn one_paragraph_moves_with_its_mark_only() {
    let mut e = three();
    select(&mut e, (1, 0), (1, 6));
    e.note_selection_includes_its_mark();
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), TEXT);
    assert_eq!(starts(&e), [0, STEP, 0]);

    let mut e = three();
    select(&mut e, (1, 0), (1, 6));
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), "First\n\t\nThird");
    assert_eq!(starts(&e), [0, 0, 0]);

    /* Nothing is selected in an empty document, whatever Select All says. */
    let mut e = engine_with(DocumentTree::from_text(""));
    ok(&mut e, Command::SelectAll);
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), "\t");
}

/// Out of the body into a table: the cells' paragraphs move too, no row is
/// emptied.
#[test]
fn a_selection_that_reaches_a_table_loses_nothing() {
    let doc = DocumentTree::from_paragraphs(["above".to_string(), "below".to_string()]);
    let doc = doc.insert_table(engine::BlockPath::top(1), 1, 2);
    let mut e = engine_with(doc);
    let cell = |col: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row: 0, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 0,
    };
    for col in 0..2 {
        let at = cell(col);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        ok(&mut e, Command::SetSelection { range, caret: at });
        let text = format!("c{col}");
        ok(&mut e, Command::InsertText { at: None, text });
    }
    let before = e.undo.current().to_plain_text();
    select(&mut e, (0, 0), (2, 5));
    tab(&mut e, false);
    assert_eq!(e.undo.current().to_plain_text(), before);
    assert_eq!(starts(&e), [STEP, STEP]);
    for col in 0..2 {
        let path = bridge_to_engine_path(cell(col).path);
        let p = e.undo.current().paragraph_at_path(&path).expect("cell");
        assert_eq!(p.props.indent.start_twips, STEP);
    }
}

#[test]
fn paragraphs_of_a_header_move_too() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let text = "one\ntwo".to_string();
    ok(&mut e, Command::PastePlain { text });
    ok(&mut e, Command::SelectAll);
    tab(&mut e, false);
    let head = e.story_doc().expect("the header");
    assert_eq!(head.to_plain_text(), "one\ntwo");
    for i in 0..2 {
        let p = head.nth_paragraph(i).expect("a paragraph");
        assert_eq!(p.props.indent.start_twips, STEP);
    }
    assert_eq!(starts(&e), [0]);
}

/// A right-to-left paragraph has its start on the right; review mode records
/// the step, and rejecting it gives the file back.
#[test]
fn review_mode_takes_the_step_back() {
    let rtl = "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
        <w:t>\u{0645}\u{0631}\u{062D}\u{0628}\u{0627}</w:t></w:r></w:p>";
    let body = format!("{}{rtl}{}{A4}", p("one"), p("three"));
    let source = fx::package_with_document_xml(&fx::document_xml_with_body(&body), &[]);
    check(&source, &|e| {
        select(e, (0, 1), (1, 10));
        tab(e, false);
    });
    let mut e = open(&source);
    select(&mut e, (0, 1), (1, 10));
    tab(&mut e, false);
    assert_eq!(starts(&e), [STEP, STEP, 0]);
}

/// Where nothing may be edited the key says so and leaves all as it was.
#[test]
fn a_protected_document_refuses_the_step() {
    let body = format!("{}{}", p("First"), p("Second"));
    let protection = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let mut e = open(&fx::protected_docx(&body, protection));
    select(&mut e, (0, 0), (1, 6));
    for shift in [false, true] {
        let evt = apply(&mut e, Command::TabKey { shift });
        assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    }
    assert_eq!(starts(&e), [0, 0]);
    assert!(!e.undo.can_undo());
}
