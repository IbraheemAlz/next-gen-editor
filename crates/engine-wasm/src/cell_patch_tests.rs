//! Issue #1023 — what Cell Properties changes on the selected cells is one
//! `SetTableProperties` patch and one undo step.

use super::review_record_tests::{assert_same_package, open, parts, save};
use super::table_delete_command_tests::{at, select, source};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{
    BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders, CellFill, ErrorKind, TableCellsPatch,
};

const RED: bridge::Color = bridge::Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// Rows 1 and 2 of the first two columns.
fn cells() -> TableCellsPatch {
    TableCellsPatch {
        from_row: 2,
        from_col: 1,
        to_row: 1,
        to_col: 0,
        ..Default::default()
    }
}

fn set(e: &mut Engine, cells: TableCellsPatch) -> Event {
    let patch = bridge::TablePropertiesPatch {
        cells: Some(cells),
        ..Default::default()
    };
    let table_path = BridgeBlockPath::top(1);
    apply(e, Command::SetTableProperties { table_path, patch })
}

fn line(size_eighth_pt: u16) -> Option<BridgeBorderStroke> {
    Some(BridgeBorderStroke {
        style: BridgeBorderStyle::Single,
        size_eighth_pt,
        color: Some(RED),
        space_pt: None,
        shadow: None,
    })
}

/// How the cells of the first table are filled and lined, row by row.
fn look(e: &Engine) -> Vec<Vec<(bool, bool)>> {
    let doc = e.undo.stored();
    let table = doc.blocks.iter().find_map(|b| b.as_table()).unwrap();
    let cell = |c: &engine::TableCell| (c.props.shading.is_some(), c.props.borders.is_some());
    let row = |r: &engine::TableRow| r.cells.iter().map(cell).collect();
    table.rows.iter().map(row).collect()
}

#[test]
fn a_fill_and_lines_on_several_cells_are_one_undo_step() {
    let mut e = open(&source());
    let merge = Command::MergeCells {
        table_path: BridgeBlockPath::top(1),
        from_row: 1,
        from_col: 0,
        to_row: 2,
        to_col: 0,
    };
    apply(&mut e, merge);
    select(&mut e, at(0, 0, 0), at(0, 0, 0));
    let before = parts(&save(&mut e));
    let depth = e.undo.depth();
    let both = TableCellsPatch {
        fill: Some(CellFill::Color { color: RED }),
        borders: Some(BridgeCellBorders {
            top: line(4),
            left: line(4),
            bottom: line(4),
            right: line(4),
            ..Default::default()
        }),
        ..cells()
    };
    set(&mut e, both.clone());
    assert_eq!(e.undo.depth(), depth + 1);
    let (yes, no) = ((true, true), (false, false));
    let beside = (false, true);
    assert_eq!(
        look(&e),
        [
            [beside, beside, no],
            [yes, yes, beside],
            [no, yes, beside],
            [beside, beside, no],
            [no; 3]
        ],
        "the merged cell once, through its first row; the cells around have \
         the line on their side of it (issue #954)"
    );
    /* The same again changes nothing and is no step. */
    set(&mut e, both);
    assert_eq!(e.undo.depth(), depth + 1);
    /* The fill alone goes, the lines stay. */
    set(
        &mut e,
        TableCellsPatch {
            fill: Some(CellFill::None),
            ..cells()
        },
    );
    assert_eq!(look(&e)[1][0], (false, true));
    apply(&mut e, Command::Undo);
    apply(&mut e, Command::Undo);
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn a_line_wider_than_word_draws_is_refused_and_changes_nothing() {
    let mut e = open(&source());
    let depth = e.undo.depth();
    let evt = set(
        &mut e,
        TableCellsPatch {
            fill: Some(CellFill::Color { color: RED }),
            borders: Some(BridgeCellBorders {
                left: line(900),
                ..Default::default()
            }),
            ..cells()
        },
    );
    assert!(
        matches!(
            &evt,
            Event::Error {
                kind: Some(ErrorKind::OutOfRange),
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(e.undo.depth(), depth);
    assert!(look(&e).iter().flatten().all(|c| *c == (false, false)));
}
