//! Issue #319 — the notes of a page stand in the order a reader meets their
//! references: header, text, footer. A note stands once, whoever asks for it.

use super::tests::{fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;
use std::collections::HashSet;

const LINE: f32 = 20.0;
const NOTE_LINE: f32 = 10.0;
/// The room of the separator.
const GAP: f32 = 12.0;

/// 400 x 300 with twelve lines of text.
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

fn note(id: u32) -> NoteAnchor {
    NoteAnchor {
        kind: engine::NoteKind::Footnote,
        id,
    }
}

/// A header or footer that refers to the notes `ids`.
fn band(ids: &[u32]) -> Option<HeaderFooterBox> {
    let line = |id: &u32| LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(*id, 1, 4.0));
    (!ids.is_empty()).then(|| HeaderFooterBox {
        blocks: ids.iter().map(line).collect::<Vec<_>>().into(),
        source_rid: None,
    })
}

/// Pages whose header and footer refer to these notes. Note `n` has `lines[n -
/// 1]` lines; the ones of `once` have several references.
fn flow<'r>(header: &[u32], footer: &[u32], lines: &[usize], once: &[u32]) -> Paginator<'r> {
    let bodies: Vec<(u32, usize, f32)> = (1..)
        .zip(lines)
        .map(|(id, n)| (id, *n, NOTE_LINE))
        .collect();
    let once: HashSet<NoteAnchor> = once.iter().map(|id| note(*id)).collect();
    Paginator::with_default_bands(page(), band(header), band(footer))
        .with_strict_watchdog(true)
        .with_note_bodies(fake_note_bodies(&bodies))
        .with_notes_once(Arc::new(once))
}

/// One line that refers to `id`, and `more` lines behind it.
fn text(pag: &mut Paginator, id: u32, more: usize) {
    let line = fake_paragraph_with_footnote_ref(id, 1, LINE);
    pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    lines(pag, more);
}

fn lines(pag: &mut Paginator, n: usize) {
    for _ in 0..n {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

/// Per page how many lines of text it has, and its notes: the number and how
/// many lines of it stand there. Checks that no text reaches into the band.
fn read(pages: &[PageBox]) -> Vec<(usize, Vec<(u32, usize)>)> {
    let read = |page: &PageBox| {
        let bottom = page.blocks.iter().map(|b| b.origin().y + b.size().height);
        let bottom = page.margins.top + bottom.fold(0.0_f32, f32::max);
        let notes = &page.footnotes;
        if !notes.is_empty() {
            assert!(bottom <= notes.y - notes.separator.height + 0.01);
            assert_eq!(notes.y + notes.content_height(), 270.0, "to the margin");
        }
        let count = |blocks: &[LayoutBlock]| {
            let paragraphs = blocks.iter().filter_map(LayoutBlock::as_paragraph);
            paragraphs.map(|p| p.lines.len()).sum::<usize>()
        };
        let entries = notes.entries.iter().map(|e| (e.id, count(&e.blocks)));
        (count(&page.blocks), entries.collect())
    };
    pages.iter().map(read).collect()
}

#[test]
fn a_page_shows_the_notes_of_its_header_its_text_and_its_footer() {
    let mut pag = flow(&[1], &[2], &[1, 2, 1, 1], &[1, 2]);
    text(&mut pag, 3, 1);
    text(&mut pag, 4, 16);
    let pages = pag.finish();
    /* 240 less the separator's 12 and five lines of notes: eight lines. The
    header and the footer are on page 2 as well, their notes are not. */
    assert_eq!(
        read(&pages),
        [(8, vec![(1, 1), (3, 1), (4, 1), (2, 2)]), (11, vec![])]
    );
    assert_eq!(page_note_order(&pages), [1, 3, 4, 2].map(note));
}

/// Without a note in the text the footer's own takes just its room.
#[test]
fn the_note_of_a_footer_alone_takes_its_room_only() {
    let mut pag = flow(&[], &[1], &[2], &[1]);
    lines(&mut pag, 14);
    /* 240 less 12 and 20: ten lines. */
    assert_eq!(read(&pag.finish()), [(10, vec![(1, 2)]), (4, vec![])]);
}

/// Nothing stands below a note that goes on: the footer's waits behind it.
#[test]
fn a_footers_note_waits_behind_a_note_that_goes_on() {
    let mut pag = flow(&[], &[1], &[1, 30], &[1]);
    lines(&mut pag, 6);
    text(&mut pag, 2, 3);
    let pages = pag.finish();
    let read = read(&pages);
    assert_eq!(read[0].1.len(), 1, "{read:?}");
    assert_eq!(read[0].1[0].0, 2);
    let last = read.last().expect("a page");
    assert_eq!(last.1.last(), Some(&(1, 1)), "{read:?}");
    let shown: usize = read.iter().flat_map(|(_, notes)| notes).map(|n| n.1).sum();
    assert_eq!(shown, 31, "every line of both once: {read:?}");
}

#[test]
fn a_note_two_places_refer_to_stands_with_the_first() {
    /* In the text of two pages. */
    let mut pag = flow(&[], &[], &[1], &[1]);
    text(&mut pag, 1, 12);
    text(&mut pag, 1, 1);
    assert_eq!(read(&pag.finish()), [(10, vec![(1, 1)]), (5, vec![])]);
    /* In the header, and in the text of the same page and of the next. */
    let mut pag = flow(&[1], &[], &[1], &[1]);
    text(&mut pag, 1, 12);
    text(&mut pag, 1, 1);
    assert_eq!(read(&pag.finish()), [(10, vec![(1, 1)]), (5, vec![])]);
    /* In the text and in the footer: where the text has it. */
    let mut pag = flow(&[], &[1], &[1, 1], &[1]);
    text(&mut pag, 1, 1);
    text(&mut pag, 2, 1);
    assert_eq!(read(&pag.finish()), [(4, vec![(1, 1), (2, 1)])]);
}

/// The room of the separator stays when the text takes the footer's only note.
#[test]
fn the_text_ends_above_a_note_it_shares_with_the_footer() {
    let mut pag = flow(&[], &[1], &[3], &[1]);
    text(&mut pag, 1, 13);
    /* 240 less 12 and 30: nine lines. */
    assert_eq!(read(&pag.finish()), [(9, vec![(1, 3)]), (5, vec![])]);
}

/// A paragraph that moves on with its heading takes a note along only if
/// nothing it leaves behind refers to it.
#[test]
fn a_note_stays_with_the_reference_that_stays() {
    let mut pag = flow(&[], &[], &[1, 1], &[1]);
    text(&mut pag, 1, 9);
    for id in [1, 2] {
        let mut line = fake_paragraph_with_footnote_ref(id, 1, 1.0);
        line.keep_next = true;
        pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    }
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, LINE)), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(read(&pages), [(10, vec![(1, 1)]), (4, vec![(2, 1)])]);
}

/// In columns the notes of a page are one text, the footer's at its end.
#[test]
fn in_columns_the_footers_note_is_the_last() {
    let mut pag = flow(&[], &[1], &[1, 1, 1, 1], &[1]);
    pag.set_columns(2, 20.0);
    for id in [2, 3, 4] {
        text(&mut pag, id, 6);
    }
    let pages = pag.finish();
    let band = &pages[0].footnotes;
    let at: Vec<(u32, f32, f32)> = band
        .entries
        .iter()
        .map(|e| (e.id, e.origin.x, e.origin.y))
        .collect();
    assert_eq!(
        at,
        [
            (2, 0.0, 0.0),
            (3, 0.0, 10.0),
            (4, 170.0, 0.0),
            (1, 170.0, 10.0)
        ]
    );
    assert_eq!(band.y, 250.0);
    assert_eq!(GAP + 2.0 * NOTE_LINE, 32.0);
}

/// Pages laid out from a point in the middle of the flow, or in one go: the
/// room kept for a footer's note is part of the state.
#[test]
fn a_resumed_flow_keeps_the_footers_room() {
    let push = |pag: &mut Paginator, from: u32| {
        for id in from..=4 {
            text(pag, id, 4);
        }
    };
    let mut whole = flow(&[], &[1], &[2, 1, 1, 1], &[1]);
    text(&mut whole, 2, 4);
    let point = whole.flow_point();
    push(&mut whole, 3);
    let mut resumed = Paginator::resumed(&point, Vec::new(), None);
    push(&mut resumed, 3);
    assert!(whole.flow_point().is_where(&resumed.flow_point()));
    let (whole, resumed) = (whole.finish(), resumed.finish());
    assert_eq!(read(&whole), read(&resumed));
    assert_eq!(read(&whole)[0].1.last(), Some(&(1, 2)));
}
