//! Issue #1003 — a continuous section on a page it did not open: the page
//! keeps its size, its top and bottom margins, its header and its number; the
//! section's side margins and columns are its own from the first line on, and
//! every one of those columns opens where the section starts.

use super::tests::{fake_band, fake_paragraph};
use super::*;

/// 400 x 300 with 30 above and below: 240 of text, 12 lines of 20.
fn page(left: f32, right: f32, top: f32) -> PageGeometry {
    PageGeometry {
        width: 400.0,
        height: 300.0,
        margins: Margins {
            top,
            right,
            bottom: 30.0,
            left,
        },
        header_offset: 10.0,
        footer_offset: 10.0,
        exact: Default::default(),
    }
}

/// The section that opens the page: 320 wide.
fn front() -> PageGeometry {
    page(40.0, 40.0, 30.0)
}

/// The section that joins it: 240 wide, 60 further right, a lower top.
fn joining() -> PageGeometry {
    page(100.0, 60.0, 60.0)
}

fn header(tag: u32) -> HeaderBands {
    HeaderBands {
        default: Some(fake_band(tag)),
        first: Some(fake_band(tag + 1)),
        even: None,
    }
}

fn paginator<'r>() -> Paginator<'r> {
    Paginator::new(front(), header(10), HeaderBands::default(), false, false)
        .with_strict_watchdog(true)
}

/// The next section starts here, as the engine hands it over.
fn join(pag: &mut Paginator, geometry: PageGeometry, title: bool, columns: &ColumnSpec, rtl: bool) {
    pag.balance_current_section_columns();
    pag.set_section_cursor(geometry);
    pag.set_section_bands(header(20), HeaderBands::default(), title);
    pag.set_section_columns(columns, 1.0, rtl);
}

fn text(lines: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(fake_paragraph(lines, 20.0))
}

fn at(page: &PageBox) -> Vec<(f32, f32)> {
    let origin = |b: &LayoutBlock| (b.origin().x, b.origin().y);
    page.blocks.iter().map(origin).collect()
}

fn header_tag(page: &PageBox) -> u32 {
    let band = page.header.as_ref().expect("a header");
    band.blocks[0]
        .as_paragraph()
        .expect("text")
        .source_paragraph_id
}

#[test]
fn the_page_stays_as_it_was_opened() {
    let mut pag = paginator();
    pag.push_block(text(2), 0.0, 0.0);
    join(&mut pag, joining(), false, &ColumnSpec::single(), false);
    assert_eq!(pag.column_width(), 240.0, "laid out at its own width");
    pag.push_block(text(15), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages.len(), 2);

    let first = &pages[0];
    assert_eq!((first.margins.left, first.margins.top), (40.0, 30.0));
    assert_eq!(header_tag(first), 10);
    assert_eq!(at(first), [(0.0, 0.0), (60.0, 40.0)]);
    let band = |i| {
        let b = first.column_band_of(i);
        (b.x, b.width)
    };
    assert_eq!((band(0), band(1)), ((0.0, 320.0), (60.0, 240.0)));
    assert_eq!(first.side_margins_of(0), (40.0, 40.0));
    assert_eq!(first.side_margins_of(1), (100.0, 60.0));

    let second = &pages[1];
    assert_eq!((second.margins.left, second.margins.top), (100.0, 60.0));
    assert_eq!(header_tag(second), 20);
    assert_eq!(at(second), [(0.0, 0.0)]);
    assert!(second.decor.columns.is_empty());
    /* 240 - 40 leaves ten lines on the first page. */
    let lines = |p: &PageBox| p.blocks.last().unwrap().as_paragraph().unwrap().lines.len();
    assert_eq!((lines(first), lines(second)), (10, 5));
}

/// Sections with one page setup record nothing: a page whose text all runs
/// across its text area is what it always was.
#[test]
fn a_section_with_the_same_margins_leaves_no_trace() {
    let mut pag = paginator();
    pag.push_block(text(2), 0.0, 0.0);
    join(&mut pag, front(), false, &ColumnSpec::single(), false);
    pag.push_block(text(2), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(at(&pages[0]), [(0.0, 0.0), (0.0, 40.0)]);
    assert!(pages[0].decor.columns.is_empty());
}

/// `<w:mirrorMargins/>`: on an even page both sections swap their sides, so
/// the text stands 60 - 40 further right there.
#[test]
fn mirrored_margins_mirror_both_sections() {
    let mut pag = paginator().with_mirror_margins(true);
    pag.set_page_numbering(
        engine::PageNumType {
            start: Some(2),
            ..Default::default()
        },
        0,
    );
    pag.push_block(text(2), 0.0, 0.0);
    join(&mut pag, joining(), false, &ColumnSpec::single(), false);
    pag.push_block(text(1), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages[0].page_number, 2);
    assert_eq!(at(&pages[0]), [(0.0, 0.0), (20.0, 40.0)]);
    assert_eq!(pages[0].side_margins_of(1), (60.0, 100.0));
}

/// Two columns of 110 with 20 between them, right to left: the first one is
/// the right one, and both open under the title, on the next page at its top.
#[test]
fn every_column_opens_where_the_section_starts() {
    let columns = ColumnSpec::equal(2, 20.0);
    for (rtl, xs) in [(false, [60.0, 190.0]), (true, [190.0, 60.0])] {
        let mut pag = paginator();
        pag.push_block(text(2), 0.0, 8.0);
        join(&mut pag, joining(), false, &columns, rtl);
        assert_eq!(pag.column_width(), 110.0);
        pag.push_block(text(25), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(
            at(&pages[0]),
            [(0.0, 0.0), (xs[0], 48.0), (xs[1], 48.0)],
            "rtl {rtl}"
        );
        assert_eq!(at(&pages[1]), [(xs[0] - 60.0, 0.0)]);
    }
}

fn heading() -> LayoutBlock {
    let mut p = fake_paragraph(1, 20.0);
    p.keep_next = true;
    LayoutBlock::Paragraph(p)
}

/// A heading that ends the section in front, kept with the first paragraph of
/// the columns below it, which has no room any more: both move, the heading
/// across its own text area, the columns below it. The page is one of the
/// section in front, so is its header.
#[test]
fn a_heading_over_columns_moves_with_them() {
    let mut pag = paginator();
    pag.push_block(text(10), 0.0, 0.0);
    pag.push_block(heading(), 0.0, 5.0);
    let columns = ColumnSpec::equal(2, 20.0);
    join(&mut pag, joining(), true, &columns, false);
    let tall = LayoutBlock::Paragraph(fake_paragraph(1, 24.0));
    pag.push_block(tall, 6.0, 0.0);
    pag.push_block(text(30), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(at(&pages[0]), [(0.0, 0.0)]);
    assert!(pages[0].decor.columns.is_empty());
    /* 5 below the heading and 6 above the paragraph add up between two
    sections. */
    assert_eq!(
        at(&pages[1]),
        [(0.0, 0.0), (60.0, 31.0), (60.0, 55.0), (190.0, 25.0)]
    );
    assert_eq!(pages[1].margins.left, 40.0);
    assert_eq!(pages[1].column_band_of(0).width, 320.0);
    let tags: Vec<u32> = pages.iter().map(header_tag).collect();
    assert_eq!(tags, [10, 10, 20]);
}

/// Such a heading that already opens the page has nowhere better to go: it is
/// let go and the columns start on the next page.
#[test]
fn a_heading_that_opens_the_page_stays_there() {
    let mut pag = paginator().with_strict_watchdog(false);
    pag.push_block(heading(), 0.0, 0.0);
    let columns = ColumnSpec::equal(2, 20.0);
    join(&mut pag, joining(), false, &columns, false);
    let tall = LayoutBlock::Paragraph(fake_paragraph(1, 200.0));
    let taller = LayoutBlock::Paragraph(fake_paragraph(1, 205.0));
    pag.push_block(tall, 0.0, 0.0);
    pag.push_block(taller, 0.0, 0.0);
    let (pages, notes) = pag.finish_with_notes();
    assert_eq!(at(&pages[0]), [(0.0, 0.0), (60.0, 20.0), (190.0, 20.0)]);
    assert!(notes.is_empty(), "{notes:?}");

    let mut pag = paginator().with_strict_watchdog(false);
    pag.push_block(heading(), 0.0, 0.0);
    join(&mut pag, front(), false, &columns, false);
    let too_tall = LayoutBlock::Paragraph(fake_paragraph(1, 230.0));
    pag.push_block(too_tall, 0.0, 0.0);
    let (pages, notes) = pag.finish_with_notes();
    assert_eq!(at(&pages[0]), [(0.0, 0.0)]);
    assert_eq!(at(&pages[1]), [(0.0, 0.0)]);
    assert_eq!(notes[0].reason, DegradeReason::KeepChainDropped);
}

/// A paragraph kept whole does not fit into the short columns under the
/// title, but on the next page: it goes there instead of being cut.
#[test]
fn a_paragraph_kept_whole_waits_for_the_taller_columns() {
    let mut pag = paginator();
    pag.push_block(text(4), 0.0, 0.0);
    let columns = ColumnSpec::equal(2, 20.0);
    join(&mut pag, joining(), false, &columns, false);
    pag.push_block(text(1), 0.0, 0.0);
    let mut whole = fake_paragraph(10, 20.0);
    whole.flow.keep_lines = true;
    pag.push_block(LayoutBlock::Paragraph(whole), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(at(&pages[0]), [(0.0, 0.0), (60.0, 80.0)]);
    assert_eq!(at(&pages[1]), [(0.0, 0.0)]);
    assert_eq!(pages[1].blocks[0].as_paragraph().unwrap().lines.len(), 10);
}

/// The first page with text of the section shows its first-page header,
/// unless it is one the section shares.
#[test]
fn the_first_page_header_is_for_a_page_of_the_sections_own() {
    /* It shares the page: no page of its own is its first. */
    let mut pag = paginator();
    pag.push_block(text(2), 0.0, 0.0);
    join(&mut pag, joining(), true, &ColumnSpec::single(), false);
    pag.push_block(text(12), 0.0, 0.0);
    let tags: Vec<u32> = pag.finish().iter().map(header_tag).collect();
    assert_eq!(tags, [10, 20]);

    /* No room left: it starts on the next page. */
    let mut pag = paginator();
    pag.push_block(text(12), 0.0, 0.0);
    join(&mut pag, joining(), true, &ColumnSpec::single(), false);
    pag.push_block(text(12), 0.0, 0.0);
    let pages = pag.finish();
    let tags: Vec<u32> = pages.iter().map(header_tag).collect();
    assert_eq!(tags, [10, 21, 20]);
    assert_eq!(pages[1].margins.left, 100.0);

    /* Behind a page break nothing stands on the page: it is the section's
    at once, whatever its margins. */
    let mut pag = paginator();
    pag.push_block(text(2), 0.0, 0.0);
    pag.force_page_break();
    join(&mut pag, joining(), true, &ColumnSpec::single(), false);
    pag.push_block(text(2), 0.0, 0.0);
    let pages = pag.finish();
    let tags: Vec<u32> = pages.iter().map(header_tag).collect();
    assert_eq!(tags, [10, 21]);
    assert_eq!((pages[1].margins.left, pages[1].margins.top), (100.0, 60.0));
    assert_eq!(at(&pages[1]), [(0.0, 0.0)]);
}

/// A balanced section below a title: the space before its first paragraph is
/// the first column's; the next section goes on with its own margins below
/// the deepest column.
#[test]
fn a_balanced_section_under_a_title() {
    let mut pag = paginator();
    pag.push_block(text(1), 0.0, 0.0);
    join(&mut pag, front(), false, &ColumnSpec::equal(2, 20.0), false);
    for i in 0..4 {
        pag.push_block(text(1), if i == 0 { 6.0 } else { 0.0 }, 0.0);
    }
    join(&mut pag, joining(), false, &ColumnSpec::single(), false);
    pag.push_block(text(1), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(
        at(&pages[0]),
        [
            (0.0, 0.0),
            (0.0, 26.0),
            (0.0, 46.0),
            (170.0, 20.0),
            (170.0, 40.0),
            (60.0, 66.0)
        ]
    );
}
