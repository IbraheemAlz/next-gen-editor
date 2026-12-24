//! Issue #1249 — a letter typed after a command that moved, joined or took
//! away cells of a table replaces nothing that was not selected before the
//! command: in the page, in a header and in a note, with Undo and Redo of it.

use super::nav_cursor_tests::{apply, engine_with};
use super::varied_documents::Rng;
use super::*;
use bridge::{HeaderFooterArea, InsertSide, TableAxis, TableSortKey, TableSortKind};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Home {
    Page,
    Header,
    Note,
}

const HOMES: [Home; 3] = [Home::Page, Home::Header, Home::Note];

fn block(steps: &[BridgePathStep], idx: u32) -> BridgeBlockPath {
    let mut steps = steps.to_vec();
    steps.push(BridgePathStep::Block { idx });
    BridgeBlockPath { steps }
}

fn in_cell(table: &BridgeBlockPath, row: u32, col: u32, offset: u32) -> BridgeLogicalPos {
    let mut steps = table.steps.clone();
    steps.push(BridgePathStep::Cell { row, col });
    BridgeLogicalPos {
        path: block(&steps, 0),
        offset,
    }
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) {
    let (start, end) = ordered(anchor, caret.clone());
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret });
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.to_string();
    apply(e, Command::InsertText { at: None, text });
}

/// A table whose cells say where they were, `r0c0`, `r0c1` and so on, made in
/// `home` with a line in front of it.
fn table_in(home: Home, rows: u32, cols: u32) -> (Engine, BridgeBlockPath) {
    let mut e = engine_with(DocumentTree::from_text("page"));
    match home {
        Home::Page => {}
        Home::Header => {
            let area = HeaderFooterArea::Header;
            apply(
                &mut e,
                Command::EnterHeaderFooter {
                    page: 0,
                    area,
                    slot: None,
                },
            );
        }
        Home::Note => {
            apply(
                &mut e,
                Command::InsertFootnote {
                    at: Some(bpos_top(0, 4)),
                },
            );
        }
    }
    let table = block(&[], 1);
    apply(
        &mut e,
        Command::InsertTable {
            at: table.clone(),
            rows,
            cols,
        },
    );
    assert_eq!(e.story_active(), home != Home::Page);
    for row in 0..rows {
        for col in 0..cols {
            let at = in_cell(&table, row, col, 0);
            select(&mut e, at.clone(), at);
            typed(&mut e, &format!("r{row}c{col}"));
        }
    }
    (e, table)
}

/// The text of every stretch that is selected.
fn selected(e: &Engine) -> Vec<String> {
    let sel = e.selection.as_ref().expect("a selection");
    if sel.anchor == sel.caret {
        return Vec::new();
    }
    let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
    e.with_selection_doc(|d| {
        let text = |t: engine::RangeTarget| {
            let p = d.paragraph_at_path(&t.path)?;
            p.text.get(t.lo as usize..t.hi as usize).map(str::to_owned)
        };
        let targets = e.format_targets_in(d, &start, &end).into_iter();
        targets.filter_map(text).filter(|s| !s.is_empty()).collect()
    })
}

/// Every word of the tree the selection is in, sorted.
fn words(e: &Engine) -> Vec<String> {
    let text = e.with_selection_doc(DocumentTree::to_plain_text);
    let mut words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    engine::sort::natural(&mut words);
    words
}

fn cells(e: &Engine, table: &BridgeBlockPath, row: usize) -> Vec<String> {
    let text = |b: &engine::Block| b.as_paragraph().map(|p| p.text.to_string());
    e.with_selection_doc(|d| {
        let t = d
            .table_at_path(&bridge_to_engine_path(table.clone()))
            .expect("the table");
        let cell = |c: &engine::TableCell| {
            c.blocks
                .iter()
                .filter_map(text)
                .collect::<Vec<_>>()
                .join("|")
        };
        t.rows[row].cells.iter().map(cell).collect()
    })
}

fn merge(table: &BridgeBlockPath, (r0, c0): (u32, u32), (r1, c1): (u32, u32)) -> Command {
    Command::MergeCells {
        table_path: table.clone(),
        from_row: r0,
        from_col: c0,
        to_row: r1,
        to_col: c1,
    }
}

#[test]
fn a_letter_after_merge_cells_leaves_the_neighbours_alone() {
    for home in HOMES {
        /* Cells of a row, of a column, a block; dragged either way. */
        for (from, to, first_row) in [
            ((0, 0), (0, 1), vec!["z", "r0c2"]),
            ((0, 1), (0, 0), vec!["z", "r0c2"]),
            ((0, 0), (1, 0), vec!["z", "r0c1", "r0c2"]),
            ((1, 1), (0, 0), vec!["z", "r0c2"]),
            ((0, 2), (2, 2), vec!["r0c0", "r0c1", "z"]),
        ] {
            let (mut e, table) = table_in(home, 3, 3);
            select(
                &mut e,
                in_cell(&table, from.0, from.1, 2),
                in_cell(&table, to.0, to.1, 2),
            );
            let before = (selected(&e), e.selection.clone());
            apply(&mut e, merge(&table, from, to));
            let what = format!("{home:?} {from:?} {to:?}");
            assert_eq!(selected(&e), before.0, "{what}: the merged cell, no other");
            let merged = e.selection.clone();
            apply(&mut e, Command::Undo);
            assert_eq!(e.selection, before.1, "{what}: undone");
            apply(&mut e, Command::Redo);
            assert_eq!(e.selection, merged, "{what}: done again");
            typed(&mut e, "z");
            assert_eq!(cells(&e, &table, 0), first_row, "{what}");
            for word in ["r1c2", "r2c1"]
                .iter()
                .filter(|w| !before.0.contains(&w.to_string()))
            {
                assert!(
                    words(&e).contains(&word.to_string()),
                    "{what}: {word} is lost"
                );
            }
        }
    }
}

#[test]
fn a_caret_stays_at_its_letter() {
    let (mut e, table) = table_in(Home::Page, 3, 3);
    let caret = |e: &mut Engine, cmd: Command, at: BridgeLogicalPos| {
        apply(e, cmd);
        let sel = e.selection.clone().expect("a caret");
        assert_eq!((sel.anchor, sel.caret), (at.clone(), at));
    };
    let here = in_cell(&table, 1, 1, 2);
    select(&mut e, here.clone(), here);
    let row = |row, side| Command::InsertRow {
        table_path: block(&[], 1),
        row,
        side,
    };
    let column = |col, side| Command::InsertColumn {
        table_path: block(&[], 1),
        col,
        side,
    };
    caret(&mut e, row(1, InsertSide::Before), in_cell(&table, 2, 1, 2));
    caret(&mut e, row(2, InsertSide::After), in_cell(&table, 2, 1, 2));
    caret(
        &mut e,
        column(1, InsertSide::Before),
        in_cell(&table, 2, 2, 2),
    );
    caret(
        &mut e,
        merge(&table, (2, 0), (2, 1)),
        in_cell(&table, 2, 1, 2),
    );
    /* Its own cell joins the one in front of it. */
    apply(&mut e, merge(&table, (2, 0), (2, 2)));
    let caret = e.selection.clone().unwrap().caret;
    let at = bridge_to_engine_path(caret.path);
    let text = e.with_selection_doc(|d| d.paragraph_at_path(&at).unwrap().text.to_string());
    assert_eq!((text.as_str(), caret.offset), ("r1c1", 2));
}

#[test]
fn a_cell_that_goes_leaves_a_caret_beside_it() {
    for home in HOMES {
        let (mut e, table) = table_in(home, 3, 3);
        select(&mut e, in_cell(&table, 1, 0, 0), in_cell(&table, 1, 2, 4));
        apply(
            &mut e,
            Command::DeleteRow {
                table_path: table.clone(),
                row: 1,
            },
        );
        assert_eq!(selected(&e), Vec::<String>::new(), "{home:?}");
        assert_eq!(e.selection.clone().unwrap().caret, in_cell(&table, 1, 0, 0));
        /* The last cell of the page is nobody's place to go on. */
        apply(
            &mut e,
            Command::DeleteTable {
                path: table.clone(),
            },
        );
        let caret = e.selection.clone().unwrap().caret;
        assert_eq!(caret, bpos_top(1, 0), "{home:?}: where the table was");
    }
}

fn sorted_by(column: u32, table: &BridgeBlockPath, from: u32, to: u32) -> Command {
    Command::SortTable {
        table_path: table.clone(),
        from,
        to,
        keys: vec![TableSortKey {
            column,
            kind: TableSortKind::Text,
            descending: true,
        }],
        header: false,
    }
}

#[test]
fn the_sorted_rows_stay_selected_and_no_other_is() {
    let (mut e, table) = table_in(Home::Page, 4, 2);
    select(&mut e, in_cell(&table, 1, 0, 1), in_cell(&table, 3, 1, 1));
    apply(&mut e, sorted_by(0, &table, 1, 3));
    assert_eq!(cells(&e, &table, 1), ["r3c0", "r3c1"]);
    let mut all = selected(&e);
    engine::sort::natural(&mut all);
    assert_eq!(all, ["r1c0", "r1c1", "r2c0", "r2c1", "r3c0", "r3c1"]);
    /* Only one column of them. */
    apply(&mut e, Command::Undo);
    select(&mut e, in_cell(&table, 1, 1, 0), in_cell(&table, 3, 1, 4));
    apply(&mut e, sorted_by(0, &table, 1, 3));
    assert_eq!(selected(&e), ["r3c1", "r2c1", "r1c1"]);
    /* Rows that part company. */
    apply(&mut e, Command::Undo);
    select(&mut e, in_cell(&table, 0, 0, 0), in_cell(&table, 1, 1, 0));
    apply(&mut e, sorted_by(0, &table, 0, 3));
    assert_eq!(selected(&e), Vec::<String>::new());
}

/// Any command that changes the shape of the table, over any of its cells.
fn some_command(r: &mut Rng, e: &Engine, table: &BridgeBlockPath) -> Option<Command> {
    let (rows, cols, rect) = {
        let (rows, cols) = e.with_selection_doc(|d| {
            let t = d.table_at_path(&bridge_to_engine_path(table.clone()))?;
            Some((t.rows.len() as u32, t.grid_width() as u32))
        })?;
        (rows, cols, e.selected_in(table))
    };
    let table_path = table.clone();
    let (row, col) = (r.below(rows as usize) as u32, r.below(cols as usize) as u32);
    let side = [InsertSide::Before, InsertSide::After][r.below(2)];
    Some(match r.below(12) {
        0 if rows < 7 => Command::InsertRow {
            table_path,
            row,
            side,
        },
        1 if cols < 7 => Command::InsertColumn {
            table_path,
            col,
            side,
        },
        2 => Command::DeleteRow { table_path, row },
        3 => Command::DeleteColumn { table_path, col },
        4 => Command::SplitCell {
            table_path,
            row,
            col,
        },
        5 | 6 => {
            let to = (r.below(rows as usize) as u32, r.below(cols as usize) as u32);
            merge(table, (row, col), to)
        }
        7 => {
            let to = r.below(rows as usize) as u32;
            sorted_by(col, table, row.min(to), row.max(to))
        }
        8 if r.chance(30) => Command::DeleteTable { path: table_path },
        9 => Command::DeleteTableSelection {
            axis: [TableAxis::Rows, TableAxis::Columns][r.below(2)],
        },
        _ => match rect {
            Some(s) => merge(table, (s.top, s.left), (s.bottom, s.right)),
            None => Command::SplitCell {
                table_path,
                row,
                col,
            },
        },
    })
}

/// A caret, a stretch of one cell, a block of cells, or from the line in front.
fn some_selection(r: &mut Rng, e: &mut Engine) {
    let places: Vec<EngineBlockPath> = e.with_selection_doc(|d| {
        d.range_targets(
            &to_engine_pos(story_edge_pos(d, false)),
            &to_engine_pos(story_edge_pos(d, true)),
        )
        .into_iter()
        .map(|t| t.path)
        .collect()
    });
    let place = |r: &mut Rng, e: &Engine| {
        let path = engine_to_bridge_path(places[r.below(places.len())].clone());
        let len = e.with_selection_doc(|d| {
            d.paragraph_at_path(&bridge_to_engine_path(path.clone()))
                .map_or(0, |p| p.text.len())
        });
        BridgeLogicalPos {
            path,
            offset: r.below(len + 1) as u32,
        }
    };
    let anchor = place(r, e);
    let caret = match r.below(4) {
        0 => anchor.clone(),
        1 => BridgeLogicalPos {
            offset: 0,
            ..anchor.clone()
        },
        _ => place(r, e),
    };
    select(e, anchor, caret);
}

#[test]
fn no_command_selects_what_was_not_selected() {
    let rounds = std::env::var("ROUNDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    for seed in 0..rounds {
        let mut r = Rng::new(seed);
        let home = HOMES[seed as usize % HOMES.len()];
        let (mut e, table) = table_in(home, 2 + r.below(3) as u32, 2 + r.below(3) as u32);
        for step in 0..14 {
            some_selection(&mut r, &mut e);
            let Some(cmd) = some_command(&mut r, &e, &table) else {
                break;
            };
            let what = format!("seed {seed}, step {step}, {home:?}: {cmd:?}");
            let (was, text) = (e.selection.clone(), words(&e));
            let (before, revision) = (selected(&e), e.undo.revision());
            /* A rectangle no command may merge or sort is refused. */
            let evt = block_on(e.apply(cmd));
            if matches!(evt, Event::Error { .. }) {
                assert_eq!(e.selection, was, "{what}: {evt:?}");
                continue;
            }
            assert!(e.selection_is_valid(), "{what}");
            let after = selected(&e);
            for s in &after {
                assert!(
                    before.contains(s),
                    "{what}: {s} of {after:?}, before {before:?}"
                );
            }
            assert!(
                e.with_selection_doc(|d| d.comment_ranges.is_empty()),
                "{what}: a place was left on board"
            );
            if e.undo.revision() == revision {
                continue;
            }
            let (now, full) = (e.selection.clone(), words(&e));
            typed(&mut e, "z");
            /* A selection that ends in front of a paragraph joins it to the
            letter. */
            let left = words(&e);
            let kept = |word: &String| left.iter().any(|w| w.replace('z', "").contains(word));
            for word in &full {
                let selected = after.iter().any(|s| word.contains(s.as_str()));
                assert!(selected || kept(word), "{what}: {word} is lost, {left:?}");
            }
            apply(&mut e, Command::Undo);
            apply(&mut e, Command::Undo);
            assert_eq!((&e.selection, words(&e)), (&was, text), "{what}: undone");
            apply(&mut e, Command::Redo);
            assert_eq!(
                (&e.selection, words(&e)),
                (&now, full),
                "{what}: done again"
            );
        }
    }
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    table_commands_tests::block_on(fut)
}
