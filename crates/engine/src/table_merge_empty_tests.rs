//! Issue #1460 — empty cells merged with others bring no empty lines along. The first
//! row of a new table made one cell for a heading was as many lines high as
//! the table has columns.

use crate::{Block, BlockPath, DocumentTree, LogicalPos, PathStep, StoryRef};

fn path() -> BlockPath {
    BlockPath::top(1)
}

fn at(row: u32, col: u32, block: u32, offset: u32) -> LogicalPos {
    let cell = path().push(PathStep::Cell { row, col });
    LogicalPos::new(cell.push(PathStep::Block(block)), offset)
}

/// A table whose cells hold `rows`, between two paragraphs.
fn doc<const N: usize>(rows: &[[&str; N]]) -> DocumentTree {
    let around = ["before".to_owned(), "after".to_owned()];
    let doc = DocumentTree::from_paragraphs(around);
    let mut doc = doc.insert_table(path(), rows.len() as u32, N as u32);
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
            doc = doc.insert_text(at(r as u32, c as u32, 0, 0), text);
        }
    }
    doc
}

/// The paragraphs of the first cell of the first row.
fn merged(doc: &DocumentTree) -> Vec<String> {
    let table = doc.blocks[1].as_table().expect("the table");
    let blocks = table.rows[0].cells[0].blocks.iter();
    let text = |b: &Block| b.as_paragraph().expect("a paragraph").text.clone();
    blocks.map(text).collect()
}

#[test]
fn an_empty_cell_brings_no_line_along() {
    for (row, lines) in [
        (["", "", "", ""], vec![""]),
        (["A", "", "", ""], vec!["A"]),
        (["A", "", "C", ""], vec!["A", "C"]),
        /* The first cell keeps its own line (Word for the web, 2026-12-25). */
        (["", "B", "", "D"], vec!["", "B", "D"]),
        (["", "", "", "D"], vec!["", "D"]),
        (["A", "B", "C", "D"], vec!["A", "B", "C", "D"]),
    ] {
        let doc = doc(&[row, ["x", "", "", ""]]).merge_cells(path(), 0, 0, 0, 3);
        assert_eq!(merged(&doc), lines, "{row:?}");
        assert_eq!(doc.table_shape_defects(), 0);
    }
    /* Over rows as well as columns. */
    let doc = doc(&[["", ""], ["", "deep"], ["", ""]]).merge_cells(path(), 0, 0, 2, 1);
    assert_eq!(merged(&doc), ["", "deep"]);
}

/// What stands on the text of a merged cell stays on it, and a bookmark on an
/// empty cell is not lost.
#[test]
fn marks_stay_on_their_text() {
    let doc = doc(&[["", "", "words"]]);
    let marked = |from: LogicalPos, to: LogicalPos| {
        let doc = doc.with_bookmark(&StoryRef::body(), "m", &from, &to);
        doc.expect("a bookmark").merge_cells(path(), 0, 0, 0, 2)
    };
    let on_words = marked(at(0, 2, 0, 0), at(0, 2, 0, 5));
    assert_eq!(merged(&on_words), ["", "words"]);
    let (_, found) = on_words.bookmark("m").expect("the bookmark");
    assert_eq!((found.start, found.end), (at(0, 0, 1, 0), at(0, 0, 1, 5)));

    let on_nothing = marked(at(0, 1, 0, 0), at(0, 1, 0, 0));
    assert!(on_nothing.bookmark("m").is_some());
    assert_eq!(
        merged(&on_nothing).last().map(String::as_str),
        Some("words")
    );
}
