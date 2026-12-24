//! Issue #1356 — Split Table and Ctrl+Shift+Enter in a table as commands: one
//! undo step, the caret in the line between, every story, the same after save
//! and reopen, and the refusals.

use crate::review_record_tests::{A4, assert_same_package, open, p, parts, save, track};
use crate::review_table_tests::grid;
use crate::story_tab_tests::apply;
use crate::table_selection_tests::{HOMES, Home, table_in};
use crate::*;
use bridge::ErrorKind;
use format_docx::test_fixtures as fixtures;

fn block(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn cell(table: u32, row: u32, col: u32) -> BridgeLogicalPos {
    let steps = vec![block(table), BridgePathStep::Cell { row, col }, block(0)];
    let path = BridgeBlockPath { steps };
    BridgeLogicalPos { path, offset: 1 }
}

#[track_caller]
fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let (start, end) = ordered(anchor, caret.clone());
    let range = BridgeLogicalRange { start, end };
    run(e, Command::SetSelection { range, caret });
}

/// `Before.`, a table of three rows, `After.`
fn source() -> Vec<u8> {
    let body = p("Before.") + &grid() + &p("After.");
    fixtures::settings_docx(&body, A4, "", "")
}

/// The first cell of every row of every table, `|` between the blocks.
fn read(e: &Engine) -> String {
    let first = |r: &engine::TableRow| match r.cells[0].blocks.first() {
        Some(engine::Block::Paragraph(p)) => p.text.clone(),
        _ => String::new(),
    };
    let words = |b: &engine::Block| match b {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(t) => {
            format!(
                "[{}]",
                t.rows.iter().map(first).collect::<Vec<_>>().join(" ")
            )
        }
    };
    e.with_selection_doc(|d| d.blocks.iter().map(words).collect::<Vec<_>>().join("|"))
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    e.selection.as_ref().expect("a selection").caret.clone()
}

#[test]
fn a_table_is_cut_above_the_row_of_the_caret() {
    for cmd in [Command::SplitTable, Command::InsertColumnBreak] {
        let mut e = open(&source());
        let before = read(&e);
        assert_eq!(before, "Before.|[r0c0 r1c0 r2c0]|After.");
        select(&mut e, cell(1, 1, 2), cell(1, 1, 2));
        run(&mut e, cmd);
        assert_eq!(read(&e), "Before.|[r0c0]||[r1c0 r2c0]|After.");
        assert_eq!(caret(&e), bpos_top(2, 0));
        run(
            &mut e,
            Command::InsertText {
                at: None,
                text: "between".to_owned(),
            },
        );
        /* Both look the same after save and reopen. */
        let bytes = save(&mut e);
        let again = open(&bytes);
        assert_eq!(read(&again), "Before.|[r0c0]|between|[r1c0 r2c0]|After.");
        let props = |n: usize| {
            let blocks = &again.undo.stored().blocks;
            let t = blocks[n].as_table().expect("a table");
            (t.props.clone(), t.grid.clone())
        };
        assert_eq!(props(1), props(3));
        run(&mut e, Command::Undo);
        run(&mut e, Command::Undo);
        assert_eq!(read(&e), before, "one step");
        assert_eq!(caret(&e), cell(1, 1, 2));
    }
}

#[test]
fn the_first_selected_row_says_where_and_the_first_row_makes_a_line_above() {
    let mut e = open(&source());
    select(&mut e, cell(1, 1, 0), cell(1, 2, 1));
    run(&mut e, Command::SplitTable);
    assert_eq!(read(&e), "Before.|[r0c0]||[r1c0 r2c0]|After.");
    let mut e = open(&source());
    select(&mut e, cell(1, 0, 1), cell(1, 0, 1));
    run(&mut e, Command::SplitTable);
    assert_eq!(read(&e), "Before.||[r0c0 r1c0 r2c0]|After.");
    assert_eq!(caret(&e), bpos_top(1, 0));
}

#[test]
fn in_every_story_with_the_key_too() {
    for home in HOMES {
        let (mut e, _) = table_in(home, 3, 2);
        let page = e.undo.current().blocks.clone();
        select(&mut e, cell(1, 2, 1), cell(1, 2, 1));
        run(&mut e, Command::InsertColumnBreak);
        let made = read(&e);
        assert!(made.contains("|[r0c0 r1c0]||[r2c0]"), "{home:?}: {made}");
        assert_eq!(caret(&e), bpos_top(2, 0), "{home:?}");
        if home != Home::Page {
            assert!(e.undo.current().blocks.ptr_eq(&page), "the page behind it");
        }
        run(&mut e, Command::Undo);
        assert!(read(&e).contains("|[r0c0 r1c0 r2c0]"), "{home:?}");
        /* Beside the table it is the column break, which only the page has. */
        select(&mut e, bpos_top(0, 0), bpos_top(0, 0));
        let evt = apply(&mut e, Command::InsertColumnBreak);
        let refused = matches!(evt, Event::Error { .. });
        assert_eq!(refused, home != Home::Page, "{home:?}: {evt:?}");
    }
}

#[test]
fn what_cannot_be_done_changes_nothing() {
    let mut e = open(&source());
    select(&mut e, bpos_top(0, 1), bpos_top(0, 1));
    let kind = |evt: Event| match evt {
        Event::Error { kind, .. } => kind,
        evt => panic!("{evt:?}"),
    };
    assert_eq!(
        kind(apply(&mut e, Command::SplitTable)),
        Some(ErrorKind::NoSuchTarget)
    );
    track(&mut e, true);
    let before = parts(&save(&mut e));
    select(&mut e, cell(1, 1, 0), cell(1, 1, 0));
    let refused = kind(apply(&mut e, Command::SplitTable));
    assert_eq!(refused, Some(ErrorKind::CannotTrackChange));
    assert_same_package(&parts(&save(&mut e)), &before, "nothing changed");
}
