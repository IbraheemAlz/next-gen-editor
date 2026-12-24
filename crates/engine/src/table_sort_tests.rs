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

#[test]
fn numbers_are_read_as_people_write_them() {
    for (text, want) in [
        /* A label is no sign. */
        ("INV-001", 1.0),
        ("Item (2)", 2.0),
        ("Room - 5", 5.0),
        ("No.5", 5.0),
        ("(5", 5.0),
        ("Balance -5", -5.0),
        ("-$ 5", -5.0),
        ("$-5", -5.0),
        ("(250)", -250.0),
        ("\u{200F}-5", -5.0),
        /* A comma, a point and a space are what stands behind them. */
        (".5", 0.5),
        ("1,75", 1.75),
        ("2,5 kg", 2.5),
        ("0,125", 0.125),
        ("1,200", 1200.0),
        ("1,234,567.89", 1_234_567.89),
        ("1.234,56", 1234.56),
        ("1.234.567", 1_234_567.0),
        ("1.234", 1.234),
        ("1.2.3", 1.2),
        ("12\u{A0}500,5", 12_500.5),
        ("1'250", 1250.0),
        ("5'11", 5.0),
        ("٢٫٥", 2.5),
    ] {
        assert_eq!(first_number(text), Some(want), "{text}");
    }
}

#[test]
fn dates_are_read_without_a_year_and_in_levant_months() {
    for (text, want) in [
        ("5 Feb", (i32::MIN, 2, 5)),
        ("Dec 3", (i32::MIN, 12, 3)),
        ("February 2026", (2026, 2, 1)),
        ("5 كانون الثاني 2026", (2026, 1, 5)),
        ("٥ تشرين الأول ٢٠٢٦", (2026, 10, 5)),
        ("5 تشرين الثاني 2026", (2026, 11, 5)),
        ("كانون الأول 2026", (2026, 12, 1)),
    ] {
        assert_eq!(read_date(text), Some(want), "{text}");
    }
}

/// The column `cells` sorted as `kind`.
fn sorted(cells: &[&str], kind: SortKind) -> Vec<String> {
    let rows: Vec<&[&str]> = cells.chunks(1).collect();
    let (doc, path) = table_of(&rows);
    let last = cells.len() as u32 - 1;
    let out = doc.try_sort_rows(&path, (0, last), &[key(0, kind)], false);
    column(&out.unwrap().unwrap(), &path, 0)
}

#[test]
fn a_column_of_labels_decimals_or_days_sorts() {
    for (kind, cells, want) in [
        (
            SortKind::Number,
            ["INV-010", "INV-002", "INV-001"],
            ["INV-001", "INV-002", "INV-010"],
        ),
        (
            SortKind::Number,
            ["10", "1,75", "2,5"],
            ["1,75", "2,5", "10"],
        ),
        (
            SortKind::Date,
            ["3 Dec", "31 Jan", "5 Feb"],
            ["31 Jan", "5 Feb", "3 Dec"],
        ),
    ] {
        assert_eq!(sorted(&cells, kind), want);
    }
}

/// Review mode keeps the deleted text in the cell: "5" replaced by "7" is
/// seven, not fifty-seven.
#[test]
fn deleted_text_does_not_count() {
    let (doc, path) = table_of(&[&["57"], &["9"], &["8"]]);
    let cell = BlockPath {
        steps: vec![
            PathStep::Block(0),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
    };
    let doc = doc.tracked_delete_range(
        LogicalPos::new(cell.clone(), 0),
        LogicalPos::new(cell, 1),
        "A".to_owned(),
        "2026-12-24T00:00:00Z".to_owned(),
    );
    assert_eq!(column(&doc, &path, 0), ["57", "9", "8"], "still there");
    let out = doc
        .try_sort_rows(&path, (0, 2), &[key(0, SortKind::Number)], false)
        .unwrap()
        .unwrap();
    assert_eq!(column(&out, &path, 0), ["57", "8", "9"]);
}

/// A comment goes with its row; one over several rows covers them wherever
/// they went, never nothing.
#[test]
fn a_comment_covers_its_rows_after_the_sort() {
    let (mut doc, path) = table_of(&[&["cc", "3"], &["aa", "1"], &["bb", "2"], &["dd", "4"]]);
    let at = |row: u32, col: u32, offset: u32| {
        let mut steps = path.steps.clone();
        steps.extend([PathStep::Cell { row, col }, PathStep::Block(0)]);
        LogicalPos::new(BlockPath { steps }, offset)
    };
    let below = LogicalPos::new(BlockPath::top(1), 3);
    let comment = |id, start, end| CommentRange { id, start, end };
    doc.comment_ranges = vec![
        comment(1, at(2, 0, 1), at(2, 1, 1)),
        comment(2, at(0, 0, 1), at(1, 0, 1)),
        comment(3, at(1, 0, 1), at(2, 0, 1)),
        comment(4, at(1, 1, 0), below.clone()),
    ]
    .into();
    let out = doc
        .try_sort_rows(&path, (0, 3), &[key(0, SortKind::Text)], false)
        .unwrap()
        .unwrap();
    assert_eq!(column(&out, &path, 0), ["aa", "bb", "cc", "dd"]);
    let got: Vec<_> = out
        .comment_ranges
        .iter()
        .map(|r| (r.start.clone(), r.end.clone()))
        .collect();
    /* Its own row; "cc" and "aa" changed places, so from the start of the
    one to the end of the other; two that kept their order; and one that
    goes on behind the table. */
    assert_eq!(got[0], (at(1, 0, 1), at(1, 1, 1)));
    assert_eq!(got[1], (at(0, 0, 0), at(2, 1, 1)));
    assert_eq!(got[2], (at(0, 0, 1), at(1, 0, 1)));
    assert_eq!(got[3], (at(0, 1, 0), below));
}

/// A content control around the second and the third row holds the second
/// and the third row afterwards; one around a single row goes with it.
#[test]
fn a_control_around_several_rows_stays_in_place() {
    let (doc, path) = table_of(&[&["d"], &["c"], &["b"], &["a"]]);
    let open = |id| BodyFragment::Open {
        id,
        open_xml: b"<w:sdt><w:sdtContent>".to_vec(),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    };
    let close = |id| BodyFragment::Close { id };
    let around = |before, after| {
        Some(Box::new(RowSourceMarkup {
            body_xml: Some(Box::new(BodyPassthrough {
                before,
                after,
                placeholders: Vec::new(),
            })),
            ..RowSourceMarkup::default()
        }))
    };
    let doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.rows[1].source_markup = around(vec![open(1), open(2)], vec![close(2)]);
            t.rows[2].source_markup = around(vec![], vec![close(1)]);
            true
        })
        .unwrap();
    let sorted = doc
        .try_sort_rows(&path, (0, 3), &[key(0, SortKind::Text)], false)
        .unwrap()
        .unwrap();
    assert_eq!(column(&sorted, &path, 0), ["a", "b", "c", "d"]);
    let markup: Vec<BodyPassthrough> = sorted
        .table_at_path(&path)
        .unwrap()
        .rows
        .iter()
        .map(|r| {
            let around = r.source_markup.as_deref().and_then(|m| m.body_xml.clone());
            *around.unwrap_or_default()
        })
        .collect();
    let of = |before, after| BodyPassthrough {
        before,
        after,
        placeholders: Vec::new(),
    };
    assert_eq!(
        markup,
        [
            of(vec![], vec![]),
            of(vec![open(1)], vec![]),
            of(vec![open(2)], vec![close(2), close(1)]),
            of(vec![], vec![]),
        ]
    );
}
