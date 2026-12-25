//! Issue #1080 — the text of a page at the top, in the middle, at the foot or
//! spread over it, and which of the sections on the page says so.

use super::tests::{fake_band, fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;
use engine::{NoteKind, PageVAlign};

/// 400 x 300 with 30 above and below: 240 of text, 12 lines of 20.
fn geometry() -> PageGeometry {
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

fn flow<'r>(v_align: PageVAlign) -> Paginator<'r> {
    let bands = HeaderBands::default;
    let mut pag =
        Paginator::new(geometry(), bands(), bands(), false, false).with_strict_watchdog(true);
    pag.set_vertical_alignment(v_align);
    pag
}

fn text(lines: usize) -> LayoutBlock {
    LayoutBlock::Paragraph(fake_paragraph(lines, 20.0))
}

/// A continuous section, as the engine hands it over.
fn join(pag: &mut Paginator, v_align: PageVAlign) {
    pag.balance_current_section_columns();
    pag.set_section_cursor(geometry());
    pag.set_vertical_alignment(v_align);
    pag.set_section_columns(&ColumnSpec::single(), 1.0, false);
}

/// Where the blocks of each page start.
fn tops(pages: &[PageBox]) -> Vec<Vec<f32>> {
    let tops = |p: &PageBox| p.blocks.iter().map(|b| b.origin().y).collect();
    pages.iter().map(tops).collect()
}

use PageVAlign::{Both, Bottom, Center, Top};

#[test]
fn the_text_of_a_page_stands_where_its_section_says() {
    for (v_align, first) in [(Top, 0.0), (Center, 65.0), (Bottom, 130.0), (Both, 0.0)] {
        let mut pag = flow(v_align);
        pag.push_block(text(1), 0.0, 0.0);
        pag.push_block(text(2), 0.0, 50.0);
        assert_eq!(pag.text_can_move(), v_align != Top);
        let pages = pag.finish();
        /* 60 of 240, and the 50 below the last line count (measured). */
        assert_eq!(tops(&pages), [[first, first + 20.0]], "{v_align:?}");
    }
}

/// Every page of the section, a full one too: there is no room on it.
#[test]
fn a_full_page_stays_and_the_last_one_moves() {
    let mut pag = flow(Center);
    pag.push_block(text(16), 0.0, 0.0);
    assert_eq!(tops(&pag.finish()), [[0.0], [80.0]]);
}

/// "Both" is for the full page: the last one, and one a break ends, start at
/// the top.
#[test]
fn a_full_page_is_spread_over_its_height() {
    let mut pag = flow(Both);
    for _ in 0..3 {
        pag.push_block(text(3), 0.0, 0.0);
    }
    /* 180 of 240 are full, and these four lines stay together. */
    let mut kept = fake_paragraph(4, 20.0);
    kept.flow.keep_lines = true;
    pag.push_block(LayoutBlock::Paragraph(kept), 0.0, 0.0);
    pag.push_block(text(1), 0.0, 0.0);
    pag.force_page_break();
    pag.push_block(text(1), 0.0, 0.0);
    pag.push_block(text(1), 0.0, 0.0);
    assert_eq!(
        tops(&pag.finish()),
        [vec![0.0, 90.0, 180.0], vec![0.0, 80.0], vec![0.0, 20.0]]
    );
}

/// Measured: 80 are free and 30 stand below the last paragraph, so 50 are
/// shared out.
#[test]
fn the_space_below_the_last_paragraph_stays_free() {
    let mut pag = flow(Both);
    for below in [0.0, 0.0, 30.0] {
        pag.push_block(text(3), 0.0, below);
    }
    let mut kept = fake_paragraph(4, 20.0);
    kept.flow.keep_lines = true;
    pag.push_block(LayoutBlock::Paragraph(kept), 0.0, 0.0);
    assert_eq!(tops(&pag.finish()), [vec![0.0, 75.0, 150.0], vec![0.0]]);
}

/// What belongs together moves together: a hidden paragraph with the one above
/// it, and blocks beside each other.
#[test]
fn spreading_keeps_together_what_belongs_together() {
    let place = |y: f32, lines: usize| {
        let mut block = text(lines);
        block.set_origin(Point { x: 0.0, y });
        block
    };
    let mut pag = flow(Both);
    let mut blocks = vec![
        place(0.0, 2),
        place(50.0, 0),
        /* A capital three lines high and the text beside it. */
        place(50.0, 3),
        place(50.0, 4),
        place(130.0, 1),
    ];
    pag.align_text(&mut blocks, None, Both);
    let at: Vec<f32> = blocks.iter().map(|b| b.origin().y).collect();
    assert_eq!(at, [0.0, 50.0, 95.0, 95.0, 220.0]);
}

#[test]
fn every_column_is_spread_by_itself() {
    let mut pag = flow(Both);
    pag.set_section_columns(&ColumnSpec::equal(2, 20.0), 1.0, false);
    let kept = |lines| {
        let mut p = fake_paragraph(lines, 20.0);
        p.flow.keep_lines = true;
        p.size.width = 150.0;
        LayoutBlock::Paragraph(p)
    };
    for lines in [5, 5, 4, 4, 3, 2] {
        pag.push_block(kept(lines), 0.0, 0.0);
    }
    let pages = pag.finish();
    assert_eq!(tops(&pages)[0], [0.0, 140.0, 0.0, 90.0, 180.0]);
    /* The columns end where their text does. */
    let columns = &pages[0].decor.columns[0];
    assert_eq!((columns.top, columns.bottom), (0.0, 240.0));
}

/// [MS-OI29500] 2.1.561: sections of one page that differ leave it at the
/// top, but for one that says "both": the page is spread as one text (issue
/// #1327, measured). From the next page on each has its own.
#[test]
fn sections_that_share_a_page_and_differ_leave_it_at_the_top() {
    for (front, back, [first, second]) in [
        (Center, Center, [80.0, 120.0]),
        (Bottom, Bottom, [160.0, 200.0]),
        (Center, Bottom, [0.0, 40.0]),
        (Center, Top, [0.0, 40.0]),
        (Top, Bottom, [0.0, 40.0]),
        (Both, Both, [0.0, 200.0]),
        (Both, Top, [0.0, 200.0]),
        (Top, Both, [0.0, 200.0]),
        (Center, Both, [0.0, 200.0]),
        (Both, Bottom, [0.0, 200.0]),
    ] {
        let mut pag = flow(front);
        pag.push_block(text(2), 0.0, 0.0);
        join(&mut pag, back);
        assert_eq!(pag.text_can_move(), (front, back) != (Top, Top));
        pag.push_block(text(2), 0.0, 0.0);
        pag.force_page_break();
        pag.push_block(text(1), 0.0, 0.0);
        let alone = match back {
            Center => 110.0,
            Bottom => 220.0,
            _ => 0.0,
        };
        assert_eq!(
            tops(&pag.finish()),
            [vec![first, second], vec![alone]],
            "{front:?} {back:?}"
        );
    }
}

/// Two sections of two paragraphs: all three gaps are equal, the one between
/// the sections too. With text in columns the page stays as it was filled: how
/// Word spreads that is not measured.
#[test]
fn the_text_of_sections_on_one_page_is_spread_as_one() {
    for (columns, want) in [
        (1, [0.0, 220.0 / 3.0, 440.0 / 3.0, 220.0]),
        (2, [0.0, 20.0, 40.0, 40.0]),
    ] {
        let mut pag = flow(Both);
        pag.push_block(text(1), 0.0, 0.0);
        pag.push_block(text(1), 0.0, 0.0);
        join(&mut pag, Top);
        pag.set_section_columns(&ColumnSpec::equal(columns, 20.0), 1.0, false);
        pag.push_block(text(1), 0.0, 0.0);
        pag.push_block(text(1), 0.0, 0.0);
        pag.balance_current_section_columns();
        let tops = tops(&pag.finish());
        assert_eq!(tops.len(), 1);
        for (at, want) in tops[0].iter().zip(want) {
            assert!((at - want).abs() < 0.01, "{columns}: {tops:?}");
        }
    }
}

/// A section that starts where the page is full has no text on it: the page is
/// the one in front's alone.
#[test]
fn a_section_that_goes_to_the_next_page_says_nothing_about_this_one() {
    let mut pag = flow(Bottom);
    pag.push_block(text(10), 0.0, 0.0);
    join(&mut pag, Center);
    let mut kept = fake_paragraph(4, 20.0);
    kept.flow.keep_lines = true;
    pag.push_block(LayoutBlock::Paragraph(kept), 0.0, 0.0);
    assert_eq!(tops(&pag.finish()), [[40.0], [80.0]]);
}

/// Footnotes at the foot of the page keep their place, their room is not the
/// text's; those beneath the text go with it, and so do endnotes.
#[test]
fn notes_and_the_text_above_them() {
    let at = |position, v_align| {
        let mut pag = flow(v_align).with_note_bodies(fake_note_bodies(&[(1, 1, 20.0)]));
        pag.set_footnote_position(position);
        let noted = fake_paragraph_with_footnote_ref(1, 2, 20.0);
        pag.push_block(LayoutBlock::Paragraph(noted), 0.0, 0.0);
        let page = pag.finish().remove(0);
        (page.blocks[0].origin().y, page.footnotes.y)
    };
    let gap = flow(Top).note_separator(NoteKind::Footnote, false).height;
    let room = 240.0 - 40.0 - 20.0 - gap;
    let foot = 300.0 - 30.0 - 20.0;
    assert_eq!(at(NotePosition::PageBottom, Top), (0.0, foot));
    assert_eq!(at(NotePosition::PageBottom, Center), (room / 2.0, foot));
    assert_eq!(at(NotePosition::PageBottom, Bottom), (room, foot));
    assert_eq!(at(NotePosition::BeneathText, Bottom), (room, foot));

    let mut pag = flow(Bottom);
    pag.push_block(text(2), 0.0, 0.0);
    let anchor = NoteAnchor {
        kind: NoteKind::Endnote,
        id: 1,
    };
    pag.push_trailing_notes(vec![(anchor, "i".into(), vec![text(1)])]);
    let page = pag.finish().remove(0);
    assert_eq!((page.blocks[0].origin().y, page.endnotes.y), (room, foot));
}

/// A header that reaches into the text takes its room.
#[test]
fn a_tall_header_moves_the_middle_down() {
    let mut band = fake_band(1);
    let tall = LayoutBlock::Paragraph(fake_paragraph(3, 20.0));
    band.blocks = vec![tall].into();
    let headers = HeaderBands {
        default: Some(band),
        ..HeaderBands::default()
    };
    let mut pag = Paginator::new(geometry(), headers, HeaderBands::default(), false, false);
    let top = pag.cursor_y();
    assert!(top > 0.0, "the header reaches into the text");
    pag.set_vertical_alignment(Center);
    pag.push_block(text(2), 0.0, 0.0);
    let y = tops(&pag.finish())[0][0];
    assert_eq!(y, top + (240.0 - top - 40.0) / 2.0);
}

/// More text than a page holds is not moved up out of it.
#[test]
fn text_past_the_foot_of_the_page_stays() {
    let mut pag = flow(Bottom).with_strict_watchdog(false).with_page_cap(1);
    /* 28 lines on the last page the layout may have. */
    pag.push_block(text(40), 0.0, 0.0);
    assert_eq!(tops(&pag.finish()), [[0.0], [0.0]]);
}
