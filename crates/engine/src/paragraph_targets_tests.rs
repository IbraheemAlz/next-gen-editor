//! Issue #901 — which paragraphs of a selection a paragraph tool acts on
//! (`DocumentTree::paragraph_targets`).

use crate::{Block, BlockPath, DocumentTree, LogicalPos, Paragraph, PathStep, SpanStyle, StyleRun};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn in_cell(row: u32, col: u32, inner: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(
        BlockPath {
            steps: vec![
                PathStep::Block(1),
                PathStep::Cell { row, col },
                PathStep::Block(inner),
            ],
        },
        offset,
    )
}

/// The paragraphs a tool over `a..b` acts on, as positions of their starts.
fn acted_on(d: &DocumentTree, a: &LogicalPos, b: &LogicalPos, end_mark: bool) -> Vec<BlockPath> {
    let targets = d.range_targets_with_end_mark(a, b, end_mark);
    let held = d.paragraph_targets(&targets);
    held.iter().map(|t| t.path.clone()).collect()
}

fn tops(blocks: &[u32]) -> Vec<BlockPath> {
    blocks.iter().map(|b| BlockPath::top(*b)).collect()
}

#[test]
fn a_paragraph_the_selection_only_ends_at_is_not_held() {
    let d = DocumentTree::from_paragraphs(["one", "two", "three"].map(String::from));
    /* Shift+Down over one line, and over two. */
    assert_eq!(acted_on(&d, &at(0, 0), &at(1, 0), false), tops(&[0]));
    assert_eq!(acted_on(&d, &at(0, 2), &at(2, 0), false), tops(&[0, 1]));
    /* Only the mark of the first one: its paragraph. */
    assert_eq!(acted_on(&d, &at(0, 3), &at(1, 0), false), tops(&[0]));
    /* One character of the next, and it is held. */
    assert_eq!(acted_on(&d, &at(0, 0), &at(1, 1), false), tops(&[0, 1]));
    /* A bare caret, and a selection inside one paragraph. */
    assert_eq!(acted_on(&d, &at(1, 0), &at(1, 0), false), tops(&[1]));
    assert_eq!(acted_on(&d, &at(1, 0), &at(1, 2), false), tops(&[1]));
    assert!(d.paragraph_targets(&[]).is_empty());
}

#[test]
fn an_empty_paragraph_is_held_by_its_mark() {
    let d = DocumentTree::from_paragraphs(["one", "", "", "four"].map(String::from));
    /* Across the empty ones: their marks are selected. */
    assert_eq!(acted_on(&d, &at(0, 0), &at(3, 0), false), tops(&[0, 1, 2]));
    /* Up to the last empty one: it is only touched … */
    assert_eq!(acted_on(&d, &at(0, 0), &at(2, 0), false), tops(&[0, 1]));
    /* … unless the selection holds its mark too (Select All). */
    assert_eq!(acted_on(&d, &at(0, 0), &at(2, 0), true), tops(&[0, 1, 2]));
}

#[test]
fn a_table_is_held_row_by_row() {
    let d = DocumentTree::from_text("head")
        .insert_table(BlockPath::top(1), 1, 2)
        .insert_text(at(2, 0), "tail");
    /* From the body to the end of the row, whose last cell is empty: the
    row is selected, that cell with it. */
    let row = acted_on(&d, &at(0, 0), &in_cell(0, 1, 0, 0), false);
    assert_eq!(row.last(), Some(&in_cell(0, 1, 0, 0).path));
    assert_eq!(row.len(), 3);
    /* From inside the table to the start of the paragraph below it. */
    let out = acted_on(&d, &in_cell(0, 0, 0, 0), &at(2, 0), false);
    assert_eq!(
        out,
        [in_cell(0, 0, 0, 0).path, in_cell(0, 1, 0, 0).path].to_vec()
    );
}

#[test]
fn two_paragraphs_of_one_cell_follow_the_same_rule() {
    let d = DocumentTree::from_text("head")
        .insert_table(BlockPath::top(1), 1, 1)
        .insert_text(in_cell(0, 0, 0, 0), "abcd")
        .split_paragraph(in_cell(0, 0, 0, 2));
    let (first, second) = (in_cell(0, 0, 0, 0), in_cell(0, 0, 1, 0));
    assert_eq!(
        acted_on(&d, &first, &second, false),
        vec![first.path.clone()]
    );
    let past = in_cell(0, 0, 1, 1);
    assert_eq!(acted_on(&d, &first, &past, false).len(), 2);
}

/// Hidden text at the start of the next paragraph shows nobody that the
/// selection goes past its start.
#[test]
fn hidden_text_in_front_does_not_make_a_paragraph_held() {
    let hidden = Paragraph {
        text: "hidden shown".into(),
        spans: vec![StyleRun {
            start: 0,
            end: 7,
            style: SpanStyle {
                vanish: Some(true),
                ..SpanStyle::default()
            },
        }],
        ..Paragraph::default()
    };
    let d = DocumentTree::from_blocks(vec![
        Block::Paragraph(Paragraph {
            text: "one".into(),
            ..Paragraph::default()
        }),
        Block::Paragraph(hidden),
    ]);
    assert_eq!(acted_on(&d, &at(0, 0), &at(1, 7), false), tops(&[0]));
    assert_eq!(acted_on(&d, &at(0, 0), &at(1, 8), false), tops(&[0, 1]));
}
