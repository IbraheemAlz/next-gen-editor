//! Issue #1064 — several rows or columns of a table deleted at once
//! (`table_delete.rs`).

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PathStep, ReviewStamp, Table, TableLines,
    VMergeRole,
};

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "A",
    date: "2026-12-24T00:00:00Z",
};

fn path() -> BlockPath {
    BlockPath::top(1)
}

/// `before`, a table whose cell (r, c) reads `r{r}c{c}`, `after`.
fn doc(rows: u32, cols: u32) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["before".to_owned(), "after".to_owned()])
        .insert_table(path(), rows, cols);
    for r in 0..rows {
        for c in 0..cols {
            doc = doc.insert_text(at(r, c, 0), &format!("r{r}c{c}"));
        }
    }
    doc
}

fn at(row: u32, col: u32, offset: u32) -> LogicalPos {
    let cell = path().push(PathStep::Cell { row, col });
    LogicalPos::new(cell.push(PathStep::Block(0)), offset)
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&path()).expect("the table")
}

/// Every cell's text, paragraphs with `|`.
fn texts(doc: &DocumentTree) -> Vec<Vec<String>> {
    let text = |blocks: &[Block]| {
        let of: Vec<&str> = blocks
            .iter()
            .filter_map(Block::as_paragraph)
            .map(|p| p.text.as_str())
            .collect();
        of.join("|")
    };
    let row = |r: &crate::TableRow| r.cells.iter().map(|c| text(&c.blocks)).collect();
    table(doc).rows.iter().map(row).collect()
}

fn delete(doc: &DocumentTree, lines: TableLines) -> (DocumentTree, LogicalPos) {
    let done = doc.delete_table_lines(&path(), lines, 1, None);
    let (out, caret) = done.expect("deleted");
    assert_eq!(out.table_shape_defects(), 0);
    assert!(out.paragraph_at_path(&caret.path).is_some(), "{caret:?}");
    (out, caret)
}

#[test]
fn every_row_of_the_run_goes_and_the_caret_is_in_the_row_that_follows() {
    let (out, caret) = delete(&doc(5, 2), TableLines::Rows(3, 1));
    assert_eq!(texts(&out), [["r0c0", "r0c1"], ["r4c0", "r4c1"]]);
    assert_eq!(caret, at(1, 1, 0));
    /* The last rows: the caret goes to the end of the row above. */
    let (out, caret) = delete(&doc(3, 3), TableLines::Rows(1, 9));
    assert_eq!(texts(&out), [["r0c0", "r0c1", "r0c2"]]);
    assert_eq!(caret, at(0, 2, 4));
}

#[test]
fn every_column_of_the_run_goes() {
    let (out, caret) = delete(&doc(2, 4), TableLines::Columns(1, 2));
    assert_eq!(texts(&out), [["r0c0", "r0c3"], ["r1c0", "r1c3"]]);
    assert_eq!(table(&out).grid.len(), 2);
    assert_eq!(caret, at(0, 1, 0), "the first row's cell");
    let (_, caret) = delete(&doc(2, 4), TableLines::Columns(2, 3));
    assert_eq!(caret, at(0, 1, 0), "of the last column");
}

#[test]
fn all_of_them_take_the_table_with_them() {
    for lines in [TableLines::Rows(0, 2), TableLines::Columns(0, 1)] {
        let (out, caret) = delete(&doc(3, 2), lines);
        assert_eq!(out.to_plain_text().trim(), "before\nafter");
        assert_eq!(caret, LogicalPos::new(path(), 0));
    }
}

#[test]
fn a_merge_that_runs_on_below_the_rows_keeps_its_text() {
    /* Column 0 is merged over rows 1 to 3; rows 0 to 2 go. */
    let merged = doc(4, 2).merge_cells(path(), 1, 0, 3, 0);
    let (out, _) = delete(&merged, TableLines::Rows(0, 2));
    assert_eq!(texts(&out), [["r1c0|r2c0|r3c0", "r3c1"]]);
    assert_eq!(table(&out).rows[0].cells[0].props.v_merge, VMergeRole::None);
    /* A merge that lies in the rows goes with them. */
    let inside = doc(4, 2).merge_cells(path(), 1, 0, 2, 0);
    let (out, _) = delete(&inside, TableLines::Rows(1, 2));
    assert_eq!(texts(&out), [["r0c0", "r0c1"], ["r3c0", "r3c1"]]);
}

#[test]
fn a_merged_cell_narrows_by_the_columns_that_go() {
    let merged = doc(2, 4).merge_cells(path(), 0, 1, 0, 3);
    let (out, _) = delete(&merged, TableLines::Columns(0, 2));
    assert_eq!(texts(&out), [["r0c1|r0c2|r0c3"], ["r1c3"]]);
    assert_eq!(table(&out).rows[0].cells[0].props.grid_span, 1);
}

#[test]
fn a_run_of_rows_leaves_what_deleting_them_one_by_one_leaves() {
    let source = doc(6, 3)
        .merge_cells(path(), 0, 0, 3, 0)
        .merge_cells(path(), 2, 1, 5, 1);
    for (from, to) in [(0, 1), (1, 4), (3, 5), (0, 4), (2, 2)] {
        let at_once = source.delete_rows(path(), (from, to));
        let one_by_one = (from..=to)
            .rev()
            .fold(source.clone(), |d, r| d.delete_row(path(), r));
        assert_eq!(texts(&at_once), texts(&one_by_one), "{from}..={to}");
    }
}

#[test]
fn a_large_table_loses_its_rows_in_one_copy() {
    let big = DocumentTree::from_paragraphs(["before".to_owned(), "after".to_owned()])
        .insert_table(path(), 3000, 3);
    let start = std::time::Instant::now();
    let (out, _) = delete(&big, TableLines::Rows(1, 2998));
    assert_eq!(table(&out).rows.len(), 2);
    /* 3 000 copies of the table took minutes. */
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[test]
fn review_mode_marks_every_row() {
    let source = doc(4, 2);
    let (out, caret) = source
        .delete_table_lines(&path(), TableLines::Rows(1, 2), 0, Some(REVIEW))
        .expect("recorded");
    let deleted: Vec<bool> = table(&out)
        .rows
        .iter()
        .map(|r| !r.props.revisions.is_empty())
        .collect();
    assert_eq!(deleted, [false, true, true, false]);
    assert_eq!(caret, at(1, 0, 0));
    /* All of them: the table is marked, not removed. */
    let (all, _) = source
        .delete_table_lines(&path(), TableLines::Rows(0, 3), 0, Some(REVIEW))
        .expect("recorded");
    assert!(
        table(&all)
            .rows
            .iter()
            .all(|r| !r.props.revisions.is_empty())
    );
}

#[test]
fn lines_past_the_table_change_nothing() {
    let source = doc(2, 2);
    for lines in [TableLines::Rows(2, 5), TableLines::Columns(7, 2)] {
        assert!(source.delete_table_lines(&path(), lines, 0, None).is_none());
    }
    let nowhere = BlockPath::top(0);
    assert!(
        source
            .delete_table_lines(&nowhere, TableLines::Rows(0, 0), 0, None)
            .is_none()
    );
}
