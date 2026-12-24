//! Issue #1045 — which locks are in the way of which change.

use super::*;
use crate::{
    Block, BodyFragment, BodyPassthrough, CellSourceMarkup, MarkerRole, Paragraph, RowSourceMarkup,
    SourceMarker, SourceMarkup, TableCell,
};

const CONTENT: &str = r#"<w:lock w:val="contentLocked"/>"#;
const CONTROL: &str = r#"<w:lock w:val="sdtLocked"/>"#;
const GROUP: &str = "<w:group/>";
const FREE: &str = r#"<w:alias w:val="free"/>"#;

const LOCKED: Option<ControlRefusal> = Some(ControlRefusal::ContentLocked);
const STAYS: Option<ControlRefusal> = Some(ControlRefusal::ControlLocked);

fn open(id: u32, inner: &str) -> BodyFragment {
    BodyFragment::Open {
        id,
        open_xml: format!("<w:sdt><w:sdtPr>{inner}</w:sdtPr><w:sdtContent>").into_bytes(),
        close_xml: b"</w:sdtContent></w:sdt>".to_vec(),
    }
}

/// `bx` with the start of control `id` in front and, when `close`, its end.
fn wrap(bx: &mut Option<Box<BodyPassthrough>>, id: u32, inner: Option<&str>, close: bool) {
    let bx = bx.get_or_insert_default();
    if let Some(inner) = inner {
        bx.before.insert(0, open(id, inner));
    }
    if close {
        bx.after.push(BodyFragment::Close { id });
    }
}

fn para(text: &str) -> Paragraph {
    Paragraph {
        text: text.to_owned(),
        ..Paragraph::default()
    }
}

/// `text` with a control around the bytes `[s, e)`.
fn inline(text: &str, s: u32, e: u32, inner: &str) -> Paragraph {
    let marker = |at, role, xml: Vec<u8>| SourceMarker {
        at,
        xml,
        role,
        ..SourceMarker::default()
    };
    let close = b"</w:sdtContent></w:sdt>".to_vec();
    let head = format!("<w:sdt><w:sdtPr>{inner}</w:sdtPr><w:sdtContent>").into_bytes();
    let markers = vec![
        marker(
            s,
            MarkerRole::Open {
                id: 90,
                close_xml: close.clone(),
            },
            head,
        ),
        marker(e, MarkerRole::Close { id: 90 }, close),
    ];
    Paragraph {
        source_markup: Some(Box::new(SourceMarkup {
            text_len: text.len() as u32,
            markers,
            ..SourceMarkup::default()
        })),
        ..para(text)
    }
}

/// Three rows of three cells, `a1` to `c3`.
fn table() -> Table {
    let cell = |r: usize, c: usize| TableCell {
        blocks: vec![Block::Paragraph(para(&format!(
            "{}{}",
            ["a", "b", "c"][r],
            c + 1
        )))],
        ..TableCell::default()
    };
    Table {
        grid: vec![2000; 3],
        rows: (0..3)
            .map(|r| TableRow {
                cells: (0..3).map(|c| cell(r, c)).collect(),
                ..TableRow::default()
            })
            .collect(),
        ..Table::default()
    }
}

fn row_control(t: &mut Table, from: usize, to: usize, inner: &str) {
    for r in from..=to {
        let m: &mut RowSourceMarkup = t.rows[r].source_markup.get_or_insert_default();
        let id = 10 + from as u32;
        wrap(&mut m.body_xml, id, (r == from).then_some(inner), r == to);
    }
}

fn cell_control(t: &mut Table, row: usize, cell: usize, inner: &str) {
    let m: &mut CellSourceMarkup = t.rows[row].cells[cell]
        .source_markup
        .get_or_insert_default();
    wrap(&mut m.body_xml, 40 + cell as u32, Some(inner), true);
}

fn tree(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    d.blocks = blocks.into_iter().collect();
    d
}

/// A paragraph, the table, a paragraph.
fn doc(t: Table) -> DocumentTree {
    tree(vec![
        Block::Paragraph(para("before")),
        Block::Table(t),
        Block::Paragraph(para("behind")),
    ])
}

fn touch(d: &DocumentTree, change: TableTouch) -> Option<ControlRefusal> {
    d.lock_refusal(Touch::Table(&BlockPath::top(1), change))
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> GridRect {
    GridRect {
        top,
        left,
        bottom,
        right,
    }
}

/// Every change of a table, by name.
fn changes() -> [(&'static str, TableTouch); 14] {
    use TableTouch as C;
    [
        ("properties", C::Properties),
        ("widths", C::Widths),
        ("row a", C::Rows(0, 0)),
        ("row b", C::Rows(1, 1)),
        ("sort", C::RowsMoved(0, 2)),
        ("insert above b", C::RowInserted(1)),
        ("insert below b", C::RowInserted(2)),
        ("delete b", C::RowsGone(1, 1)),
        ("insert at 2", C::ColumnInserted(1)),
        ("delete 2", C::ColumnsGone(1, 1)),
        ("cell a1", C::Cells(rect(0, 0, 0, 0))),
        ("cell b2", C::Cells(rect(1, 1, 1, 1))),
        ("merge b2 b3", C::CellsMerged(rect(1, 2, 1, 1))),
        ("delete", C::Gone),
    ]
}

fn refused(d: &DocumentTree) -> Vec<(&'static str, ControlRefusal)> {
    changes()
        .into_iter()
        .filter_map(|(name, change)| Some((name, touch(d, change)?)))
        .collect()
}

fn names(d: &DocumentTree, why: ControlRefusal) -> Vec<&'static str> {
    refused(d)
        .into_iter()
        .filter(|(_, w)| *w == why)
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn a_free_table_and_a_free_control_refuse_nothing() {
    assert!(refused(&doc(table())).is_empty());
    let mut t = table();
    row_control(&mut t, 1, 1, FREE);
    cell_control(&mut t, 1, 1, FREE);
    assert!(refused(&doc(t)).is_empty());
}

/// Around the table: everything about it is content. Around the table and
/// more: `sdtLocked` lets the table go, alone it would take the control.
#[test]
fn a_control_around_the_table_holds_all_of_it() {
    let around = |inner: &str, more: bool| {
        let mut d = doc(table());
        let mut blocks: Vec<Block> = d.blocks.iter().cloned().collect();
        let Block::Table(t) = &mut blocks[1] else {
            unreachable!()
        };
        wrap(&mut t.body_xml, 5, Some(inner), !more);
        if more {
            let Block::Paragraph(p) = &mut blocks[2] else {
                unreachable!()
            };
            wrap(&mut p.body_xml, 5, None, true);
        }
        d.blocks = blocks.into_iter().collect();
        d
    };
    let all: Vec<&str> = changes().iter().map(|c| c.0).collect();
    for more in [false, true] {
        let d = around(CONTENT, more);
        assert_eq!(names(&d, ControlRefusal::ContentLocked), all, "{more}");
        assert_eq!(
            touch(&d, TableTouch::RowsGone(9, 9)),
            LOCKED,
            "a row that is not there is no way in"
        );
    }
    assert_eq!(
        names(&around(CONTROL, false), ControlRefusal::ControlLocked),
        ["delete"]
    );
    assert!(refused(&around(CONTROL, true)).is_empty());
}

#[test]
fn a_control_around_rows_holds_them_and_what_is_between_them() {
    let mut t = table();
    row_control(&mut t, 1, 1, CONTENT);
    assert_eq!(
        names(&doc(t), ControlRefusal::ContentLocked),
        [
            "widths",
            "row b",
            "delete b",
            "insert at 2",
            "delete 2",
            "cell b2",
            "merge b2 b3"
        ],
        "a new row beside it, another row and the table's own look are free"
    );
    let mut t = table();
    row_control(&mut t, 0, 1, CONTENT);
    let d = doc(t);
    assert_eq!(touch(&d, TableTouch::RowInserted(0)), None);
    assert_eq!(touch(&d, TableTouch::RowInserted(1)), LOCKED);
    assert_eq!(touch(&d, TableTouch::RowInserted(2)), None);
    assert_eq!(touch(&d, TableTouch::RowsMoved(0, 2)), LOCKED);
    assert_eq!(touch(&d, TableTouch::RowsMoved(2, 2)), None);
    assert_eq!(touch(&d, TableTouch::Gone), None, "it goes with the table");

    let mut t = table();
    row_control(&mut t, 1, 1, CONTROL);
    assert_eq!(
        names(&doc(t), ControlRefusal::ControlLocked),
        ["delete b", "delete"]
    );
    let mut t = table();
    row_control(&mut t, 0, 1, CONTROL);
    let d = doc(t);
    assert_eq!(
        touch(&d, TableTouch::RowsGone(1, 1)),
        None,
        "the other row keeps it"
    );
    assert_eq!(touch(&d, TableTouch::Gone), STAYS);
}

#[test]
fn a_control_around_a_cell_holds_the_cell() {
    let mut t = table();
    cell_control(&mut t, 1, 1, CONTENT);
    let d = doc(t);
    assert_eq!(
        names(&d, ControlRefusal::ContentLocked),
        [
            "widths",
            "insert at 2",
            "delete 2",
            "cell b2",
            "merge b2 b3"
        ]
    );
    let mut t = table();
    cell_control(&mut t, 1, 1, CONTROL);
    let d = doc(t);
    assert_eq!(
        names(&d, ControlRefusal::ControlLocked),
        ["delete b", "delete 2", "merge b2 b3", "delete"]
    );
}

/// What stands in a cell keeps nobody from changing the table around it, but
/// a control that must stay does not go with its row.
#[test]
fn a_control_in_a_cell_goes_with_the_cell_unless_it_must_stay() {
    let with = |inner: &str| {
        let mut t = table();
        t.rows[1].cells[1].blocks = vec![Block::Paragraph(inline("a word", 2, 6, inner))];
        doc(t)
    };
    assert!(refused(&with(CONTENT)).is_empty());
    assert_eq!(
        names(&with(CONTROL), ControlRefusal::ControlLocked),
        ["delete b", "delete 2", "delete"]
    );
    let mut one_row = table();
    one_row.rows.truncate(1);
    one_row.rows[0].cells[0].blocks = vec![Block::Paragraph(inline("a word", 2, 6, CONTROL))];
    assert_eq!(
        touch(&doc(one_row), TableTouch::RowsGone(0, 0)),
        STAYS,
        "a table that loses its last row is gone"
    );
}

/// A group is fixed; a free control in it is not.
#[test]
fn a_free_control_in_a_group_is_free() {
    let mut t = table();
    row_control(&mut t, 1, 1, FREE);
    wrap(&mut t.body_xml, 5, Some(GROUP), true);
    let d = doc(t);
    assert_eq!(touch(&d, TableTouch::Cells(rect(1, 0, 1, 2))), None);
    assert_eq!(touch(&d, TableTouch::Cells(rect(0, 0, 1, 2))), LOCKED);
    assert_eq!(touch(&d, TableTouch::Rows(1, 1)), None);
    assert_eq!(touch(&d, TableTouch::Properties), LOCKED);

    let mut p = inline("name here", 5, 9, FREE);
    wrap(&mut p.body_xml, 5, Some(GROUP), true);
    let d = tree(vec![Block::Paragraph(p)]);
    let at = |lo, hi| {
        [RangeTarget {
            path: BlockPath::top(0),
            lo,
            hi,
            mark: false,
        }]
    };
    assert_eq!(d.lock_refusal(Touch::Characters(&at(5, 9))), None);
    assert_eq!(d.lock_refusal(Touch::Characters(&at(4, 9))), LOCKED);
    assert_eq!(
        d.lock_refusal(Touch::Paragraphs(&at(6, 6))),
        LOCKED,
        "the paragraph is the group's"
    );
    let free = d.content_controls().remove(1);
    assert!(!d.content_is_locked(&free));
    let group = d.content_controls().remove(0);
    assert!(d.content_is_locked(&group));
}

/// A control inside a line holds its characters; one around paragraphs holds
/// the paragraphs.
#[test]
fn formatting_meets_the_control_it_reaches() {
    let t = |block: u32, lo: u32, hi: u32, mark: bool| RangeTarget {
        path: BlockPath::top(block),
        lo,
        hi,
        mark,
    };
    let mut held = para("held");
    wrap(&mut held.body_xml, 5, Some(CONTENT), true);
    let d = tree(vec![
        Block::Paragraph(inline("in a line", 3, 4, CONTENT)),
        Block::Paragraph(held),
        Block::Paragraph(para("free")),
    ]);
    let chars = |t: &[RangeTarget]| d.lock_refusal(Touch::Characters(t));
    let paras = |t: &[RangeTarget]| d.lock_refusal(Touch::Paragraphs(t));
    assert_eq!(chars(&[t(0, 0, 3, false)]), None, "up to its edge");
    assert_eq!(chars(&[t(0, 0, 4, false)]), LOCKED);
    assert_eq!(chars(&[t(0, 4, 9, true)]), None);
    assert_eq!(chars(&[t(0, 0, 9, true), t(1, 0, 4, true)]), LOCKED);
    assert_eq!(chars(&[t(1, 4, 4, true)]), LOCKED, "its mark");
    assert_eq!(chars(&[t(1, 2, 2, false)]), None, "nothing is covered");
    assert_eq!(chars(&[t(2, 0, 4, true)]), None);

    assert_eq!(paras(&[t(0, 1, 1, false)]), None, "beside it in the line");
    assert_eq!(paras(&[t(0, 3, 3, false)]), None, "at its edge");
    assert_eq!(paras(&[t(0, 0, 9, false)]), LOCKED);
    assert_eq!(paras(&[t(1, 0, 0, false)]), LOCKED);
    assert_eq!(paras(&[t(2, 0, 0, false)]), None);
}

/// The lock of a control further out counts, and a caret strictly in a
/// one-letter control is in it.
#[test]
fn the_lock_of_an_outer_control_counts() {
    let mut p = inline("name here", 5, 9, FREE);
    wrap(&mut p.body_xml, 5, Some(CONTENT), true);
    let d = tree(vec![Block::Paragraph(p)]);
    let all = d.content_controls();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|c| d.content_is_locked(c)));
    let caret = [RangeTarget {
        path: BlockPath::top(0),
        lo: 7,
        hi: 7,
        mark: false,
    }];
    assert_eq!(d.lock_refusal(Touch::Paragraphs(&caret)), LOCKED);
}

/// Between two blocks of a control is in it; in front of its first one and
/// behind its last one is not, unless the control is around the whole cell.
#[test]
fn a_gap_is_locked_when_one_control_is_around_both_sides() {
    let gaps = |d: &DocumentTree, container: &[PathStep], n: u32| -> Vec<u32> {
        (0..=n)
            .filter(|&k| d.gap_is_locked(&crate::block_path_in(container, k)))
            .collect()
    };
    let lines = |inner: &str| {
        let mut p: Vec<Paragraph> = ["one", "two", "three"].map(para).to_vec();
        wrap(&mut p[0].body_xml, 5, Some(inner), false);
        wrap(&mut p[1].body_xml, 5, None, true);
        p.into_iter().map(Block::Paragraph).collect::<Vec<_>>()
    };
    assert_eq!(gaps(&tree(lines(CONTENT)), &[], 3), [1]);
    assert!(gaps(&tree(lines(CONTROL)), &[], 3).is_empty());
    /* Two controls that meet: what comes between them is in neither. */
    let mut two = lines(CONTENT);
    two.extend(lines(CONTENT));
    two.remove(2);
    assert_eq!(gaps(&tree(two), &[], 5), [1, 3]);

    let cell = |inner: &str| {
        let mut t = table();
        t.rows[1].cells[1].blocks = lines(CONTENT);
        cell_control(&mut t, 1, 1, inner);
        doc(t)
    };
    let b2 = [PathStep::Block(1), PathStep::Cell { row: 1, col: 1 }];
    assert_eq!(gaps(&cell(FREE), &b2, 3), [1]);
    assert_eq!(gaps(&cell(CONTENT), &b2, 3), [0, 1, 2, 3]);
    let a1 = [PathStep::Block(1), PathStep::Cell { row: 0, col: 0 }];
    assert!(gaps(&cell(CONTENT), &a1, 1).is_empty());
    /* A path that is no place between blocks is no way in either. */
    assert!(!cell(CONTENT).gap_is_locked(&BlockPath { steps: Vec::new() }));
}

/// Every key asks whether the control it is in is locked: no table beside it is
/// read for that.
#[test]
fn the_lock_of_a_control_reads_no_other_table() {
    let mut d = tree(vec![Block::Paragraph(inline("name here", 5, 9, CONTENT))]);
    for _ in 0..3 {
        d = d.insert_table(BlockPath::top(0), 2, 2);
    }
    let own = d.content_controls().remove(0);
    crate::content_control::TABLES_READ.set(0);
    assert!(d.content_is_locked(&own));
    assert_eq!(crate::content_control::TABLES_READ.get(), 0);
}
