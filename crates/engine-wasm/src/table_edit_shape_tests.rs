//! Issues #641, #642, #634 and #635 — what the structural table commands
//! do to a table's SHAPE, driven through the real dispatcher
//! (`Engine::apply_sync`).
//!
//! - #641: `InsertColumn` keeps every column's width; the new column takes
//!   half of the column it was inserted beside, so the table keeps its
//!   total width (it used to re-divide the A4 body width over every
//!   column).
//! - #642: a table command that changes nothing (`SplitCell` of an
//!   unmerged cell, the shading / borders / direction already there, a
//!   merge of one whole cell) answers the unchanged selection: no undo
//!   step, no dirtied table, no announcement.
//! - #634: `InsertRow` inside a vertical merge extends it; `DeleteRow` of
//!   a merge's first row hands the merged cell (and its content) down to
//!   the next row.
//! - #635: deleting a table's only row or only column deletes the table.
//!
//! Every command keeps `DocumentTree::table_shape_defects` (ragged rows,
//! orphan continuations, cell-less rows, row-less tables) at 0. Gated on
//! `fuzz-native` (`apply_sync`, the fuzz invariants).

use super::*;
use bridge::{BlockPath as WirePath, InsertSide};
use engine::{CellWidth, VMergeRole};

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

fn vmerged(text: &str, role: VMergeRole) -> engine::TableCell {
    let mut c = cell(text);
    c.props.v_merge = role;
    c
}

/// A table as a `.docx` would give it: clean, with its source bytes.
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
        dirty: false,
        source_xml: Some(b"<w:tbl/>".to_vec()),
        ..Default::default()
    }
}

fn engine_with(blocks: Vec<engine::Block>) -> Engine {
    let mut doc = DocumentTree::new();
    doc.blocks.clear();
    for b in blocks {
        doc.blocks.push_back(b);
    }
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

/// `[table, "tail"]`, caret in `tail`.
fn engine_of(t: engine::Table) -> Engine {
    engine_with(vec![engine::Block::Table(t), para("tail")])
}

/// A 4 x 4 table whose column 3 is ONE cell merged down rows 1-3:
///
/// ```text
/// row 0: | A | B | C | D |
/// row 1: | E | F | G | H (vMerge restart)
/// row 2: | I | J | K | ^
/// row 3: | L | M | N | ^
/// ```
fn run_table() -> engine::Table {
    table(
        vec![
            vec![cell("A"), cell("B"), cell("C"), cell("D")],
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
            vec![
                cell("L"),
                cell("M"),
                cell("N"),
                vmerged("", VMergeRole::Continue),
            ],
        ],
        vec![2000; 4],
    )
}

fn top() -> WirePath {
    WirePath::top(0)
}

/// Apply `cmd`, which must succeed; the fuzz invariants hold afterwards
/// and no table is left in a shape Word never writes.
fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    e.check_invariants_for_fuzzing()
        .unwrap_or_else(|err| panic!("{name}: invariants: {err}"));
    assert_eq!(
        e.table_shape_defects_for_fuzzing(),
        0,
        "{name}: table shape"
    );
    evt
}

fn the_table(e: &Engine) -> engine::Table {
    e.undo
        .current()
        .blocks
        .get(0)
        .and_then(engine::Block::as_table)
        .expect("a table at block 0")
        .clone()
}

/// Each row as the label of the cell covering every grid column: `^`
/// under a `vMerge` continuation, `_` for an empty cell.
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

fn texts(c: &engine::TableCell) -> Vec<String> {
    c.blocks
        .iter()
        .map(|b| {
            b.as_paragraph()
                .map_or("<table>".into(), |p| p.text.clone())
        })
        .collect()
}

fn insert_column(path: WirePath, col: u32, side: InsertSide) -> Command {
    Command::InsertColumn {
        table_path: path,
        col,
        side,
    }
}

fn insert_row(path: WirePath, row: u32, side: InsertSide) -> Command {
    Command::InsertRow {
        table_path: path,
        row,
        side,
    }
}

fn red() -> Option<bridge::Color> {
    Some(bridge::Color {
        r: 0xff,
        g: 0,
        b: 0,
        a: 0xff,
    })
}

fn thick_borders() -> bridge::BridgeCellBorders {
    let stroke = || {
        Some(bridge::BridgeBorderStroke {
            style: bridge::BridgeBorderStyle::Single,
            size_eighth_pt: 24,
            color: None,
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

/* ------------------------------------------------------------------ */
/* #641 — InsertColumn keeps the widths the document gave its columns  */
/* ------------------------------------------------------------------ */

#[test]
fn insert_column_keeps_every_other_width_and_splits_its_donor() {
    /* 1 in / 4 in / 1.5 in. */
    let mut e = engine_of(table(
        vec![
            vec![cell("a"), cell("b"), cell("c")],
            vec![cell("d"), cell("e"), cell("f")],
        ],
        vec![1440, 5760, 2160],
    ));
    run(&mut e, insert_column(top(), 1, InsertSide::After));
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["ab_c", "de_f"]);
    assert_eq!(
        t.grid,
        vec![1440, 2880, 2880, 2160],
        "the 4 in column gives the new column half its width; the others keep theirs"
    );
    run(&mut e, insert_column(top(), 0, InsertSide::Before));
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["_ab_c", "_de_f"]);
    assert_eq!(t.grid, vec![720, 720, 2880, 2880, 2160]);
    assert_eq!(t.grid.iter().sum::<i32>(), 1440 + 5760 + 2160, "same total");
    /* An odd width: the donor keeps the larger half. */
    let mut e = engine_of(table(vec![vec![cell("a"), cell("b")]], vec![1001, 500]));
    run(&mut e, insert_column(top(), 0, InsertSide::After));
    assert_eq!(the_table(&e).grid, vec![501, 500, 500]);
}

#[test]
fn repeated_column_inserts_never_widen_the_table() {
    let mut e = engine_of(table(
        vec![vec![cell("a"), cell("b")], vec![cell("c"), cell("d")]],
        vec![3000, 3765],
    ));
    for _ in 0..12 {
        run(&mut e, insert_column(top(), 0, InsertSide::After));
    }
    let t = the_table(&e);
    assert_eq!(t.grid.len(), 14);
    assert_eq!(t.grid.iter().sum::<i32>(), 6765);
    assert_eq!(t.grid[13], 3765, "the column nobody inserted beside");
}

#[test]
fn insert_column_moves_the_donor_cells_preferred_width_with_it() {
    let sized = |text: &str, twips: i32| {
        let mut c = cell(text);
        c.props.width = Some(CellWidth::Dxa(twips));
        c
    };
    let mut e = engine_of(table(
        vec![vec![sized("a", 2000), sized("b", 4000)]],
        vec![2000, 4000],
    ));
    run(&mut e, insert_column(top(), 1, InsertSide::Before));
    let t = the_table(&e);
    assert_eq!(t.grid, vec![2000, 2000, 2000]);
    let widths: Vec<Option<CellWidth>> = t.rows[0].cells.iter().map(|c| c.props.width).collect();
    assert_eq!(
        widths,
        vec![
            Some(CellWidth::Dxa(2000)),
            Some(CellWidth::Dxa(2000)),
            Some(CellWidth::Dxa(2000))
        ],
        "every <w:tcW> agrees with the grid it is read against"
    );
}

#[test]
fn insert_column_in_a_nested_table_stays_inside_its_cell() {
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
    let mut e = engine_with(vec![para("intro"), engine::Block::Table(outer), para("")]);
    let inner_path = WirePath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 1 },
        ],
    };
    for _ in 0..3 {
        run(
            &mut e,
            insert_column(inner_path.clone(), 1, InsertSide::After),
        );
    }
    let t = e
        .undo
        .current()
        .table_at_path(&bridge_to_engine_path(inner_path))
        .unwrap()
        .clone();
    assert_eq!(t.grid.len(), 5);
    assert_eq!(
        t.grid.iter().sum::<i32>(),
        2400,
        "the nested table is as wide as before (it used to become A4-wide)"
    );
    let outer = e.undo.current().blocks[1].as_table().unwrap().clone();
    assert_eq!(outer.grid, vec![3000, 3000], "the host table is untouched");
}

#[test]
fn a_grid_less_table_gets_a_grid_as_wide_as_the_body() {
    let mut e = engine_of(table(
        vec![vec![cell("a"), cell("b"), cell("c")]],
        Vec::new(),
    ));
    run(&mut e, insert_column(top(), 2, InsertSide::After));
    let t = the_table(&e);
    assert_eq!(t.grid.len(), 4);
    /* Issue #754 — the body's real text column: A4 less 1 in margins is
    9 026 twips, a third of it per column (it used to be the stale 6 765). */
    assert_eq!(t.grid[..2], [3008, 3008]);
    assert_eq!(t.grid[2] + t.grid[3], 3008);
}

/* ------------------------------------------------------------------ */
/* #642 — a table command that changes nothing is no undo step         */
/* ------------------------------------------------------------------ */

/// `cmd` changes nothing: the reply is the selection, no undo step is
/// pushed (the redo branch survives), the document revision stays, the
/// table keeps its source bytes and nothing is announced.
fn assert_no_op(e: &mut Engine, cmd: Command) {
    let name = format!("{cmd:?}");
    let depth = e.undo_depth();
    let can_redo = e.undo.can_redo();
    let revision = e.document_mutation_seq();
    let fingerprint = e.state_fingerprint_for_fuzzing()[0];
    e.pending_announcements.clear();
    let evt = run(e, cmd);
    assert!(
        matches!(evt, Event::SelectionChanged { .. }),
        "{name}: {evt:?}"
    );
    assert_eq!(e.undo_depth(), depth, "{name}: no undo step");
    assert_eq!(
        e.undo.can_redo(),
        can_redo,
        "{name}: the redo branch survives"
    );
    assert_eq!(e.document_mutation_seq(), revision, "{name}: no revision");
    assert_eq!(
        e.state_fingerprint_for_fuzzing()[0],
        fingerprint,
        "{name}: the document is unchanged"
    );
    let t = the_table(e);
    assert!(!t.dirty, "{name}: the table stays clean");
    assert!(t.source_xml.is_some(), "{name}: its source bytes stay");
    assert!(
        e.pending_announcements.is_empty(),
        "{name}: nothing to announce: {:?}",
        e.pending_announcements
    );
}

#[test]
fn table_commands_that_change_nothing_push_no_undo_step() {
    let mut e = engine_of(run_table());
    /* A redo branch to protect: shade a cell, then undo it. */
    run(
        &mut e,
        Command::SetCellShading {
            table_path: top(),
            row: 0,
            col: 0,
            color: red(),
        },
    );
    run(&mut e, Command::Undo);
    assert!(e.undo.can_redo());
    assert!(!the_table(&e).dirty);

    /* Split an unmerged cell. */
    assert_no_op(
        &mut e,
        Command::SplitCell {
            table_path: top(),
            row: 0,
            col: 1,
        },
    );
    /* A merge of one unmerged cell. */
    assert_no_op(
        &mut e,
        Command::MergeCells {
            table_path: top(),
            from_row: 0,
            from_col: 2,
            to_row: 0,
            to_col: 2,
        },
    );
    /* The shading, borders and direction the table already has. */
    assert_no_op(
        &mut e,
        Command::SetCellShading {
            table_path: top(),
            row: 0,
            col: 0,
            color: None,
        },
    );
    assert_no_op(
        &mut e,
        Command::SetTableProperties {
            table_path: top(),
            patch: bridge::TablePropertiesPatch {
                bidi_visual: Some(false),
                ..Default::default()
            },
        },
    );

    /* Real edits still are steps — and the same value again is not. */
    let mut e = engine_of(run_table());
    let shade = || Command::SetCellShading {
        table_path: top(),
        row: 2,
        col: 0,
        color: red(),
    };
    let depth = e.undo_depth();
    run(&mut e, shade());
    assert_eq!(e.undo_depth(), depth + 1);
    assert!(the_table(&e).dirty);
    let fingerprint = e.state_fingerprint_for_fuzzing()[0];
    run(&mut e, shade());
    assert_eq!(e.undo_depth(), depth + 1, "the same shading again");
    assert_eq!(e.state_fingerprint_for_fuzzing()[0], fingerprint);
    let borders = || Command::SetCellBorders {
        table_path: top(),
        row: 2,
        col: 0,
        borders: thick_borders(),
    };
    run(&mut e, borders());
    assert_eq!(e.undo_depth(), depth + 2);
    run(&mut e, borders());
    assert_eq!(e.undo_depth(), depth + 2, "the same borders again");
    /* A merged cell's every grid position addresses the same owner: the
    dialog's per-position loop is ONE step. */
    for row in 1..4 {
        run(
            &mut e,
            Command::SetCellShading {
                table_path: top(),
                row,
                col: 3,
                color: red(),
            },
        );
    }
    assert_eq!(e.undo_depth(), depth + 3);
}

#[test]
fn split_cell_still_splits_a_merged_cell_from_any_of_its_positions() {
    /* A continuation's position splits the whole vertical merge (#484);
    a no-op split never cuts a merge in two. */
    let mut e = engine_of(run_table());
    let depth = e.undo_depth();
    run(
        &mut e,
        Command::SplitCell {
            table_path: top(),
            row: 3,
            col: 3,
        },
    );
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(
        grid_map(&the_table(&e)),
        vec!["ABCD", "EFGH", "IJK_", "LMN_"]
    );
}

#[test]
fn a_no_op_on_a_nested_table_leaves_the_host_table_clean() {
    let inner = table(vec![vec![cell("1"), cell("2")]], vec![1200, 1200]);
    let outer = table(
        vec![vec![
            engine::TableCell {
                blocks: vec![engine::Block::Table(inner), para("")],
                ..Default::default()
            },
            cell("o2"),
        ]],
        vec![3000, 3000],
    );
    let mut e = engine_with(vec![engine::Block::Table(outer), para("")]);
    let depth = e.undo_depth();
    run(
        &mut e,
        Command::SplitCell {
            table_path: WirePath {
                steps: vec![
                    BridgePathStep::Block { idx: 0 },
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 0 },
                ],
            },
            row: 0,
            col: 1,
        },
    );
    assert_eq!(e.undo_depth(), depth);
    let host = the_table(&e);
    assert!(!host.dirty && host.source_xml.is_some());
}

/* ------------------------------------------------------------------ */
/* #634 — row commands keep vertical merges whole                      */
/* ------------------------------------------------------------------ */

#[test]
fn a_row_inserted_inside_a_vertical_merge_extends_it() {
    /* "Insert row below" on G (row 1): the new row lands inside H's run. */
    let mut e = engine_of(run_table());
    run(&mut e, insert_row(top(), 1, InsertSide::After));
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["ABCD", "EFGH", "___^", "IJK^", "LMN^"]);
    let continued = &t.rows[2].cells[3];
    assert_eq!(continued.props.v_merge, VMergeRole::Continue);
    assert_eq!(texts(continued), vec![""], "a content-free placeholder");
    /* "Insert row above" on L (row 3): inside the run too. */
    run(&mut e, insert_row(top(), 4, InsertSide::Before));
    assert_eq!(
        grid_map(&the_table(&e)),
        vec!["ABCD", "EFGH", "___^", "IJK^", "___^", "LMN^"]
    );
    /* At the run's edges the new row is a plain row. */
    let mut e = engine_of(run_table());
    run(&mut e, insert_row(top(), 1, InsertSide::Before));
    run(&mut e, insert_row(top(), 4, InsertSide::After));
    assert_eq!(
        grid_map(&the_table(&e)),
        vec!["ABCD", "____", "EFGH", "IJK^", "LMN^", "____"]
    );
}

#[test]
fn a_row_inserted_through_a_wide_vertical_merge_continues_its_span() {
    /* Columns 1-2 merged down rows 0-1 (one cell, gridSpan 2). */
    let mut wide = vmerged("W", VMergeRole::Restart);
    wide.props.grid_span = 2;
    let mut below = vmerged("", VMergeRole::Continue);
    below.props.grid_span = 2;
    let mut e = engine_of(table(
        vec![
            vec![cell("a"), wide, cell("d")],
            vec![cell("e"), below, cell("h")],
        ],
        vec![1000; 4],
    ));
    run(&mut e, insert_row(top(), 0, InsertSide::After));
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["aWWd", "_^^_", "e^^h"]);
    assert_eq!(t.rows[1].cells.len(), 3);
    assert_eq!(t.rows[1].cells[1].props.grid_span, 2);
}

#[test]
fn deleting_a_merges_first_row_hands_the_merged_cell_down() {
    let mut e = engine_of(run_table());
    run(
        &mut e,
        Command::DeleteRow {
            table_path: top(),
            row: 1,
        },
    );
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["ABCD", "IJKH", "LMN^"]);
    let owner = &t.rows[1].cells[3];
    assert_eq!(owner.props.v_merge, VMergeRole::Restart);
    assert_eq!(texts(owner), vec!["H"], "the merged content stays");
    /* Down to one row: a plain cell. */
    run(
        &mut e,
        Command::DeleteRow {
            table_path: top(),
            row: 1,
        },
    );
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["ABCD", "LMNH"]);
    assert_eq!(t.rows[1].cells[3].props.v_merge, VMergeRole::None);
    /* One step each. */
    run(&mut e, Command::Undo);
    run(&mut e, Command::Undo);
    assert_eq!(grid_map(&the_table(&e)), grid_map(&run_table()));
}

#[test]
fn a_continuation_with_content_of_its_own_keeps_it_after_the_merged_content() {
    let mut t = run_table();
    t.rows[2].cells[3].blocks = vec![para("own")];
    t.rows[1].cells[3].props.shading = Some([1, 2, 3, 255]);
    let mut e = engine_of(t);
    run(
        &mut e,
        Command::DeleteRow {
            table_path: top(),
            row: 1,
        },
    );
    let owner = the_table(&e).rows[1].cells[3].clone();
    assert_eq!(texts(&owner), vec!["H", "own"]);
    assert_eq!(
        owner.props.shading,
        Some([1, 2, 3, 255]),
        "the merged cell's properties travel with it"
    );
}

#[test]
fn deleting_a_row_inside_or_below_a_merge_keeps_it() {
    for (row, expected) in [
        (2, vec!["ABCD", "EFGH", "LMN^"]),
        (3, vec!["ABCD", "EFGH", "IJK^"]),
        (0, vec!["EFGH", "IJK^", "LMN^"]),
    ] {
        let mut e = engine_of(run_table());
        run(
            &mut e,
            Command::DeleteRow {
                table_path: top(),
                row,
            },
        );
        assert_eq!(grid_map(&the_table(&e)), expected, "row {row}");
    }
}

#[test]
fn every_row_command_keeps_a_merged_table_free_of_orphans() {
    for row in 0..4 {
        for cmd in [
            insert_row(top(), row, InsertSide::Before),
            insert_row(top(), row, InsertSide::After),
            Command::DeleteRow {
                table_path: top(),
                row,
            },
        ] {
            let mut e = engine_of(run_table());
            /* `run` asserts `table_shape_defects` stays 0. */
            run(&mut e, cmd);
        }
    }
}

#[test]
fn accepting_a_tracked_deletion_of_a_merges_first_row_restarts_the_merge() {
    let mut e = engine_of(run_table());
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    run(
        &mut e,
        Command::DeleteRow {
            table_path: top(),
            row: 1,
        },
    );
    assert_eq!(the_table(&e).rows.len(), 4, "tracked: only marked");
    run(&mut e, Command::AcceptAllRevisions);
    let t = the_table(&e);
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.rows[1].cells[3].props.v_merge, VMergeRole::Restart);
}

/* ------------------------------------------------------------------ */
/* #635 — the last row / column takes the table with it                */
/* ------------------------------------------------------------------ */

#[test]
fn deleting_the_only_row_or_column_deletes_the_table() {
    let one_row = || table(vec![vec![cell("a"), cell("b"), cell("c")]], vec![2000; 3]);
    let one_col = || table(vec![vec![cell("a")], vec![cell("b")]], vec![6000]);
    for (t, cmd) in [
        (
            one_row(),
            Command::DeleteRow {
                table_path: top(),
                row: 0,
            },
        ),
        (
            one_col(),
            Command::DeleteColumn {
                table_path: top(),
                col: 0,
            },
        ),
    ] {
        let mut e = engine_of(t);
        /* The caret in the table, like the context menu's click. */
        let in_cell = BridgeLogicalPos {
            path: WirePath {
                steps: vec![
                    BridgePathStep::Block { idx: 0 },
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 0 },
                ],
            },
            offset: 1,
        };
        run(
            &mut e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: in_cell.clone(),
                    end: in_cell.clone(),
                },
                caret: in_cell,
            },
        );
        let name = format!("{cmd:?}");
        let depth = e.undo_depth();
        e.pending_announcements.clear();
        run(&mut e, cmd);
        let doc = e.undo.current();
        assert_eq!(doc.blocks.len(), 1, "{name}: the table went");
        assert_eq!(
            doc.blocks[0].as_paragraph().map(|p| p.text.as_str()),
            Some("tail")
        );
        assert_eq!(e.undo_depth(), depth + 1, "{name}: one step");
        assert!(
            e.pending_announcements
                .iter()
                .any(|(_, m)| m == "Table deleted"),
            "{name}: {:?}",
            e.pending_announcements
        );
        run(&mut e, Command::Undo);
        assert!(e.undo.current().blocks[0].as_table().is_some(), "{name}");
    }
}

#[test]
fn deleting_a_nested_tables_only_row_deletes_the_nested_table() {
    let inner = table(vec![vec![cell("1"), cell("2")]], vec![1200, 1200]);
    let outer = table(
        vec![vec![
            engine::TableCell {
                blocks: vec![engine::Block::Table(inner)],
                ..Default::default()
            },
            cell("o2"),
        ]],
        vec![3000, 3000],
    );
    let mut e = engine_with(vec![engine::Block::Table(outer), para("")]);
    run(
        &mut e,
        Command::DeleteRow {
            table_path: WirePath {
                steps: vec![
                    BridgePathStep::Block { idx: 0 },
                    BridgePathStep::Cell { row: 0, col: 0 },
                    BridgePathStep::Block { idx: 0 },
                ],
            },
            row: 0,
        },
    );
    let host = the_table(&e);
    assert_eq!(
        texts(&host.rows[0].cells[0]),
        vec![""],
        "the emptied cell gets its paragraph back"
    );
    assert_eq!(host.rows.len(), 1, "the host table stays");
}

#[test]
fn a_column_delete_drops_a_short_row_it_empties() {
    /* Row 1 is short (one cell, a `.docx` may hold that). */
    let mut e = engine_of(table(
        vec![vec![cell("a"), cell("b")], vec![cell("c")]],
        vec![3000, 3000],
    ));
    let defects = e.table_shape_defects_for_fuzzing();
    assert_eq!(defects, 1, "the ragged row");
    let evt = e.apply_sync(Command::DeleteColumn {
        table_path: top(),
        col: 0,
    });
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let t = the_table(&e);
    assert_eq!(grid_map(&t), vec!["b"]);
    assert_eq!(e.table_shape_defects_for_fuzzing(), 0);
}
