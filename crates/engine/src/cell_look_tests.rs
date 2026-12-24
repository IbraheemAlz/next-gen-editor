//! Issues #954 / #1067 — a side that changes changes on both cells, and what
//! a selection shows.

use super::*;
use crate::text_ground::NO_COLOR;

const RED: [u8; 4] = [255, 0, 0, 255];

fn stroke(color: [u8; 4]) -> BorderStroke {
    BorderStroke {
        style: BorderStyle::Single,
        size_eighth_pt: 8,
        color: Some(color),
        ..BorderStroke::default()
    }
}

fn off() -> BorderStroke {
    BorderStroke {
        style: BorderStyle::None,
        size_eighth_pt: 0,
        ..BorderStroke::default()
    }
}

/// A 3 x 3 table whose borders draw every line, `merge` applied to it.
fn ruled(change: impl FnOnce(&mut Table)) -> DocumentTree {
    let cell = TableCell {
        props: CellProperties {
            borders: None,
            ..default_table_cell().props
        },
        ..default_table_cell()
    };
    let row = TableRow {
        cells: vec![cell; 3],
        ..TableRow::default()
    };
    let mut table = Table {
        grid: vec![2000; 3],
        rows: vec![row; 3].into(),
        ..Table::default()
    };
    let line = Some(stroke([0, 0, 0, 255]));
    table.props.borders = Some(CellBorders {
        top: line.clone(),
        left: line.clone(),
        bottom: line.clone(),
        right: line.clone(),
        inside_h: line.clone(),
        inside_v: line,
        ..CellBorders::default()
    });
    change(&mut table);
    let mut doc = DocumentTree::from_text("");
    doc.blocks = std::iter::once(Block::Table(table)).collect();
    doc
}

fn own(doc: &DocumentTree, row: usize, cell: usize) -> CellBorders {
    let table = doc.table_at_path(&BlockPath::top(0)).expect("the table");
    let props = &table.rows[row].cells[cell].props;
    props.borders.clone().unwrap_or_default()
}

fn set(doc: &DocumentTree, rect: [u32; 4], lines: CellBorders) -> Option<DocumentTree> {
    let [top, left, bottom, right] = rect;
    let cells = CellPropsEdit {
        rect: GridRect {
            top,
            left,
            bottom,
            right,
        },
        borders: Some(lines),
        ..CellPropsEdit::default()
    };
    let edit = TablePropsEdit {
        cells: Some(cells),
        ..TablePropsEdit::default()
    };
    doc.try_edit_table_props(&BlockPath::top(0), &edit)
}

fn look(doc: &DocumentTree, rect: [u32; 4]) -> SharedCellLook {
    let table = doc.table_at_path(&BlockPath::top(0)).expect("the table");
    let [top, left, bottom, right] = rect;
    table.shared_cell_look(
        &doc.table_format(table),
        GridRect {
            top,
            left,
            bottom,
            right,
        },
    )
}

/// Off on one side is off on the other, stored only where something says
/// otherwise; and the whole of `SetCellBorders`' four sides changes only the
/// neighbour across the one that looks different.
#[test]
fn a_line_switched_off_goes_from_both_cells() {
    let doc = ruled(|_| {});
    let left = CellBorders {
        left: Some(off()),
        ..CellBorders::default()
    };
    let made = set(&doc, [1, 1, 1, 1], left.clone()).expect("a change");
    assert_eq!(own(&made, 1, 1), left);
    assert_eq!(own(&made, 1, 0).right, Some(off()));
    assert_eq!(own(&made, 1, 0).left, None);
    for (r, c) in [(0, 1), (2, 1), (1, 2)] {
        assert_eq!(own(&made, r, c), CellBorders::default(), "({r}, {c})");
    }
    assert_eq!(look(&made, [1, 1, 1, 1]).lines.left, Some(off()));
    assert!(set(&made, [1, 1, 1, 1], left).is_none(), "and again");

    let line = Some(stroke([0, 0, 0, 255]));
    let command = CellBorders {
        top: line.clone(),
        bottom: line.clone(),
        right: line,
        ..CellBorders::default()
    };
    let path = BlockPath::top(0);
    let same = doc
        .try_set_cell_borders(path.clone(), 1, 1, command.clone())
        .expect("a change");
    assert_eq!(own(&same, 1, 0), own(&made, 1, 0));
    assert_eq!(own(&same, 1, 1), own(&made, 1, 1));
    assert!(same.try_set_cell_borders(path, 1, 1, command).is_none());
}

/// The line one sees is the one to switch off, whichever cell draws it.
#[test]
fn a_line_drawn_by_the_neighbour_alone_can_be_switched_off() {
    let doc = ruled(|t| {
        t.props.borders = None;
        t.rows[0].cells[0].props.borders = Some(CellBorders {
            right: Some(stroke(RED)),
            ..CellBorders::default()
        });
    });
    assert_eq!(look(&doc, [0, 1, 0, 1]).lines.left, Some(stroke(RED)));
    let left = CellBorders {
        left: Some(off()),
        ..CellBorders::default()
    };
    let made = set(&doc, [0, 1, 0, 1], left).expect("a change");
    assert_eq!(own(&made, 0, 0), CellBorders::default());
    assert_eq!(own(&made, 0, 1), CellBorders::default());
}

/// A merged cell beside one of its rows keeps its line; beside all of them it
/// follows. The merged cell itself has several neighbours.
#[test]
fn a_merged_neighbour_follows_only_as_a_whole() {
    let doc = ruled(|t| {
        t.rows[0].cells[0].props.v_merge = VMergeRole::Restart;
        t.rows[1].cells[0].props.v_merge = VMergeRole::Continue;
    });
    let red = |line: fn(&mut CellBorders) -> &mut Option<BorderStroke>| {
        let mut b = CellBorders::default();
        *line(&mut b) = Some(stroke(RED));
        b
    };
    let one = set(&doc, [0, 1, 0, 1], red(|b| &mut b.left)).expect("a change");
    assert_eq!(own(&one, 0, 1).left, Some(stroke(RED)));
    assert_eq!(own(&one, 0, 0), CellBorders::default());
    let both = set(&doc, [0, 1, 1, 1], red(|b| &mut b.left)).expect("a change");
    assert_eq!(own(&both, 0, 0).right, Some(stroke(RED)));
    let merged = set(&doc, [1, 0, 1, 0], red(|b| &mut b.right)).expect("a change");
    assert_eq!(own(&merged, 0, 0).right, Some(stroke(RED)));
    for r in [0, 1] {
        assert_eq!(own(&merged, r, 1).left, Some(stroke(RED)), "row {r}");
    }
    assert_eq!(own(&merged, 2, 1), CellBorders::default());
}

/// Of the cells that were asked each has what was asked, and cells that stand
/// apart have no line in common.
#[test]
fn cells_of_the_selection_and_cells_that_stand_apart_are_on_their_own() {
    let left_only = CellBorders {
        left: Some(stroke(RED)),
        right: Some(off()),
        ..CellBorders::default()
    };
    let doc = ruled(|_| {});
    let made = set(&doc, [0, 0, 0, 1], left_only.clone()).expect("a change");
    assert_eq!(own(&made, 0, 0), left_only);
    assert_eq!(own(&made, 0, 1), left_only);
    assert_eq!(own(&made, 0, 2).left, Some(off()));

    /* One side alone: the line between two selected cells is one line. */
    let right_off = CellBorders {
        right: Some(off()),
        ..CellBorders::default()
    };
    let bare = set(&doc, [0, 0, 0, 1], right_off).expect("a change");
    for c in [1, 2] {
        assert_eq!(own(&bare, 0, c).left, Some(off()), "cell {c}");
    }
    assert_eq!(own(&bare, 0, 0).left, None);

    let spaced = ruled(|t| t.props.cell_spacing = Some(CellWidth::Dxa(40)));
    let made = set(&spaced, [1, 1, 1, 1], left_only).expect("a change");
    assert_eq!(own(&made, 1, 0), CellBorders::default());
    assert_eq!(own(&made, 1, 2), CellBorders::default());
}

/// Issue #1067 — the lines across a cell: named they change, absent they stay.
#[test]
fn diagonals_are_set_kept_and_removed() {
    let doc = ruled(|_| {});
    let down = CellBorders {
        tl2br: Some(stroke(RED)),
        ..CellBorders::default()
    };
    let made = set(&doc, [0, 0, 1, 1], down.clone()).expect("a change");
    assert_eq!(own(&made, 1, 1), down);
    assert_eq!(look(&made, [0, 0, 1, 1]).lines.tl2br, Some(stroke(RED)));
    assert_eq!(look(&made, [0, 0, 1, 1]).lines.tr2bl, Some(off()));
    assert_eq!(look(&made, [0, 0, 2, 2]).lines.tl2br, None, "mixed");
    let path = BlockPath::top(0);
    /* The older command does not name them: they stay. */
    let bare = made
        .try_set_cell_borders(path.clone(), 0, 0, CellBorders::default())
        .expect("four sides off");
    assert_eq!(own(&bare, 0, 0).tl2br, Some(stroke(RED)));
    let none = CellBorders {
        tl2br: Some(off()),
        ..CellBorders::default()
    };
    let gone = set(&made, [0, 0, 1, 1], none).expect("a change");
    assert_eq!(own(&gone, 1, 1), CellBorders::default());
}

#[test]
fn the_fill_of_a_selection_is_set_in_one_step() {
    let doc = ruled(|t| t.rows[0].cells[0].props.set_shading(Some(RED)));
    assert_eq!(look(&doc, [0, 0, 0, 1]).fill, None, "mixed");
    assert_eq!(look(&doc, [1, 0, 2, 2]).fill, Some(NO_COLOR));
    let fill = |doc: &DocumentTree, color| {
        let cells = CellPropsEdit {
            rect: GridRect {
                top: 0,
                left: 0,
                bottom: 0,
                right: 1,
            },
            fill: Some(color),
            ..CellPropsEdit::default()
        };
        let edit = TablePropsEdit {
            cells: Some(cells),
            ..TablePropsEdit::default()
        };
        doc.try_edit_table_props(&BlockPath::top(0), &edit)
    };
    let made = fill(&doc, Some(RED)).expect("a change");
    assert_eq!(look(&made, [0, 0, 0, 1]).fill, Some(RED));
    let bare = fill(&made, None).expect("a change");
    assert_eq!(look(&bare, [0, 0, 0, 1]).fill, Some(NO_COLOR));
    assert!(fill(&bare, None).is_none());
}
