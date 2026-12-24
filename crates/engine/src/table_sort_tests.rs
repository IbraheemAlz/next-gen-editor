//! Issue #864 — sorting table rows.

use super::table_sort::{collation_key, first_number, read_date};
use super::*;

fn table_of(rows: &[&[&str]]) -> (DocumentTree, BlockPath) {
    let path = BlockPath::top(0);
    let mut doc = DocumentTree::from_text("after").insert_table(
        path.clone(),
        rows.len() as u32,
        rows[0].len() as u32,
    );
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            let at = LogicalPos::new(
                BlockPath {
                    steps: vec![
                        PathStep::Block(0),
                        PathStep::Cell {
                            row: r as u32,
                            col: c as u32,
                        },
                        PathStep::Block(0),
                    ],
                },
                0,
            );
            doc = doc.insert_text(at, text);
        }
    }
    (doc, path)
}

fn column(doc: &DocumentTree, path: &BlockPath, col: usize) -> Vec<String> {
    doc.table_at_path(path)
        .unwrap()
        .rows
        .iter()
        .map(|r| r.cells[col].blocks[0].as_paragraph().unwrap().text.clone())
        .collect()
}

fn key(column: u32, kind: SortKind) -> SortKey {
    SortKey {
        column,
        kind,
        descending: false,
    }
}

#[test]
fn rows_sort_by_text_number_and_date() {
    let (doc, path) = table_of(&[
        &["Name", "Amount", "Due"],
        &["pear", "1,200", "3/1/2027"],
        &["Apple", "90", "24 December 2026"],
        &["apple", "$ 100.5", "2026-01-05"],
    ]);
    let sort = |keys: &[SortKey]| doc.try_sort_rows(&path, (0, 3), keys, true).unwrap();
    let by_name = sort(&[key(0, SortKind::Text), key(1, SortKind::Number)]).unwrap();
    assert_eq!(
        column(&by_name, &path, 0),
        ["Name", "Apple", "apple", "pear"]
    );
    let by_amount = sort(&[SortKey {
        descending: true,
        ..key(1, SortKind::Number)
    }]);
    /* Already in that order but for the last two. */
    assert_eq!(
        column(&by_amount.unwrap(), &path, 1),
        ["Amount", "1,200", "$ 100.5", "90"]
    );
    let by_date = sort(&[key(2, SortKind::Date)]).unwrap();
    assert_eq!(
        column(&by_date, &path, 2),
        ["Due", "2026-01-05", "24 December 2026", "3/1/2027"]
    );
    /* Sorted already: no change, no undo step. */
    assert!(
        by_date
            .try_sort_rows(&path, (0, 3), &[key(2, SortKind::Date)], true)
            .unwrap()
            .is_none()
    );
}

#[test]
fn arabic_sorts_by_its_alphabet() {
    let (doc, path) = table_of(&[&["يوسف"], &["إبراهيم"], &["بَدر"], &["أحمد"], &["بدر"]]);
    let sorted = doc
        .try_sort_rows(&path, (0, 4), &[key(0, SortKind::Text)], false)
        .unwrap()
        .unwrap();
    assert_eq!(
        column(&sorted, &path, 0),
        ["إبراهيم", "أحمد", "بدر", "بَدر", "يوسف"]
    );
    assert_eq!(collation_key("مُــحَمَّد"), "محمد");
    assert_eq!(collation_key("Élan ٣"), "elan 3");
    assert_eq!(first_number("(١٬٢٥٠٫٥) ر.س"), Some(-1250.5));
    assert_eq!(first_number("n/a"), None);
    assert_eq!(read_date("٢٤ ديسمبر ٢٠٢٦"), Some((2026, 12, 24)));
    assert_eq!(read_date("12/24/26"), Some((2026, 12, 24)));
    assert_eq!(read_date("24/12/1998"), Some((1998, 12, 24)));
    assert_eq!(read_date("December 24, 2026"), Some((2026, 12, 24)));
    assert_eq!(read_date("no date"), None);
}

#[test]
fn header_rows_stay_and_merged_rows_are_refused() {
    let (doc, path) = table_of(&[&["z"], &["y"], &["b"], &["a"]]);
    let headed = doc
        .try_edit_table_props(
            &path,
            &TablePropsEdit {
                rows: Some(RowPropsEdit {
                    rows: (0, 1),
                    header: Some(true),
                    ..RowPropsEdit::default()
                }),
                ..TablePropsEdit::default()
            },
        )
        .unwrap();
    let sorted = headed
        .try_sort_rows(&path, (0, 3), &[key(0, SortKind::Text)], false)
        .unwrap()
        .unwrap();
    assert_eq!(column(&sorted, &path, 0), ["z", "y", "a", "b"]);
    let merged = doc.merge_cells(path.clone(), 1, 0, 2, 0);
    assert_eq!(
        merged
            .try_sort_rows(&path, (0, 3), &[key(0, SortKind::Text)], false)
            .unwrap_err(),
        SortRefusal::VerticalMerge
    );
    assert_eq!(
        doc.try_sort_rows(&path, (0, 3), &[key(4, SortKind::Text)], false)
            .unwrap_err(),
        SortRefusal::BadKeys
    );
}
