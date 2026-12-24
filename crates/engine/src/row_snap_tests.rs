//! Issue #615 — a range whose ends lie in different containers snaps to
//! WHOLE ROWS of every table it enters (`DocumentTree::snap_range_to_rows`),
//! and Delete clears those rows where Backspace / Cut remove them
//! (`RowDelete`, `DocumentTree::delete_range_at`). The reference is Word
//! for the web (2026-12-23): `Before` + a 3 x 3 table whose rows read
//! `a1 a2 a3 / b1 b2 b3 / c1 c2 c3`, caret at the start of `Before`,
//! Shift+click inside `b2` — rows 1-2 are selected whole; Delete removes
//! `Before` and clears rows 1-2 (caret in a1); Backspace removes `Before`
//! and rows 1-2. Rules: `range_delete.rs` module docs.

use crate::{
    Block, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, ReviewStamp, RevisionKind,
    RowDelete, Table, TableCell, TableRow,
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

fn table(rows: Vec<Vec<TableCell>>) -> Block {
    let cols = rows.first().map_or(1, Vec::len);
    Block::Table(Table {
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
    })
}

fn grid(texts: &[&[&str]]) -> Block {
    table(
        texts
            .iter()
            .map(|row| row.iter().map(|t| cell(vec![para(t)])).collect())
            .collect(),
    )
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

fn at(steps: &[PathStep], offset: u32) -> LogicalPos {
    LogicalPos::new(
        BlockPath {
            steps: steps.to_vec(),
        },
        offset,
    )
}

/// Every block as text: a paragraph's text, a table as `[row / row]` of
/// `cell | cell`, recursively.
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

/// The oracle document: `Before`, the 3 x 3 table, `After`.
fn oracle() -> DocumentTree {
    doc_of(vec![
        para("Before"),
        grid(&[
            &["a1", "a2", "a3"],
            &["b1", "b2", "b3"],
            &["c1", "c2", "c3"],
        ]),
        para("After"),
    ])
}

/// Cell `(row, col)` of the table at body block 1, offset `off`.
fn cell_at(row: u32, col: u32, off: u32) -> LogicalPos {
    at(&[b(1), c(row, col), b(0)], off)
}

#[test]
fn a_body_range_into_a_cell_snaps_to_the_end_of_its_row() {
    let d = oracle();
    let (s, e) = d.snap_range_to_rows(at(&[b(0)], 0), cell_at(1, 1, 1));
    assert_eq!(s, at(&[b(0)], 0), "the body end stays");
    assert_eq!(e, cell_at(1, 2, 2), "the end of row 2 (after `b3`)");
    /* Either order in, ordered out. */
    assert_eq!(
        d.snap_range_to_rows(cell_at(1, 1, 1), at(&[b(0)], 0)),
        (s.clone(), e.clone())
    );
    /* Snapping a snapped range changes nothing. */
    assert_eq!(d.snap_range_to_rows(s.clone(), e.clone()), (s, e));
}

#[test]
fn a_cell_range_into_the_body_snaps_to_the_start_of_its_row() {
    let d = oracle();
    let (s, e) = d.snap_range_to_rows(cell_at(1, 1, 1), at(&[b(2)], 2));
    assert_eq!(s, cell_at(1, 0, 0), "the start of row 2 (before `b1`)");
    assert_eq!(e, at(&[b(2)], 2));
}

#[test]
fn a_range_from_one_table_into_another_snaps_in_both() {
    let d = doc_of(vec![
        grid(&[&["a", "b"], &["c", "d"]]),
        para("mid"),
        grid(&[&["e", "f"], &["g", "h"]]),
    ]);
    let (s, e) = d.snap_range_to_rows(at(&[b(0), c(1, 1), b(0)], 1), at(&[b(2), c(0, 0), b(0)], 0));
    assert_eq!(s, at(&[b(0), c(1, 0), b(0)], 0), "row 2 of the first");
    assert_eq!(e, at(&[b(2), c(0, 1), b(0)], 1), "row 1 of the second");
}

#[test]
fn nested_tables_snap_at_the_depth_where_the_ends_part() {
    /* A body range into a nested table inside cell (1, 1): the OUTER
    table is the one entered, its row 2 is taken whole. */
    let d = doc_of(vec![
        para("Before"),
        table(vec![
            vec![cell(vec![para("x")]), cell(vec![para("y")])],
            vec![
                cell(vec![para("z")]),
                cell(vec![para("head"), grid(&[&["n1", "n2"], &["n3", "n4"]])]),
            ],
            vec![cell(vec![para("p")]), cell(vec![para("q")])],
        ]),
        para("After"),
    ]);
    let deep = at(&[b(1), c(1, 1), b(1), c(0, 0), b(0)], 1);
    let (s, e) = d.snap_range_to_rows(at(&[b(0)], 2), deep.clone());
    assert_eq!(s, at(&[b(0)], 2));
    assert_eq!(
        e,
        at(&[b(1), c(1, 1), b(1), c(1, 1), b(0)], 2),
        "the end of outer row 2: the nested table's last cell"
    );
    /* Inside the cell: from `head` into the nested table, the NESTED
    table's row 1 is taken whole. */
    let (s, e) = d.snap_range_to_rows(at(&[b(1), c(1, 1), b(0)], 1), deep);
    assert_eq!(s, at(&[b(1), c(1, 1), b(0)], 1));
    assert_eq!(e, at(&[b(1), c(1, 1), b(1), c(0, 1), b(0)], 2));
}

#[test]
fn ranges_inside_one_container_or_one_table_are_not_snapped() {
    let d = oracle();
    for (s, e) in [
        (at(&[b(0)], 1), at(&[b(0)], 4)),
        (at(&[b(0)], 1), at(&[b(2)], 2)),
        /* Two cells of ONE table: a cell selection. */
        (cell_at(0, 1, 1), cell_at(1, 1, 1)),
        (cell_at(1, 1, 0), cell_at(1, 1, 2)),
    ] {
        assert_eq!(d.snap_range_to_rows(s.clone(), e.clone()), (s, e));
    }
}

#[test]
fn delete_clears_the_snapped_rows_and_removes_the_covered_paragraph() {
    let d = oracle();
    let (out, caret) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 1, 1), RowDelete::Clear);
    assert_eq!(
        shape(&out),
        r#"["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#,
        "`Before` went with its mark; rows 1-2 cleared and kept"
    );
    assert_eq!(caret, at(&[b(0), c(0, 0), b(0)], 0), "the caret in a1");
}

#[test]
fn backspace_removes_the_snapped_rows_and_the_covered_paragraph() {
    let d = oracle();
    let (out, caret) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 1, 1), RowDelete::Remove);
    assert_eq!(shape(&out), r#"["c1" | "c2" | "c3"], "After""#);
    assert_eq!(caret, at(&[b(0), c(0, 0), b(0)], 0), "the caret in c1");
    /* `delete_range` (no key) is Backspace's edit. */
    assert_eq!(
        shape(&d.delete_range(at(&[b(0)], 0), cell_at(1, 1, 1))),
        shape(&out)
    );
}

#[test]
fn a_range_started_mid_paragraph_keeps_the_head() {
    let d = oracle();
    let (out, caret) = d.delete_range_at(at(&[b(0)], 3), cell_at(1, 1, 1), RowDelete::Clear);
    assert_eq!(
        shape(&out),
        r#""Bef", ["" | "" | "" / "" | "" | "" / "c1" | "c2" | "c3"], "After""#
    );
    assert_eq!(caret, at(&[b(0)], 3));
    let (out, caret) = d.delete_range_at(at(&[b(0)], 3), cell_at(1, 1, 1), RowDelete::Remove);
    assert_eq!(shape(&out), r#""Bef", ["c1" | "c2" | "c3"], "After""#);
    assert_eq!(caret, at(&[b(0)], 3));
}

#[test]
fn a_range_from_a_cell_into_the_body_clears_or_removes_the_rows_after_its_start() {
    let d = oracle();
    let (out, caret) = d.delete_range_at(cell_at(1, 1, 1), at(&[b(2)], 2), RowDelete::Clear);
    assert_eq!(
        shape(&out),
        r#""Before", ["a1" | "a2" | "a3" / "" | "" | "" / "" | "" | ""], "ter""#
    );
    assert_eq!(
        caret,
        cell_at(1, 0, 0),
        "the start of the first cleared row"
    );
    let (out, _) = d.delete_range_at(cell_at(1, 1, 1), at(&[b(2)], 2), RowDelete::Remove);
    assert_eq!(shape(&out), r#""Before", ["a1" | "a2" | "a3"], "ter""#);
}

#[test]
fn every_row_entered_clear_keeps_an_empty_table_remove_drops_it() {
    let d = oracle();
    let last = cell_at(2, 1, 0);
    let (out, caret) = d.delete_range_at(at(&[b(0)], 0), last.clone(), RowDelete::Clear);
    assert_eq!(
        shape(&out),
        r#"["" | "" | "" / "" | "" | "" / "" | "" | ""], "After""#
    );
    assert_eq!(caret, at(&[b(0), c(0, 0), b(0)], 0));
    /* Backspace: the table goes, and `Before` with it — `After` holds the
    caret. */
    let (out, caret) = d.delete_range_at(at(&[b(0)], 0), last.clone(), RowDelete::Remove);
    assert_eq!(shape(&out), r#""After""#);
    assert_eq!(caret, at(&[b(0)], 0));
    /* With nothing after the table, `Before`'s (emptied) paragraph stays
    as the caret's home. */
    let d = doc_of(vec![para("Before"), grid(&[&["a1", "a2"], &["b1", "b2"]])]);
    let (out, caret) = d.delete_range_at(
        at(&[b(0)], 0),
        at(&[b(1), c(1, 0), b(0)], 1),
        RowDelete::Remove,
    );
    assert_eq!(shape(&out), r#""""#);
    assert_eq!(caret, at(&[b(0)], 0));
}

#[test]
fn a_section_break_on_the_covered_paragraph_keeps_it() {
    let mut d = oracle();
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) {
        p.section_end = Some(Box::default());
    }
    let (out, caret) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 1, 1), RowDelete::Remove);
    assert_eq!(shape(&out), r#""", ["c1" | "c2" | "c3"], "After""#);
    assert_eq!(caret, at(&[b(0)], 0));
    assert!(
        out.blocks[0]
            .as_paragraph()
            .is_some_and(|p| p.section_end.is_some()),
        "the break survives"
    );
}

#[test]
fn a_bracketed_table_goes_with_either_key() {
    /* Neither end inside the table: it is covered whole and goes, for
    Delete as for Backspace. */
    let d = oracle();
    for rows in [RowDelete::Clear, RowDelete::Remove] {
        let (out, caret) = d.delete_range_at(at(&[b(0)], 3), at(&[b(2)], 2), rows);
        assert_eq!(shape(&out), r#""Befter""#, "{rows:?}");
        assert_eq!(caret, at(&[b(0)], 3));
    }
}

#[test]
fn two_tables_are_cleared_or_cut_from_the_entered_rows() {
    let d = doc_of(vec![
        grid(&[&["a", "b"], &["c", "d"]]),
        para("mid"),
        grid(&[&["e", "f"], &["g", "h"]]),
    ]);
    let s = at(&[b(0), c(1, 1), b(0)], 0);
    let e = at(&[b(2), c(0, 0), b(0)], 1);
    let (out, caret) = d.delete_range_at(s.clone(), e.clone(), RowDelete::Clear);
    assert_eq!(
        shape(&out),
        r#"["a" | "b" / "" | ""], "", ["" | "" / "g" | "h"]"#
    );
    assert_eq!(caret, at(&[b(0), c(1, 0), b(0)], 0));
    let (out, _) = d.delete_range_at(s, e, RowDelete::Remove);
    assert_eq!(shape(&out), r#"["a" | "b"], "", ["g" | "h"]"#);
}

#[test]
fn a_cleared_cell_keeps_its_end_of_cell_mark() {
    /* A cell of two paragraphs clears to ONE: the last one's mark. */
    let last = Paragraph {
        text: "y".into(),
        style_id: Some("Heading1".into()),
        ..Default::default()
    };
    let d = doc_of(vec![
        para("Before"),
        table(vec![
            vec![cell(vec![para("x"), Block::Paragraph(last)])],
            vec![cell(vec![para("z")])],
        ]),
        para("After"),
    ]);
    let (out, _) = d.delete_range_at(
        at(&[b(0)], 0),
        at(&[b(1), c(0, 0), b(1)], 1),
        RowDelete::Clear,
    );
    let Some(Block::Table(t)) = out.blocks.front() else {
        panic!("the table leads: {}", shape(&out));
    };
    let blocks: Vec<Block> = t.rows[0].cells[0].blocks.to_vec();
    assert_eq!(shape_of(&blocks), r#""""#);
    assert_eq!(
        blocks[0].as_paragraph().and_then(|p| p.style_id.clone()),
        Some("Heading1".into())
    );
}

fn no_review() -> Option<ReviewStamp<'static>> {
    None
}

fn review() -> Option<ReviewStamp<'static>> {
    Some(ReviewStamp {
        author: ME,
        date: DATE,
    })
}

/// Issue #756 (Word for the web, 2026-12-24) — Delete in an EMPTY
/// paragraph right above a table: the paragraph goes, the caret lands at
/// the END of the paragraph above it; with none there (the story's start,
/// or another table) at the start of the table's first cell.
#[test]
fn an_empty_paragraph_above_a_table_goes_and_the_caret_moves_up() {
    let t = || grid(&[&["c1", "c2"]]);
    let d = doc_of(vec![para("Before"), para(""), t(), para("After")]);
    let gone = r#""Before", ["c1" | "c2"], "After""#;
    let (out, caret) = d
        .remove_empty_paragraph_above_table(&BlockPath::top(1), no_review())
        .expect("removed");
    assert_eq!(shape(&out), gone);
    assert_eq!(caret, at(&[b(0)], 6), "the end of `Before`");
    /* An empty paragraph above is a paragraph above. */
    let two = doc_of(vec![para(""), para(""), t()]);
    let (out, caret) = two
        .remove_empty_paragraph_above_table(&BlockPath::top(1), no_review())
        .expect("removed");
    assert_eq!(shape(&out), r#""", ["c1" | "c2"]"#);
    assert_eq!(caret, at(&[b(0)], 0));
    /* Nothing above, or a table above: the first cell of the next table. */
    let (out, caret) = doc_of(vec![para(""), t()])
        .remove_empty_paragraph_above_table(&BlockPath::top(0), no_review())
        .expect("removed");
    assert_eq!(shape(&out), r#"["c1" | "c2"]"#);
    assert_eq!(caret, at(&[b(0), c(0, 0), b(0)], 0));
    let (out, caret) = doc_of(vec![t(), para(""), t()])
        .remove_empty_paragraph_above_table(&BlockPath::top(1), no_review())
        .expect("removed");
    assert_eq!(shape(&out), r#"["c1" | "c2"], ["c1" | "c2"]"#);
    assert_eq!(caret, at(&[b(1), c(0, 0), b(0)], 0));
    /* The same inside a cell, above a nested table. */
    let nested = doc_of(vec![table(vec![vec![cell(vec![
        para("in"),
        para(""),
        t(),
        para("tail"),
    ])]])]);
    let empty = at(&[b(0), c(0, 0), b(1)], 0).path;
    let (out, caret) = nested
        .remove_empty_paragraph_above_table(&empty, no_review())
        .expect("removed");
    assert_eq!(shape(&out), r#"["in", ["c1" | "c2"], "tail"]"#);
    assert_eq!(caret, at(&[b(0), c(0, 0), b(0)], 2), "the end of `in`");
}

/// Issue #756 — review mode records the paragraph's mark as deleted (the
/// caret as above); accepting it leaves the untracked result, rejecting
/// gives the document back. The reviewer's own new paragraph goes at once.
#[test]
fn review_mode_records_the_empty_paragraph_above_a_table() {
    let d = doc_of(vec![para("Before"), para(""), grid(&[&["c1", "c2"]])]);
    let empty = BlockPath::top(1);
    let (plain, _) = d
        .remove_empty_paragraph_above_table(&empty, no_review())
        .expect("removed");
    let (out, caret) = d
        .remove_empty_paragraph_above_table(&empty, review())
        .expect("recorded");
    assert_eq!(shape(&out), shape(&d), "nothing removed yet");
    assert_eq!(caret, at(&[b(0)], 6));
    let marks = &out.blocks[1].as_paragraph().expect("kept").mark_revisions;
    assert_eq!(marks.len(), 1);
    assert_eq!(
        (marks[0].kind, marks[0].author.as_str()),
        (RevisionKind::Delete, ME)
    );
    assert_eq!(shape(&out.resolve_all_revisions(true)), shape(&plain));
    assert_eq!(shape(&out.resolve_all_revisions(false)), shape(&d));
    /* Recorded once: the next Delete there only moves on. */
    assert!(!out.is_empty_paragraph_above_table(&empty));
    assert!(
        out.remove_empty_paragraph_above_table(&empty, review())
            .is_none()
    );

    let mut own = d.clone();
    if let Some(Block::Paragraph(p)) = own.blocks.get_mut(1) {
        p.mark_revisions
            .push(crate::tracked::mark_change(RevisionKind::Insert, ME, DATE));
    }
    let (out, caret) = own
        .remove_empty_paragraph_above_table(&empty, review())
        .expect("removed");
    assert_eq!(shape(&out), shape(&plain), "the author's own insertion");
    assert!(!out.has_revisions());
    assert_eq!(caret, at(&[b(0)], 6));
}

/// Text, a section break or no table after it: not that paragraph.
#[test]
fn only_an_empty_paragraph_right_above_a_table_is_removed() {
    let t = || grid(&[&["c1", "c2"]]);
    let refuse = |d: &DocumentTree, i: u32| {
        for stamp in [no_review(), review()] {
            assert!(
                d.remove_empty_paragraph_above_table(&BlockPath::top(i), stamp)
                    .is_none(),
                "{} / {i}",
                shape(d)
            );
        }
    };
    let d = doc_of(vec![para("x"), t(), para(""), para("y")]);
    for i in 0..4 {
        refuse(&d, i);
    }
    let mut section = doc_of(vec![para("x"), para(""), t()]);
    if let Some(Block::Paragraph(p)) = section.blocks.get_mut(1) {
        p.section_end = Some(Box::default());
    }
    refuse(&section, 1);
}

/// Review mode: Delete marks the CONTENTS of the entered rows' cells
/// deleted and leaves the rows unmarked, so accepting it clears them like
/// the untracked Delete; Backspace keeps the #365 row marking.
#[test]
fn tracked_delete_marks_the_cells_text_and_backspace_the_rows() {
    let d = oracle();
    let t = d
        .try_tracked_delete_range_rows(at(&[b(0)], 0), cell_at(1, 2, 2), ME, DATE, RowDelete::Clear)
        .expect("recorded");
    assert_eq!(shape(&t.doc), shape(&d), "nothing removed yet");
    let Some(Block::Table(tb)) = t.doc.blocks.get(1) else {
        panic!("the table stays");
    };
    for (r, row) in tb.rows.iter().enumerate() {
        assert!(
            row.props.revisions.is_empty(),
            "row {r} is not marked deleted"
        );
        for (col, cl) in row.cells.iter().enumerate() {
            let p = cl.blocks[0].as_paragraph().expect("a paragraph");
            let marked = p.revisions.iter().any(|x| x.kind == RevisionKind::Delete);
            assert_eq!(marked, r < 2, "cell ({r},{col}) text marked: {marked}");
        }
    }
    let accepted = t.doc.resolve_all_revisions(true);
    let (cleared, _) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 2, 2), RowDelete::Clear);
    /* Issue #755 — the WHOLE document: `Before` goes with its mark, as
    the untracked Delete removes it (the mark is recorded deleted). */
    assert!(
        t.doc.blocks[0].as_paragraph().is_some_and(|p| p
            .mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::Delete)),
        "Before's mark is recorded as deleted"
    );
    assert_eq!(
        shape(&accepted),
        shape(&cleared),
        "accept clears the rows and removes Before like the untracked Delete"
    );
    assert!(!accepted.has_revisions());
    /* Backspace: every entered row marked deleted (#365). */
    let t = d
        .try_tracked_delete_range_rows(
            at(&[b(0)], 0),
            cell_at(1, 2, 2),
            ME,
            DATE,
            RowDelete::Remove,
        )
        .expect("recorded");
    let Some(Block::Table(tb)) = t.doc.blocks.get(1) else {
        panic!("the table stays");
    };
    for (r, row) in tb.rows.iter().enumerate() {
        let marked = row
            .props
            .revisions
            .iter()
            .any(|x| x.kind == RevisionKind::Delete);
        assert_eq!(marked, r < 2, "row {r} marked deleted: {marked}");
    }
    let accepted = t.doc.resolve_all_revisions(true);
    let (removed, _) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 2, 2), RowDelete::Remove);
    assert_eq!(
        shape(&accepted),
        shape(&removed),
        "accept == the untracked Backspace"
    );
    assert_eq!(shape(&accepted), r#"["c1" | "c2" | "c3"], "After""#);
    /* Reject gives the document back. */
    assert_eq!(shape(&t.doc.resolve_all_revisions(false)), shape(&d));
}

/// Issue #755 — the untracked rule's exceptions hold for the tracked twin:
/// a start INSIDE the paragraph keeps its mark (the paragraph keeps its
/// head), a mark that ends a section stays, and when the entered table
/// goes whole with no paragraph after it, the paragraph stays to hold the
/// caret. Several paragraphs before the table all go. Accepting matches
/// the untracked deletion every time.
#[test]
fn a_tracked_delete_into_a_table_takes_the_front_mark_by_the_untracked_rule() {
    let check = |d: &DocumentTree, from: LogicalPos, to: LogicalPos, rows: RowDelete| {
        let t = d
            .try_tracked_delete_range_rows(from.clone(), to.clone(), ME, DATE, rows)
            .expect("recorded");
        let (untracked, _) = d.delete_range_at(from, to, rows);
        let accepted = t.doc.resolve_all_revisions(true);
        assert_eq!(shape(&accepted), shape(&untracked), "accept == untracked");
        assert!(!accepted.has_revisions());
        assert_eq!(shape(&t.doc.resolve_all_revisions(false)), shape(d));
        accepted
    };
    let d = oracle();
    /* From inside `Before`: its head and mark stay. */
    let kept = check(&d, at(&[b(0)], 3), cell_at(1, 2, 2), RowDelete::Clear);
    assert!(shape(&kept).starts_with(r#""Bef", ["#), "{}", shape(&kept));
    /* Two paragraphs in front of the table, from the first one's start. */
    let two = doc_of(vec![
        para("One"),
        para("Two"),
        grid(&[&["a1", "a2"], &["b1", "b2"]]),
        para("After"),
    ]);
    let gone = check(
        &two,
        at(&[b(0)], 0),
        at(&[b(2), c(0, 1), b(0)], 2),
        RowDelete::Clear,
    );
    assert!(shape(&gone).starts_with('['), "{}", shape(&gone));
    let gone = check(
        &two,
        at(&[b(0)], 0),
        at(&[b(2), c(0, 1), b(0)], 2),
        RowDelete::Remove,
    );
    assert_eq!(shape(&gone), r#"["b1" | "b2"], "After""#);
    /* The whole table removed and nothing after it: the paragraph holds
    the caret. */
    let last = doc_of(vec![para("Before"), grid(&[&["a1", "a2"], &["b1", "b2"]])]);
    let held = check(
        &last,
        at(&[b(0)], 0),
        at(&[b(1), c(1, 1), b(0)], 2),
        RowDelete::Remove,
    );
    assert_eq!(shape(&held), r#""""#);
    /* A section break on the mark: the paragraph stays. */
    let mut sect = oracle();
    if let Some(Block::Paragraph(p)) = sect.blocks.get_mut(0) {
        p.section_end = Some(Box::default());
    }
    let kept = check(&sect, at(&[b(0)], 0), cell_at(1, 2, 2), RowDelete::Clear);
    assert!(shape(&kept).starts_with(r#""", ["#), "{}", shape(&kept));
}

/// Issue #839 — a section break BETWEEN the start and the table goes with its
/// paragraph: accepted, the text behind it is in the following section, which
/// takes the headers it had none of its own for, as in the untracked deletion.
#[test]
fn a_tracked_delete_into_a_table_takes_a_section_break_on_the_way() {
    let mut d = doc_of(vec![
        para("One"),
        para("Two"),
        para("Three"),
        grid(&[&["a1", "a2"], &["b1", "b2"]]),
        para("After"),
    ]);
    if let Some(Block::Paragraph(p)) = d.blocks.get_mut(1) {
        let mut section = crate::SectionProps::default();
        section.header_refs.default = Some("rId7".into());
        section.footer_refs.default = Some("rId8".into());
        p.section_end = Some(Box::new(section));
    }
    d.body_section.footer_refs.default = Some("rId9".into());
    let ends = |d: &DocumentTree| {
        d.blocks
            .iter()
            .filter(|b| {
                b.as_paragraph()
                    .is_some_and(|p| p.section_end.as_deref().is_some())
            })
            .count()
    };
    let refs = |d: &DocumentTree| {
        let of = |r: &crate::HeaderFooterRefs| r.default.clone();
        (
            of(&d.body_section.header_refs),
            of(&d.body_section.footer_refs),
        )
    };
    for rows in [RowDelete::Clear, RowDelete::Remove] {
        let (from, to) = (at(&[b(0)], 0), at(&[b(3), c(0, 1), b(0)], 2));
        let t = d
            .try_tracked_delete_range_rows(from.clone(), to.clone(), ME, DATE, rows)
            .expect("recorded");
        let (untracked, _) = d.delete_range_at(from, to, rows);
        let accepted = t.doc.resolve_all_revisions(true);
        assert_eq!(shape(&accepted), shape(&untracked), "{rows:?}");
        assert_eq!((ends(&accepted), ends(&untracked)), (0, 0), "{rows:?}");
        assert_eq!(refs(&accepted), refs(&untracked), "{rows:?}");
        assert_eq!(refs(&accepted), (Some("rId7".into()), Some("rId9".into())));
        let rejected = t.doc.resolve_all_revisions(false);
        assert_eq!((shape(&rejected), ends(&rejected)), (shape(&d), 1));
        assert_eq!(refs(&rejected), refs(&d));
    }
}

/// The row snap never leaves a malformed table (`table_shape_defects`, the
/// fuzz invariant): removing rows that start a vertical merge heals the
/// continuation below (`Table::heal_orphan_continuations`), clearing skips
/// continuations, and a table left with no rows goes.
#[test]
fn snapped_row_edits_keep_the_table_well_formed() {
    let mut restart = TableCell {
        blocks: vec![para("m")],
        ..Default::default()
    };
    restart.props.v_merge = crate::VMergeRole::Restart;
    let mut cont = TableCell {
        blocks: vec![para("")],
        ..Default::default()
    };
    cont.props.v_merge = crate::VMergeRole::Continue;
    let d = doc_of(vec![
        para("Before"),
        table(vec![
            vec![cell(vec![para("a1")]), cell(vec![para("a2")])],
            vec![restart, cell(vec![para("b2")])],
            vec![cont, cell(vec![para("c2")])],
        ]),
        para("After"),
    ]);
    assert_eq!(d.table_shape_defects(), 0);
    for rows in [RowDelete::Clear, RowDelete::Remove] {
        /* Into row 2 (the merge's first row): rows 1-2 are entered. */
        let (out, _) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 1, 1), rows);
        assert_eq!(out.table_shape_defects(), 0, "{rows:?}: {}", shape(&out));
        /* Every row entered. */
        let (out, _) = d.delete_range_at(at(&[b(0)], 0), cell_at(2, 1, 1), rows);
        assert_eq!(out.table_shape_defects(), 0, "{rows:?}: {}", shape(&out));
    }
    let (out, _) = d.delete_range_at(at(&[b(0)], 0), cell_at(1, 1, 1), RowDelete::Remove);
    let Some(Block::Table(t)) = out.blocks.front() else {
        panic!("the table leads: {}", shape(&out));
    };
    assert_eq!(t.rows.len(), 1, "row 3 is left");
    assert_eq!(
        t.rows[0].cells[0].props.v_merge,
        crate::VMergeRole::Restart,
        "the orphaned continuation restarts"
    );
}
