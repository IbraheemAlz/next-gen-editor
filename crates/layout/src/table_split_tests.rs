//! Issue #623 — a table row whose cell paragraphs carry spacing, cut
//! inside its cells: the gap a break lands in is swallowed by it, the
//! continuation opens without a space-before (the body's page-top rule),
//! every other gap survives, and the row parts are as tall as what they
//! hold.

use crate::boxes::{
    LayoutBlock, LineBox, LineHyphen, ParaFlow, ParagraphBox, Point, Size, StackCursor,
    TableCellBox, TableRowBox, stacked_height,
};
use crate::table_split::{SplitRule, split_row_in_cells};

/// `n` lines of 16 pt.
fn paragraph(n: usize) -> LayoutBlock {
    let lines = (0..n)
        .map(|i| LineBox {
            origin: Point {
                x: 0.0,
                y: i as f32 * 16.0,
            },
            baseline: 12.0,
            height: 16.0,
            width: 50.0,
            runs: Vec::new(),
            alignment: text_pipeline::Alignment::Start,
            source_start: 0,
            segments: Vec::new(),
            segment: 0,
            hyphen: LineHyphen::None,
        })
        .collect();
    LayoutBlock::Paragraph(ParagraphBox {
        origin: Point::default(),
        size: Size {
            width: 100.0,
            height: n as f32 * 16.0,
        },
        lines,
        direction: text_pipeline::ShapingDirection::Ltr,
        marker: None,
        source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
    })
}

/// A cell stacking `(lines, before, after)` paragraphs, pushed down by a
/// `vAlign` offset of `shift`.
fn cell(paras: &[(usize, f32, f32)], shift: f32) -> TableCellBox {
    let mut at = StackCursor::default();
    let mut content: Vec<LayoutBlock> = Vec::new();
    for &(n, before, after) in paras {
        let mut b = paragraph(n);
        at.place(content.last_mut(), &mut b, before, after);
        content.push(b);
    }
    assert_eq!(stacked_height(&content), at.top_for(0.0));
    for b in &mut content {
        let mut o = b.origin();
        o.y += shift;
        b.set_origin(o);
    }
    TableCellBox {
        origin: Point::default(),
        size: Size {
            width: 100.0,
            height: 0.0,
        },
        grid_span: 1,
        v_merge: engine::VMergeRole::None,
        borders: engine::CellBorders::default(),
        shading: None,
        content,
        padding_left: 0.0,
        padding_top: 2.0,
        padding_right: 0.0,
        padding_bottom: 3.0,
        content_offset: 0,
    }
}

fn row(cells: Vec<TableCellBox>) -> TableRowBox {
    let height = cells
        .iter()
        .map(|c| stacked_height(&c.content) + c.padding_top + c.padding_bottom)
        .fold(0.0_f32, f32::max);
    TableRowBox {
        origin: Point::default(),
        size: Size {
            width: 200.0,
            height,
        },
        cells,
        header: false,
        cant_split: false,
        source_row: 0,
        exact_height: false,
    }
}

fn tops(c: &TableCellBox) -> Vec<f32> {
    c.content.iter().map(|b| b.origin().y).collect()
}

/// Cut between two paragraphs: 6 + 16 | gap | 16 + max(12, 6) + 16 + 12.
#[test]
fn a_cut_between_paragraphs_swallows_the_gap() {
    let p = (1usize, 6.0, 12.0);
    let r = row(vec![cell(&[p, p, p], 0.0)]);
    assert_eq!(r.size.height, 6.0 + 3.0 * 28.0 + 5.0);
    /* Room for the first paragraph and its space-after, not for the next. */
    let split = split_row_in_cells(&r, 50.0, SplitRule::EveryCell).expect("cut");
    let tail = split.tail.expect("continues");
    assert_eq!(tops(&split.head.cells[0]), vec![6.0]);
    assert_eq!(split.head.size.height, 6.0 + 16.0 + 5.0, "text only");
    assert_eq!(tail.cells[0].content_offset, 1);
    assert_eq!(tops(&tail.cells[0]), vec![0.0, 28.0], "opens at its top");
    assert_eq!(
        tail.size.height,
        28.0 + 16.0 + 12.0 + 5.0,
        "the last after counts"
    );
    /* The continuation is itself cut the same way on the next page. */
    let again = split_row_in_cells(&tail, 30.0, SplitRule::EveryCell).expect("cut");
    assert_eq!(tops(&again.head.cells[0]), vec![0.0]);
    let rest = again.tail.expect("continues");
    assert_eq!(rest.cells[0].content_offset, 2);
    assert_eq!(tops(&rest.cells[0]), vec![0.0]);
}

/// Cut inside a paragraph: its head keeps the gap above it, its tail the
/// gap below it.
#[test]
fn a_cut_inside_a_paragraph_keeps_the_outer_gaps() {
    let r = row(vec![cell(&[(4, 10.0, 20.0), (1, 0.0, 8.0)], 0.0)]);
    let split = split_row_in_cells(&r, 5.0 + 10.0 + 33.0, SplitRule::EveryCell).expect("cut");
    let tail = split.tail.expect("continues");
    assert_eq!(tops(&split.head.cells[0]), vec![10.0]);
    assert_eq!(split.head.cells[0].content[0].size().height, 32.0);
    assert_eq!(split.head.size.height, 10.0 + 32.0 + 5.0);
    assert_eq!(tops(&tail.cells[0]), vec![0.0, 32.0 + 20.0]);
    assert_eq!(tail.size.height, 52.0 + 16.0 + 8.0 + 5.0);
}

/// A centred cell's `vAlign` offset goes, its space-before stays (#155).
#[test]
fn the_v_align_offset_is_not_the_space_before() {
    let r = row(vec![
        cell(&[(6, 0.0, 0.0)], 0.0),
        cell(&[(1, 7.0, 0.0)], 30.0),
    ]);
    let split = split_row_in_cells(&r, 5.0 + 40.0, SplitRule::EveryCell).expect("cut");
    assert_eq!(tops(&split.head.cells[1]), vec![7.0]);
}

/// Only the last paragraph's space-after overruns: nothing continues, the
/// row part ends at the page's edge.
#[test]
fn trailing_space_never_makes_a_blank_continuation() {
    let r = row(vec![cell(&[(2, 0.0, 40.0)], 0.0)]);
    let split = split_row_in_cells(&r, 50.0, SplitRule::AnyCell).expect("cut");
    assert!(split.tail.is_none());
    assert_eq!(split.head.size.height, 50.0);
}
