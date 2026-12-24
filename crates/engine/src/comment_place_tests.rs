//! Issue #692 — the number of a new comment, and where a comment goes whose
//! paragraph is gone.

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, Table, TableCell, TableRow,
    check_text_offsets,
};

fn commented(doc: &DocumentTree, start: LogicalPos, end: LogicalPos) -> DocumentTree {
    let (text, author) = ("why?".into(), "A".into());
    doc.insert_comment(start, end, text, author, String::new())
        .0
}

fn text(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Paragraph::default()
    })
}

/// A table of one column, a row for each list of blocks.
fn table(rows: Vec<Vec<Block>>) -> Block {
    let row = |blocks| TableRow {
        cells: vec![TableCell {
            blocks,
            ..TableCell::default()
        }],
        ..TableRow::default()
    };
    Block::Table(Table {
        grid: vec![2000],
        rows: rows.into_iter().map(row).collect(),
        ..Table::default()
    })
}

fn document(blocks: Vec<Block>) -> DocumentTree {
    DocumentTree {
        blocks: blocks.into_iter().collect(),
        ..DocumentTree::default()
    }
}

/// The paragraph `row` of the table at `table`, its block `block`.
fn in_cell(table: &BlockPath, row: u32, block: u32) -> BlockPath {
    let cell = table.clone().push(PathStep::Cell { row, col: 0 });
    cell.push(PathStep::Block(block))
}

/// Where the one comment stands: the text of its paragraph and the offset;
/// it must be a paragraph and a place in it.
fn place(doc: &DocumentTree) -> (String, u32) {
    check_text_offsets(doc).expect("the comment stands in a paragraph");
    let r = &doc.comment_ranges[0];
    assert_eq!(r.start, r.end, "its text is gone");
    let paragraph = doc.paragraph_at_path(&r.start.path).unwrap();
    (paragraph.text.clone(), r.start.offset)
}

#[test]
fn a_new_comment_never_takes_a_number_that_is_there() {
    let signed = i32::MAX as u32;
    let cases: [(&[u32], u32); 7] = [
        (&[], 1),
        (&[0], 1),
        (&[1, 7, 3], 8),
        (&[1, u32::MAX], 2),
        (&[2, signed], 1),
        (&[1, 2, 4, signed, u32::MAX], 3),
        (&[signed - 1], signed),
    ];
    for (there, next) in cases {
        let mut doc = DocumentTree::from_text("alpha beta");
        for id in there {
            doc.comment_defs.insert(*id, Default::default());
        }
        assert_eq!(doc.next_comment_id(), next, "{there:?}");
        /* The number of a deleted one counts as well, whoever knows it. */
        let mut gone = DocumentTree::from_text("alpha beta");
        gone.deleted_comments.extend(there.iter().copied());
        assert_eq!(gone.next_comment_id(), next, "{there:?} deleted");
    }
    let mut doc = DocumentTree::from_text("alpha beta");
    let old = crate::CommentDef {
        author: "B".into(),
        ..Default::default()
    };
    doc.comment_defs.insert(u32::MAX, old);
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let doc = commented(&doc, at(0), at(5));
    assert_eq!(doc.comment_defs.len(), 2);
    assert_eq!(doc.comment_defs[&u32::MAX].author, "B");
}

/// The table with the comment goes, another table stands behind it.
#[test]
fn beside_a_table_it_goes_into_its_first_cell() {
    let two = document(vec![
        table(vec![vec![text("one")]]),
        table(vec![vec![text("two")], vec![text("three")]]),
        text("end"),
    ]);
    let first = BlockPath::top(0);
    let at = |offset| LogicalPos::new(in_cell(&first, 0, 0), offset);
    let doc = commented(&two, at(0), at(3));
    assert_eq!(
        place(&doc.delete_table(first.clone())),
        ("two".to_owned(), 0)
    );
    /* All its rows accepted as deleted: the same place. */
    let mut doc = doc;
    assert!(doc.remove_table_rows(&first, &[0]));
    assert_eq!(place(&doc), ("two".to_owned(), 0));
}

/// With nothing behind it, the end of the last paragraph before it.
#[test]
fn behind_a_table_it_goes_to_the_end_of_its_last_cell() {
    let two = document(vec![
        table(vec![vec![text("one")], vec![text("two")]]),
        table(vec![vec![text("three")]]),
    ]);
    let second = BlockPath::top(1);
    let at = |offset| LogicalPos::new(in_cell(&second, 0, 0), offset);
    let mut doc = commented(&two, at(0), at(5));
    assert!(doc.remove_table_rows(&second, &[0]));
    assert_eq!(place(&doc), ("two".to_owned(), 3));
}

/// A row goes, and the cell the comment moves to holds a table first.
#[test]
fn a_cell_that_begins_with_a_table_is_entered() {
    let inner = table(vec![vec![text("inner")]]);
    let blocks = vec![
        table(vec![vec![text("one")], vec![inner, text("after")]]),
        text("end"),
    ];
    let outer = BlockPath::top(0);
    let at = |offset| LogicalPos::new(in_cell(&outer, 0, 0), offset);
    let doc = commented(&document(blocks), at(0), at(3));
    assert_eq!(
        place(&doc.delete_row(outer.clone(), 0)),
        ("inner".to_owned(), 0)
    );
}

/// An emptied paragraph above a table goes.
#[test]
fn from_a_paragraph_above_a_table_it_goes_into_the_table() {
    let blocks = vec![text(""), table(vec![vec![text("one")]]), text("end")];
    let at = LogicalPos::new(BlockPath::top(0), 0);
    let doc = commented(&document(blocks), at.clone(), at.clone());
    let (doc, _) = doc
        .remove_empty_paragraph_above_table(&at.path, None)
        .expect("it is empty and above a table");
    assert_eq!(place(&doc), ("one".to_owned(), 0));
}

/// A paragraph replaced by a table, and one replaced by a shorter text of
/// letters of several bytes.
#[test]
fn a_replacement_is_entered_and_never_cut_in_a_letter() {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let before = document(vec![text("alpha"), text("end")]);
    let mut doc = commented(&before, at(5), at(5));
    doc.blocks.set(0, table(vec![vec![text("one")]]));
    doc.remap_block_splice(&[], 0, 1, 1);
    assert_eq!(place(&doc), ("one".to_owned(), 0));

    let mut doc = commented(&before, at(3), at(3));
    doc.blocks.set(0, text("سلام"));
    doc.remap_block_splice(&[], 0, 1, 1);
    assert_eq!(place(&doc), ("سلام".to_owned(), 2));
}
