//! Issue #757 — a selection of EVERY cell of a table is the table itself
//! for Backspace: `Table::is_covered_by` decides it, and
//! `DocumentTree::delete_whole_table` removes the table and says where the
//! caret goes; `tracked_delete_whole_table` is the review-mode twin (every
//! row marked deleted, the #365 path). Rules: `range_delete.rs` module
//! docs. Word for the web and Google Docs, oracle row C9 (2026-12-23).

use crate::{
    Block, BlockPath, DocumentTree, GridRect, LogicalPos, Paragraph, PathStep, RevisionKind, Table,
    TableCell, TableRow, VMergeRole,
};

const ME: &str = "Reviewer";
const DATE: &str = "2026-12-23T00:00:00Z";

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

fn cell(blocks: Vec<Block>) -> TableCell {
    TableCell {
        blocks,
        ..Default::default()
    }
}

fn table(rows: Vec<Vec<TableCell>>) -> Table {
    let cols = rows
        .iter()
        .map(|r| r.iter().map(|c| c.props.grid_span.max(1) as usize).sum())
        .max()
        .unwrap_or(1);
    Table {
        grid: vec![2000; cols],
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        dirty: true,
        ..Default::default()
    }
}

fn grid(texts: &[&[&str]]) -> Block {
    Block::Table(table(
        texts
            .iter()
            .map(|row| row.iter().map(|t| cell(vec![para(t)])).collect())
            .collect(),
    ))
}

fn doc_of(blocks: Vec<Block>) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks.clear();
    for b in blocks {
        d.blocks.push_back(b);
    }
    d
}

fn b(i: u32) -> PathStep {
    PathStep::Block(i)
}

fn c(row: u32, col: u32) -> PathStep {
    PathStep::Cell { row, col }
}

fn path(steps: &[PathStep]) -> BlockPath {
    BlockPath {
        steps: steps.to_vec(),
    }
}

fn at(steps: &[PathStep], offset: u32) -> LogicalPos {
    LogicalPos::new(path(steps), offset)
}

fn shape_of(blocks: &[Block]) -> String {
    blocks
        .iter()
        .map(|blk| match blk {
            Block::Paragraph(p) => format!("{:?}", p.text),
            Block::Table(t) => format!(
                "[{}]",
                t.rows
                    .iter()
                    .map(|r| r
                        .cells
                        .iter()
                        .map(|cl| shape_of(&cl.blocks))
                        .collect::<Vec<_>>()
                        .join(" | "))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn shape(d: &DocumentTree) -> String {
    let blocks: Vec<Block> = d.blocks.iter().cloned().collect();
    shape_of(&blocks)
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> GridRect {
    GridRect {
        top,
        left,
        bottom,
        right,
    }
}

/// The table at body block `i` removed: the document and the caret.
fn removed(d: &DocumentTree, i: u32) -> (String, LogicalPos) {
    let (out, caret) = d
        .delete_whole_table(&BlockPath::top(i))
        .expect("a table there");
    assert!(
        out.paragraph_at_path(&caret.path).is_some(),
        "the caret has a paragraph: {caret:?} in {}",
        shape(&out)
    );
    (shape(&out), caret)
}

#[test]
fn a_rectangle_covers_the_table_only_with_every_cell() {
    let Block::Table(t) = grid(&[&["a", "b", "c"], &["d", "e", "f"]]) else {
        unreachable!()
    };
    assert!(t.is_covered_by(rect(0, 0, 1, 2)));
    assert!(!t.is_covered_by(rect(0, 0, 0, 2)), "row 1 only");
    assert!(!t.is_covered_by(rect(1, 0, 1, 2)), "row 2 only");
    assert!(!t.is_covered_by(rect(0, 0, 1, 1)), "two columns");
    assert!(!t.is_covered_by(rect(0, 1, 1, 2)), "two columns");
    assert!(!Table::default().is_covered_by(rect(0, 0, 9, 9)), "no cell");
}

/// GRID columns, not cell indices: a merged cell counts by its span, a
/// ragged row by what it holds.
#[test]
fn a_merged_or_ragged_table_is_covered_by_its_grid() {
    let mut wide = cell(vec![para("ab")]);
    wide.props.grid_span = 2;
    let t = table(vec![
        vec![wide],
        vec![cell(vec![para("c")]), cell(vec![para("d")])],
    ]);
    assert!(t.is_covered_by(rect(0, 0, 1, 1)));
    assert!(!t.is_covered_by(rect(0, 0, 1, 0)), "half the merged cell");
    /* A vertical merge down the first column. */
    let mut top = cell(vec![para("m")]);
    top.props.v_merge = VMergeRole::Restart;
    let mut below = cell(vec![para("")]);
    below.props.v_merge = VMergeRole::Continue;
    let t = table(vec![
        vec![top, cell(vec![para("x")])],
        vec![below, cell(vec![para("y")])],
    ]);
    assert!(t.is_covered_by(rect(0, 0, 1, 1)));
    /* A short second row. */
    let t = table(vec![
        vec![cell(vec![para("a")]), cell(vec![para("b")])],
        vec![cell(vec![para("c")])],
    ]);
    assert!(t.is_covered_by(rect(0, 0, 1, 1)));
}

#[test]
fn the_caret_goes_to_the_paragraph_after_the_table() {
    let t = || grid(&[&["a", "b"], &["c", "d"]]);
    let d = doc_of(vec![para("Before"), t(), para("After")]);
    assert_eq!(
        removed(&d, 1),
        (r#""Before", "After""#.into(), at(&[b(1)], 0))
    );
    /* Not a table, or nothing there: nothing happens. */
    assert!(d.delete_whole_table(&BlockPath::top(0)).is_none());
    assert!(d.delete_whole_table(&BlockPath::top(7)).is_none());
}

#[test]
fn without_a_paragraph_after_it_the_caret_goes_to_the_nearest_place() {
    let t = || grid(&[&["a", "b"], &["c", "d"]]);
    let u = || grid(&[&["u"]]);
    /* Only a paragraph before: its end. */
    assert_eq!(
        removed(&doc_of(vec![para("Before"), t()]), 1),
        (r#""Before""#.into(), at(&[b(0)], 6))
    );
    /* Another table after: its first cell. */
    assert_eq!(
        removed(&doc_of(vec![t(), u()]), 0),
        (r#"["u"]"#.into(), at(&[b(0), c(0, 0), b(0)], 0))
    );
    assert_eq!(
        removed(&doc_of(vec![para("Before"), t(), u()]), 1),
        (r#""Before", ["u"]"#.into(), at(&[b(1), c(0, 0), b(0)], 0))
    );
    /* Nothing left, or a table before: an empty paragraph takes its place
    (two tables never become adjacent). */
    assert_eq!(
        removed(&doc_of(vec![t()]), 0),
        (r#""""#.into(), at(&[b(0)], 0))
    );
    assert_eq!(
        removed(&doc_of(vec![u(), t()]), 1),
        (r#"["u"], """#.into(), at(&[b(1)], 0))
    );
    assert_eq!(
        removed(&doc_of(vec![u(), t(), u()]), 1),
        (r#"["u"], "", ["u"]"#.into(), at(&[b(1)], 0))
    );
}

#[test]
fn a_nested_table_leaves_its_cell() {
    let inner = || grid(&[&["N1", "N2"], &["N3", "N4"]]);
    let outer = |blocks| {
        doc_of(vec![
            para("intro"),
            Block::Table(table(vec![vec![cell(blocks), cell(vec![para("B")])]])),
            para("outro"),
        ])
    };
    let nested = path(&[b(1), c(0, 0), b(1)]);
    let d = outer(vec![para("x"), inner(), para("y")]);
    let (out, caret) = d.delete_whole_table(&nested).expect("a nested table");
    assert_eq!(shape(&out), r#""intro", ["x", "y" | "B"], "outro""#);
    assert_eq!(caret, at(&[b(1), c(0, 0), b(1)], 0));
    let Block::Table(t) = &out.blocks[1] else {
        panic!("the outer table stays");
    };
    assert!(t.dirty && t.source_xml.is_none(), "it is written anew");
    /* The cell's only content: the cell keeps one empty paragraph. */
    let d = outer(vec![inner()]);
    let (out, caret) = d
        .delete_whole_table(&path(&[b(1), c(0, 0), b(0)]))
        .expect("a nested table");
    assert_eq!(shape(&out), r#""intro", ["" | "B"], "outro""#);
    assert_eq!(caret, at(&[b(1), c(0, 0), b(0)], 0));
}

#[test]
fn a_comment_after_the_table_follows_its_text() {
    let d = doc_of(vec![para("Before"), grid(&[&["a", "b"]]), para("After")])
        .insert_comment(
            at(&[b(2)], 0),
            at(&[b(2)], 5),
            "on After".into(),
            "A".into(),
            DATE.into(),
        )
        .0;
    let (out, _) = d.delete_whole_table(&BlockPath::top(1)).expect("a table");
    let r = &out.comment_ranges[0];
    assert_eq!(out.text_range(r.start.clone(), r.end.clone()), "After");
}

/// Review mode: every row is marked deleted, nothing goes; accepting
/// removes the table, rejecting restores it.
#[test]
fn the_tracked_twin_marks_every_row_deleted() {
    /* One row too: across cells of ONE row a plain tracked range marks the
    text alone (#365). */
    for rows in [
        &[&["a", "b"][..], &["c", "d"][..]][..],
        &[&["a", "b"][..]][..],
    ] {
        let d = doc_of(vec![para("Before"), grid(rows), para("After")]);
        let t = d
            .tracked_delete_whole_table(&BlockPath::top(1), ME, DATE)
            .expect("a table");
        assert_eq!(shape(&t.doc), shape(&d), "nothing removed yet");
        let Block::Table(tb) = &t.doc.blocks[1] else {
            panic!("the table stays");
        };
        assert!(tb.rows.iter().all(|r| {
            r.props
                .revisions
                .iter()
                .any(|x| x.kind == RevisionKind::Delete && x.author == ME)
        }));
        assert_eq!(t.start, at(&[b(1), c(0, 0), b(0)], 0));
        let last = rows.len() as u32 - 1;
        assert_eq!(t.end, at(&[b(1), c(last, 1), b(0)], 1));
        assert_eq!(
            shape(&t.doc.resolve_all_revisions(true)),
            r#""Before", "After""#
        );
        assert_eq!(shape(&t.doc.resolve_all_revisions(false)), shape(&d));
    }
}

/// The reviewer's own inserted table was never in the original: it goes.
#[test]
fn the_reviewers_own_inserted_table_goes_outright() {
    let d = doc_of(vec![para("Before"), para("After")]).tracked_insert_table(
        BlockPath::top(1),
        2,
        2,
        ME,
        DATE,
    );
    assert!(matches!(d.blocks[1], Block::Table(_)), "{}", shape(&d));
    let t = d
        .tracked_delete_whole_table(&BlockPath::top(1), ME, DATE)
        .expect("a table");
    assert_eq!(shape(&t.doc), r#""Before", "After""#);
    assert_eq!((t.start, t.end), (at(&[b(1)], 0), at(&[b(1)], 0)));
    /* Another author's insertion is marked, not removed. */
    let t = d
        .tracked_delete_whole_table(&BlockPath::top(1), "Someone", DATE)
        .expect("a table");
    assert_eq!(shape(&t.doc), shape(&d));
}
