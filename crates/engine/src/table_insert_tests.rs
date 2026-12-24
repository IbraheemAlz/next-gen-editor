//! Issues #600 / #754 / #759 / #771 / #779 — inserting a table at the
//! caret and Enter above a table that starts its container
//! (`table_insert.rs`).

use crate::{
    Block, BlockPath, ColumnSpec, DocumentTree, LogicalPos, PageGeometry, Paragraph, PathStep,
    RevisionKind, SpanStyle, Table, TextDirection,
};

fn pos(steps: Vec<PathStep>, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath { steps }, offset)
}

fn top(i: u32, offset: u32) -> LogicalPos {
    pos(vec![PathStep::Block(i)], offset)
}

/// The text of every top-level block, a table as `[table]`.
fn shape(doc: &DocumentTree) -> Vec<String> {
    doc.blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.text.clone(),
            Block::Table(_) => "[table]".to_owned(),
        })
        .collect()
}

fn table(doc: &DocumentTree, i: usize) -> &Table {
    doc.blocks[i].as_table().expect("a table")
}

fn cell_para(t: &Table, row: usize, col: usize) -> &Paragraph {
    t.rows[row].cells[col].blocks[0]
        .as_paragraph()
        .expect("a cell paragraph")
}

fn first_cell(i: u32) -> LogicalPos {
    pos(
        vec![
            PathStep::Block(i),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
        0,
    )
}

fn insert(doc: &DocumentTree, caret: LogicalPos) -> (DocumentTree, LogicalPos) {
    doc.insert_table_at_caret(&caret, 2, 2, false, None)
        .expect("inserted")
}

/* ---- #600: where the table lands ----------------------------------- */

/// Issue #600 (oracle F5) — a caret inside a paragraph's text splits it:
/// `Af|ter` → `Af`, the table, `ter`; the caret lands in the first cell.
/// Before, the table went after the whole paragraph (`After`, table).
#[test]
fn a_mid_text_caret_splits_the_paragraph_around_the_table() {
    let doc = DocumentTree::from_paragraphs(["Before".to_owned(), "After".to_owned()]);
    let (out, caret) = insert(&doc, top(1, 2));
    assert_eq!(shape(&out), ["Before", "Af", "[table]", "ter"]);
    assert_eq!(caret, first_cell(2));
}

/// Issue #600 — at the start of a paragraph the table goes ABOVE it (no
/// empty paragraph in front); at its end, below it.
#[test]
fn a_caret_at_a_paragraph_edge_puts_the_table_above_or_below_it() {
    let doc = DocumentTree::from_paragraphs(["one".to_owned(), "two".to_owned()]);
    let (start, caret) = insert(&doc, top(1, 0));
    assert_eq!(shape(&start), ["one", "[table]", "two"]);
    assert_eq!(caret, first_cell(1));

    let (end, caret) = insert(&doc, top(0, 3));
    assert_eq!(shape(&end), ["one", "[table]", "two"]);
    assert_eq!(caret, first_cell(1));

    /* The first paragraph of the document: the table starts it. */
    let (first, caret) = insert(&doc, top(0, 0));
    assert_eq!(shape(&first), ["[table]", "one", "two"]);
    assert_eq!(caret, first_cell(0));
}

/// Issue #600 — an EMPTY paragraph keeps its place above the table (Google
/// Docs does the same; only Word replaces it — the owner rule keeps ours),
/// and the table ending its container gets the escape paragraph after it.
#[test]
fn an_empty_paragraph_stays_above_the_table() {
    let doc = DocumentTree::from_paragraphs(["x".to_owned(), String::new()]);
    let (out, caret) = insert(&doc, top(1, 0));
    assert_eq!(shape(&out), ["x", "", "[table]", ""]);
    assert_eq!(caret, first_cell(2));
}

/// Issue #600 — the same rule inside a table cell: the cell's paragraph is
/// split and the nested table goes between its halves.
#[test]
fn a_mid_text_caret_in_a_cell_splits_the_cell_paragraph() {
    let doc = DocumentTree::from_text("p").insert_table(BlockPath::top(1), 1, 1);
    let cell = vec![
        PathStep::Block(1),
        PathStep::Cell { row: 0, col: 0 },
        PathStep::Block(0),
    ];
    let doc = doc.insert_text(pos(cell.clone(), 0), "abcd");
    let (out, caret) = insert(&doc, pos(cell, 2));
    let host = &table(&out, 1).rows[0].cells[0];
    let texts: Vec<String> = host
        .blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.text.clone(),
            Block::Table(_) => "[table]".to_owned(),
        })
        .collect();
    assert_eq!(texts, ["ab", "[table]", "cd"]);
    assert_eq!(
        caret.path.steps,
        [
            PathStep::Block(1),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(1),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ]
    );
}

/// Issue #600 — review mode: the split's new mark is a tracked insertion
/// (reject merges `Af` / `ter` back) and the table's rows are inserted.
#[test]
fn a_tracked_mid_text_insert_records_the_split_and_the_rows() {
    let doc = DocumentTree::from_text("After");
    let (out, _) = doc
        .insert_table_at_caret(
            &top(0, 2),
            2,
            2,
            false,
            Some(("Rev", "2026-12-23T00:00:00Z")),
        )
        .expect("inserted");
    assert_eq!(shape(&out), ["Af", "[table]", "ter"]);
    let left = out.blocks[0].as_paragraph().unwrap();
    assert!(
        left.mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::Insert),
        "the split's mark is recorded"
    );
    for row in &table(&out, 1).rows {
        assert!(
            row.props
                .revisions
                .iter()
                .any(|r| r.kind == RevisionKind::Insert)
        );
    }
}

/// A caret in a paragraph that ends a section keeps the table in that
/// section: the paragraph is split at its end (the mark with the section
/// break goes after the table), never a table pushed past the break.
#[test]
fn a_table_never_lands_past_the_carets_section_break() {
    let doc = DocumentTree::from_paragraphs(["one".to_owned(), "two".to_owned()])
        .insert_section_break_at(top(0, 3), crate::SectionType::NextPage);
    let breaker = doc
        .blocks
        .iter()
        .position(|b| b.as_paragraph().is_some_and(|p| p.section_end.is_some()))
        .expect("a section break") as u32;
    let text_len = doc.blocks[breaker as usize]
        .as_paragraph()
        .unwrap()
        .text
        .len() as u32;
    let (out, caret) = insert(&doc, top(breaker, text_len));
    let t = caret.path.steps[0];
    let PathStep::Block(t) = t else { panic!() };
    let after = out.blocks[t as usize + 1].as_paragraph().unwrap();
    assert!(after.section_end.is_some(), "the break follows the table");
    assert!(
        out.blocks
            .iter()
            .take(t as usize)
            .all(|b| b.as_paragraph().is_none_or(|p| p.section_end.is_none())),
        "no break in front of the table"
    );
}

/// A caret that addresses no paragraph is refused, not an append.
#[test]
fn a_caret_on_no_paragraph_is_refused() {
    let doc = DocumentTree::from_text("x");
    assert!(
        doc.insert_table_at_caret(&top(7, 0), 2, 2, false, None)
            .is_err()
    );
    assert!(
        doc.insert_table_at_caret(&top(0, 0), 0, 2, false, None)
            .is_err()
    );
}

/* ---- #754: the grid spans the text area ----------------------------- */

fn grid_total(t: &Table) -> i32 {
    t.grid.iter().sum()
}

/// A document Word lays out as a new one.
fn new_doc() -> DocumentTree {
    let mut doc = DocumentTree::from_text("x");
    doc.settings.compatibility_mode = Some(15);
    doc
}

/// Issue #754 — a fresh table spans its section's text column: A4 with
/// 1 in margins is 9 026 twips (451.3 pt), not the stale 6 765 seed. Issue
/// #939 — from the outer side of its first line to that of its last one, as
/// Word's: its grid is one half-point line narrower.
#[test]
fn a_fresh_table_spans_the_a4_text_column() {
    for cols in 1u32..=8 {
        let doc = new_doc().insert_table(BlockPath::top(1), 1, cols);
        assert_eq!(grid_total(table(&doc, 1)), 9026 - 10, "{cols} columns");
    }
}

/// Issues #183 / #939 — in a document Word lays out as before 2013 a table
/// fills the page with its text: Word 2010's new table has 9576 twips on a
/// Letter page. One in a cell of it stands by its lines all the same.
#[test]
fn a_fresh_table_of_an_older_document_reaches_past_the_text_column() {
    let mut doc = new_doc();
    doc.settings.compatibility_mode = Some(14);
    doc.body_section.geometry = PageGeometry::letter();
    let doc = doc.insert_table(BlockPath::top(1), 1, 2);
    assert_eq!(grid_total(table(&doc, 1)), 9576);
    let cell = BlockPath::top(1).push(PathStep::Cell { row: 0, col: 0 });
    let inner = cell.push(PathStep::Block(0));
    let doc = doc.insert_table(inner.clone(), 1, 2);
    let inner = doc.table_at_path(&inner).expect("nested");
    assert_eq!(grid_total(inner), 9576 / 2 - 216 - 10);
}

/// Issue #754 — the section at the position decides: a Letter page, other
/// margins, a two-column section.
#[test]
fn the_grid_follows_the_sections_geometry() {
    let mut doc = new_doc();
    doc.body_section.geometry = PageGeometry::letter();
    assert_eq!(
        grid_total(table(&doc.insert_table(BlockPath::top(1), 1, 2), 1)),
        9350
    );

    let mut doc = new_doc();
    doc.body_section.geometry =
        PageGeometry::from_twips(11906, 16838, 1440, 720, 1440, 720, 720, 720);
    assert_eq!(
        grid_total(table(&doc.insert_table(BlockPath::top(1), 1, 2), 1)),
        11906 - 1440 - 10
    );

    let mut doc = new_doc();
    doc.body_section.columns = ColumnSpec {
        count: 2,
        gutter_pt: 36.0,
        ..ColumnSpec::default()
    };
    /* (9 026 − 720) / 2 = 4 153 twips a column. */
    assert_eq!(
        grid_total(table(&doc.insert_table(BlockPath::top(1), 1, 1), 1)),
        4153 - 10
    );
}

/* ---- #771 / #779: the insertion point's formatting -------------------- */

fn size28(doc: &DocumentTree, para: usize) -> DocumentTree {
    let mut doc = doc.clone();
    let p = doc.blocks[para].as_paragraph().unwrap();
    let len = p.text.len() as u32;
    let sized = p.apply_style(
        0,
        len,
        SpanStyle {
            font_size: Some(28.0),
            ..SpanStyle::default()
        },
    );
    doc.blocks.set(para, Block::Paragraph(sized));
    doc
}

/// Issue #771 (oracle F1 / F5) — the new cells type in the formatting at
/// the insertion point (28 pt), and so does the escape paragraph. Before,
/// every cell typed at the document default.
#[test]
fn new_cells_type_in_the_insertion_points_formatting() {
    let doc = size28(&DocumentTree::from_text("After"), 0);
    let (out, _) = insert(&doc, top(0, 5));
    let t = table(&out, 1);
    for r in 0..2 {
        for c in 0..2 {
            assert_eq!(
                cell_para(t, r, c).typing_style_at(0).font_size,
                Some(28.0),
                "cell ({r},{c})"
            );
        }
    }
    let escape = out.blocks[2].as_paragraph().unwrap();
    assert_eq!(escape.typing_style_at(0).font_size, Some(28.0));
}

/// Issue #771 (oracle F1) — a row added beside 28 pt cells (Tab in the last
/// cell, Insert Row) types at 28 pt: the new cell takes the formatting at
/// the end of the cell above it.
#[test]
fn a_new_row_types_like_the_cells_above_it() {
    let doc = DocumentTree::from_text("x").insert_table(BlockPath::top(1), 1, 2);
    let mut doc = doc;
    for c in 0..2u32 {
        let at = pos(
            vec![
                PathStep::Block(1),
                PathStep::Cell { row: 0, col: c },
                PathStep::Block(0),
            ],
            0,
        );
        doc = doc.insert_text(at.clone(), "c3");
        doc = doc.apply_style(
            at.clone(),
            LogicalPos::new(at.path.clone(), 2),
            SpanStyle {
                font_size: Some(28.0),
                ..SpanStyle::default()
            },
        );
    }
    let grown = doc.insert_row(BlockPath::top(1), 1);
    let t = table(&grown, 1);
    assert_eq!(t.rows.len(), 2);
    for c in 0..2 {
        assert_eq!(
            cell_para(t, 1, c).typing_style_at(0).font_size,
            Some(28.0),
            "new cell (1,{c})"
        );
        assert_eq!(cell_para(t, 1, c).text, "", "content stays fresh");
    }
}

/// Issue #779 (oracle J7) — a table inserted from a right-to-left paragraph
/// is a right-to-left table: `<w:bidiVisual/>`, `<w:bidi/>` paragraphs.
#[test]
fn a_table_from_a_right_to_left_paragraph_is_right_to_left() {
    let doc = DocumentTree::from_text("\u{645}\u{631}\u{62D}\u{628}\u{627}");
    let (out, _) = doc
        .insert_table_at_caret(&top(0, 10), 2, 2, true, None)
        .expect("inserted");
    let t = table(&out, 1);
    assert!(t.props.bidi_visual);
    for r in 0..2 {
        for c in 0..2 {
            let p = cell_para(t, r, c);
            assert_eq!(p.props.direction, Some(TextDirection::Rtl));
            assert_eq!(p.direct_overrides.direction, Some(TextDirection::Rtl));
        }
    }
    /* Its new row stays right-to-left. */
    let grown = out.insert_row(BlockPath::top(1), 2);
    assert_eq!(
        cell_para(table(&grown, 1), 2, 0).props.direction,
        Some(TextDirection::Rtl)
    );
    /* A left-to-right insertion point keeps the default table. */
    let (ltr, _) = insert(&DocumentTree::from_text("abc"), top(0, 3));
    assert!(!table(&ltr, 1).props.bidi_visual);
    assert_eq!(cell_para(table(&ltr, 1), 0, 0).props.direction, None);
}

/* ---- #759: Enter above a table that starts its container ------------- */

fn leading_table() -> DocumentTree {
    let doc = DocumentTree::from_text("").insert_table(BlockPath::top(0), 2, 2);
    doc.insert_text(first_cell(0), "c11")
}

/// Issue #759 (oracle D4) — Enter at the very start of the first cell of a
/// table that starts the document inserts an empty paragraph ABOVE the
/// table and moves the caret into it; the cell is untouched.
#[test]
fn enter_at_the_start_of_a_leading_tables_first_cell_adds_a_paragraph_above() {
    let doc = leading_table();
    assert_eq!(shape(&doc)[0], "[table]");
    let (out, caret) = doc
        .paragraph_above_leading_table(&first_cell(0), None)
        .expect("a paragraph above");
    assert_eq!(shape(&out)[..2], ["", "[table]"]);
    assert_eq!(caret, top(0, 0));
    let t = table(&out, 1);
    assert_eq!(t.rows[0].cells[0].blocks.len(), 1);
    assert_eq!(cell_para(t, 0, 0).text, "c11");
}

/// Issue #759 — only there: not mid-cell, not another cell, not a table
/// that has a paragraph in front of it.
#[test]
fn enter_elsewhere_in_a_table_is_not_the_above_rule() {
    let doc = leading_table();
    let mut mid = first_cell(0);
    mid.offset = 1;
    assert!(doc.paragraph_above_leading_table(&mid, None).is_none());
    let other = pos(
        vec![
            PathStep::Block(0),
            PathStep::Cell { row: 0, col: 1 },
            PathStep::Block(0),
        ],
        0,
    );
    assert!(doc.paragraph_above_leading_table(&other, None).is_none());
    let after_text = DocumentTree::from_text("p").insert_table(BlockPath::top(1), 2, 2);
    assert!(
        after_text
            .paragraph_above_leading_table(&first_cell(1), None)
            .is_none()
    );
}

/// Issue #759 — a table right after another table, and a nested table
/// that starts its cell, get the paragraph in front of them too; review
/// mode records the new paragraph mark.
#[test]
fn enter_above_a_table_after_a_table_and_above_a_nested_table() {
    let doc = leading_table().insert_table(BlockPath::top(1), 1, 1);
    assert_eq!(shape(&doc)[..2], ["[table]", "[table]"]);
    let (out, caret) = doc
        .paragraph_above_leading_table(&first_cell(1), Some(("Rev", "2026-12-23T00:00:00Z")))
        .expect("a paragraph between the tables");
    assert_eq!(shape(&out)[..3], ["[table]", "", "[table]"]);
    assert_eq!(caret, top(1, 0));
    let p = out.blocks[1].as_paragraph().unwrap();
    assert!(
        p.mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::Insert)
    );

    let nested = leading_table().insert_table(
        BlockPath {
            steps: vec![
                PathStep::Block(0),
                PathStep::Cell { row: 1, col: 1 },
                PathStep::Block(0),
            ],
        },
        1,
        1,
    );
    let inner = pos(
        vec![
            PathStep::Block(0),
            PathStep::Cell { row: 1, col: 1 },
            PathStep::Block(0),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
        0,
    );
    let (out, caret) = nested
        .paragraph_above_leading_table(&inner, None)
        .expect("a paragraph above the nested table");
    let host = &table(&out, 0).rows[1].cells[1];
    assert!(host.blocks[0].as_paragraph().is_some());
    assert!(host.blocks[1].as_table().is_some());
    assert_eq!(
        caret.path.steps,
        [
            PathStep::Block(0),
            PathStep::Cell { row: 1, col: 1 },
            PathStep::Block(0),
        ]
    );
}
