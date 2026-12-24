//! Issue #1355 — `SplitCells` as a command: one undo step, the caret stays in
//! its words (after joining it stands in front of them), a refusal says why and
//! changes nothing.

use super::nav_cursor_tests::{apply, engine_with};
use super::*;
use bridge::ErrorKind;

fn table() -> BridgeBlockPath {
    engine_to_bridge_path(EngineBlockPath::top(1))
}

fn in_cell(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    let mut path = table();
    path.steps.push(BridgePathStep::Cell { row, col });
    path.steps.push(BridgePathStep::Block { idx: 0 });
    BridgeLogicalPos { path, offset }
}

fn caret(e: &mut Engine, at: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

/// A line of text and a table of `rows` by `cols` cells that say where they are.
fn page(rows: u32, cols: u32) -> Engine {
    let mut e = engine_with(DocumentTree::from_text("page"));
    let at = table();
    apply(&mut e, Command::InsertTable { at, rows, cols });
    for (row, col) in (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c))) {
        caret(&mut e, in_cell(row, col, 0));
        let text = format!("r{row}c{col}");
        apply(&mut e, Command::InsertText { at: None, text });
    }
    e
}

fn split(from: (u32, u32), to: (u32, u32), columns: u32, rows: u32, merge_first: bool) -> Command {
    Command::SplitCells {
        table_path: table(),
        from_row: from.0,
        from_col: from.1,
        to_row: to.0,
        to_col: to.1,
        columns,
        rows,
        merge_first,
    }
}

/// The words of each row, the cells one after the other.
fn rows(e: &Engine) -> Vec<String> {
    e.with_selection_doc(|d| {
        let t = d
            .table_at_path(&bridge_to_engine_path(table()))
            .expect("the table");
        assert_eq!(d.table_shape_defects(), 0);
        let words = |c: &engine::TableCell| {
            let paragraphs = c.blocks.iter().filter_map(engine::Block::as_paragraph);
            paragraphs
                .map(|p| p.text.to_string())
                .collect::<Vec<_>>()
                .join("|")
        };
        let row = |r: &engine::TableRow| r.cells.iter().map(words).collect::<Vec<_>>().join(",");
        t.rows.iter().map(row).collect()
    })
}

#[test]
fn the_caret_stays_in_its_words_and_one_undo_takes_it_back() {
    let mut e = page(2, 3);
    let was = rows(&e);
    caret(&mut e, in_cell(1, 2, 2));
    let before = e.selection.clone();
    apply(&mut e, split((0, 1), (1, 1), 2, 2, false));
    assert_eq!(
        rows(&e),
        ["r0c0,r0c1,,r0c2", ",,,", "r1c0,r1c1,,r1c2", ",,,"]
    );
    let caret_now = e.selection.clone().expect("a caret").caret;
    assert_eq!(caret_now, in_cell(2, 3, 2), "in r1c2 still");
    let text = "X".to_string();
    apply(&mut e, Command::InsertText { at: None, text });
    assert_eq!(rows(&e)[2], "r1c0,r1c1,,r1Xc2");
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    assert_eq!(rows(&e), was);
    assert_eq!(e.selection, before);
    apply(&mut e, Command::Redo);
    assert_eq!(rows(&e).len(), 4);
}

#[test]
fn selected_cells_are_joined_first_when_asked() {
    let mut e = page(2, 3);
    let (start, end) = (in_cell(0, 0, 2), in_cell(0, 2, 1));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    apply(&mut e, Command::SetSelection { range, caret });
    let was = e.selection.clone();
    apply(&mut e, split((0, 0), (0, 2), 2, 1, true));
    assert_eq!(rows(&e), ["r0c0|r0c1|r0c2,", "r1c0,r1c1,r1c2"]);
    /* As after a merge: no word of theirs stays selected. */
    let now = e.selection.clone().expect("a caret");
    assert_eq!(
        (now.anchor, now.caret),
        (in_cell(0, 0, 0), in_cell(0, 0, 0))
    );
    apply(&mut e, Command::Undo);
    assert_eq!(rows(&e), ["r0c0,r0c1,r0c2", "r1c0,r1c1,r1c2"], "one step");
    assert_eq!(e.selection, was);
}

#[test]
fn what_cannot_be_split_so_is_refused_with_the_reason() {
    let mut e = page(3, 2);
    let merge = Command::MergeCells {
        table_path: table(),
        from_row: 0,
        from_col: 0,
        to_row: 2,
        to_col: 0,
    };
    apply(&mut e, merge);
    let was = rows(&e);
    for (cmd, kind, says) in [
        (
            split((0, 0), (0, 0), 1, 2, false),
            ErrorKind::UnsupportedHere,
            "over 3 rows cannot be split into 2 rows",
        ),
        (
            split((0, 0), (0, 1), 2, 1, true),
            ErrorKind::UnsupportedHere,
            "select the whole merged region",
        ),
        (
            split((0, 1), (0, 1), 0, 1, false),
            ErrorKind::OutOfRange,
            "at least one row and one column",
        ),
        (
            split((0, 1), (0, 1), 70, 1, false),
            ErrorKind::OutOfRange,
            "63-column limit",
        ),
        (
            split((0, 1), (3, 1), 2, 1, false),
            ErrorKind::OutOfRange,
            "row 3 is out of range",
        ),
    ] {
        match crate::table_commands_tests::block_on(e.apply(cmd.clone())) {
            Event::Error {
                message,
                kind: Some(k),
                ..
            } => {
                assert_eq!(k, kind, "{message}");
                assert!(message.starts_with("SplitCells: "), "{message}");
                assert!(message.contains(says), "{message}");
            }
            other => panic!("{cmd:?}: {other:?}"),
        }
        assert_eq!(rows(&e), was, "{cmd:?}");
    }
    /* Into one: no step either. The next Undo takes back the merge. */
    apply(&mut e, split((0, 1), (0, 1), 1, 1, false));
    apply(&mut e, Command::Undo);
    assert_eq!(rows(&e), ["r0c0,r0c1", "r1c0,r1c1", "r2c0,r2c1"]);
}
