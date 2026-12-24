//! Issue #1079 — a note longer than the page of its reference. The numbers are
//! Word's pages (oracle nge-57): eleven lines of 20 pt, one of them the
//! separator's where notes stand.

use super::tests::{fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;

const LINE: f32 = 20.0;

/// A page: how many lines of text, and of its notes `(number, lines, goes on
/// from the page before, goes on on the next one)`.
type Page = (usize, Vec<(u32, usize, bool, bool)>);

/// A page of so many lines.
fn paper(lines: f32) -> PageGeometry {
    PageGeometry {
        width: 400.0,
        height: lines * LINE + 80.0,
        margins: Margins::uniform(40.0),
        header_offset: 5.0,
        footer_offset: 5.0,
        exact: Default::default(),
    }
}

/// A flow on pages of eleven lines; note 1 has `long` lines, note 2 one.
fn flow(long: usize) -> Paginator<'static> {
    let mut bodies = fake_note_bodies(&[(1, long, LINE), (2, 1, LINE)]);
    for block in bodies.values_mut().flatten() {
        if let LayoutBlock::Paragraph(p) = block {
            p.flow.widow_control = true;
        }
    }
    let line = NoteSeparator {
        height: LINE,
        ..Default::default()
    };
    Paginator::with_default_bands(paper(11.0), None, None)
        .with_strict_watchdog(true)
        .with_note_bodies(bodies)
        .with_note_separators(Some(NoteSeparators {
            footnotes: [line; 2],
            endnotes: [line; 2],
        }))
}

fn plain(pag: &mut Paginator, lines: usize) {
    for _ in 0..lines {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

fn with_note(pag: &mut Paginator, id: u32) {
    let line = fake_paragraph_with_footnote_ref(id, 1, LINE);
    pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
}

fn shown(pages: &[PageBox]) -> Vec<Page> {
    let lines = |blocks: &[LayoutBlock]| -> usize {
        let paragraphs = blocks.iter().filter_map(LayoutBlock::as_paragraph);
        paragraphs.map(|p| p.lines.len()).sum()
    };
    let shown = pages.iter().map(|p| {
        let notes = p.footnotes.entries.iter().map(|e| {
            let (from, on) = (e.continued_from_previous, e.continues_on_next);
            (e.id, lines(&e.blocks), from, on)
        });
        (lines(&p.blocks), notes.collect())
    });
    shown.collect()
}

/// The first line of a text has note 1 of `long` lines, then come `between`
/// lines, then one with note 2, and `after` more.
fn pages(long: usize, between: usize, after: usize) -> Vec<Page> {
    let mut pag = flow(long);
    with_note(&mut pag, 1);
    plain(&mut pag, between);
    with_note(&mut pag, 2);
    plain(&mut pag, after);
    shown(&pag.finish())
}

/// The pages between hold nothing but the note; the text begins again on the
/// one where it ends, and so does the next note.
#[test]
fn a_note_that_goes_on_has_the_page_to_itself() {
    assert_eq!(
        pages(34, 3, 0),
        [
            (1, vec![(1, 9, false, true)]),
            (0, vec![(1, 10, true, true)]),
            (0, vec![(1, 10, true, true)]),
            (4, vec![(1, 5, true, false), (2, 1, false, false)]),
        ]
    );
}

/// The last two lines of the note stay together. The line that is free then
/// takes no text.
#[test]
fn no_text_stands_on_the_page_even_where_a_line_is_free() {
    assert_eq!(
        pages(40, 9, 7),
        [
            (1, vec![(1, 9, false, true)]),
            (0, vec![(1, 10, true, true)]),
            (0, vec![(1, 10, true, true)]),
            (0, vec![(1, 9, true, true)]),
            (8, vec![(1, 2, true, false)]),
            (9, vec![(2, 1, false, false)]),
        ]
    );
}

/// Nor does a line that is free below the reference.
#[test]
fn a_note_that_goes_on_ends_the_text_of_its_page() {
    assert_eq!(
        pages(10, 3, 0),
        [
            (1, vec![(1, 8, false, true)]),
            (4, vec![(1, 2, true, false), (2, 1, false, false)]),
        ]
    );
}

/// The end of the note fills its page to the last line: the text goes on on
/// the next one, nothing is printed over the note.
#[test]
fn text_without_room_below_the_end_of_a_note_goes_on_on_the_next_page() {
    assert_eq!(
        pages(19, 2, 0),
        [
            (1, vec![(1, 9, false, true)]),
            (0, vec![(1, 10, true, false)]),
            (3, vec![(2, 1, false, false)]),
        ]
    );
}

/// The next section has pages of six lines: the end of the note has the room
/// they give it, not that of the pages before.
#[test]
fn the_end_of_a_note_has_the_room_of_the_page_it_stands_on() {
    let mut pag = flow(17);
    with_note(&mut pag, 1);
    let bands = HeaderBands::default;
    pag.start_new_section(paper(6.0), bands(), bands(), false);
    plain(&mut pag, 3);
    let pages = pag.finish();
    assert_eq!(
        shown(&pages),
        [
            (1, vec![(1, 9, false, true)]),
            (0, vec![(1, 5, true, true)]),
            (2, vec![(1, 3, true, false)]),
            (1, vec![]),
        ]
    );
    let top = |p: &PageBox| p.footnotes.y - p.footnotes.separator.height;
    assert!(
        pages
            .iter()
            .all(|p| p.footnotes.is_empty() || top(p) >= 40.0)
    );
}

/// A paragraph of a note that has room for its first line only goes on whole;
/// one that opens the note does not.
#[test]
fn two_lines_of_a_paragraph_stay_together_in_a_note() {
    let note = |lines: [usize; 2], widow_control: bool| {
        let mut y = 0.0;
        lines.map(|n| {
            let mut p = fake_paragraph(n, LINE);
            p.flow.widow_control = widow_control;
            p.origin.y = y;
            y += p.size.height;
            LayoutBlock::Paragraph(p)
        })
    };
    let above = |lines, budget: f32, widow_control| -> Vec<usize> {
        let blocks = note(lines, widow_control);
        let (head, ..) = split_note_blocks(&blocks, budget * LINE, GapRule::default());
        let paragraphs = head.iter().filter_map(LayoutBlock::as_paragraph);
        paragraphs.map(|p| p.lines.len()).collect()
    };
    for (lines, budget, kept) in [
        ([2, 4], 3.0, vec![2]),
        ([2, 4], 4.0, vec![2, 2]),
        ([2, 4], 5.0, vec![2, 2]),
        ([2, 3], 4.0, vec![2]),
        ([4, 1], 1.0, vec![1]),
        ([3, 1], 2.0, vec![2]),
        ([5, 1], 4.0, vec![3]),
    ] {
        assert_eq!(above(lines, budget, true), kept, "{lines:?} in {budget}");
    }
    assert_eq!(above([2, 4], 3.0, false), [2, 1]);
}
