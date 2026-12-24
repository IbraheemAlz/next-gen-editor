//! Issue #722 — the notes of a section in columns stand in columns, filled
//! evenly, one after the other, wherever their references are.

use super::tests::{fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;

/// A line of the text and one of a note; the room of the separator.
const LINE: f32 = 20.0;
const NOTE_LINE: f32 = 10.0;
const GAP: f32 = 12.0;

/// 400 x 300 with 240 of text, 12 lines, 320 wide.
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

/// Notes `1..` of so many lines, none of which leaves one line alone.
fn notes(lines: &[usize]) -> HashMap<NoteAnchor, NoteBody> {
    let numbered = (1..).zip(lines).map(|(id, n)| (id, *n, NOTE_LINE));
    let mut bodies = fake_note_bodies(&numbered.collect::<Vec<_>>());
    for body in bodies.values_mut() {
        Paginator::for_each_paragraph_in_block(&mut body[0], &mut |p| {
            p.flow.widow_control = true;
        });
    }
    bodies
}

/// Two columns of 150, 20 apart.
fn two_columns<'r>(lines: &[usize]) -> Paginator<'r> {
    let mut pag = Paginator::with_default_bands(page(), None, None)
        .with_strict_watchdog(true)
        .with_note_bodies(notes(lines));
    pag.set_columns(2, 20.0);
    pag
}

/// A line with a reference to each of `ids`, and `more` lines of text.
fn text(pag: &mut Paginator, ids: &[u32], more: usize) {
    for id in ids {
        let line = fake_paragraph_with_footnote_ref(*id, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    }
    for _ in 0..more {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

/// The entries of the footnotes on `page`: the note, where it stands, its
/// lines, and whether it comes from before and goes on.
fn entries(page: &PageBox) -> Vec<(u32, f32, f32, usize, bool, bool)> {
    let lines = |e: &FootnoteEntry| {
        let paragraphs = e.blocks.iter().filter_map(LayoutBlock::as_paragraph);
        paragraphs.map(|p| p.lines.len()).sum()
    };
    let bands = page.footnotes.entries.iter();
    bands
        .map(|e| {
            (
                e.id,
                e.origin.x,
                e.origin.y,
                lines(e),
                e.continued_from_previous,
                e.continues_on_next,
            )
        })
        .collect()
}

/// How many lines of the text stand in each column of `page`.
fn body(page: &PageBox) -> [usize; 2] {
    let mut out = [0, 0];
    for b in &page.blocks {
        let lines = b.as_paragraph().map_or(0, |p| p.lines.len());
        out[usize::from(b.origin().x > 100.0)] += lines;
    }
    out
}

/// Word's page (oracle nge-9, F1): notes 1 and 2 on the left, 3 and 4 on the
/// right, the separator over the left column alone, and the line between the
/// columns as high as the notes.
#[test]
fn four_notes_are_two_and_two() {
    let mut pag = two_columns(&[2, 2, 2, 2]);
    pag.set_section_columns(
        &ColumnSpec {
            separator: true,
            ..ColumnSpec::equal(2, 20.0)
        },
        1.0,
        false,
    );
    text(&mut pag, &[1, 2, 3, 4], 14);
    let pages = pag.finish();
    let whole = |id, x, y| (id, x, y, 2, false, false);
    assert_eq!(
        entries(&pages[0]),
        [
            whole(1, 0.0, 0.0),
            whole(2, 0.0, 20.0),
            whole(3, 170.0, 0.0),
            whole(4, 170.0, 20.0),
        ]
    );
    let band = &pages[0].footnotes;
    assert_eq!(band.y, 230.0, "the notes end at the bottom margin");
    assert!(band.entries.iter().all(|e| e.width == 150.0));
    /* 240 less 40 of notes and the separator: nine lines a column. */
    assert_eq!(body(&pages[0]), [9, 9]);
    let (x, _, width, _) = band.separator_rule(&pages[0]).expect("a separator");
    assert_eq!((x, width), (40.0, 144.0));
    let half = crate::COLUMN_RULE_WIDTH / 2.0;
    let rule = (40.0 + 160.0 - half, 230.0, crate::COLUMN_RULE_WIDTH, 40.0);
    assert_eq!(band.column_rules(&pages[0]), [rule]);
}

/// A note goes on in the next column; both parts are one note of one page.
#[test]
fn a_note_is_cut_between_columns() {
    let mut pag = two_columns(&[5]);
    text(&mut pag, &[1], 3);
    let pages = pag.finish();
    assert_eq!(
        entries(&pages[0]),
        [
            (1, 0.0, 0.0, 3, false, false),
            (1, 170.0, 0.0, 2, true, false)
        ]
    );
    assert_eq!(pages[0].footnotes.y, 240.0);
    assert_eq!(pages[0].footnotes.content_height(), 30.0);
}

/// A note longer than the columns fills them and goes on on the next page,
/// evenly again. No line is lost.
#[test]
fn a_long_note_goes_on_on_the_next_page() {
    let mut pag = two_columns(&[56]);
    text(&mut pag, &[1], 20);
    let pages = pag.finish();
    /* 240 less a line of text and the separator: 20 lines a column. */
    assert_eq!(
        entries(&pages[0]),
        [
            (1, 0.0, 0.0, 20, false, false),
            (1, 170.0, 0.0, 20, true, true),
        ]
    );
    assert_eq!(body(&pages[0]), [1, 1]);
    assert_eq!(
        entries(&pages[1]),
        [
            (1, 0.0, 0.0, 8, true, false),
            (1, 170.0, 0.0, 8, true, false)
        ]
    );
    assert!(pages[1].footnotes.continuation);
}

/// Behind a note that goes on nothing more stands on the page: a later note
/// waits for the next one, its reference does not.
#[test]
fn a_note_behind_one_that_goes_on_waits() {
    let mut pag = two_columns(&[56, 2]);
    text(&mut pag, &[1, 2], 20);
    let pages = pag.finish();
    let ids = |page: usize| -> Vec<u32> { entries(&pages[page]).iter().map(|e| e.0).collect() };
    assert_eq!(ids(0), [1, 1]);
    assert_eq!(body(&pages[0]), [1, 1]);
    assert_eq!(ids(1), [1, 1, 2]);
    let last = entries(&pages[1])[2];
    assert_eq!((last.3, last.4), (2, false), "it begins there");
}

/// The first column of a section from right to left is the right one.
#[test]
fn notes_from_right_to_left() {
    let mut pag = two_columns(&[2, 2]);
    pag.set_section_columns(&ColumnSpec::equal(2, 20.0), 1.0, true);
    text(&mut pag, &[1, 2], 3);
    let pages = pag.finish();
    let at: Vec<(u32, f32)> = entries(&pages[0]).iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(at, [(1, 170.0), (2, 0.0)]);
    let (x, _, width, _) = pages[0].footnotes.separator_rule(&pages[0]).expect("one");
    /* Issue #929 — over all the columns; on which side is its paragraph's say. */
    assert_eq!((x, width), (40.0, 144.0));
}

/// Two notes, 10 after the first and 20 before the second: between them the
/// larger gap, none on top of a column.
#[test]
fn the_space_of_notes_is_that_of_paragraphs() {
    let spaced = |lines: &[usize]| {
        let mut bodies = notes(lines);
        for body in bodies.values_mut() {
            let LayoutBlock::Paragraph(p) = &mut body[0] else {
                unreachable!()
            };
            (p.flow.space_before, p.flow.space_after) = (20.0, 10.0);
            p.origin.y = 20.0;
        }
        let mut pag = two_columns(&[]).with_note_bodies(bodies);
        let ids: Vec<u32> = (1..=lines.len() as u32).collect();
        text(&mut pag, &ids, 1);
        let pages = pag.finish();
        let at: Vec<(f32, f32)> = entries(&pages[0]).iter().map(|e| (e.1, e.2)).collect();
        (at, pages[0].footnotes.y)
    };
    /* 20 before, two lines, 20 between, two lines; the other column begins at
    the top. The space after the last one counts. */
    let (at, y) = spaced(&[2, 2, 2]);
    assert_eq!(at, [(0.0, 20.0), (170.0, 0.0), (170.0, 40.0)]);
    assert_eq!(y, 270.0 - 70.0);
}

/// A heading that moves to the next column takes its note along: the room of
/// the others is counted anew.
#[test]
fn a_note_leaves_with_its_line() {
    let mut pag = two_columns(&[2, 6]);
    text(&mut pag, &[1], 7);
    let mut heading = fake_paragraph_with_footnote_ref(2, 1, LINE);
    heading.keep_next = true;
    pag.push_block(LayoutBlock::Paragraph(heading), 0.0, 0.0);
    assert_eq!(pag.cur_notes.len(), 2);
    pag.uncommit_notes(&[pag.cur_notes[1].anchor]);
    assert_eq!(pag.cur_footnote_height, GAP + 20.0);
}

/// Hidden paragraphs of a note take no room and stay where they are in it.
#[test]
fn hidden_paragraphs_stay_in_their_note() {
    let mut bodies = notes(&[2, 2]);
    let second = bodies.values_mut().find(|b| b.len() == 1).expect("a note");
    let hidden = ParagraphBox::collapsed(150.0, text_pipeline::ShapingDirection::Ltr);
    second.insert(0, LayoutBlock::Paragraph(hidden.clone()));
    second.push(LayoutBlock::Paragraph(hidden));
    let mut pag = two_columns(&[]).with_note_bodies(bodies);
    text(&mut pag, &[1, 2], 1);
    let pages = pag.finish();
    let band = &pages[0].footnotes;
    let mut blocks: Vec<usize> = band.entries.iter().map(|e| e.blocks.len()).collect();
    blocks.sort_unstable();
    assert_eq!(blocks, [1, 3]);
    assert_eq!(band.y, 250.0);
}
