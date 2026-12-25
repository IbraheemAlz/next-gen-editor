//! Epic #555 row 40 — Up and Down follow the text through the columns of a
//! page, a page step stays in the column under the caret.

use super::review_record_tests::{A4, open, p};
use super::story_tab_tests::apply;
use super::table_delete_command_tests::grid;
use super::uneven_columns_tests::columns_engine;
use super::*;
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use format_docx::test_fixtures as fx;
use line_columns::LineColumn;

/// The line the caret is drawn on: its paragraph and first byte, how deep it
/// is, its column, and where the caret stands on it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Here {
    line: (BridgeBlockPath, u32),
    pub(super) y: f32,
    pub(super) column: LineColumn,
    pub(super) x: f32,
}

pub(super) fn here(e: &Engine) -> Here {
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    let lines = e.geometry_at_caret(&caret).expect("lines");
    let line = caret_line(&lines, &caret, e.caret_line_hint).expect("the caret's line");
    Here {
        line: (line.path.clone(), line.start_byte),
        y: line.y_top,
        column: line.column,
        x: slot_x_for_byte(line, caret.offset),
    }
}

pub(super) fn text_here(e: &Engine) -> String {
    let path = bridge_to_engine_path(here(e).line.0);
    let doc = e.undo.current();
    doc.paragraph_at_path(&path).expect("text").text.clone()
}

pub(super) fn press(e: &mut Engine, direction: MoveDirection, extend: bool) {
    let evt = apply(e, Command::MoveCaret { direction, extend });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

pub(super) fn put(e: &mut Engine, at: BridgeLogicalPos) {
    e.store_selection(at.clone(), at, None);
    e.caret_line_hint = LineHint::default();
}

/// Every line of the text in the order it runs in.
pub(super) fn in_order(e: &Engine) -> Vec<(BridgeBlockPath, u32)> {
    let mut all = e.document_geometry().expect("lines");
    all.sort_by(|a, b| {
        let depth = a.y_top.partial_cmp(&b.y_top).expect("numbers");
        a.column.order.cmp(&b.column.order).then(depth)
    });
    let line = |l: LineGeom| (l.path, l.start_byte);
    all.into_iter().map(line).collect()
}

/// Down from the first line to the last, and Up again.
#[track_caller]
fn walks_every_line(e: &mut Engine, what: &str) {
    let lines = in_order(e);
    let start = |i: usize| BridgeLogicalPos {
        path: lines[i].0.clone(),
        offset: lines[i].1,
    };
    put(e, start(0));
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(&here(e).line, line, "{what}: down to line {i}");
        press(e, MoveDirection::Down, false);
    }
    assert_eq!(&here(e).line, &lines[lines.len() - 1], "{what}: the end");
    for (i, line) in lines.iter().enumerate().rev() {
        assert_eq!(&here(e).line, line, "{what}: up to line {i}");
        press(e, MoveDirection::Up, false);
    }
}

#[test]
fn down_reads_the_columns_one_after_the_other() {
    /* Three uneven columns, then two from right to left. */
    let mut e = columns_engine();
    let of = |e: &Engine| in_order(e).len();
    assert!(of(&e) > 60, "{} lines", of(&e));
    walks_every_line(&mut e, "uneven columns");
    for seed in 0..6 {
        let with = With {
            columns: true,
            sections: true,
            fields: true,
            bands: true,
            ..With::default()
        };
        let doc = varied_document(&mut Rng::new(seed), 16, with);
        let mut e = test_engine_with_doc(doc);
        e.lazy_layout.min_target_y = 1.0e9;
        walks_every_line(&mut e, &format!("seed {seed}"));
    }
}

/// `A4` with two equal columns.
fn two_columns() -> String {
    A4.replace(
        "</w:sectPr>",
        "<w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr>",
    )
}

fn numbered(n: usize) -> String {
    (1..=n)
        .map(|i| p(&format!("line {i} of the text")))
        .collect()
}

/// The caret keeps its distance from the column's edge, and has its old
/// place again when it goes back.
#[test]
fn the_caret_stands_as_far_into_the_next_column() {
    let mut e = open(&fx::settings_docx(&numbered(80), &two_columns(), "", ""));
    put(&mut e, bpos_top(0, 9));
    let from = here(&e);
    let into = |h: &Here| h.x - h.column.left;
    let mut seen = vec![from.clone()];
    while here(&e).column == from.column {
        press(&mut e, MoveDirection::Down, false);
        seen.push(here(&e));
    }
    let over = here(&e);
    assert!(over.column.left > from.column.right, "{over:?}");
    assert!((into(&over) - into(&from)).abs() < 8.0, "{from:?} {over:?}");
    assert!(over.y < seen[1].y, "at the top");
    while seen.pop().is_some() && !seen.is_empty() {
        press(&mut e, MoveDirection::Up, false);
        assert_eq!(Some(&here(&e)), seen.last());
    }
}

/// Shift extends over the end of a column in the order of the text.
#[test]
fn shift_down_selects_into_the_next_column() {
    let mut e = open(&fx::settings_docx(&numbered(80), &two_columns(), "", ""));
    let lines = in_order(&e);
    let first = e.document_geometry().expect("lines");
    let second = first
        .iter()
        .find(|l| l.column.order.1.1 == 1)
        .expect("a second column");
    let at = lines
        .iter()
        .position(|l| l.0 == second.path)
        .expect("its line");
    let last = BridgeLogicalPos {
        path: lines[at - 1].0.clone(),
        offset: 0,
    };
    put(&mut e, last.clone());
    press(&mut e, MoveDirection::Down, true);
    let sel = e.selection.clone().expect("a selection");
    assert_eq!((sel.anchor, sel.caret.path), (last, lines[at].0.clone()));
}

/// A one-column title above two columns and a line below them, on one page.
#[test]
fn a_title_stands_in_front_of_both_columns_and_what_follows_behind() {
    let ending = |sect: &str, text: &str| {
        format!("<w:p><w:pPr>{sect}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let continuous =
        |sect: &str| sect.replace("<w:sectPr>", "<w:sectPr><w:type w:val=\"continuous\"/>");
    let body = [
        ending(A4, "The title of all of it"),
        numbered(9),
        ending(&continuous(&two_columns()), "line 10 of the text"),
        p("below"),
    ]
    .concat();
    let mut e = open(&fx::settings_docx(&body, &continuous(A4), "", ""));
    walks_every_line(&mut e, "a title above");
    let lines = e.document_geometry().expect("lines");
    let second = lines.iter().find(|l| l.column.order.1.1 == 1);
    let second = second.expect("balanced columns");
    assert_eq!((lines.len(), second.column.page()), (12, 0));
    let above = |e: &mut Engine, path: &BridgeBlockPath| {
        let path = path.clone();
        put(e, BridgeLogicalPos { path, offset: 0 });
        press(e, MoveDirection::Up, false);
        text_here(e)
    };
    assert_eq!(above(&mut e, &second.path), "line 5 of the text");
    let last = &lines[11].path;
    assert_eq!(above(&mut e, last), "line 10 of the text");
}

/// A table cut between two columns: the cell under the caret goes on in the
/// next column, and a short cell beside a long one leads into the next row.
#[test]
fn a_table_that_goes_on_in_the_next_column_is_walked_down_its_own_cells() {
    let table = grid(70, 2);
    let body = format!("{}{table}{}", p("above"), p("below"));
    let mut e = open(&fx::settings_docx(&body, &two_columns(), "", ""));
    let cell = |row: u32, col: u32| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 2,
    };
    for col in 0..2 {
        put(&mut e, cell(0, col));
        let from = here(&e).column;
        for row in 0..70 {
            assert_eq!(text_here(&e), format!("r{row}c{col}"));
            press(&mut e, MoveDirection::Down, false);
        }
        assert_ne!(here(&e).column, from, "it goes on");
        assert_eq!(text_here(&e), "below");
        for row in (0..70).rev() {
            press(&mut e, MoveDirection::Up, false);
            assert_eq!(text_here(&e), format!("r{row}c{col}"));
        }
        press(&mut e, MoveDirection::Up, false);
        assert_eq!(text_here(&e), "above");
    }

    let long: String = (0..60).map(|i| p(&format!("long {i}"))).collect();
    let table = grid(3, 2).replacen(&p("r1c0"), &long, 1);
    let body = format!("{}{table}{}", p("above"), p("below"));
    let mut e = open(&fx::settings_docx(&body, &two_columns(), "", ""));
    put(&mut e, cell(0, 1));
    let mut seen = Vec::new();
    for _ in 0..3 {
        press(&mut e, MoveDirection::Down, false);
        seen.push(text_here(&e));
    }
    assert_eq!(seen, ["r1c1", "r2c1", "below"]);
}

/// A step of a window's height looks in the column under the caret; at the
/// end of it the text goes on in the next one.
#[test]
fn a_page_step_stays_in_its_column() {
    let mut e = open(&fx::settings_docx(&numbered(230), &two_columns(), "", ""));
    e.lazy_layout.viewport_h = 400.0;
    for (first, column) in [(0, 0), (60, 1)] {
        put(&mut e, bpos_top(first, 0));
        assert_eq!(here(&e).column.order, (0, (1, column)));
        let mut pages = Vec::new();
        for _ in 0..3 {
            press(&mut e, MoveDirection::PageDown, false);
            pages.push(here(&e).column.order.0);
            assert_eq!(here(&e).column.order.1, (1, column), "{:?}", here(&e));
        }
        assert!(pages.iter().any(|p| *p > 0), "{pages:?}");
        for _ in 0..12 {
            press(&mut e, MoveDirection::PageDown, false);
        }
        assert_eq!(text_here(&e), "line 230 of the text", "column {column}");
        for _ in 0..12 {
            press(&mut e, MoveDirection::PageUp, false);
        }
        assert_eq!(text_here(&e), "line 1 of the text");
    }
}
