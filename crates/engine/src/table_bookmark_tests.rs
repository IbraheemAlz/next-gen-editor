//! A bookmark over rows or columns of a table is one after every edit of
//! them, around what is left: both its ends, in their order.

use super::table_sort::{SortKey, SortKind};
use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, PathStep, ReviewStamp, StoryRef, Table, TableLines,
};

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "A",
    date: "2026-12-24T00:00:00Z",
};

fn path() -> BlockPath {
    BlockPath::top(1)
}

fn at(row: u32, col: u32, offset: u32) -> LogicalPos {
    let cell = path().push(PathStep::Cell { row, col });
    LogicalPos::new(cell.push(PathStep::Block(0)), offset)
}

fn outside(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `before`, a table whose cell (r, c) reads `r{r}c{c}`, `after`; the
/// bookmark "m" from `start` to `end`.
fn doc((rows, cols): (u32, u32), start: LogicalPos, end: LogicalPos) -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["before".to_owned(), "after".to_owned()])
        .insert_table(path(), rows, cols);
    for r in 0..rows {
        for c in 0..cols {
            doc = doc.insert_text(at(r, c, 0), &format!("r{r}c{c}"));
        }
    }
    let doc = doc.with_bookmark(&StoryRef::body(), "m", &start, &end);
    doc.expect("a bookmark")
}

/// How many bookmark elements the paragraphs of `blocks` hold.
fn elements<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> usize {
    let of = |b: &Block| match b {
        Block::Paragraph(p) => {
            let markers = p.source_markup.iter().flat_map(|m| &m.markers);
            let is_bookmark = |xml: &[u8]| xml.windows(11).any(|w| w == b"<w:bookmark");
            markers.filter(|m| is_bookmark(&m.xml)).count()
        }
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            cells.map(|c| elements(&c.blocks)).sum()
        }
    };
    blocks.into_iter().map(of).sum()
}

/// Where "m" is: both ends of it, or nothing of it at all.
fn mark(doc: &DocumentTree) -> Option<(LogicalPos, LogicalPos)> {
    let found = doc.bookmark("m").map(|(_, b)| (b.start, b.end));
    let expected = if found.is_some() { 2 } else { 0 };
    assert_eq!(elements(&doc.blocks), expected, "ends of {found:?}");
    found
}

fn delete(doc: &DocumentTree, lines: TableLines) -> DocumentTree {
    let done = doc.delete_table_lines(&path(), lines, 0, None);
    done.expect("deleted").0
}

#[test]
fn it_covers_its_rows_after_a_sort() {
    let sort = |doc: &DocumentTree| {
        let key = SortKey {
            column: 0,
            kind: SortKind::Text,
            descending: true,
        };
        let sorted = doc.try_sort_rows(&path(), (0, 3), &[key], false);
        sorted.expect("allowed").expect("another order")
    };
    /* Rows 1 and 2 of four are rows 2 and 1 afterwards. */
    let over = doc((4, 2), at(1, 0, 1), at(2, 1, 2));
    assert_eq!(mark(&sort(&over)), Some((at(1, 0, 0), at(2, 1, 4))));
    /* Inside one row it goes along with it, as it is. */
    let inside = doc((4, 2), at(3, 0, 1), at(3, 1, 2));
    assert_eq!(mark(&sort(&inside)), Some((at(0, 0, 1), at(0, 1, 2))));
    /* From the text in front of the table: its end goes with its row. */
    let into = doc((4, 2), outside(0, 3), at(0, 1, 2));
    assert_eq!(mark(&sort(&into)), Some((outside(0, 3), at(3, 1, 2))));
}

#[test]
fn it_goes_around_the_rows_that_are_left() {
    let over = doc((4, 2), at(1, 0, 1), at(3, 1, 2));
    let rows = |a, b| delete(&over, TableLines::Rows(a, b));
    assert_eq!(mark(&rows(0, 0)), Some((at(0, 0, 1), at(2, 1, 2))));
    assert_eq!(mark(&rows(1, 1)), Some((at(1, 0, 0), at(2, 1, 2))));
    assert_eq!(mark(&rows(2, 2)), Some((at(1, 0, 1), at(2, 1, 2))));
    assert_eq!(mark(&rows(3, 3)), Some((at(1, 0, 1), at(2, 1, 4))));
    assert_eq!(mark(&rows(0, 2)), Some((at(0, 0, 0), at(0, 1, 2))));
    /* Nothing of it is left. */
    assert_eq!(mark(&rows(1, 3)), None);
    /* From before the table, or to behind it. */
    let into = doc((3, 2), outside(0, 3), at(0, 1, 2));
    let into = delete(&into, TableLines::Rows(0, 0));
    assert_eq!(mark(&into), Some((outside(0, 3), outside(0, 6))));
    let out_of = doc((3, 2), at(2, 0, 1), outside(2, 2));
    let out_of = delete(&out_of, TableLines::Rows(2, 2));
    assert_eq!(mark(&out_of), Some((outside(2, 0), outside(2, 2))));
}

#[test]
fn it_goes_around_the_columns_that_are_left() {
    let over = doc((2, 4), at(0, 1, 1), at(1, 2, 2));
    let columns = |a, b| delete(&over, TableLines::Columns(a, b));
    assert_eq!(mark(&columns(0, 0)), Some((at(0, 0, 1), at(1, 1, 2))));
    assert_eq!(mark(&columns(1, 1)), Some((at(0, 1, 0), at(1, 1, 2))));
    assert_eq!(mark(&columns(2, 2)), Some((at(0, 1, 1), at(1, 1, 4))));
    assert_eq!(mark(&columns(1, 2)), Some((at(0, 1, 0), at(1, 0, 4))));
    let one = doc((1, 3), at(0, 1, 0), at(0, 1, 4));
    assert_eq!(mark(&delete(&one, TableLines::Columns(1, 1))), None);
}

#[test]
fn a_merged_cell_that_stays_keeps_it() {
    let over = doc((3, 2), at(0, 0, 1), at(2, 1, 2));
    let merged = over.merge_cells(path(), 0, 0, 1, 0);
    let out = delete(&merged, TableLines::Rows(0, 0));
    assert_eq!(mark(&out), Some((at(0, 0, 1), at(1, 1, 2))));
}

#[test]
fn it_closes_up_where_a_whole_table_was() {
    let into = doc((2, 2), outside(0, 3), at(1, 0, 2));
    let gone = into.delete_table(path());
    assert_eq!(mark(&gone), Some((outside(0, 3), outside(1, 0))));
    let inside = doc((2, 2), at(0, 0, 0), at(1, 0, 2));
    assert_eq!(mark(&inside.delete_table(path())), None);
}

#[test]
fn it_goes_around_the_rows_whose_deletion_is_accepted() {
    let over = doc((4, 2), at(1, 0, 1), at(3, 1, 2));
    let accepted = |(from, to)| {
        let out = over.tracked_delete_rows(path(), (from, to), REVIEW.author, REVIEW.date);
        assert_eq!(mark(&out), mark(&over));
        assert_eq!(mark(&out.resolve_all_revisions(false)), mark(&over));
        mark(&out.resolve_all_revisions(true))
    };
    assert_eq!(accepted((1, 1)), Some((at(1, 0, 0), at(2, 1, 2))));
    assert_eq!(accepted((3, 3)), Some((at(1, 0, 1), at(2, 1, 4))));
    assert_eq!(accepted((1, 3)), None);
    let into = doc((2, 2), outside(0, 3), at(1, 0, 2));
    let into = into.tracked_delete_rows(path(), (0, 1), REVIEW.author, REVIEW.date);
    let into = into.resolve_all_revisions(true);
    assert_eq!(mark(&into), Some((outside(0, 3), outside(1, 0))));
}

#[test]
fn it_goes_around_the_text_pasted_over_its_first_and_last_cell() {
    let copied = |rows, cols| -> Table {
        let nothing = outside(0, 0);
        let source = doc((rows, cols), nothing.clone(), nothing);
        source.table_at_path(&path()).expect("the table").clone()
    };
    let paste = |doc: &DocumentTree, to, source: &Table| {
        let pasted = doc.paste_cells(&path(), to, source, None);
        pasted.expect("pasted").0
    };
    let over = doc((3, 2), at(0, 1, 2), at(2, 0, 2));
    assert_eq!(
        mark(&paste(&over, (0, 1), &copied(1, 1))),
        Some((at(0, 1, 0), at(2, 0, 2)))
    );
    assert_eq!(
        mark(&paste(&over, (2, 0), &copied(1, 1))),
        Some((at(0, 1, 2), at(2, 0, 4)))
    );
    assert_eq!(
        mark(&paste(&over, (0, 0), &copied(3, 2))),
        Some((at(0, 1, 0), at(2, 0, 4)))
    );
    let inside = doc((2, 2), at(0, 1, 1), at(0, 1, 3));
    assert_eq!(mark(&paste(&inside, (0, 1), &copied(1, 1))), None);
    /* Two rows are merged into one cell by the paste. */
    let one = copied(2, 1).clone();
    let mut merged = doc((3, 2), at(0, 0, 2), at(1, 0, 2));
    merged = merged.merge_cells(path(), 0, 1, 1, 1);
    assert_eq!(
        mark(&paste(&merged, (0, 0), &one)),
        Some((at(0, 0, 0), at(1, 0, 4)))
    );
}
