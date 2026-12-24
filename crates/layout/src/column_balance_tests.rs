//! Issue #1056 — balanced columns are the ordinary flow in columns of the
//! least height: paragraphs are cut at a line, tables between rows, and what
//! belongs together stays together.

use super::tests::{fake_paragraph, fake_table};
use super::*;

/// A line, and the page: 400 x 300 with 240 of text, 12 lines, 320 wide.
const LINE: f32 = 20.0;

fn page() -> PageGeometry {
    PageGeometry {
        width: 400.0,
        height: 300.0,
        margins: Margins {
            top: 30.0,
            right: 40.0,
            bottom: 30.0,
            left: 40.0,
        },
        header_offset: 10.0,
        footer_offset: 10.0,
        exact: Default::default(),
    }
}

/// Two columns of 150, the second one 170 to the right.
fn two_columns<'r>() -> Paginator<'r> {
    let mut pag = Paginator::with_default_bands(page(), None, None).with_strict_watchdog(true);
    pag.set_columns(2, 20.0);
    pag
}

fn lines(n: usize) -> ParagraphBox {
    fake_paragraph(n, LINE)
}

fn text(n: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(lines(n))
}

fn heading(n: usize) -> LayoutBlock {
    let mut p = lines(n);
    p.keep_next = true;
    LayoutBlock::Paragraph(p)
}

fn controlled(n: usize) -> LayoutBlock {
    let mut p = lines(n);
    p.flow.widow_control = true;
    LayoutBlock::Paragraph(p)
}

/// The blocks of `page`: which column, how far down, how many lines or rows.
fn placed(page: &PageBox) -> Vec<(usize, f32, usize)> {
    let place = |b: &LayoutBlock| {
        let units = match b {
            LayoutBlock::Paragraph(p) => p.lines.len(),
            LayoutBlock::Table(t) => t.rows.len(),
        };
        (usize::from(b.origin().x > 100.0), b.origin().y, units)
    };
    page.blocks.iter().map(place).collect()
}

/// `blocks` in a section of two columns that ends on its page, and where the
/// next section starts.
fn balanced(blocks: Vec<LayoutBlock>) -> (Vec<PageBox>, f32) {
    let mut pag = two_columns();
    for block in blocks {
        pag.push_block(block, 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    let cursor = pag.cursor_y();
    (pag.finish(), cursor)
}

fn on_one_page(blocks: Vec<LayoutBlock>) -> Vec<(usize, f32, usize)> {
    let (pages, _) = balanced(blocks);
    assert_eq!(pages.len(), 1);
    placed(&pages[0])
}

#[test]
fn a_paragraph_is_cut_at_the_line_that_makes_the_columns_even() {
    let (pages, cursor) = balanced(vec![text(10)]);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 5), (1, 0.0, 5)]);
    assert_eq!(cursor, 5.0 * LINE, "the next section starts below them");
    /* The first column is the fuller one. */
    assert_eq!(on_one_page(vec![text(9)]), [(0, 0.0, 5), (1, 0.0, 4)]);
    assert_eq!(on_one_page(vec![text(1)]), [(0, 0.0, 1)]);
}

/// The cut falls in whichever paragraph stands there.
#[test]
fn the_cut_goes_through_the_paragraph_in_the_middle() {
    assert_eq!(
        on_one_page(vec![text(2), text(7), text(1)]),
        [
            (0, 0.0, 2),
            (0, 2.0 * LINE, 3),
            (1, 0.0, 4),
            (1, 4.0 * LINE, 1)
        ]
    );
}

#[test]
fn three_columns_share_the_lines() {
    let mut pag = Paginator::with_default_bands(page(), None, None).with_strict_watchdog(true);
    pag.set_columns(3, 10.0);
    pag.push_block(text(11), 0.0, 0.0);
    pag.balance_current_section_columns();
    let pages = pag.finish();
    let at: Vec<(f32, usize)> = pages[0]
        .blocks
        .iter()
        .map(|b| (b.origin().x, b.as_paragraph().expect("text").lines.len()))
        .collect();
    assert_eq!(at, [(0.0, 4), (110.0, 4), (220.0, 3)]);
}

/// A paragraph the page's own columns cut is balanced as if they had not: 14
/// lines are 12 + 2 in the flow and 7 + 7 in the balance, in two pieces.
#[test]
fn a_paragraph_the_flow_cut_is_whole_again_before_it_is_balanced() {
    assert_eq!(on_one_page(vec![text(14)]), [(0, 0.0, 7), (1, 0.0, 7)]);
    /* Also when the cut one is not the first and not the last. */
    assert_eq!(
        on_one_page(vec![text(8), text(8), text(2)]),
        [
            (0, 0.0, 8),
            (0, 8.0 * LINE, 1),
            (1, 0.0, 7),
            (1, 7.0 * LINE, 2)
        ]
    );
}

/// The balance joins what the flow cut, so blocks of the next section stand
/// where its pieces were. They are not taken for them.
#[test]
fn two_sections_on_one_page_keep_their_own_text() {
    let mut pag = Paginator::with_default_bands(page(), None, None).with_strict_watchdog(true);
    pag.set_columns(3, 10.0);
    for _ in 0..3 {
        pag.push_block(text(10), 0.0, 0.0);
    }
    assert_eq!(pag.current_blocks().len(), 5, "the last two are cut");
    pag.balance_current_section_columns();
    pag.set_columns(2, 20.0);
    pag.push_block(text(4), 0.0, 0.0);
    pag.balance_current_section_columns();
    let pages = pag.finish();
    let lines: Vec<usize> = placed(&pages[0]).iter().map(|b| b.2).collect();
    assert_eq!(lines, [10, 10, 10, 2, 2]);
}

/// What went to an earlier page is not touched; the rest of the paragraph on
/// this one is balanced.
#[test]
fn only_the_last_page_is_balanced() {
    let (pages, _) = balanced(vec![text(30)]);
    assert_eq!(pages.len(), 2);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 12), (1, 0.0, 12)]);
    assert_eq!(placed(&pages[1]), [(0, 0.0, 3), (1, 0.0, 3)]);
}

/// A heading never ends a column: at three lines each it would, so the
/// columns get one line more.
#[test]
fn a_heading_goes_with_the_paragraph_behind_it() {
    assert_eq!(
        on_one_page(vec![text(2), heading(1), text(3)]),
        [
            (0, 0.0, 2),
            (0, 2.0 * LINE, 1),
            (0, 3.0 * LINE, 1),
            (1, 0.0, 2)
        ]
    );
    /* The heading and its paragraph start the second column. */
    let mut whole = lines(3);
    whole.flow.keep_lines = true;
    assert_eq!(
        on_one_page(vec![text(4), heading(1), LayoutBlock::Paragraph(whole)]),
        [(0, 0.0, 4), (1, 0.0, 1), (1, LINE, 3)]
    );
}

/// Widow control: no single line of a paragraph alone at the end or at the top
/// of a column. Three lines cannot be cut at all.
#[test]
fn a_single_line_is_never_left_alone() {
    assert_eq!(on_one_page(vec![controlled(3)]), [(0, 0.0, 3)]);
    assert_eq!(on_one_page(vec![controlled(4)]), [(0, 0.0, 2), (1, 0.0, 2)]);
    /* 3 + 3 would leave one line of the second paragraph in column 1. */
    assert_eq!(
        on_one_page(vec![controlled(2), controlled(4)]),
        [(0, 0.0, 2), (0, 2.0 * LINE, 2), (1, 0.0, 2)]
    );
}

#[test]
fn a_kept_paragraph_is_not_cut() {
    let kept = |n: usize| {
        let mut p = lines(n);
        p.flow.keep_lines = true;
        LayoutBlock::Paragraph(p)
    };
    assert_eq!(
        on_one_page(vec![kept(5), kept(3)]),
        [(0, 0.0, 5), (1, 0.0, 3)]
    );
    /* Too high for one column of the page: cut as on a page, and even. */
    let mut pag = Paginator::with_default_bands(page(), None, None);
    pag.set_columns(2, 20.0);
    pag.push_block(kept(16), 0.0, 0.0);
    pag.balance_current_section_columns();
    assert_eq!(placed(&pag.finish()[0]), [(0, 0.0, 8), (1, 0.0, 8)]);
}

/// A table is cut between rows, and a header row stands over both parts.
#[test]
fn a_table_is_cut_between_its_rows() {
    let table = |rows: &[(f32, bool)]| LayoutBlock::Table(fake_table(rows));
    let plain = [(LINE, false); 6];
    assert_eq!(on_one_page(vec![table(&plain)]), [(0, 0.0, 3), (1, 0.0, 3)]);
    let mut headed = [(LINE, false); 7];
    headed[0].1 = true;
    let (pages, _) = balanced(vec![table(&headed)]);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 4), (1, 0.0, 4)]);
    for block in &pages[0].blocks {
        let LayoutBlock::Table(t) = block else {
            panic!("a table");
        };
        assert!(t.rows[0].header, "the header row is repeated");
    }
    /* Cut by the page's own columns before: 14 rows are 12 + 2 there. */
    assert_eq!(
        on_one_page(vec![table(&[(LINE, false); 14])]),
        [(0, 0.0, 7), (1, 0.0, 7)]
    );
}

/// The gaps between paragraphs are the flow's: the larger of the two, none at
/// the top of a column but the section's first.
#[test]
fn the_gaps_are_the_flows() {
    let mut pag = two_columns();
    for _ in 0..3 {
        pag.push_block(text(3), 6.0, 10.0);
    }
    pag.balance_current_section_columns();
    /* 6 + 60 + 10 + 20 | 40 + 10 + 60: the least height both stay under. */
    assert_eq!(pag.cursor_y(), 110.0 + 10.0);
    assert_eq!(
        placed(&pag.finish()[0]),
        [(0, 6.0, 3), (0, 76.0, 1), (1, 0.0, 2), (1, 50.0, 3)]
    );
}

/// A section below a title has the rest of the page, and its columns open
/// where it starts.
#[test]
fn a_section_below_a_title_uses_what_is_left() {
    let mut pag = Paginator::with_default_bands(page(), None, None).with_strict_watchdog(true);
    pag.push_block(text(4), 0.0, 0.0);
    pag.balance_current_section_columns();
    pag.set_section_cursor(page());
    pag.set_columns(2, 20.0);
    /* Eight lines of room: 8 + 3 in the flow. */
    pag.push_block(text(11), 0.0, 0.0);
    pag.balance_current_section_columns();
    pag.set_columns(1, 0.0);
    pag.push_block(text(1), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        placed(&pages[0]),
        [(0, 0.0, 4), (0, 80.0, 6), (1, 80.0, 5), (0, 200.0, 1)]
    );
}

fn boxed(n: usize, id: u32) -> LayoutBlock {
    let edge = Some(engine::BorderStroke {
        style: engine::BorderStyle::Single,
        size_eighth_pt: 8,
        space_pt: Some(4),
        ..Default::default()
    });
    let strokes = engine::CellBorders {
        top: edge.clone(),
        left: edge.clone(),
        bottom: edge.clone(),
        right: edge,
        ..Default::default()
    };
    let mut p = lines(n);
    p.source_paragraph_id = id;
    p.set_borders(crate::ParagraphBorders::new(&strokes, [0.0; 2], 1.0));
    LayoutBlock::Paragraph(p)
}

/// Room above and below the text of each block (a border's 5, or nothing where
/// the box goes on).
fn rooms(page: &PageBox) -> Vec<(f32, f32)> {
    page.blocks
        .iter()
        .filter_map(LayoutBlock::as_paragraph)
        .map(|p| {
            let above = p.text_top();
            (above, p.size.height - above - p.text_height())
        })
        .collect()
}

/// A bordered paragraph is one box over both columns, open at the cut, and one
/// that came from the page before stays open at its top.
#[test]
fn a_border_box_is_open_where_a_column_ends() {
    let (pages, _) = balanced(vec![boxed(8, 1)]);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 4), (1, 0.0, 4)]);
    assert_eq!(rooms(&pages[0]), [(5.0, 0.0), (0.0, 5.0)]);

    /* 11 lines under the top border, 12, and 7 on the next page. */
    let (pages, _) = balanced(vec![boxed(30, 1)]);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 11), (1, 0.0, 12)]);
    assert_eq!(placed(&pages[1]), [(0, 0.0, 4), (1, 0.0, 3)]);
    assert_eq!(rooms(&pages[1]), [(0.0, 0.0), (0.0, 5.0)]);

    /* The next member of a box that stands on the page before: there is room
    for one more line there, which widow control does not leave alone. */
    let mut next = boxed(4, 2);
    if let LayoutBlock::Paragraph(p) = &mut next {
        p.flow.widow_control = true;
    }
    let (pages, _) = balanced(vec![boxed(22, 1), next]);
    assert_eq!(placed(&pages[0]), [(0, 0.0, 11), (1, 0.0, 11)]);
    assert_eq!(placed(&pages[1]), [(0, 0.0, 2), (1, 0.0, 2)]);
    assert_eq!(rooms(&pages[1]), [(0.0, 0.0), (0.0, 5.0)]);
}

/// The height is searched for, not guessed: with blocks of any size nothing
/// passes the deepest column, nothing is lost, and one step less would not
/// hold the text.
#[test]
fn the_height_is_the_least_one() {
    let mut seed = 7_u32;
    let mut next = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    for round in 0..200 {
        let blocks: Vec<LayoutBlock> = (0..1 + next(6))
            .map(|_| text(1 + next(4) as usize))
            .collect();
        let total: usize = blocks
            .iter()
            .filter_map(LayoutBlock::as_paragraph)
            .map(|p| p.lines.len())
            .sum();
        let (pages, cursor) = balanced(blocks);
        assert_eq!(pages.len(), 1, "round {round}");
        let at = placed(&pages[0]);
        assert_eq!(
            at.iter().map(|b| b.2).sum::<usize>(),
            total,
            "round {round}"
        );
        assert_eq!(
            cursor,
            total.div_ceil(2) as f32 * LINE,
            "round {round}: {at:?}"
        );
    }
}

/// A section with many short paragraphs asks for a handful of arrangements,
/// not for one per line of the page.
#[test]
fn a_long_section_is_balanced_in_a_few_tries() {
    let mut geometry = page();
    geometry.height = 60.0 + 400.0 * LINE;
    let mut pag = Paginator::with_default_bands(geometry, None, None).with_strict_watchdog(true);
    pag.set_columns(2, 20.0);
    for _ in 0..250 {
        pag.push_block(text(3), 0.0, 0.0);
    }
    pag.balance_current_section_columns();
    assert_eq!(pag.cursor_y(), 375.0 * LINE);
}
