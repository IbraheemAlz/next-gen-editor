//! Issue #833 — cells pasted over a table's cells (`table_paste.rs`).

use crate::offset_repair::check_text_offsets;
use crate::{
    Block, BlockPath, CellWidth, CommentRange, DocumentTree, LogicalPos, Paragraph, PathStep,
    ReviewStamp, Table, TextDirection, VMergeRole, copied_cells,
};

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "A",
    date: "2026-12-24T00:00:00Z",
};

fn path() -> BlockPath {
    BlockPath::top(1)
}

/// `before`, a table whose cell (r, c) reads `{name}{r}{c}`, `after`.
fn doc(name: &str, rows: u32, cols: u32) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["before".to_owned(), "after".to_owned()])
        .insert_table(path(), rows, cols);
    for r in 0..rows {
        for c in 0..cols {
            doc = doc.insert_text(at(r, c, 0), &format!("{name}{r}{c}"));
        }
    }
    doc
}

fn cells(name: &str, rows: u32, cols: u32) -> Table {
    table(&doc(name, rows, cols)).clone()
}

fn at(row: u32, col: u32, offset: u32) -> LogicalPos {
    let cell = path().push(PathStep::Cell { row, col });
    LogicalPos::new(cell.push(PathStep::Block(0)), offset)
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&path()).expect("the table")
}

/// Every cell's text, paragraphs with `|`, a merged cell with its size.
fn texts(doc: &DocumentTree) -> Vec<Vec<String>> {
    let t = table(doc);
    let spans = t.row_spans();
    let mut out = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        let mut line = Vec::new();
        for (c, cell) in row.cells.iter().enumerate() {
            let text = |b: &Block| match b {
                Block::Paragraph(p) => p.text.clone(),
                Block::Table(_) => "[table]".to_owned(),
            };
            let mut s = cell.blocks.iter().map(text).collect::<Vec<_>>().join("|");
            if cell.props.v_merge == VMergeRole::Continue {
                s.push('^');
            }
            if spans[r][c] > 1 || cell.props.grid_span > 1 {
                s.push_str(&format!(
                    "({}x{})",
                    spans[r][c],
                    cell.props.grid_span.max(1)
                ));
            }
            line.push(s);
        }
        out.push(line);
    }
    out
}

fn paste(doc: &DocumentTree, to: (u32, u32), source: &Table) -> (DocumentTree, LogicalPos) {
    let (out, caret) = doc.paste_cells(&path(), to, source, None).expect("pasted");
    assert_eq!(out.table_shape_defects(), 0);
    assert!(out.paragraph_at_path(&caret.path).is_some(), "{caret:?}");
    (out, caret)
}

#[test]
fn copied_cells_take_the_places_of_the_cells_they_land_on() {
    let (out, caret) = paste(&doc("t", 3, 3), (1, 1), &cells("s", 2, 2));
    assert_eq!(
        texts(&out),
        [
            ["t00", "t01", "t02"],
            ["t10", "s00", "s01"],
            ["t20", "s10", "s11"]
        ]
    );
    assert_eq!(caret, at(2, 2, 3));
}

#[test]
fn rows_and_columns_are_added_where_the_copy_runs_past_the_edge() {
    let source = doc("t", 2, 2);
    let wide = |d: &DocumentTree| table(d).grid.iter().sum::<i32>();
    let (out, caret) = paste(&source, (1, 1), &cells("s", 3, 3));
    assert_eq!(
        texts(&out),
        [
            ["t00", "t01", "", ""],
            ["t10", "s00", "s01", "s02"],
            ["", "s10", "s11", "s12"],
            ["", "s20", "s21", "s22"],
        ]
    );
    assert_eq!(caret, at(3, 3, 3));
    /* The table is as wide as it was; the last column shared its width. */
    assert_eq!(wide(&out), wide(&source));
    let grid = &table(&out).grid;
    assert_eq!(grid[0], table(&source).grid[0]);
    assert!(grid[1].abs_diff(grid[3]) <= 1, "{grid:?}");
    for row in &table(&out).rows {
        for (cell, w) in row.cells.iter().zip(grid) {
            assert!(matches!(cell.props.width, None | Some(CellWidth::Dxa(_))));
            if let Some(CellWidth::Dxa(stated)) = cell.props.width {
                assert_eq!(stated, *w);
            }
        }
    }
}

#[test]
fn a_merged_cell_of_the_table_stays_and_takes_all_that_lands_in_it() {
    let merged = doc("t", 3, 3).merge_cells(path(), 1, 1, 1, 2);
    let (out, _) = paste(&merged, (0, 1), &cells("s", 2, 2));
    assert_eq!(
        texts(&out),
        [
            vec!["t00", "s00", "s01"],
            vec!["t10", "s10|s11(1x2)"],
            vec!["t20", "t21", "t22"],
        ]
    );
}

#[test]
fn a_merged_cell_of_the_copy_merges_the_cells_it_lands_on() {
    let copied = doc("s", 2, 2).merge_cells(path(), 0, 0, 1, 0);
    let (out, _) = paste(&doc("t", 3, 3), (1, 1), table(&copied));
    assert_eq!(
        texts(&out),
        [
            vec!["t00", "t01", "t02"],
            vec!["t10", "s00|s10(2x1)", "s01"],
            vec!["t20", "^", "s11"],
        ]
    );
    /* Where a merged cell of the table is in the way, the text comes alone. */
    let blocked = doc("t", 3, 3).merge_cells(path(), 2, 1, 2, 2);
    let (out, _) = paste(&blocked, (1, 1), table(&copied));
    assert_eq!(texts(&out)[1], ["t10", "s00|s10", "s01"]);
    assert_eq!(texts(&out)[2], ["t20", "s11(1x2)"]);
}

#[test]
fn the_cells_look_comes_along_and_the_columns_stay_as_wide() {
    let mut copied = cells("s", 1, 1);
    copied.rows[0].cells[0].props.shading = Some([1, 2, 3, 255]);
    copied.rows[0].cells[0].props.width = Some(CellWidth::Dxa(7));
    let source = doc("t", 2, 2);
    let (out, _) = paste(&source, (0, 1), &copied);
    let cell = &table(&out).rows[0].cells[1];
    assert_eq!(cell.props.shading, Some([1, 2, 3, 255]));
    assert_eq!(
        cell.props.width,
        table(&source).rows[0].cells[1].props.width
    );
    let (back, _) = paste(&out, (0, 1), &cells("s", 1, 1));
    assert_eq!(table(&back).rows[0].cells[1].props.shading, None);
}

#[test]
fn text_without_a_direction_reads_like_what_it_replaces() {
    let rtl = doc("t", 1, 2).set_direction(at(0, 1, 0), at(0, 1, 0), TextDirection::Rtl);
    let (out, _) = paste(&rtl, (0, 0), &cells("s", 1, 2));
    let direction = |c: u32| {
        let p = out.paragraph_at_path(&at(0, c, 0).path).unwrap();
        p.direct_overrides.direction
    };
    assert_eq!(
        (direction(0), direction(1)),
        (None, Some(TextDirection::Rtl))
    );
}

#[test]
fn comments_beside_the_paste_stay_and_those_under_it_move_to_its_start() {
    let mut source = doc("t", 2, 3).merge_cells(path(), 0, 0, 0, 1);
    for (id, (row, col)) in [(1, (0, 1)), (2, (1, 0)), (3, (1, 2))] {
        source.comment_ranges.push(CommentRange {
            id,
            start: at(row, col, 0),
            end: at(row, col, 3),
        });
    }
    let copied = doc("s", 1, 2).merge_cells(path(), 0, 0, 0, 1);
    let (out, _) = paste(&source, (1, 0), table(&copied));
    let ranges: Vec<_> = out
        .comment_ranges
        .iter()
        .map(|r| (r.start.clone(), r.end.clone()))
        .collect();
    assert_eq!(
        ranges,
        [
            (at(0, 1, 0), at(0, 1, 3)),
            (at(1, 0, 0), at(1, 0, 0)),
            (at(1, 1, 0), at(1, 1, 3)),
        ]
    );
}

#[test]
fn review_mode_records_the_old_text_the_new_text_and_the_new_rows() {
    let source = doc("t", 2, 2);
    let (out, caret) = source
        .paste_cells(&path(), (1, 0), &cells("s", 2, 2), Some(REVIEW))
        .expect("recorded");
    assert_eq!(texts(&out)[1], ["t10s00", "t11s01"]);
    assert_eq!(texts(&out)[2], ["s10", "s11"]);
    assert_eq!(caret, at(2, 1, 3));
    let accepted = out.resolve_all_revisions(true);
    assert_eq!(
        texts(&accepted),
        [["t00", "t01"], ["s00", "s01"], ["s10", "s11"]]
    );
    let rejected = out.resolve_all_revisions(false);
    assert_eq!(texts(&rejected), texts(&source));
}

/// Issue #1134 — the reviewer's own new text really goes, and the comments
/// in the cell move as with any deletion.
#[test]
fn comments_in_a_cell_with_own_new_text_stay_with_their_words() {
    let pasted = |typed: &str, start: LogicalPos, end: LogicalPos| {
        let (mut source, _) =
            doc("t", 2, 2).tracked_insert_multiline(at(0, 0, 0), typed, REVIEW.author, REVIEW.date);
        source
            .comment_ranges
            .push(CommentRange { id: 1, start, end });
        let pasted = source.paste_cells(&path(), (0, 0), &cells("s", 1, 1), Some(REVIEW));
        let (out, caret) = pasted.expect("recorded");
        assert_eq!(texts(&out)[0], ["t00s00", "t01"]);
        assert_eq!(caret, at(0, 0, 6));
        check_text_offsets(&out).expect("every anchor on a text");
        let range = &out.comment_ranges[0];
        (range.start.clone(), range.end.clone())
    };
    let second = |offset| {
        let mut pos = at(0, 0, offset);
        pos.path.steps.pop();
        pos.path.steps.push(PathStep::Block(1));
        pos
    };
    /* The text is gone: where it was. */
    assert_eq!(
        pasted("one\ntwo", second(0), second(3)),
        (at(0, 0, 0), at(0, 0, 0))
    );
    /* Own text in front of the commented text. */
    assert_eq!(
        pasted("own ", at(0, 0, 4), at(0, 0, 7)),
        (at(0, 0, 0), at(0, 0, 3))
    );
    assert_eq!(
        pasted("one\ntwo", second(4), second(6)),
        (at(0, 0, 1), at(0, 0, 3))
    );
    /* One end of it in another cell, or outside the table. */
    assert_eq!(
        pasted("own ", at(0, 0, 5), at(1, 1, 2)),
        (at(0, 0, 1), at(1, 1, 2))
    );
    let before = LogicalPos::new(BlockPath::top(0), 2);
    assert_eq!(
        pasted("own ", before.clone(), at(0, 0, 6)),
        (before, at(0, 0, 2))
    );
}

#[test]
fn what_is_no_set_of_cells_or_does_not_fit_is_not_pasted_this_way() {
    let cells_alone = Block::Table(cells("s", 1, 1));
    let blank = Block::Paragraph(Paragraph::default());
    let text = Block::Paragraph(Paragraph {
        text: "beside".to_owned(),
        ..Paragraph::default()
    });
    assert!(copied_cells(&[blank.clone(), cells_alone.clone(), blank]).is_some());
    assert!(copied_cells(&[text, cells_alone.clone()]).is_none());
    assert!(copied_cells(&[cells_alone.clone(), cells_alone]).is_none());
    let source = doc("t", 1, 2);
    let wide = cells("s", 1, 63);
    assert!(source.paste_cells(&path(), (0, 0), &wide, None).is_some());
    assert!(source.paste_cells(&path(), (0, 1), &wide, None).is_none());
    assert!(source.paste_cells(&path(), (1, 0), &wide, None).is_none());
    let growth = |at, source_cells: &Table| table(&source).growth_for_cells(at, source_cells);
    assert_eq!(growth((0, 0), &wide), Some((0, 61)));
    assert_eq!(growth((0, 1), &cells("s", 9, 1)), Some((8, 0)));
}

#[test]
fn a_large_paste_copies_the_table_a_few_times_not_once_per_cell() {
    let big = cells("s", 1, 1);
    let mut rows = big.clone();
    rows.rows = std::iter::repeat_n(big.rows[0].clone(), 3000).collect();
    let start = std::time::Instant::now();
    let source = doc("t", 1, 1);
    for review in [None, Some(REVIEW)] {
        let (out, _) = source.paste_cells(&path(), (0, 0), &rows, review).unwrap();
        assert_eq!(table(&out).rows.len(), 3000);
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// Issue #1145 — 30,000 copied rows merged into one cell: the cell each of
/// them lands in is found in one pass, not by a walk up the merge per row.
#[test]
fn a_tall_merged_cell_is_pasted_in_one_pass() {
    let mut source = cells("n", 2, 1);
    source.rows[0].cells[0].props.v_merge = VMergeRole::Restart;
    source.rows[1].cells[0].props.v_merge = VMergeRole::Continue;
    let covered = source.rows[1].clone();
    source.rows.extend(std::iter::repeat_n(covered, 29_998));
    let (out, _) = paste(&doc("o", 1, 1), (0, 0), &source);
    let spans = table(&out).row_spans();
    assert_eq!((spans.len(), spans[0][0]), (30_000, 30_000));
}
