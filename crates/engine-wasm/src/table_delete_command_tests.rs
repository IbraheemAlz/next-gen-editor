//! Issue #1064 — `Command::DeleteTableSelection`: "Delete row" and "Delete
//! column" over everything the selection touches, through `Engine::apply`.

use super::review_record_tests::{A4, assert_same_package, check, open, p, parts, save, track};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{ErrorKind, TableAxis};
use format_docx::test_fixtures as fixtures;

/// A table of `rows` x `cols`, cell (r, c) reading `r{r}c{c}`.
pub(super) fn grid(rows: u32, cols: u32) -> String {
    let cell = |r: u32, c: u32| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"1500\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
            p(&format!("r{r}c{c}"))
        )
    };
    let row = |r: u32| -> String {
        let cells: String = (0..cols).map(|c| cell(r, c)).collect();
        format!("<w:tr>{cells}</w:tr>")
    };
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
         <w:tblGrid>{}</w:tblGrid>{}</w:tbl>",
        "<w:gridCol w:w=\"1500\"/>".repeat(cols as usize),
        (0..rows).map(row).collect::<String>()
    )
}

/// `before`, a table of 5 rows and 3 columns, `after`.
pub(super) fn source() -> Vec<u8> {
    let body = format!("{}{}{}", p("before"), grid(5, 3), p("after"));
    fixtures::settings_docx(&body, A4, "", "")
}

pub(super) fn at(row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    }
}

pub(super) fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The first column of every row, the first row of every column.
fn left(e: &Engine) -> (Vec<String>, Vec<String>) {
    e.with_selection_doc(|d| {
        let Some(t) = d.blocks.iter().find_map(|b| b.as_table()) else {
            return (Vec::new(), Vec::new());
        };
        let text = |c: &engine::TableCell| c.blocks[0].as_paragraph().unwrap().text.clone();
        (
            t.rows.iter().map(|r| text(&r.cells[0])).collect(),
            t.rows[0].cells.iter().map(text).collect(),
        )
    })
}

fn press(e: &mut Engine, axis: TableAxis) -> Event {
    apply(e, Command::DeleteTableSelection { axis })
}

#[test]
fn every_selected_row_goes_in_one_step() {
    let mut e = open(&source());
    let before = parts(&save(&mut e));
    select(&mut e, at(1, 0, 0), at(3, 2, 0));
    let depth = e.undo.depth();
    press(&mut e, TableAxis::Rows);
    assert_eq!(left(&e).0, ["r0c0", "r4c0"]);
    assert_eq!(e.undo.depth(), depth + 1);
    let sel = e.selection.clone().expect("a caret");
    assert_eq!((sel.anchor, sel.caret), (at(1, 0, 0), at(1, 0, 0)));
    apply(&mut e, Command::Undo);
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn a_selection_dragged_upwards_deletes_the_same_rows() {
    let mut e = open(&source());
    select(&mut e, at(3, 2, 0), at(1, 1, 0));
    press(&mut e, TableAxis::Rows);
    assert_eq!(left(&e).0, ["r0c0", "r4c0"]);
}

#[test]
fn every_selected_column_goes() {
    let mut e = open(&source());
    select(&mut e, at(0, 1, 0), at(1, 2, 0));
    press(&mut e, TableAxis::Columns);
    assert_eq!(left(&e).1, ["r0c0"]);
    assert_eq!(left(&e).0.len(), 5);
}

#[test]
fn a_caret_stands_for_its_own_row_or_column() {
    let mut e = open(&source());
    select(&mut e, at(2, 1, 2), at(2, 1, 2));
    press(&mut e, TableAxis::Rows);
    assert_eq!(left(&e).0, ["r0c0", "r1c0", "r3c0", "r4c0"]);
    press(&mut e, TableAxis::Columns);
    assert_eq!(left(&e).1, ["r0c0", "r0c2"]);
}

#[test]
fn a_selection_from_the_text_above_deletes_the_rows_it_reaches() {
    let mut e = open(&source());
    let mut from = at(0, 0, 3);
    from.path.steps = vec![BridgePathStep::Block { idx: 0 }];
    select(&mut e, from, at(1, 0, 1));
    press(&mut e, TableAxis::Rows);
    assert_eq!(left(&e).0, ["r2c0", "r3c0", "r4c0"]);
}

#[test]
fn all_rows_or_all_columns_take_the_table_with_them() {
    for axis in [TableAxis::Rows, TableAxis::Columns] {
        let mut e = open(&source());
        select(&mut e, at(0, 0, 0), at(4, 2, 0));
        press(&mut e, axis);
        assert_eq!(e.undo.current().to_plain_text().trim(), "before\nafter");
        assert!(!matches!(
            apply(
                &mut e,
                Command::InsertText {
                    at: None,
                    text: "x".into(),
                }
            ),
            Event::Error { .. }
        ));
    }
}

#[test]
fn a_nested_table_loses_its_own_rows() {
    let host = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid>\
         <w:tr><w:tc><w:tcPr/>{}{}</w:tc></w:tr></w:tbl>",
        grid(3, 2),
        p("host")
    );
    let body = format!("{}{host}{}", p("before"), p("after"));
    let mut e = open(&fixtures::settings_docx(&body, A4, "", ""));
    let inner = |row, col| {
        let mut pos = at(0, 0, 0);
        pos.path.steps.push(BridgePathStep::Cell { row, col });
        pos.path.steps.push(BridgePathStep::Block { idx: 0 });
        pos
    };
    select(&mut e, inner(0, 0), inner(1, 1));
    press(&mut e, TableAxis::Rows);
    let text = e.undo.current().to_plain_text();
    assert!(!text.contains("r0c0") && !text.contains("r1c1"), "{text}");
    assert!(text.contains("r2c0") && text.contains("host"), "{text}");
}

#[test]
fn a_tables_rows_in_a_header_go_too() {
    let mut e = open(&fixtures::page_margins_docx(1440, 1440, 2, 0));
    let evt = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let evt = apply(&mut e, Command::InsertTableAtCaret { rows: 4, cols: 2 });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let table = e
        .with_selection_doc(|d| d.blocks.iter().position(|b| b.as_table().is_some()))
        .expect("the table") as u32;
    let cell = |row, col| {
        let mut pos = at(row, col, 0);
        pos.path.steps[0] = BridgePathStep::Block { idx: table };
        pos
    };
    for row in 0..4 {
        select(&mut e, cell(row, 0), cell(row, 0));
        let evt = apply(
            &mut e,
            Command::InsertText {
                at: None,
                text: format!("r{row}c0"),
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    }
    select(&mut e, cell(1, 0), cell(2, 1));
    press(&mut e, TableAxis::Rows);
    assert!(e.story_active());
    assert_eq!(left(&e).0, ["r0c0", "r3c0"]);
}

#[test]
fn review_mode_records_the_rows_and_refuses_the_columns() {
    check(&source(), &|e| {
        select(e, at(1, 0, 0), at(3, 2, 0));
        let evt = press(e, TableAxis::Rows);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    });
    check(&source(), &|e| {
        select(e, at(1, 0, 0), at(1, 0, 0));
        let path = BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx: 1 }],
        };
        apply(e, Command::DeleteTable { path });
    });
    let mut e = open(&source());
    track(&mut e, true);
    select(&mut e, at(1, 0, 0), at(1, 1, 0));
    let depth = e.undo.depth();
    let evt = press(&mut e, TableAxis::Columns);
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::CannotTrackChange),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!((left(&e).1.len(), e.undo.depth()), (3, depth));
}

#[test]
fn outside_a_table_it_is_refused() {
    let mut e = open(&source());
    let mut pos = at(0, 0, 0);
    pos.path.steps = vec![BridgePathStep::Block { idx: 0 }];
    select(&mut e, pos.clone(), pos);
    let evt = press(&mut e, TableAxis::Rows);
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::NoSuchTarget),
                ..
            }
        ),
        "{evt:?}"
    );
}
