//! Issues #954 / #955 / #1067 — the fill and the lines of cells through the
//! commands: one step for a whole dialog, and what the dialog opens with.

use super::table_commands_tests::{block_on, engine, in_cell, path, report, run, select, table};
use super::*;
use bridge::{
    BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders, CellFill, TableCellsPatch,
    TablePropertiesPatch,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

fn stroke() -> Option<BridgeBorderStroke> {
    Some(BridgeBorderStroke {
        style: BridgeBorderStyle::Double,
        size_eighth_pt: 6,
        color: Some(RED),
        ..Default::default()
    })
}

fn no_line() -> Option<BridgeBorderStroke> {
    Some(BridgeBorderStroke {
        style: BridgeBorderStyle::None,
        size_eighth_pt: 0,
        color: None,
        ..Default::default()
    })
}

fn cells(from: (u32, u32), to: (u32, u32), patch: TableCellsPatch) -> Command {
    Command::SetTableProperties {
        table_path: path(),
        patch: TablePropertiesPatch {
            cells: Some(TableCellsPatch {
                from_row: from.0,
                from_col: from.1,
                to_row: to.0,
                to_col: to.1,
                ..patch
            }),
            ..Default::default()
        },
    }
}

/// Everything one OK says is one undo step, and the box opens with it again.
#[test]
fn the_look_of_cells_is_one_step_and_reads_back() {
    let mut e = engine(["a", "b", "c"]);
    let opened = report(&mut e);
    assert_eq!(opened.fill, Some(CellFill::None));
    assert!(opened.borders.top.is_some(), "Table Grid's line");
    assert_eq!(opened.borders.tl2br, no_line());
    let steps = e.undo.depth();
    let look = TableCellsPatch {
        fill: Some(CellFill::Color { color: RED }),
        borders: Some(BridgeCellBorders {
            right: no_line(),
            tl2br: stroke(),
            ..Default::default()
        }),
        ..Default::default()
    };
    run(&mut e, cells((0, 0), (1, 0), look.clone()));
    assert_eq!(e.undo.depth(), steps + 1);
    select(&mut e, in_cell(0, 0, 0), in_cell(0, 0, 0));
    let now = report(&mut e);
    assert_eq!(now.fill, look.fill);
    assert_eq!(now.borders.tl2br, stroke());
    assert_eq!(now.borders.right, no_line());
    assert_eq!(now.borders.top, opened.borders.top);
    /* The cell across the line lost its half of it too. */
    select(&mut e, in_cell(0, 1, 0), in_cell(0, 1, 0));
    assert_eq!(report(&mut e).borders.left, no_line());
    run(&mut e, cells((0, 0), (1, 0), look));
    assert_eq!(e.undo.depth(), steps + 1, "nothing new, no step");
    run(&mut e, Command::Undo);
    select(&mut e, in_cell(0, 0, 0), in_cell(0, 0, 0));
    assert_eq!(report(&mut e).borders, opened.borders);
}

/// The older command names four sides; the lines across the cell are not
/// among them and stay.
#[test]
fn the_older_border_command_leaves_the_diagonals() {
    let mut e = engine(["a", "b", "c"]);
    let borders = |borders| Command::SetCellBorders {
        table_path: path(),
        row: 0,
        col: 0,
        borders,
    };
    let both = BridgeCellBorders {
        top: stroke(),
        tr2bl: stroke(),
        ..Default::default()
    };
    run(&mut e, borders(both));
    run(&mut e, borders(BridgeCellBorders::default()));
    let own = |e: &Engine| table(e).rows[0].cells[0].props.borders.clone();
    let left = own(&e).expect("its lines");
    assert_eq!(left.tr2bl.map(|s| s.size_eighth_pt), Some(6));
    let no_top = left.top.map(|s| s.style);
    assert_eq!(no_top, Some(engine::BorderStyle::None));
}

/// A width no line can have changes nothing, whichever command says it.
#[test]
fn a_line_out_of_range_is_refused() {
    let mut e = engine(["a", "b", "c"]);
    let before = e.undo.depth();
    let too_wide = BridgeCellBorders {
        tr2bl: Some(BridgeBorderStroke {
            style: BridgeBorderStyle::Single,
            size_eighth_pt: 4000,
            color: None,
            ..Default::default()
        }),
        ..Default::default()
    };
    let patch = TableCellsPatch {
        borders: Some(too_wide),
        ..Default::default()
    };
    let evt = block_on(e.apply(cells((0, 0), (0, 0), patch)));
    let Event::Error { kind, message, .. } = evt else {
        panic!("refused");
    };
    assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange));
    assert!(message.contains("patch.cells.borders.tr2bl"), "{message}");
    assert_eq!(e.undo.depth(), before);
}
