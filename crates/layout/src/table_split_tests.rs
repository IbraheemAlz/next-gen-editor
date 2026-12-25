//! Issues #623 / #821 — a table row whose cell paragraphs carry spacing, cut
//! inside its cells: the two parts share the gap a break lands in as Word
//! shares it (the space-after above the break, what the next paragraph asks
//! for beyond it below), every other gap survives, and the row parts are as
//! tall as what they hold. A paragraph ends above the break only with its
//! space-after (issue #879).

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
            spare: 0.0,
            width: 50.0,
            runs: Default::default(),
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
        bars: Vec::new(),
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
        source: None,
    })
}

/// A cell stacking `(lines, before, after)` paragraphs, pushed down by a
/// `vAlign` offset of `shift`.
pub(crate) fn cell(paras: &[(usize, f32, f32)], shift: f32) -> TableCellBox {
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
        ..Default::default()
    }
}

pub(crate) fn row(mut cells: Vec<TableCellBox>) -> TableRowBox {
    for (i, c) in cells.iter_mut().enumerate() {
        c.grid_col = i as u32;
    }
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
        cells: cells.into(),
        header: false,
        cant_split: false,
        source_row: 0,
        exact_height: false,
        border_above: 0.0,
        border_below: 0.0,
        ..Default::default()
    }
}

fn tops(c: &TableCellBox) -> Vec<f32> {
    c.content.iter().map(|b| b.origin().y).collect()
}

/// The cut a page with `avail` left for `r` makes.
fn cut(r: &TableRowBox, avail: f32, rule: SplitRule, gap: GapRule) -> RowSplit {
    let split = split_row_in_cells(r, avail, rule, gap).expect("cut");
    assert!(split.head.size.height <= avail);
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
    /* The next page has room for one more line but not for the space below it:
    the row moves on whole, and on a page of its own the space is cut. */
    let gap = GapRule::Larger;
    assert!(split_row_in_cells(&tail, 30.0, SplitRule::EveryCell, gap).is_none());
    let again = cut(&tail, 30.0, SplitRule::AnyCell, gap);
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

/// A space-after that no page holds together with its line is cut at the
/// page's end: nothing continues.
#[test]
fn trailing_space_never_makes_a_blank_continuation() {
    let r = row(vec![cell(&[(1, 0.0, 40.0)], 0.0)]);
    let split = cut(&r, 50.0, SplitRule::AnyCell, GapRule::Larger);
    assert!(split.tail.is_none());
    assert_eq!(split.head.size.height, 50.0);
}

/// The same two last resorts behind a paragraph the document hides (issue
/// #857): its box holds nothing, so it is not what a page of the row's own
/// shows.
#[test]
fn a_hidden_first_paragraph_changes_no_last_resort() {
    let behind_hidden = |before: f32, after: f32| {
        let mut c = cell(&[(1, before, after)], 0.0);
        let hidden = ParagraphBox::collapsed(100.0, text_pipeline::ShapingDirection::Ltr);
        c.content.insert(0, LayoutBlock::Paragraph(hidden));
        row(vec![cell(&[(9, 0.0, 0.0)], 0.0), c])
    };
    let shown = |c: &TableCellBox| -> Vec<f32> {
        let blocks = c.content.iter().filter(|b| !b.is_collapsed());
        blocks.map(|b| b.origin().y).collect()
    };
    for (before, after) in [(0.0, 40.0), (40.0, 0.0)] {
        let r = behind_hidden(before, after);
        let split = cut(&r, 50.0, SplitRule::AnyCell, GapRule::Larger);
        assert_eq!(shown(&split.head.cells[1]), vec![0.0], "{before} {after}");
        let tail = split.tail.expect("the first cell continues");
        assert!(shown(&tail.cells[1]).is_empty(), "{before} {after}");
    }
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

/// Issue #879 (Word's page) — all the text of a paragraph has room and its
/// space-after has not: the last line goes on with the space, two lines under
/// widow control, and a paragraph that would leave one line behind whole.
#[test]
fn the_last_line_goes_on_with_its_space() {
    let row_of = |paras: &[(usize, f32, f32)], widow: bool| {
        let mut c = cell(paras, 0.0);
        for b in &mut c.content {
            if let LayoutBlock::Paragraph(p) = b {
                p.flow.widow_control = widow;
            }
        }
        row(vec![c])
    };
    let lines = |r: &TableRowBox| -> Vec<usize> {
        let blocks = r.cells[0].content.iter();
        blocks
            .map(|b| b.as_paragraph().expect("text").lines.len())
            .collect()
    };
    for (n, widow, above, below) in [
        (5, false, 4, 1),
        (5, true, 3, 2),
        (4, true, 2, 2),
        (2, false, 1, 1),
    ] {
        let r = row_of(&[(n, 0.0, 20.0)], widow);
        let text = n as f32 * 16.0;
        let split = cut(&r, text + 19.0 + 5.0, SplitRule::EveryCell, GapRule::Larger);
        let tail = split.tail.expect("continues");
        assert_eq!(lines(&split.head), vec![above], "{n} lines, {widow}");
        assert_eq!(lines(&tail), vec![below], "{n} lines, {widow}");
        assert_eq!(split.head.size.height, above as f32 * 16.0 + 5.0);
        assert_eq!(tail.size.height, below as f32 * 16.0 + 20.0 + 5.0);
    }
    let whole = |paras: &[(usize, f32, f32)], widow: bool, avail: f32| {
        split_row_in_cells(
            &row_of(paras, widow),
            avail,
            SplitRule::EveryCell,
            GapRule::Larger,
        )
    };
    for (n, widow) in [(3, true), (1, false)] {
        let avail = n as f32 * 16.0 + 24.0;
        assert!(whole(&[(n, 0.0, 20.0)], widow, avail).is_none(), "{n}");
        /* Under another paragraph only that one stays, with its own space. */
        let above = whole(&[(1, 0.0, 8.0), (n, 0.0, 20.0)], widow, avail + 24.0);
        let split = above.expect("cut");
        assert_eq!(lines(&split.head), vec![1]);
        assert_eq!(split.head.size.height, 16.0 + 8.0 + 5.0);
        assert_eq!(lines(&split.tail.expect("continues")), vec![n]);
    }
}

/// Issue #172 (Word's page) — widow and orphan control holds in a cell: a
/// paragraph leaves two lines on each side of the break or goes on whole, and
/// a row of which a cell would keep nothing goes with it.
#[test]
fn a_cut_leaves_two_lines_of_a_paragraph_on_each_side() {
    let row_of = |heights: &[usize], widow: bool| {
        let cells = heights.iter().map(|&n| {
            let mut c = cell(&[(n, 0.0, 0.0)], 0.0);
            if let LayoutBlock::Paragraph(p) = &mut c.content[0] {
                p.flow.widow_control = widow;
            }
            c
        });
        row(cells.collect())
    };
    let lines = |r: &TableRowBox| -> Vec<usize> {
        let first = |c: &TableCellBox| c.content[0].as_paragraph().expect("text").lines.len();
        r.cells.iter().map(first).collect()
    };
    let parts = |heights: &[usize], widow: bool, room: usize| {
        let avail = room as f32 * 16.0 + 5.0;
        let r = row_of(heights, widow);
        let split = split_row_in_cells(&r, avail, SplitRule::EveryCell, GapRule::Larger)?;
        Some((lines(&split.head), lines(&split.tail.expect("goes on"))))
    };
    /* Room for one line, for two: no cell may leave one behind. */
    assert_eq!(parts(&[5, 4], true, 1), None);
    assert_eq!(parts(&[4, 3], true, 2), None);
    assert_eq!(parts(&[5, 4], true, 2), Some((vec![2, 2], vec![3, 2])));
    /* The last line takes the one above it along. */
    assert_eq!(parts(&[5, 5], true, 4), Some((vec![3, 3], vec![2, 2])));
    /* A paragraph that does not ask for it parts at any line. */
    assert_eq!(parts(&[5, 4], false, 1), Some((vec![1, 1], vec![4, 3])));
    assert_eq!(parts(&[5, 5], false, 4), Some((vec![4, 4], vec![1, 1])));
}

/// Issue #1450 (Word's page) — "Keep lines together" in a cell: the paragraph
/// goes on whole. What stands above it stays, the cell beside it is cut as
/// ever, and a cell that would keep nothing takes the row along.
#[test]
fn a_cut_never_parts_a_kept_paragraph() {
    type Paras<'a> = &'a [(usize, bool)];
    let cell_of = |paras: &Paras| {
        let plain: Vec<_> = paras.iter().map(|&(n, _)| (n, 0.0, 0.0)).collect();
        let mut c = cell(&plain, 0.0);
        for (b, &(_, keep)) in c.content.iter_mut().zip(*paras) {
            if let LayoutBlock::Paragraph(p) = b {
                p.flow.keep_lines = keep;
            }
        }
        c
    };
    let lines = |r: &TableRowBox| -> Vec<Vec<usize>> {
        let of = |b: &LayoutBlock| b.as_paragraph().expect("text").lines.len();
        let cells = r.cells.iter();
        cells.map(|c| c.content.iter().map(of).collect()).collect()
    };
    let parts = |cells: &[Paras], room: usize, rule: SplitRule| {
        let r = row(cells.iter().map(cell_of).collect());
        let split = split_row_in_cells(&r, room as f32 * 16.0 + 5.0, rule, GapRule::Larger)?;
        Some((lines(&split.head), lines(&split.tail.expect("goes on"))))
    };
    let six = [(1, false); 6];
    assert_eq!(parts(&[&[(6, true)], &six], 3, SplitRule::EveryCell), None);
    assert_eq!(
        parts(
            &[&[(2, false), (6, true)], &[(8, false)]],
            4,
            SplitRule::EveryCell
        ),
        Some((vec![vec![2], vec![4]], vec![vec![6], vec![4]]))
    );
    assert_eq!(
        parts(
            &[&[(2, true), (4, false)], &[(6, false)]],
            3,
            SplitRule::EveryCell
        ),
        Some((vec![vec![2, 1], vec![3]], vec![vec![3], vec![3]]))
    );
    /* Longer than a page: on a page of the row's own it parts at any line. */
    assert_eq!(
        parts(&[&[(12, true)], &[(1, false)]], 8, SplitRule::AnyCell),
        Some((vec![vec![8], vec![1]], vec![vec![4], vec![]]))
    );
}

/// Issue #1357 — a row of 200 pt at least, 10 lines of 16 pt in it: the part
/// below a break is as high as what the part above has left of the 200.
#[test]
fn a_cut_row_keeps_its_stated_height() {
    let mut r = row(vec![cell(&[(10, 0.0, 0.0)], 0.0)]);
    r.at_least = 200.0;
    r.size.height = 200.0;
    /* 2 + 6 x 16 + 3 above, 200 - 101 below: 4 lines ask for 69. */
    let split = cut(&r, 110.0, SplitRule::EveryCell, GapRule::Larger);
    let tail = split.tail.expect("goes on");
    assert_eq!(split.head.size.height, 101.0);
    assert_eq!((tail.size.height, tail.at_least), (99.0, 99.0));
    assert!(tail.cells.iter().all(|c| c.size.height == 99.0));
    /* A second break goes on counting: 2 + 2 x 16 + 3 of the 99. */
    let split = cut(&tail, 40.0, SplitRule::EveryCell, GapRule::Larger);
    let last = split.tail.expect("goes on");
    assert_eq!(split.head.size.height, 37.0);
    assert_eq!(last.size.height, 62.0);
    /* Text that needs more has it. */
    r.at_least = 120.0;
    let tail = cut(&r, 110.0, SplitRule::EveryCell, GapRule::Larger).tail;
    assert_eq!(tail.expect("goes on").size.height, 69.0);
}

/// The room of the lines above and below each part is no part of the height
/// the row states.
#[test]
fn the_lines_of_a_cut_row_come_on_top_of_its_height() {
    let mut r = row(vec![cell(&[(10, 0.0, 0.0)], 0.0)]);
    /* A line of 1 above it, one of 4 closes the table. */
    r.border_above = 1.0;
    r.beside = 1.0;
    r.border_closing = 4.0;
    r.cells[0].padding_top += 1.0;
    r.at_least = 200.0;
    r.size.height = 201.0;
    r.close();
    assert_eq!((r.size.height, r.own_height()), (205.0, 200.0));
    let split = cut(&r, 114.0, SplitRule::EveryCell, GapRule::Larger);
    let mut tail = split.tail.expect("goes on");
    assert_eq!(split.head.own_height() + tail.own_height(), 200.0);
    assert_eq!(tail.own_height(), tail.at_least);
    /* So does the thicker one that opens a part of the table. */
    tail.border_opening = 3.0;
    tail.open(&engine::CellBorders::default());
    assert_eq!(tail.own_height(), tail.at_least);
}

/// A row that states no height is cut as before.
#[test]
fn a_cut_row_without_a_height_is_as_high_as_its_text() {
    let mut r = row(vec![cell(&[(10, 0.0, 0.0)], 0.0)]);
    r.size.height = 200.0;
    let split = cut(&r, 110.0, SplitRule::EveryCell, GapRule::Larger);
    let tail = split.tail.expect("goes on");
    assert_eq!((tail.size.height, tail.at_least), (69.0, 0.0));
}
