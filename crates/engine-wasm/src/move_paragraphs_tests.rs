//! Issue #1240 — Alt+Shift+Up / Down as commands: what moves, where the
//! selection is afterwards, one undo step, every story, and review mode.

use crate::review_record_tests::{
    A4, assert_same_package, check, open, p, parts, save, struck_mark, track,
};
use crate::review_table_tests::grid;
use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::{ErrorKind, HeaderFooterArea, MarkupView};
use format_docx::test_fixtures as fixtures;

fn at(steps: &[BridgePathStep], offset: u32) -> BridgeLogicalPos {
    let path = BridgeBlockPath {
        steps: steps.to_vec(),
    };
    BridgeLogicalPos { path, offset }
}

fn block(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn cell(table: u32, row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    at(
        &[block(table), BridgePathStep::Cell { row, col }, block(0)],
        offset,
    )
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let (start, end) = ordered(anchor, caret.clone());
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

#[track_caller]
fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn go(e: &mut Engine, up: bool) -> Event {
    run(e, Command::MoveParagraphs { up })
}

fn words(p: &engine::Block) -> String {
    match p {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(t) => {
            let row = |r: &engine::TableRow| {
                let texts = r.cells.iter().flat_map(|c| &c.blocks).map(words);
                texts.collect::<Vec<_>>().join(" ")
            };
            format!(
                "[{}]",
                t.rows.iter().map(row).collect::<Vec<_>>().join(", ")
            )
        }
    }
}

/// What the document, or the open story, reads.
fn read(e: &Engine) -> String {
    e.with_selection_doc(|d| d.blocks.iter().map(words).collect::<Vec<_>>().join("|"))
}

fn ends(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let sel = e.selection.as_ref().expect("a selection");
    (sel.anchor.clone(), sel.caret.clone())
}

fn lines(texts: &[&str]) -> Engine {
    let mut doc = DocumentTree::new();
    let line = |text: &&str| {
        engine::Block::Paragraph(engine::Paragraph {
            text: (*text).to_owned(),
            ..Default::default()
        })
    };
    doc.blocks = texts.iter().map(line).collect();
    engine_with(doc)
}

fn three() -> Engine {
    lines(&["one", "two", "three"])
}

#[test]
fn the_paragraph_of_the_caret_goes_and_the_caret_with_it() {
    let mut e = three();
    select(&mut e, bpos_top(1, 2), bpos_top(1, 2));
    go(&mut e, true);
    assert_eq!(read(&e), "two|one|three");
    assert_eq!(ends(&e), (bpos_top(0, 2), bpos_top(0, 2)));
    /* The first line: nothing happens, and there is nothing to undo of it. */
    let steps = e.undo.current().clone();
    go(&mut e, true);
    assert_eq!(read(&e), "two|one|three");
    assert!(e.undo.current().blocks.ptr_eq(&steps.blocks));
    go(&mut e, false);
    go(&mut e, false);
    assert_eq!(read(&e), "one|three|two");
    assert_eq!(ends(&e).1, bpos_top(2, 2));
    for was in ["one|two|three", "two|one|three", "one|two|three"] {
        run(&mut e, Command::Undo);
        assert_eq!(read(&e), was);
    }
    assert_eq!(ends(&e).1, bpos_top(1, 2));
}

#[test]
fn several_go_together_and_stay_selected() {
    let mut e = lines(&["a", "bb", "cc", "d"]);
    /* Backwards: the moving end stays the upper one. */
    select(&mut e, bpos_top(2, 1), bpos_top(1, 1));
    go(&mut e, false);
    assert_eq!(read(&e), "a|d|bb|cc");
    assert_eq!(ends(&e), (bpos_top(3, 1), bpos_top(2, 1)));
    go(&mut e, true);
    go(&mut e, true);
    assert_eq!(read(&e), "bb|cc|a|d");
    assert_eq!(ends(&e), (bpos_top(1, 1), bpos_top(0, 1)));
}

#[test]
fn in_a_table_the_rows_go() {
    let source = fixtures::settings_docx(&(p("Before.") + &grid() + &p("After.")), A4, "", "");
    let mut e = open(&source);
    let before = read(&e);
    let rows = |e: &Engine| -> Vec<String> {
        let table = e.undo.current().blocks[1].clone();
        let table = table.as_table().expect("the table");
        table
            .rows
            .iter()
            .map(|r| words(&r.cells[0].blocks[0]))
            .collect()
    };
    let was = rows(&e);
    select(&mut e, cell(1, 1, 1, 1), cell(1, 1, 1, 1));
    go(&mut e, true);
    assert_eq!(rows(&e), [&was[1], &was[0], &was[2]].map(String::clone));
    assert_eq!(ends(&e).1, cell(1, 0, 1, 1));
    go(&mut e, true);
    run(&mut e, Command::Undo);
    assert_eq!(read(&e), before);
    /* Two rows of selected cells. */
    select(&mut e, cell(1, 0, 0, 0), cell(1, 1, 1, 1));
    go(&mut e, false);
    assert_eq!(rows(&e), [&was[2], &was[0], &was[1]].map(String::clone));
    let kind = &e.selection.as_ref().expect("a selection").kind;
    let SelectionKind::TableCells {
        from_row, to_row, ..
    } = kind
    else {
        panic!("{kind:?}");
    };
    assert_eq!((*from_row.min(to_row), *from_row.max(to_row)), (1, 2));
}

#[test]
fn in_a_header_and_in_a_note() {
    let header = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    let note = Command::InsertFootnote {
        at: Some(bpos_top(0, 3)),
    };
    for enter in [header, note] {
        let mut e = three();
        let body = |e: &Engine| {
            e.undo
                .current()
                .blocks
                .iter()
                .map(words)
                .collect::<Vec<_>>()
        };
        run(&mut e, enter);
        run(
            &mut e,
            Command::InsertText {
                at: None,
                text: "first".to_owned(),
            },
        );
        run(&mut e, Command::SplitParagraph { at: None });
        run(
            &mut e,
            Command::InsertText {
                at: None,
                text: "second".to_owned(),
            },
        );
        let (page, story) = (body(&e), read(&e));
        let mut lines: Vec<&str> = story.split('|').collect();
        let [.., first, second] = &mut lines[..] else {
            panic!("{story}");
        };
        /* In a note its number stands in front of the first word. */
        assert!(first.ends_with("first") && *second == "second", "{story}");
        std::mem::swap(first, second);
        go(&mut e, true);
        assert_eq!(read(&e), lines.join("|"));
        assert_eq!(ends(&e).1, bpos_top(lines.len() as u32 - 2, 6));
        assert_eq!(body(&e), page, "the page behind it");
        run(&mut e, Command::Undo);
        assert_eq!(read(&e), story);
    }
}

#[test]
fn review_mode_records_a_row_and_refuses_a_paragraph() {
    let source = fixtures::settings_docx(&(p("Before.") + &grid() + &p("After.")), A4, "", "");
    for up in [true, false] {
        check(&source, &|e| {
            select(e, cell(1, 1, 1, 1), cell(1, 1, 1, 1));
            go(e, up);
        });
    }
    /* The caret is in the row that came, and that row goes on. */
    let mut e = open(&source);
    track(&mut e, true);
    let word = |e: &Engine| {
        let caret = to_engine_pos(ends(e).1);
        let p = e.undo.current().paragraph_at_path(&caret.path).cloned();
        p.expect("the caret's paragraph").text
    };
    select(&mut e, cell(1, 2, 0, 1), cell(1, 2, 0, 1));
    let its = word(&e);
    for _ in 0..2 {
        go(&mut e, true);
        assert_eq!(word(&e), its);
    }
    let first = |e: &Engine| {
        let table = e.undo.current().blocks[1].clone();
        words(&table.as_table().expect("the table").rows[0].cells[0].blocks[0])
    };
    assert_eq!(first(&e), its);

    let mut e = open(&source);
    let before = parts(&save(&mut e));
    track(&mut e, true);
    let before_tracked = parts(&save(&mut e));
    assert_ne!(before, before_tracked);
    select(&mut e, bpos_top(0, 1), bpos_top(0, 1));
    let evt = apply(&mut e, Command::MoveParagraphs { up: false });
    let refused = matches!(
        &evt,
        Event::Error {
            kind: Some(ErrorKind::CannotTrackChange),
            ..
        }
    );
    assert!(refused, "{evt:?}");
    assert_same_package(&parts(&save(&mut e)), &before_tracked, "nothing changed");
    /* Nothing above it: nothing to refuse either. */
    go(&mut e, true);
}

/// Issue #1409 — where the page shows every change as accepted, a line may be
/// several paragraphs of the file, whose marks are struck. It goes, and is
/// passed, in one piece.
#[test]
fn a_line_of_several_paragraphs_goes_in_one_piece() {
    let body = struck_mark("One ") + &p("two.") + &p("Three.") + &p("Four.");
    let source = fixtures::settings_docx(&body, A4, "", "");
    let moved = |view: MarkupView, block: u32, up: bool| {
        let mut e = open(&source);
        run(&mut e, Command::SetMarkupView { view });
        select(&mut e, bpos_top(block, 1), bpos_top(block, 1));
        go(&mut e, up);
        let stored = read(&e);
        run(&mut e, Command::AcceptAllRevisions);
        (stored, read(&e))
    };
    for view in [MarkupView::NoMarkup, MarkupView::SimpleMarkup] {
        for (block, up) in [(0, false), (1, false), (2, true)] {
            let (stored, shown) = moved(view, block, up);
            assert_eq!(stored, "Three.|One |two.|Four.", "{view:?} {block} {up}");
            assert_eq!(shown, "Three.|One two.|Four.", "{view:?} {block} {up}");
        }
        /* The first line of the page: there is nothing above it. */
        assert_eq!(moved(view, 1, true).0, "One |two.|Three.|Four.");
    }
    /* All Markup shows two paragraphs, and one of them goes. */
    let (stored, _) = moved(MarkupView::AllMarkup, 0, false);
    assert_eq!(stored, "two.|One |Three.|Four.");
}

/// A struck mark in front of a table joins nothing. In front of text it would.
#[test]
fn no_line_becomes_one_with_other_text() {
    let body = struck_mark("One.") + &grid() + &p("After.");
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    let view = MarkupView::NoMarkup;
    run(&mut e, Command::SetMarkupView { view });
    let before = read(&e);
    select(&mut e, bpos_top(0, 1), bpos_top(0, 1));
    let evt = apply(&mut e, Command::MoveParagraphs { up: false });
    let kind = Some(ErrorKind::UnsupportedHere);
    assert!(
        matches!(&evt, Event::Error { kind: k, .. } if *k == kind),
        "{evt:?}"
    );
    assert_eq!(read(&e), before);
}
