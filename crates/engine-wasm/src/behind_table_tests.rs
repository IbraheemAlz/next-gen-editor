//! Issue #1452 — a file that ends with a table, in the editor: the empty line
//! below it takes the caret and what is typed, one step gives the file back, and
//! a crash, review mode and a change elsewhere leave it as it is.

use super::review_record_tests::{caret, done, open, parts, save, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use format_docx::test_fixtures::notes_docx;

const TABLE: &str = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2400\"/></w:tblGrid>\
     <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
const SECTION: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
     <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"/></w:sectPr>";

fn file(body: &str) -> Vec<u8> {
    notes_docx(&format!("{body}{SECTION}"), "", "", "", "")
}

fn body(e: &mut Engine) -> String {
    parts(&save(e))
        .remove("word/document.xml")
        .expect("the body")
}

fn at_the_caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.clone().expect("a caret").caret
}

fn go(e: &mut Engine, direction: MoveDirection) {
    let extend = false;
    done(apply(e, Command::MoveCaret { direction, extend }));
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.into();
    done(apply(e, Command::InsertText { at: None, text }));
}

#[test]
fn the_caret_goes_below_the_table_and_what_is_typed_is_saved_there() {
    let source = file(TABLE);
    let as_it_was = parts(&source).remove("word/document.xml").expect("a body");
    let mut e = open(&source);
    assert_eq!(body(&mut e), as_it_was);
    let mut cell = bpos_top(0, 0);
    cell.path
        .steps
        .push(BridgePathStep::Cell { row: 0, col: 0 });
    cell.path.steps.push(BridgePathStep::Block { idx: 0 });
    let range = BridgeLogicalRange {
        start: cell.clone(),
        end: cell.clone(),
    };
    done(apply(&mut e, Command::SetSelection { range, caret: cell }));
    go(&mut e, MoveDirection::Down);
    assert_eq!(at_the_caret(&e), bpos_top(1, 0));
    let depth = e.undo.depth();
    typed(&mut e, "x");
    assert_eq!(e.undo.depth(), depth + 1);
    let line = "</w:tbl><w:p><w:r><w:t xml:space=\"preserve\">x</w:t></w:r></w:p>";
    assert_eq!(body(&mut e), as_it_was.replace("</w:tbl>", line));
    done(apply(&mut e, Command::Undo));
    assert_eq!(body(&mut e), as_it_was, "undone");
}

/// The page is laid out as if the file had the line.
#[test]
fn it_takes_its_height_on_the_page() {
    let lines = |body: &str| {
        let e = open(&file(body));
        e.with_selection_doc(doc_paragraph_paths).len()
    };
    let with = format!("{TABLE}<w:p/>");
    assert_eq!(lines(TABLE), lines(&with));
    let tops = |body: &str| {
        let e = open(&file(body));
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let tops = pages[0].blocks.iter().map(|b| b.origin().y);
        tops.collect::<Vec<_>>()
    };
    assert_eq!(tops(TABLE), tops(&with));
}

/// Rejected, the line stays, empty, as Word writes one.
#[test]
fn review_mode_records_what_is_typed_there() {
    let source = file(TABLE);
    let as_it_was = parts(&source).remove("word/document.xml").expect("a body");
    let mut e = open(&source);
    track(&mut e, true);
    caret(&mut e, 1, 0);
    typed(&mut e, "new");
    let recorded = body(&mut e);
    assert!(recorded.contains("</w:tbl><w:p><w:ins "), "{recorded}");
    for (decide, text) in [
        (Command::AcceptAllRevisions, "new"),
        (Command::RejectAllRevisions, ""),
    ] {
        done(apply(&mut e, decide));
        let run = format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
        let line = format!("</w:tbl><w:p>{run}</w:p>");
        assert_eq!(body(&mut e), as_it_was.replace("</w:tbl>", &line));
        done(apply(&mut e, Command::Undo));
    }
    done(apply(&mut e, Command::Undo));
    assert_eq!(body(&mut e), as_it_was, "undone");
}

#[test]
fn a_recovered_session_still_knows_that_the_file_has_none() {
    let source = file(TABLE);
    let mut e = open(&source);
    let bytes = e.snapshot_bytes().expect("a snapshot");
    let mut after = engine_with(DocumentTree::from_text(""));
    after.restore_from_bytes(&bytes).expect("restored");
    assert_eq!(body(&mut after), body(&mut e));
    assert!(body(&mut after).contains("</w:tbl><w:sectPr>"));
}

/// Pasted behind another text it is a paragraph like any other.
#[test]
fn a_copy_of_it_is_saved() {
    let mut e = open(&file(TABLE));
    done(apply(&mut e, Command::SelectAll));
    let doc = e.undo.current().clone();
    let (start, end) = (to_engine_pos(bpos_top(0, 0)), to_engine_pos(bpos_top(1, 0)));
    let copied = doc.slice_blocks(start, end);
    let last = copied.last().and_then(|b| b.as_paragraph());
    assert!(last.is_some_and(|p| !p.is_added()), "{last:?}");
}
