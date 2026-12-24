//! Issue #1355 — cells split into columns and rows, on the model.

use super::*;

const ROWS: u32 = 3;
const COLS: u32 = 3;

/// A 3 × 3 table of 3,000 twips a column, every cell with its name in it, and a
/// paragraph behind it.
fn doc() -> (DocumentTree, BlockPath) {
    let path = BlockPath::top(0);
    let mut doc = DocumentTree::from_text("after").insert_table(path.clone(), ROWS, COLS);
    for r in 0..ROWS {
        for c in 0..COLS {
            doc = write(&doc, &path, (r, c), &format!("r{r}c{c}"));
        }
    }
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.grid = vec![3000; COLS as usize];
            for row in &mut t.rows {
                for i in 0..row.cells.len() {
                    row.cells[i].props.width = Some(CellWidth::Dxa(3000));
                }
            }
            true
        })
        .unwrap();
    (doc, path)
}

fn cell(path: &BlockPath, (row, col): (u32, u32)) -> BlockPath {
    path.clone()
        .push(PathStep::Cell { row, col })
        .push(PathStep::Block(0))
}

fn write(doc: &DocumentTree, path: &BlockPath, at: (u32, u32), text: &str) -> DocumentTree {
    doc.insert_text(LogicalPos::new(cell(path, at), 0), text)
}

fn table<'d>(doc: &'d DocumentTree, path: &BlockPath) -> &'d Table {
    doc.table_at_path(path).unwrap()
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> GridRect {
    GridRect {
        top,
        left,
        bottom,
        right,
    }
}

fn split(cells: GridRect, columns: u32, rows: u32) -> CellSplit {
    CellSplit {
        cells,
        columns,
        rows,
        merge_first: false,
    }
}

fn one(row: u32, col: u32, columns: u32, rows: u32) -> CellSplit {
    split(rect(row, col, row, col), columns, rows)
}

fn done(doc: &DocumentTree, path: &BlockPath, split: &CellSplit) -> DocumentTree {
    assert_eq!(table(doc, path).check_split(split), Ok(()));
    let out = doc.try_split_cells(path.clone(), split).unwrap();
    assert_whole(&out, path);
    out
}

/// Every row as wide as the grid, no continuation without a start.
fn assert_whole(doc: &DocumentTree, path: &BlockPath) {
    let t = table(doc, path);
    assert_eq!(t.shape_defect_count(), 0, "{:?}", shape(t));
    assert_eq!(t.ragged_row_count(), 0, "{:?}", shape(t));
}

fn text(cell: &TableCell) -> String {
    cell.blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

/// Row by row: each cell's columns, merge and text.
fn shape(t: &Table) -> Vec<Vec<String>> {
    t.rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|c| {
                    let role = match c.props.v_merge {
                        VMergeRole::None => "",
                        VMergeRole::Restart => "v",
                        VMergeRole::Continue => "^",
                    };
                    format!("{}{role}{}", cell_span(c), text(c))
                })
                .collect()
        })
        .collect()
}

/// Every cell states the columns it covers.
fn assert_in_step(t: &Table) {
    for row in &t.rows {
        for (i, start, span) in row_extents(row) {
            let sum: i32 = t.grid[start..start + span].iter().sum();
            assert_eq!(row.cells[i].props.width, Some(CellWidth::Dxa(sum)));
        }
    }
}

#[test]
fn a_cell_in_two_columns_shares_its_width_and_the_others_keep_theirs() {
    let (doc, path) = doc();
    let out = done(&doc, &path, &one(1, 1, 2, 1));
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 1500, 1500, 3000]);
    assert_eq!(
        shape(t),
        [
            vec!["1r0c0", "2r0c1", "1r0c2"],
            vec!["1r1c0", "1r1c1", "1", "1r1c2"],
            vec!["1r2c0", "2r2c1", "1r2c2"],
        ]
    );
    assert_in_step(t);
}

#[test]
fn a_cell_in_two_rows_merges_its_neighbours_over_both() {
    let (doc, path) = doc();
    let out = done(&doc, &path, &one(1, 1, 1, 2));
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000; 3]);
    assert_eq!(
        shape(t),
        [
            vec!["1r0c0", "1r0c1", "1r0c2"],
            vec!["1vr1c0", "1r1c1", "1vr1c2"],
            vec!["1^", "1", "1^"],
            vec!["1r2c0", "1r2c1", "1r2c2"],
        ]
    );
    assert_in_step(t);
}

#[test]
fn columns_and_rows_at_once() {
    let (doc, path) = doc();
    let out = done(&doc, &path, &one(0, 2, 3, 2));
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 3000, 1000, 1000, 1000]);
    assert_eq!(
        shape(t),
        [
            vec!["1vr0c0", "1vr0c1", "1r0c2", "1", "1"],
            vec!["1^", "1^", "1", "1", "1"],
            vec!["1r1c0", "1r1c1", "3r1c2"],
            vec!["1r2c0", "1r2c1", "3r2c2"],
        ]
    );
}

/// A row said to be at least so high is so with its parts together; a heading
/// row stays one with all of them.
#[test]
fn the_parts_of_a_row_are_as_high_as_it_was_and_repeat_with_it() {
    let (doc, path) = doc();
    let with = |height| {
        doc.try_mutate_table(path.clone(), |t| {
            t.rows[0].props.header = true;
            t.rows[0].props.cant_split = true;
            t.rows[0].props.height = height;
            true
        })
        .unwrap()
    };
    let at_least = |twips| Some(RowHeight::AtLeast { twips });
    let exact = Some(RowHeight::Exact { twips: 1000 });
    for (height, then) in [
        (
            at_least(1000),
            [at_least(334), at_least(333), at_least(333)],
        ),
        (exact, [exact; 3]),
        (None, [None; 3]),
    ] {
        let out = done(&with(height), &path, &one(0, 0, 1, 3));
        let t = table(&out, &path);
        for (r, height) in then.iter().enumerate() {
            assert_eq!(&t.rows[r].props.height, height, "row {r}");
            assert!(t.rows[r].props.header && t.rows[r].props.cant_split);
        }
        assert!(!t.rows[3].props.header);
    }
}

/// Split into as many columns as it covers, a merged cell stands under the
/// others again, however wide they are: what the undo of a merge does.
#[test]
fn a_merged_cell_gets_its_own_columns_and_rows_back() {
    let (doc, path) = doc();
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.grid = vec![1000, 5000, 3000];
            for row in &mut t.rows {
                for (i, w) in [1000, 5000, 3000].into_iter().enumerate() {
                    row.cells[i].props.width = Some(CellWidth::Dxa(w));
                }
            }
            true
        })
        .unwrap();
    let merged = doc.merge_cells(path.clone(), 0, 0, 1, 1);
    let out = done(&merged, &path, &one(0, 0, 2, 2));
    assert_eq!(table(&out, &path).grid, [1000, 5000, 3000]);
    assert_eq!(
        shape(table(&out, &path))[..2],
        [
            vec!["1r0c0|r0c1|r1c0|r1c1", "1", "1r0c2"],
            vec!["1", "1", "1r1c2"],
        ]
    );
    assert_in_step(table(&out, &path));
    assert_eq!(
        shape(table(&out, &path)),
        shape(table(&merged.split_cell(path.clone(), 0, 0), &path))
    );
    /* From any place of the merged cell. */
    let from_its_end = done(&merged, &path, &one(1, 1, 2, 2));
    assert_eq!(
        shape(table(&from_its_end, &path)),
        shape(table(&out, &path))
    );
}

#[test]
fn a_merged_cell_in_another_number_of_columns_shares_its_width() {
    let (doc, path) = doc();
    let merged = doc.merge_cells(path.clone(), 0, 0, 0, 1);
    let out = done(&merged, &path, &one(0, 0, 4, 1));
    let t = table(&out, &path);
    assert_eq!(
        t.grid,
        [1500, 1500, 1500, 1500, 3000],
        "the line there is one of them"
    );
    assert_eq!(
        shape(t)[..2],
        [
            vec!["1r0c0|r0c1", "1", "1", "1", "1r0c2"],
            vec!["2r1c0", "2r1c1", "1r1c2"],
        ]
    );
    let out = done(&merged, &path, &one(0, 0, 3, 1));
    let t = table(&out, &path);
    assert_eq!(t.grid, [2000, 1000, 1000, 2000, 3000]);
    assert_eq!(
        shape(t)[..2],
        [
            vec!["1r0c0|r0c1", "2", "1", "1r0c2"],
            vec!["2r1c0", "2r1c1", "1r1c2"],
        ]
    );
    assert_in_step(t);
}

/// As in Word: the parts of a cell merged over rows share these rows.
#[test]
fn a_cell_over_several_rows_shares_them() {
    let path = BlockPath::top(0);
    let doc = DocumentTree::from_text("after").insert_table(path.clone(), 4, 2);
    let merged = write(&doc, &path, (0, 0), "tall").merge_cells(path.clone(), 0, 0, 3, 0);
    let out = done(&merged, &path, &one(0, 0, 1, 2));
    assert_eq!(
        shape(table(&out, &path)),
        [
            vec!["1vtall|||", "1"],
            vec!["1^", "1"],
            vec!["1v", "1"],
            vec!["1^", "1"],
        ]
    );
    let out = done(&merged, &path, &one(2, 0, 1, 4));
    assert_eq!(shape(table(&out, &path))[1], ["1", "1"]);
    for rows in [3, 5, 8] {
        let no = one(0, 0, 2, rows);
        assert_eq!(
            table(&merged, &path).check_split(&no),
            Err(TableError::RowsNotShared { rows, over: 4 })
        );
        assert!(merged.try_split_cells(path.clone(), &no).is_none());
    }
    let words = TableError::RowsNotShared { rows: 3, over: 4 }.to_string();
    assert!(words.contains("over 4 rows cannot be split into 3 rows"));
}

#[test]
fn selected_cells_become_one_first() {
    let (doc, path) = doc();
    let all = CellSplit {
        merge_first: true,
        ..split(rect(0, 0, 1, 1), 3, 1)
    };
    let out = done(&doc, &path, &all);
    let t = table(&out, &path);
    assert_eq!(t.grid, [2000, 1000, 1000, 2000, 3000]);
    assert_eq!(
        shape(t),
        [
            vec!["1vr0c0|r0c1|r1c0|r1c1", "2v", "1v", "1r0c2"],
            vec!["1^", "2^", "1^", "1r1c2"],
            vec!["2r2c0", "2r2c1", "1r2c2"],
        ]
    );
    /* In one: that is a merge. */
    let merged = CellSplit { columns: 1, ..all };
    assert_eq!(
        shape(table(&done(&doc, &path, &merged), &path)),
        shape(table(&doc.merge_cells(path.clone(), 0, 0, 1, 1), &path))
    );
}

#[test]
fn every_selected_cell_is_split_for_itself() {
    let (doc, path) = doc();
    let out = done(&doc, &path, &split(rect(0, 1, 1, 2), 2, 2));
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 1500, 1500, 1500, 1500]);
    assert_eq!(
        shape(t),
        [
            vec!["1vr0c0", "1r0c1", "1", "1r0c2", "1"],
            vec!["1^", "1", "1", "1", "1"],
            vec!["1vr1c0", "1r1c1", "1", "1r1c2", "1"],
            vec!["1^", "1", "1", "1", "1"],
            vec!["1r2c0", "2r2c1", "2r2c2"],
        ]
    );
    assert_in_step(t);
}

/// A merged cell beside single ones: their new rows are its rows too.
#[test]
fn a_merged_cell_and_its_neighbours_are_split_together() {
    let (doc, path) = doc();
    let merged = doc.merge_cells(path.clone(), 0, 0, 1, 0);
    let out = done(&merged, &path, &split(rect(0, 0, 1, 1), 1, 2));
    assert_eq!(
        shape(table(&out, &path)),
        [
            vec!["1vr0c0|r1c0", "1r0c1", "1vr0c2"],
            vec!["1^", "1", "1^"],
            vec!["1v", "1r1c1", "1vr1c2"],
            vec!["1^", "1", "1^"],
            vec!["1r2c0", "1r2c1", "1r2c2"],
        ]
    );
}

#[test]
fn what_cannot_be_is_refused_and_changes_nothing() {
    let (doc, path) = doc();
    let t = table(&doc, &path);
    for (no, why) in [
        (
            one(3, 0, 2, 1),
            TableError::RowOutOfRange { row: 3, rows: 3 },
        ),
        (
            one(0, 3, 2, 1),
            TableError::ColOutOfRange { col: 3, cols: 3 },
        ),
        (one(0, 0, 0, 1), TableError::ZeroDimension),
        (one(0, 0, 1, 0), TableError::ZeroDimension),
        (
            one(0, 0, 64, 1),
            TableError::TooManyCols {
                requested: 64,
                max: MAX_TABLE_COLS,
            },
        ),
        (
            one(0, 0, 62, 1),
            TableError::TooManyCols {
                requested: 64,
                max: MAX_TABLE_COLS,
            },
        ),
        (
            one(0, 0, 1, u32::MAX),
            TableError::TooManyRows {
                requested: u32::MAX.into(),
                max: MAX_TABLE_ROWS,
            },
        ),
        (
            split(rect(0, 0, 2, 2), 1, 20_000),
            TableError::TooManyRows {
                requested: 60_000,
                max: MAX_TABLE_ROWS,
            },
        ),
    ] {
        assert_eq!(t.check_split(&no), Err(why), "{no:?}");
        assert!(doc.try_split_cells(path.clone(), &no).is_none(), "{no:?}");
    }
    let merged = doc.merge_cells(path.clone(), 0, 0, 1, 0);
    let through = CellSplit {
        merge_first: true,
        ..split(rect(0, 0, 0, 1), 2, 1)
    };
    assert!(matches!(
        table(&merged, &path).check_split(&through),
        Err(TableError::CrossesMerge { .. })
    ));
    /* In one part: nothing to do, no undo step. */
    assert_eq!(t.check_split(&one(0, 0, 1, 1)), Ok(()));
    assert!(doc.try_split_cells(path, &one(0, 0, 1, 1)).is_none());
}

/// However narrow the cell or wrong the grid of the file, the parts are columns.
#[test]
fn a_part_is_never_without_width() {
    let (doc, path) = doc();
    for grid in [vec![], vec![0, 0, 0], vec![90, 3000, 3000], vec![-5, 1, 2]] {
        let doc = doc
            .try_mutate_table(path.clone(), |t| {
                t.grid = grid.clone();
                true
            })
            .unwrap();
        let out = done(&doc, &path, &one(1, 0, 4, 1));
        let t = table(&out, &path);
        assert_eq!(t.rows[1].cells.len(), 6, "{grid:?}");
        let parts = &t.grid[..4];
        assert!(parts.iter().all(|&w| w >= 45), "{grid:?}: {:?}", t.grid);
    }
}

#[test]
fn a_share_of_the_page_is_shared_too() {
    let (doc, path) = doc();
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            for row in &mut t.rows {
                row.cells[1].props.width = Some(CellWidth::Pct(1667));
                row.cells[2].props.width = Some(CellWidth::Auto);
            }
            true
        })
        .unwrap();
    let out = done(&doc, &path, &split(rect(0, 1, 0, 2), 2, 1));
    let widths: Vec<_> = table(&out, &path).rows[0]
        .cells
        .iter()
        .map(|c| c.props.width)
        .collect();
    assert_eq!(
        widths[1..],
        [
            Some(CellWidth::Pct(833)),
            Some(CellWidth::Pct(834)),
            Some(CellWidth::Auto),
            Some(CellWidth::Auto),
        ]
    );
}

/// The new cells look like the one they are parts of.
#[test]
fn the_parts_look_like_the_cell() {
    let (doc, path) = doc();
    let doc = doc.set_cell_shading(path.clone(), 1, 1, Some([255, 0, 0, 255]));
    let out = done(&doc, &path, &one(1, 1, 2, 2));
    let t = table(&out, &path);
    for (r, cells) in [(1, 1..3), (2, 1..3)] {
        for c in cells {
            let props = &t.rows[r].cells[c].props;
            assert_eq!(props.shading, Some([255, 0, 0, 255]), "{r} {c}");
            assert_eq!(props.borders, t.rows[1].cells[1].props.borders);
        }
    }
    assert_eq!(t.rows[2].cells[0].props.shading, None);
}

/// Rows that begin further in or end earlier than the table (issue #986).
#[test]
fn a_row_that_skips_columns_stays_as_wide_as_the_table() {
    let (doc, path) = doc();
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.rows[0].cells.remove(0);
            t.rows[0].props.grid_before = 1;
            t.rows[2].cells.remove(2);
            t.rows[2].props.grid_after = 1;
            true
        })
        .unwrap();
    let out = done(&doc, &path, &split(rect(1, 0, 1, 2), 2, 2));
    let t = table(&out, &path);
    assert_eq!(t.rows[0].props.grid_before, 2);
    assert_eq!(t.rows[4 - 1].props.grid_after, 2);
    assert_eq!(shape(t)[0], ["2r0c1", "2r0c2"]);
    assert_eq!(shape(t)[3], ["2r2c0", "2r2c1"]);
    /* A row that skips columns, split itself: its parts skip them too. */
    let out = done(&doc, &path, &one(0, 1, 1, 2));
    assert_eq!(table(&out, &path).rows[1].props.grid_before, 1);
    /* Where a row has no cell there is nothing to split. */
    assert!(table(&doc, &path).check_split(&one(0, 0, 2, 1)).is_err());
}

/// A file may leave a row short, let one reach past the grid, or say that a cell
/// goes on where nothing begins: a split makes none of it worse.
#[test]
fn a_broken_table_gets_no_worse() {
    let (doc, path) = doc();
    let breaks: [fn(&mut Table); 3] = [
        |t| {
            t.rows[1].cells.pop();
        },
        |t| {
            let more = t.rows[1].cells[0].clone();
            t.rows[1].cells.push(more);
        },
        |t| {
            for c in [0, 1] {
                t.rows[0].cells[c].props.v_merge = VMergeRole::Continue;
            }
        },
    ];
    for (n, breaks) in breaks.into_iter().enumerate() {
        let doc = doc
            .try_mutate_table(path.clone(), |t| {
                breaks(t);
                true
            })
            .unwrap();
        let faults = |doc: &DocumentTree| {
            let t = table(doc, &path);
            (t.shape_defect_count(), t.ragged_row_count())
        };
        let was = faults(&doc);
        for (row, col) in (0..3).flat_map(|r| (0..2).map(move |c| (r, c))) {
            for (columns, rows) in [(2, 1), (1, 2), (3, 2)] {
                let how = one(row, col, columns, rows);
                assert_eq!(table(&doc, &path).check_split(&how), Ok(()));
                let out = doc.try_split_cells(path.clone(), &how).unwrap();
                let now = faults(&out);
                assert!(
                    now.0 <= was.0 && now.1 <= was.1,
                    "{n} {how:?}: {was:?} {now:?}"
                );
            }
        }
    }
}

/// The locks of the table's controls ask for it: the split cells, whatever gets
/// a column or a row more, and nothing else is changed.
#[test]
fn a_split_says_which_cells_it_changes() {
    let (doc, path) = doc();
    let said = |doc: &DocumentTree, how: &CellSplit| table(doc, &path).touched_by_split(how);
    let (own, across, beside) = (rect(1, 1, 1, 1), rect(0, 1, 2, 1), rect(1, 0, 1, 2));
    let cells = |r: &[GridRect]| r.iter().copied().map(TableTouch::Cells).collect::<Vec<_>>();
    assert_eq!(said(&doc, &one(1, 1, 2, 1)), cells(&[own, across]));
    assert_eq!(said(&doc, &one(1, 1, 1, 2)), cells(&[own, beside]));
    assert_eq!(said(&doc, &one(1, 1, 2, 2)), cells(&[own, across, beside]));
    assert_eq!(said(&doc, &one(1, 1, 64, 1)), [], "refused");
    /* A merged cell is split whole; its lines and rows are there. */
    let merged = doc.merge_cells(path.clone(), 0, 0, 1, 1);
    assert_eq!(said(&merged, &one(1, 1, 2, 2)), cells(&[rect(0, 0, 1, 1)]));

    /* Of every cell with a name: changed only where that is said. */
    let mut seed = 0x9e37_79b9_u64;
    let mut pick = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n) as u32
    };
    for _ in 0..400 {
        let (a, b) = ((pick(3), pick(3)), (pick(3), pick(3)));
        let doc = doc.merge_cells(path.clone(), a.0, a.1, b.0, b.1);
        let (r, c) = (pick(3), pick(3));
        let to = (r + pick(2 + u64::from(r == 0)), c + pick(2));
        let how = split(
            rect(r, c, to.0.min(2), to.1.min(2)),
            1 + pick(3),
            1 + pick(3),
        );
        let Some(next) = doc.try_split_cells(path.clone(), &how) else {
            continue;
        };
        let touched = said(&doc, &how);
        let new: Vec<&TableCell> = table(&next, &path)
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .collect();
        for (r, row) in table(&doc, &path).rows.iter().enumerate() {
            for (i, start, span) in row_extents(row) {
                let was = &row.cells[i];
                let same = |c: &&&TableCell| !text(was).is_empty() && text(c) == text(was);
                let Some(now) = new.iter().find(same) else {
                    continue;
                };
                let told = touched.iter().any(|t| match t {
                    TableTouch::Cells(t) => {
                        let rows = t.top as usize..=t.bottom as usize;
                        let ends = (t.left as usize, t.right as usize);
                        rows.contains(&r) && start <= ends.1 && ends.0 < start + span
                    }
                    _ => false,
                });
                assert!(
                    told || was.props == now.props,
                    "{how:?} on {:?}: {was:?} became {now:?}",
                    shape(table(&doc, &path))
                );
            }
        }
    }
}

/// Issue #253 — a comment stays with its words.
#[test]
fn comments_go_with_their_cells() {
    let (doc, path) = doc();
    let at = |doc: &DocumentTree, words: &str| {
        let t = table(doc, &path);
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if text(cell) == words {
                    return (r as u32, c as u32);
                }
            }
        }
        panic!("{words} is gone");
    };
    let places = ["r0c2", "r1c0", "r1c1", "r1c2", "r2c1"];
    let aboard: Vec<LogicalPos> = places
        .iter()
        .map(|w| LogicalPos::new(cell(&path, at(&doc, w)), 2))
        .collect();
    let with = doc.with_places_aboard(&aboard);
    for how in [
        one(1, 1, 3, 1),
        one(1, 1, 1, 3),
        one(1, 1, 2, 2),
        split(rect(0, 0, 1, 1), 2, 2),
    ] {
        let mut out = done(&with, &path, &how);
        let landed = out.land_places(aboard.len(), &doc).unwrap();
        for (words, place) in places.iter().zip(landed) {
            assert_eq!(place.path, cell(&path, at(&out, words)), "{words}, {how:?}");
            assert_eq!(place.offset, 2);
        }
    }
}

/// A file may state no grid: only a new line makes one.
#[test]
fn a_table_without_a_grid_gets_one_for_a_new_line_only() {
    let (doc, path) = doc();
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.grid.clear();
            true
        })
        .unwrap();
    let out = done(&doc, &path, &one(1, 1, 1, 2));
    assert_eq!(table(&out, &path).rows.len(), 4);
    assert!(table(&out, &path).grid.is_empty());
    let out = done(&doc, &path, &one(1, 1, 2, 1));
    assert_eq!(table(&out, &path).grid.len(), 4);
}

/// Splits and merges in any order: the table stays whole and no word is lost.
#[test]
fn any_mix_of_splits_and_merges_keeps_the_table_whole() {
    let mut seed = 0x9e37_79b9_u32;
    let mut pick = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n.max(1)
    };
    for _ in 0..60 {
        let (mut doc, path) = doc();
        let words = |doc: &DocumentTree| {
            let mut all: Vec<String> = table(doc, &path)
                .rows
                .iter()
                .flat_map(|r| r.cells.iter())
                .flat_map(|c| text(c).split('|').map(str::to_owned).collect::<Vec<_>>())
                .filter(|w| !w.is_empty())
                .collect();
            all.sort();
            all
        };
        let all = words(&doc);
        for _ in 0..6 {
            let t = table(&doc, &path);
            let (rows, cols) = (t.rows.len() as u32, t.grid_width() as u32);
            let (top, left) = (pick(rows), pick(cols));
            let cells = rect(
                top,
                left,
                (top + pick(3)).min(rows - 1),
                (left + pick(3)).min(cols - 1),
            );
            let how = CellSplit {
                merge_first: pick(2) == 0,
                ..split(cells, 1 + pick(4), 1 + pick(3))
            };
            let total: i32 = t.grid.iter().sum();
            let next = match (t.check_split(&how), doc.try_split_cells(path.clone(), &how)) {
                (Err(_), changed) => {
                    assert!(changed.is_none(), "{how:?} was refused and done");
                    continue;
                }
                (Ok(()), Some(next)) => next,
                (Ok(()), None) => continue,
            };
            assert_whole(&next, &path);
            assert_eq!(words(&next), all, "{how:?}");
            /* Wider only where a part had no room. */
            let now: i32 = table(&next, &path).grid.iter().sum();
            assert!(now == total || how.columns > 1 && now > total, "{how:?}");
            doc = next;
        }
    }
}
