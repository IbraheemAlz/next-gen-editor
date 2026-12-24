//! Issues #623 / #821 — a table row whose cell paragraphs carry spacing, cut
//! inside its cells: the two parts share the gap a break lands in as Word
//! shares it (the space-after above the break, what the next paragraph asks
//! for beyond it below), every other gap survives, and the row parts are as
//! tall as what they hold.

use crate::boxes::{
    GapRule, LayoutBlock, LineBox, LineHyphen, ParaFlow, ParagraphBox, Point, Size, StackCursor,
    TableCellBox, TableRowBox, stacked_height,
};
use crate::table_split::{RowSplit, SplitRule, split_row_in_cells};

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
        border_below: 0.0,
        closed: false,
    }
}

fn tops(c: &TableCellBox) -> Vec<f32> {
    c.content.iter().map(|b| b.origin().y).collect()
}

/// The cut a page with `avail` left for `r` makes, its space-after kept.
fn cut(r: &TableRowBox, avail: f32, rule: SplitRule, gap: GapRule) -> RowSplit {
    let mut split = split_row_in_cells(r, avail, rule, gap).expect("cut");
    let text = split.head.size.height;
    split.keep_space_after(avail);
    assert!(split.head.size.height >= text && split.head.size.height <= avail);
    split
}

/// Cut between two paragraphs: 6 + 16 + 12 | 16 + max(12, 6) + 16 + 12. The 12
/// after stay above the break and are more than the 6 before ask for.
#[test]
fn a_cut_between_paragraphs_keeps_the_space_after_above_it() {
    let p = (1usize, 6.0, 12.0);
    let r = row(vec![cell(&[p, p, p], 0.0)]);
    assert_eq!(r.size.height, 6.0 + 3.0 * 28.0 + 5.0);
    /* Room for the first paragraph and its space-after, not for the next. */
    let split = split_row_in_cells(&r, 50.0, SplitRule::EveryCell, GapRule::Larger).expect("cut");
    assert_eq!(
        split.head.size.height,
        6.0 + 16.0 + 5.0,
        "the text decides the cut and its notes"
    );
    let split = cut(&r, 50.0, SplitRule::EveryCell, GapRule::Larger);
    let tail = split.tail.expect("continues");
    assert_eq!(tops(&split.head.cells[0]), vec![6.0]);
    assert_eq!(split.head.size.height, 6.0 + 16.0 + 12.0 + 5.0);
    assert_eq!(split.head.cells[0].size.height, split.head.size.height);
    assert_eq!(tail.cells[0].content_offset, 1);
    assert_eq!(tops(&tail.cells[0]), vec![0.0, 28.0]);
    assert_eq!(
        tail.size.height,
        28.0 + 16.0 + 12.0 + 5.0,
        "the last after counts"
    );
    /* The continuation is itself cut the same way on the next page, where not
    all of the space-after has room. */
    let again = cut(&tail, 30.0, SplitRule::EveryCell, GapRule::Larger);
    assert_eq!(tops(&again.head.cells[0]), vec![0.0]);
    assert_eq!(again.head.size.height, 30.0, "never past the page");
    let rest = again.tail.expect("continues");
    assert_eq!(rest.cells[0].content_offset, 2);
    assert_eq!(tops(&rest.cells[0]), vec![0.0]);
}

/// What the lower paragraph asks for beyond the space-after opens the
/// continuation; where the two spacings add up, all of it does.
#[test]
fn the_rest_of_the_gap_opens_the_continuation() {
    let r = row(vec![cell(&[(2, 0.0, 10.0), (3, 20.0, 0.0)], 0.0)]);
    for (gap, rest) in [(GapRule::Larger, 10.0), (GapRule::Sum, 20.0)] {
        let split = cut(&r, 60.0, SplitRule::EveryCell, gap);
        assert_eq!(split.head.size.height, 32.0 + 10.0 + 5.0, "{gap:?}");
        let tail = split.tail.expect("continues");
        assert_eq!(tops(&tail.cells[0]), vec![rest], "{gap:?}");
        assert_eq!(tail.size.height, rest + 48.0 + 5.0, "{gap:?}");
        /* Cut again inside that paragraph: the rest stays above its lines. */
        let again = cut(&tail, rest + 32.0 + 5.0, SplitRule::EveryCell, gap);
        assert_eq!(tops(&again.head.cells[0]), vec![rest], "{gap:?}");
        assert_eq!(again.head.size.height, rest + 32.0 + 5.0, "{gap:?}");
        assert_eq!(tops(&again.tail.expect("rest").cells[0]), vec![0.0]);
    }
}

/// The last resort, on a page of the row's own: a space-before that leaves no
/// room for a line gives way, since the next page has no more room for it.
#[test]
fn a_space_before_that_fills_the_page_gives_way() {
    let r = row(vec![
        cell(&[(9, 0.0, 0.0)], 0.0),
        cell(&[(1, 40.0, 0.0), (1, 7.0, 0.0)], 0.0),
    ]);
    assert!(
        split_row_in_cells(&r, 50.0, SplitRule::EveryCell, GapRule::Larger).is_none(),
        "a row that may still land whole moves on"
    );
    /* 45 pt inside the cell: 40 + 16 do not fit, 16 + 7 + 16 do. */
    let split = cut(&r, 50.0, SplitRule::AnyCell, GapRule::Larger);
    assert_eq!(tops(&split.head.cells[1]), vec![0.0, 23.0]);
    let tail = split.tail.expect("the first cell continues");
    assert!(tail.cells[1].content.is_empty());
}

/// Cut inside a paragraph: its head keeps the gap above it, its tail the
/// gap below it.
#[test]
fn a_cut_inside_a_paragraph_keeps_the_outer_gaps() {
    let r = row(vec![cell(&[(4, 10.0, 20.0), (1, 0.0, 8.0)], 0.0)]);
    let split = cut(&r, 5.0 + 10.0 + 33.0, SplitRule::EveryCell, GapRule::Larger);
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
    let split = cut(&r, 5.0 + 40.0, SplitRule::EveryCell, GapRule::Larger);
    assert_eq!(tops(&split.head.cells[1]), vec![7.0]);
}

/// Only the last paragraph's space-after overruns: nothing continues, the
/// row part ends at the page's edge.
#[test]
fn trailing_space_never_makes_a_blank_continuation() {
    let r = row(vec![cell(&[(2, 0.0, 40.0)], 0.0)]);
    let split = cut(&r, 50.0, SplitRule::AnyCell, GapRule::Larger);
    assert!(split.tail.is_none());
    assert_eq!(split.head.size.height, 50.0);
}

/// Only the row's own height overruns: each cell's text stays where its `vAlign`
/// put it while that is inside the shorter row, and moves up when it is not.
#[test]
fn a_row_shortened_to_the_page_keeps_every_cells_text() {
    let mut r = row(vec![
        cell(&[(1, 0.0, 0.0)], 20.0),
        cell(&[(1, 0.0, 0.0)], 80.0),
    ]);
    r.size.height = 101.0;
    let split = cut(&r, 50.0, SplitRule::AnyCell, GapRule::Larger);
    assert!(split.tail.is_none());
    assert_eq!(split.head.size.height, 50.0);
    assert_eq!(tops(&split.head.cells[0]), vec![20.0]);
    assert_eq!(tops(&split.head.cells[1]), vec![0.0]);
}
