//! Issues #484 and #175 — how table commands address a table and its
//! columns.
//!
//! - #484: every table command (`InsertColumn`, `DeleteColumn`,
//!   `MergeCells`, `SplitCell`, `SetCellShading`, `SetCellBorders`) and the
//!   `TABLE_CELLS` selection rectangle address GRID columns; a
//!   `PathStep::Cell` (the caret's path) keeps the per-row cell index. The
//!   one translation is `engine::Table::{cell_at_grid, grid_col_of,
//!   cell_region}`, and `SelectionChanged.cell_properties.address` reports
//!   the caret's cell in command coordinates. Before, every command but
//!   `MergeCells` took a cell index, so on a row holding a `gridSpan` cell
//!   the command hit the wrong column (and `DeleteColumn` left a ragged
//!   row).
//! - #175: `table_path` may address a table nested in a cell, at any
//!   depth, and the command acts on THAT table (before, `resolve_table`
//!   refused it as "nested-table editing is not supported yet").
//!
//! Every refusal leaves the #341 fingerprint (document, selection, story,
//! name, undo depth) unchanged. Gated on `fuzz-native` (`apply_sync`, the
//! fuzz fingerprint and invariants).

use super::*;
use bridge::{BlockPath as WirePath, ErrorKind, InsertSide, TableCellAddress};
use engine::VMergeRole;

/* ------------------------------------------------------------------ */
/* Fixtures                                                            */
/* ------------------------------------------------------------------ */

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(text: &str) -> engine::TableCell {
    engine::TableCell {
        blocks: vec![para(text)],
        ..Default::default()
    }
}

fn spanning(text: &str, span: u8) -> engine::TableCell {
    let mut c = cell(text);
    c.props.grid_span = span;
    c
}

fn vmerged(text: &str, role: VMergeRole) -> engine::TableCell {
    let mut c = cell(text);
    c.props.v_merge = role;
    c
}

fn table(rows: Vec<Vec<engine::TableCell>>, grid: Vec<i32>) -> engine::Table {
    engine::Table {
        grid,
        rows: rows
            .into_iter()
            .map(|cells| engine::TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

fn doc_of(blocks: Vec<engine::Block>) -> DocumentTree {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    for b in blocks {
        doc.blocks.push_back(b);
    }
    doc
}

/// A 4-column grid with a horizontal merge in row 0 and a vertical one in
/// column 3:
///
/// ```text
/// row 0: | A (2 columns)  | C | D |
/// row 1: | E | F          | G | H (vMerge restart)
/// row 2: | I | J          | K | ^ (vMerge continue)
/// ```
///
/// Row 0's cell INDEX 1 is `C`, at GRID column 2.
fn merged_table() -> engine::Table {
    table(
        vec![
            vec![spanning("A", 2), cell("C"), cell("D")],
            vec![
                cell("E"),
                cell("F"),
                cell("G"),
                vmerged("H", VMergeRole::Restart),
            ],
            vec![
                cell("I"),
                cell("J"),
                cell("K"),
                vmerged("", VMergeRole::Continue),
            ],
        ],
        vec![2000; 4],
    )
}

/// `[merged_table(), "tail"]`, caret in `tail`.
fn merged_engine() -> Engine {
    engine_with(doc_of(vec![
        engine::Block::Table(merged_table()),
        para("tail"),
    ]))
}

fn engine_with(doc: DocumentTree) -> Engine {
    let mut e = Engine::new_headless(doc);
    let tail = bpos_top(e.undo.current().blocks.len() as u32 - 1, 0);
    e.selection = Some(SelectionState {
        anchor: tail.clone(),
        caret: tail,
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
    e
}

fn b(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn c(row: u32, col: u32) -> BridgePathStep {
    BridgePathStep::Cell { row, col }
}

fn wire(steps: Vec<BridgePathStep>) -> WirePath {
    WirePath { steps }
}

fn pos(steps: Vec<BridgePathStep>) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: wire(steps),
        offset: 0,
    }
}

/// Apply `cmd`, which must succeed; the fuzz invariants (selection in the
/// document, every row square, …) hold afterwards.
fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    e.check_invariants_for_fuzzing()
        .unwrap_or_else(|err| panic!("{name}: invariants: {err}"));
    evt
}

/// Apply `cmd`, which must be refused with `kind`, leaving the #341
/// fingerprint untouched.
fn refused(e: &mut Engine, cmd: Command, kind: ErrorKind) {
    let name = format!("{cmd:?}");
    let before = e.state_fingerprint_for_fuzzing();
    let evt = e.apply_sync(cmd);
    match &evt {
        Event::Error {
            kind: k, message, ..
        } => {
            assert_eq!(*k, Some(kind), "{name}: {message}");
        }
        other => panic!("{name}: expected a refusal, got {other:?}"),
    }
    assert_eq!(
        e.state_fingerprint_for_fuzzing(),
        before,
        "{name}: a refused table command changes nothing"
    );
}

fn caret_at(e: &mut Engine, at: BridgeLogicalPos) -> Event {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    )
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) -> Event {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: anchor,
                end: caret.clone(),
            },
            caret,
        },
    )
}

fn table_at(e: &Engine, steps: Vec<BridgePathStep>) -> engine::Table {
    e.undo
        .current()
        .table_at_path(&bridge_to_engine_path(wire(steps)))
        .expect("a table there")
        .clone()
}

/// Each row as the label of the cell covering every grid column, in grid
/// order: `^` under a `vMerge` continuation, `_` for an empty cell.
fn grid_map(t: &engine::Table) -> Vec<String> {
    t.rows
        .iter()
        .map(|row| {
            let mut out = String::new();
            for cell in &row.cells {
                let label = match cell.props.v_merge {
                    VMergeRole::Continue => "^".to_string(),
                    _ => match cell.blocks.first() {
                        Some(engine::Block::Paragraph(p)) if !p.text.is_empty() => {
                            p.text.chars().next().unwrap().to_string()
                        }
                        _ => "_".to_string(),
                    },
                };
                for _ in 0..cell.props.grid_span.max(1) {
                    out.push_str(&label);
                }
            }
            out
        })
        .collect()
}

fn address_of(evt: &Event) -> TableCellAddress {
    match evt {
        Event::SelectionChanged {
            cell_properties, ..
        } => cell_properties
            .as_ref()
            .and_then(|p| p.address.clone())
            .expect("a caret in a cell reports its address"),
        other => panic!("{other:?}"),
    }
}

fn kind_of(evt: &Event) -> SelectionKind {
    match evt {
        Event::SelectionChanged { selection_kind, .. } => selection_kind.clone(),
        other => panic!("{other:?}"),
    }
}

fn insert_column(path: WirePath, col: u32, side: InsertSide) -> Command {
    Command::InsertColumn {
        table_path: path,
        col,
        side,
    }
}

fn shade(path: WirePath, row: u32, col: u32) -> Command {
    Command::SetCellShading {
        table_path: path,
        row,
        col,
        color: Some(bridge::Color {
            r: 0xff,
            g: 0,
            b: 0,
            a: 0xff,
        }),
    }
}

fn thick_borders() -> bridge::BridgeCellBorders {
    let stroke = || {
        Some(bridge::BridgeBorderStroke {
            size_eighth_pt: 24,
            ..Default::default()
        })
    };
    bridge::BridgeCellBorders {
        top: stroke(),
        left: stroke(),
        bottom: stroke(),
        right: stroke(),
        ..Default::default()
    }
}

/// Which cells (by first-paragraph label) carry shading.
fn shaded(t: &engine::Table) -> Vec<String> {
    let mut out = Vec::new();
    for row in &t.rows {
        for cell in &row.cells {
            if cell.props.shading.is_some()
                && let Some(engine::Block::Paragraph(p)) = cell.blocks.first()
            {
                out.push(p.text.clone());
            }
        }
    }
    out
}

/* ------------------------------------------------------------------ */
/* #484 — the caret's cell in command coordinates                      */
/* ------------------------------------------------------------------ */

#[test]
fn the_caret_cell_reports_its_grid_region() {
    let mut e = merged_engine();
    /* `C` is cell index 1 of row 0 but sits at grid column 2. */
    let evt = caret_at(&mut e, pos(vec![b(0), c(0, 1), b(0)]));
    assert_eq!(
        address_of(&evt),
        TableCellAddress {
            table_path: WirePath::top(0),
            row: 0,
            col: 2,
            row_span: 1,
            col_span: 1,
        }
    );
    /* The merged `A` covers grid columns 0-1. */
    let evt = caret_at(&mut e, pos(vec![b(0), c(0, 0), b(0)]));
    let a = address_of(&evt);
    assert_eq!((a.row, a.col, a.row_span, a.col_span), (0, 0, 1, 2));
    /* `H` starts a two-row vertical merge at grid column 3. */
    let evt = caret_at(&mut e, pos(vec![b(0), c(1, 3), b(0)]));
    let h = address_of(&evt);
    assert_eq!((h.row, h.col, h.row_span, h.col_span), (1, 3, 2, 1));
}

/* ------------------------------------------------------------------ */
/* #484 — every column command acts on the visually addressed column   */
/* ------------------------------------------------------------------ */

#[test]
fn insert_column_right_of_a_cell_beside_a_merge_lands_right_of_it() {
    let mut e = merged_engine();
    let evt = caret_at(&mut e, pos(vec![b(0), c(0, 1), b(0)]));
    let at = address_of(&evt);
    /* What the context menu sends for "Insert column right". */
    run(
        &mut e,
        insert_column(at.table_path, at.col + at.col_span - 1, InsertSide::After),
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AAC_D", "EFG_H", "IJK_^"],
        "a new column right of C in every row"
    );
}

#[test]
fn insert_column_left_of_a_cell_beside_a_merge_lands_left_of_it() {
    let mut e = merged_engine();
    run(
        &mut e,
        insert_column(WirePath::top(0), 2, InsertSide::Before),
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AA_CD", "EF_GH", "IJ_K^"]
    );
}

#[test]
fn insert_column_through_a_merged_cell_widens_it() {
    let mut e = merged_engine();
    run(
        &mut e,
        insert_column(WirePath::top(0), 0, InsertSide::After),
    );
    let t = table_at(&e, vec![b(0)]);
    assert_eq!(grid_map(&t), vec!["AAACD", "E_FGH", "I_JK^"]);
    assert_eq!(t.grid.len(), 5);
    assert_eq!(t.rows[0].cells[0].props.grid_span, 3);
}

#[test]
fn insert_column_after_the_last_column_appends_beside_a_vertical_merge() {
    let mut e = merged_engine();
    run(
        &mut e,
        insert_column(WirePath::top(0), 3, InsertSide::After),
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AACD_", "EFGH_", "IJK^_"]
    );
}

#[test]
fn delete_column_inside_a_merged_cell_narrows_it() {
    let mut e = merged_engine();
    run(
        &mut e,
        Command::DeleteColumn {
            table_path: WirePath::top(0),
            col: 1,
        },
    );
    let t = table_at(&e, vec![b(0)]);
    assert_eq!(grid_map(&t), vec!["ACD", "EGH", "IK^"]);
    assert_eq!(t.grid.len(), 3);
}

#[test]
fn delete_column_beside_a_merge_deletes_the_visual_column() {
    let mut e = merged_engine();
    run(
        &mut e,
        Command::DeleteColumn {
            table_path: WirePath::top(0),
            col: 2,
        },
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AAD", "EFH", "IJ^"],
        "C, G and K go; the merged A and the vertical merge stay"
    );
    /* The vertically merged column itself. */
    let mut e = merged_engine();
    run(
        &mut e,
        Command::DeleteColumn {
            table_path: WirePath::top(0),
            col: 3,
        },
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AAC", "EFG", "IJK"]
    );
}

#[test]
fn split_cell_addresses_any_grid_column_of_the_merge() {
    /* Grid column 1 is the SECOND column of the merged A (as a cell
    index, 1 would have been C). */
    let mut e = merged_engine();
    run(
        &mut e,
        Command::SplitCell {
            table_path: WirePath::top(0),
            row: 0,
            col: 1,
        },
    );
    assert_eq!(grid_map(&table_at(&e, vec![b(0)]))[0], "A_CD");
    /* A position inside a vertical merge's continuation splits its owner. */
    let mut e = merged_engine();
    run(
        &mut e,
        Command::SplitCell {
            table_path: WirePath::top(0),
            row: 2,
            col: 3,
        },
    );
    let t = table_at(&e, vec![b(0)]);
    assert_eq!(grid_map(&t), vec!["AACD", "EFGH", "IJK_"]);
    assert_eq!(t.rows[1].cells[3].props.v_merge, VMergeRole::None);
}

#[test]
fn cell_shading_and_borders_reach_the_visually_addressed_cell() {
    let mut e = merged_engine();
    run(&mut e, shade(WirePath::top(0), 0, 2));
    assert_eq!(shaded(&table_at(&e, vec![b(0)])), vec!["C"], "not D");
    /* Either grid column of the merged A shades A. */
    let mut e = merged_engine();
    run(&mut e, shade(WirePath::top(0), 0, 1));
    assert_eq!(shaded(&table_at(&e, vec![b(0)])), vec!["A"]);
    /* A continuation's position shades the merge's owner. */
    let mut e = merged_engine();
    run(&mut e, shade(WirePath::top(0), 2, 3));
    assert_eq!(shaded(&table_at(&e, vec![b(0)])), vec!["H"]);

    let mut e = merged_engine();
    run(
        &mut e,
        Command::SetCellBorders {
            table_path: WirePath::top(0),
            row: 0,
            col: 3,
            borders: thick_borders(),
        },
    );
    let t = table_at(&e, vec![b(0)]);
    let all_four = |c: &engine::TableCell| {
        let lines = c.props.borders.clone().unwrap_or_default();
        [lines.top, lines.left, lines.bottom, lines.right].map(|l| l.is_some())
    };
    let bordered: Vec<[bool; 4]> = t.rows[0].cells.iter().map(all_four).collect();
    let (none, c, d) = ([false; 4], [false, false, false, true], [true; 4]);
    assert_eq!(
        bordered,
        vec![none, c, d],
        "D (cell index 2), not past the row, and the side of C that faces it (issue #954)"
    );
}

/* ------------------------------------------------------------------ */
/* #484 — the TABLE_CELLS rectangle is on the grid, merges whole       */
/* ------------------------------------------------------------------ */

#[test]
fn a_cell_selection_rectangle_is_in_grid_columns_and_merges_what_it_shows() {
    let mut e = merged_engine();
    /* From C (row 0, grid 2) to E (row 1, grid 0): as cell indices the
    rectangle was columns 0-1 — the wrong columns. */
    let evt = select(
        &mut e,
        pos(vec![b(0), c(0, 1), b(0)]),
        pos(vec![b(0), c(1, 0), b(0)]),
    );
    let SelectionKind::TableCells {
        table_path,
        from_row,
        from_col,
        to_row,
        to_col,
    } = kind_of(&evt)
    else {
        panic!("{evt:?}");
    };
    assert_eq!(
        (from_row, from_col, to_row, to_col),
        (0, 0, 1, 2),
        "rows 0-1, grid columns 0-2"
    );
    /* The highlight covers exactly the five cells inside it. */
    let Event::SelectionChanged { rects, .. } = &evt else {
        unreachable!()
    };
    assert_eq!(rects.len(), 5, "A, C, E, F, G: {rects:?}");

    /* Merging the selection merges exactly what is highlighted. */
    run(
        &mut e,
        Command::MergeCells {
            table_path,
            from_row,
            from_col,
            to_row,
            to_col,
        },
    );
    let t = table_at(&e, vec![b(0)]);
    assert_eq!(grid_map(&t), vec!["AAAD", "^^^H", "IJK^"]);
    assert_eq!(e.ragged_table_rows_for_fuzzing(), 0);
}

#[test]
fn a_cell_selection_grows_to_hold_every_merged_region_it_touches() {
    let mut e = merged_engine();
    /* G (row 1, grid 2) to D (row 0, grid 3): the rectangle reaches H,
    whose vertical merge runs down into row 2 — so row 2 joins, and with it
    K. */
    let evt = select(
        &mut e,
        pos(vec![b(0), c(1, 2), b(0)]),
        pos(vec![b(0), c(0, 2), b(0)]),
    );
    let SelectionKind::TableCells {
        table_path,
        from_row,
        from_col,
        to_row,
        to_col,
    } = kind_of(&evt)
    else {
        panic!("{evt:?}");
    };
    assert_eq!((from_row, from_col, to_row, to_col), (0, 2, 2, 3));
    /* So a merge of the selection is never refused as crossing a merge. */
    run(
        &mut e,
        Command::MergeCells {
            table_path,
            from_row,
            from_col,
            to_row,
            to_col,
        },
    );
    assert_eq!(
        grid_map(&table_at(&e, vec![b(0)])),
        vec!["AACC", "EF^^", "IJ^^"]
    );
}

#[test]
fn the_accessibility_mirror_reports_grid_columns_and_vertical_spans() {
    /* A vertical merge right of a horizontal one: by cell index the run
    lives in column 2 of row 1 but column 3 of row 2. */
    let t = table(
        vec![
            vec![
                spanning("A", 2),
                vmerged("B", VMergeRole::Restart),
                cell("C"),
            ],
            vec![
                cell("D"),
                cell("E"),
                vmerged("", VMergeRole::Continue),
                cell("F"),
            ],
        ],
        vec![2000; 4],
    );
    let e = engine_with(doc_of(vec![engine::Block::Table(t), para("tail")]));
    let nodes = e.build_a11y_nodes();
    let A11yNode::Table(mirror) = &nodes[0] else {
        panic!("{nodes:?}");
    };
    let cells: Vec<Vec<(u32, u32, u32)>> = mirror
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| (c.col, c.col_span, c.row_span))
                .collect()
        })
        .collect();
    assert_eq!(
        cells,
        vec![
            vec![(0, 2, 1), (2, 1, 2), (3, 1, 1)],
            vec![(0, 1, 1), (1, 1, 1), (3, 1, 1)],
        ]
    );
}

/* ------------------------------------------------------------------ */
/* #484 / #454 — refusals are typed and change nothing (#341)          */
/* ------------------------------------------------------------------ */

#[test]
fn table_command_refusals_are_typed_and_leave_the_session_untouched() {
    /* A short row: row 1 has no cell at grid column 2. */
    let mut short = merged_table();
    short.rows[1].cells.truncate(2);
    let mut e = engine_with(doc_of(vec![engine::Block::Table(short), para("tail")]));
    let t = WirePath::top(0);
    refused(&mut e, shade(t.clone(), 1, 2), ErrorKind::OutOfRange);
    refused(
        &mut e,
        Command::SplitCell {
            table_path: t.clone(),
            row: 1,
            col: 3,
        },
        ErrorKind::OutOfRange,
    );
    refused(
        &mut e,
        Command::SetCellBorders {
            table_path: t.clone(),
            row: 0,
            col: 4,
            borders: thick_borders(),
        },
        ErrorKind::OutOfRange,
    );
    refused(
        &mut e,
        Command::DeleteColumn {
            table_path: t.clone(),
            col: 4,
        },
        ErrorKind::OutOfRange,
    );
    refused(
        &mut e,
        insert_column(t.clone(), 4, InsertSide::Before),
        ErrorKind::OutOfRange,
    );
    refused(
        &mut e,
        Command::DeleteRow {
            table_path: t.clone(),
            row: 3,
        },
        ErrorKind::OutOfRange,
    );
    /* A merge rectangle that cuts the merged A in half. */
    let mut e = merged_engine();
    refused(
        &mut e,
        Command::MergeCells {
            table_path: t.clone(),
            from_row: 0,
            from_col: 1,
            to_row: 1,
            to_col: 2,
        },
        ErrorKind::UnsupportedHere,
    );
    /* A path that addresses a cell paragraph, or nothing. */
    for path in [
        wire(vec![b(0), c(0, 0), b(0)]),
        WirePath::top(1),
        WirePath::top(7),
    ] {
        refused(
            &mut e,
            Command::SetTableProperties {
                table_path: path.clone(),
                patch: bridge::TablePropertiesPatch {
                    bidi_visual: Some(true),
                    ..Default::default()
                },
            },
            ErrorKind::NoSuchTarget,
        );
        refused(&mut e, shade(path, 0, 0), ErrorKind::NoSuchTarget);
    }
}

#[test]
fn every_column_command_keeps_a_merged_table_square() {
    let commands = || {
        let t = WirePath::top(0);
        let mut out = Vec::new();
        for col in 0..4 {
            for side in [InsertSide::Before, InsertSide::After] {
                out.push(insert_column(t.clone(), col, side));
            }
            out.push(Command::DeleteColumn {
                table_path: t.clone(),
                col,
            });
            for row in 0..3 {
                out.push(Command::SplitCell {
                    table_path: t.clone(),
                    row,
                    col,
                });
                for (columns, rows) in [(2, 1), (1, 2), (3, 2)] {
                    out.push(Command::SplitCells {
                        table_path: t.clone(),
                        from_row: row,
                        from_col: col,
                        to_row: row,
                        to_col: col,
                        columns,
                        rows,
                        merge_first: false,
                    });
                }
                out.push(shade(t.clone(), row, col));
            }
        }
        out
    };
    for cmd in commands() {
        let mut e = merged_engine();
        let label = format!("{cmd:?}");
        run(&mut e, cmd);
        assert_eq!(e.ragged_table_rows_for_fuzzing(), 0, "{label}");
    }
}

/* ------------------------------------------------------------------ */
/* #175 — table commands on a nested table                            */
/* ------------------------------------------------------------------ */

/// `intro`, a 1 x 2 outer table whose cell (0,0) holds `o1`, a nested
/// 2 x 2 table (`i1 i2 / i3 i4`) and an empty paragraph, and whose cell
/// (0,1) holds `o2`; then `outro`.
fn nested_engine() -> Engine {
    let inner = table(
        vec![vec![cell("1"), cell("2")], vec![cell("3"), cell("4")]],
        vec![1200, 1200],
    );
    let outer = table(
        vec![vec![
            engine::TableCell {
                blocks: vec![para("o1"), engine::Block::Table(inner), para("")],
                ..Default::default()
            },
            cell("o2"),
        ]],
        vec![3000, 3000],
    );
    engine_with(doc_of(vec![
        para("intro"),
        engine::Block::Table(outer),
        para("outro"),
    ]))
}

fn inner_steps() -> Vec<BridgePathStep> {
    vec![b(1), c(0, 0), b(1)]
}

fn inner_cell(row: u32, col: u32) -> BridgeLogicalPos {
    let mut steps = inner_steps();
    steps.extend([c(row, col), b(0)]);
    pos(steps)
}

fn outer_shape(e: &Engine) -> (Vec<String>, usize) {
    let t = table_at(e, vec![b(1)]);
    (grid_map(&t), t.rows[0].cells[0].blocks.len())
}

#[test]
fn a_caret_in_a_nested_table_reports_the_nested_table() {
    let mut e = nested_engine();
    let evt = caret_at(&mut e, inner_cell(1, 0));
    assert_eq!(
        address_of(&evt),
        TableCellAddress {
            table_path: wire(inner_steps()),
            row: 1,
            col: 0,
            row_span: 1,
            col_span: 1,
        }
    );
}

#[test]
fn every_table_command_acts_on_the_nested_table_itself() {
    let inner = || wire(inner_steps());
    let cases: Vec<(Command, Vec<&str>)> = vec![
        (
            Command::InsertRow {
                table_path: inner(),
                row: 1,
                side: InsertSide::After,
            },
            vec!["12", "34", "__"],
        ),
        (
            Command::DeleteRow {
                table_path: inner(),
                row: 0,
            },
            vec!["34"],
        ),
        (
            insert_column(inner(), 0, InsertSide::After),
            vec!["1_2", "3_4"],
        ),
        (
            Command::DeleteColumn {
                table_path: inner(),
                col: 1,
            },
            vec!["1", "3"],
        ),
        (
            Command::MergeCells {
                table_path: inner(),
                from_row: 0,
                from_col: 0,
                to_row: 1,
                to_col: 1,
            },
            vec!["11", "^^"],
        ),
        (shade(inner(), 1, 1), vec!["12", "34"]),
        (
            Command::SetCellBorders {
                table_path: inner(),
                row: 0,
                col: 1,
                borders: thick_borders(),
            },
            vec!["12", "34"],
        ),
        (
            Command::SetTableProperties {
                table_path: inner(),
                patch: bridge::TablePropertiesPatch {
                    bidi_visual: Some(true),
                    ..Default::default()
                },
            },
            vec!["12", "34"],
        ),
    ];
    for (cmd, expected) in cases {
        let mut e = nested_engine();
        caret_at(&mut e, inner_cell(0, 0));
        let label = format!("{cmd:?}");
        let outer_before = outer_shape(&e);
        let before = e.state_fingerprint_for_fuzzing()[0];
        run(&mut e, cmd);
        let t = table_at(&e, inner_steps());
        assert_eq!(grid_map(&t), expected, "{label}");
        assert_eq!(
            outer_shape(&e),
            outer_before,
            "{label}: the outer table is untouched"
        );
        assert!(
            table_at(&e, vec![b(1)]).dirty,
            "{label}: the chain regenerates"
        );
        run(&mut e, Command::Undo);
        assert_eq!(
            e.state_fingerprint_for_fuzzing()[0],
            before,
            "{label}: undo"
        );
    }
    /* The property commands landed on the nested table. */
    let mut e = nested_engine();
    run(&mut e, shade(inner(), 1, 1));
    assert_eq!(shaded(&table_at(&e, inner_steps())), vec!["4"]);
    assert!(shaded(&table_at(&e, vec![b(1)])).is_empty());
    let evt = caret_at(&mut e, inner_cell(0, 0));
    let Event::SelectionChanged {
        cell_properties, ..
    } = &evt
    else {
        unreachable!()
    };
    assert_eq!(
        cell_properties.as_ref().map(|p| p.table_bidi_visual),
        Some(false)
    );
    let evt = run(
        &mut e,
        Command::SetTableProperties {
            table_path: inner(),
            patch: bridge::TablePropertiesPatch {
                bidi_visual: Some(true),
                ..Default::default()
            },
        },
    );
    let Event::SelectionChanged {
        cell_properties, ..
    } = &evt
    else {
        panic!("{evt:?}")
    };
    assert_eq!(
        cell_properties.as_ref().map(|p| p.table_bidi_visual),
        Some(true),
        "the caret's (nested) table reads back right-to-left"
    );
    assert!(table_at(&e, inner_steps()).props.bidi_visual);
    assert!(!table_at(&e, vec![b(1)]).props.bidi_visual);
}

#[test]
fn split_and_delete_reach_a_nested_table() {
    let inner = || wire(inner_steps());
    let mut e = nested_engine();
    run(
        &mut e,
        Command::MergeCells {
            table_path: inner(),
            from_row: 0,
            from_col: 0,
            to_row: 0,
            to_col: 1,
        },
    );
    run(
        &mut e,
        Command::SplitCell {
            table_path: inner(),
            row: 0,
            col: 1,
        },
    );
    assert_eq!(grid_map(&table_at(&e, inner_steps())), vec!["1_", "34"]);

    /* DeleteTable with the caret inside the nested table: the cell keeps
    its other blocks, the caret lands back in the document. */
    caret_at(&mut e, inner_cell(1, 1));
    run(&mut e, Command::DeleteTable { path: inner() });
    let outer = table_at(&e, vec![b(1)]);
    let texts: Vec<&str> = outer.rows[0].cells[0]
        .blocks
        .iter()
        .map(|b| b.as_paragraph().map_or("<table>", |p| p.text.as_str()))
        .collect();
    assert_eq!(texts, vec!["o1", ""]);
    assert_eq!(
        e.undo.current().blocks.len(),
        3,
        "the body keeps its blocks"
    );
}

#[test]
fn a_nested_table_command_refusal_is_typed_and_changes_nothing() {
    let mut e = nested_engine();
    caret_at(&mut e, inner_cell(0, 0));
    let inner = wire(inner_steps());
    refused(
        &mut e,
        Command::DeleteRow {
            table_path: inner.clone(),
            row: 2,
        },
        ErrorKind::OutOfRange,
    );
    refused(
        &mut e,
        insert_column(inner.clone(), 2, InsertSide::After),
        ErrorKind::OutOfRange,
    );
    refused(&mut e, shade(inner, 0, 5), ErrorKind::OutOfRange);
    /* The cell paragraph beside the nested table is no table. */
    refused(
        &mut e,
        Command::DeleteTable {
            path: wire(vec![b(1), c(0, 0), b(0)]),
        },
        ErrorKind::NoSuchTarget,
    );
}

#[test]
fn a_nested_table_s_border_and_direction_round_trip_through_docx() {
    let inner = || wire(inner_steps());
    let mut e = nested_engine();
    run(
        &mut e,
        Command::SetTableProperties {
            table_path: inner(),
            patch: bridge::TablePropertiesPatch {
                bidi_visual: Some(true),
                ..Default::default()
            },
        },
    );
    run(
        &mut e,
        Command::SetCellBorders {
            table_path: inner(),
            row: 1,
            col: 0,
            borders: thick_borders(),
        },
    );
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reread").document;
    let t = back
        .table_at_path(&bridge_to_engine_path(wire(inner_steps())))
        .expect("the nested table re-reads in its cell");
    assert!(t.props.bidi_visual, "<w:bidiVisual/> on the nested table");
    let borders = t.rows[1].cells[0]
        .props
        .borders
        .as_ref()
        .expect("the nested cell's borders");
    assert_eq!(borders.top.as_ref().map(|s| s.size_eighth_pt), Some(24));
    let outer = back
        .table_at_path(&bridge_to_engine_path(WirePath::top(1)))
        .expect("the outer table");
    assert!(
        !outer.props.bidi_visual,
        "the outer table stays left-to-right"
    );
}

/// Issue #454 — a table command the open document's enforced protection
/// does not admit is the typed `Protected` refusal (the #345 gate, before
/// the table boundary), on a top-level and on a nested table alike, and
/// changes nothing.
#[test]
fn a_protected_document_refuses_table_commands_on_any_table() {
    let cell = |inner: &str| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{inner}</w:tc>")
    };
    let p = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let nested = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"1400\"/></w:tblGrid><w:tr>{}</w:tr></w:tbl>",
        cell(&p("n"))
    );
    let body = format!(
        "{}<w:tbl><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>\
         <w:tr>{}{}</w:tr></w:tbl>{}",
        p("intro"),
        cell(&format!("{}{nested}<w:p/>", p("o1"))),
        cell(&p("o2")),
        p("outro"),
    );
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let evt = e.apply_sync(Command::OpenDocument {
        bytes: format_docx::test_fixtures::protected_docx(
            &body,
            "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>",
        ),
        format: DocFormat::Docx,
        name: Some("locked.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    let inner = wire(vec![b(1), c(0, 0), b(1)]);
    assert!(
        e.undo
            .current()
            .table_at_path(&bridge_to_engine_path(inner.clone()))
            .is_some(),
        "the fixture nests a table in cell (0,0)"
    );
    for path in [WirePath::top(1), inner] {
        refused(
            &mut e,
            insert_column(path.clone(), 0, InsertSide::After),
            ErrorKind::Protected,
        );
        refused(&mut e, shade(path.clone(), 0, 0), ErrorKind::Protected);
        refused(
            &mut e,
            Command::SetTableProperties {
                table_path: path,
                patch: bridge::TablePropertiesPatch {
                    bidi_visual: Some(true),
                    ..Default::default()
                },
            },
            ErrorKind::Protected,
        );
    }
}
