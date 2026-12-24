//! Issue #980 — the space after a note's last paragraph takes its room: it
//! separates two notes and lies above the bottom margin under the last one.
//! The notes of a band used to be stacked down to their last lines, edge to
//! edge.

use super::tests::{a4_geometry, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;

const LINE: f32 = 16.0;
const NOTE_LINE: f32 = 14.0;

fn anchor(id: u32, kind: engine::NoteKind) -> NoteAnchor {
    NoteAnchor { kind, id }
}

/// A note of one paragraph with `lines` lines and `before` / `after`.
fn note(lines: usize, before: f32, after: f32) -> NoteBody {
    let mut block = LayoutBlock::Paragraph(fake_paragraph(lines, NOTE_LINE));
    StackCursor::default().place(None, &mut block, before, after);
    vec![block]
}

fn paginator<'r>(notes: &[NoteBody], rule: GapRule) -> Paginator<'r> {
    let bodies = notes.iter().enumerate().map(|(i, body)| {
        let id = i as u32 + 1;
        (anchor(id, engine::NoteKind::Footnote), body.clone())
    });
    Paginator::with_default_bands(a4_geometry(), None, None)
        .with_strict_watchdog(true)
        .with_gap_rule(rule)
        .with_note_bodies(bodies.collect::<std::collections::HashMap<_, _>>())
}

/// `lead` plain lines, one line for each of `notes`, one page.
fn page(notes: &[NoteBody], rule: GapRule, lead: usize) -> Vec<PageBox> {
    let mut pag = paginator(notes, rule);
    for _ in 0..lead {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
    for id in 1..=notes.len() as u32 {
        let p = fake_paragraph_with_footnote_ref(id, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
    }
    pag.finish()
}

/// Top and bottom of the text of every note of `band`, page-relative.
fn texts(band: &NoteBand) -> Vec<(f32, f32)> {
    band.entries
        .iter()
        .map(|e| {
            let top = band.y + e.origin.y;
            (top + space_above(&e.blocks), top + blocks_height(&e.blocks))
        })
        .collect()
}

fn assert_near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.01, "{what}: {got}, not {want}");
}

/// The bottom of the text area.
fn foot() -> f32 {
    let g = a4_geometry();
    g.height - g.margins.bottom
}

/// Two notes are two paragraphs of one text: the larger of the two spaces is
/// between them, or both under the compatibility setting.
#[test]
fn two_notes_stand_their_spacing_apart() {
    for (after, before, larger, sum) in [
        (10.0, 0.0, 10.0, 10.0),
        (8.0, 20.0, 20.0, 28.0),
        (20.0, 8.0, 20.0, 28.0),
        (0.0, 12.0, 12.0, 12.0),
        (0.0, 0.0, 0.0, 0.0),
    ] {
        for (rule, want) in [(GapRule::Larger, larger), (GapRule::Sum, sum)] {
            let notes = [note(2, 0.0, after), note(1, before, 0.0)];
            let pages = page(&notes, rule, 0);
            assert_eq!(pages.len(), 1);
            let at = texts(&pages[0].footnotes);
            let what = format!("{after} after, {before} before, {rule:?}");
            assert_near(at[1].0 - at[0].1, want, &what);
            assert_near(at[1].1, foot(), &what);
        }
    }
}

/// The last note's space lies between its text and the bottom margin, and the
/// body has that much less room.
#[test]
fn the_space_under_the_last_note_is_room_the_body_does_not_get() {
    let lines_on_page_one = |after: f32| {
        let mut pag = paginator(&[note(1, 0.0, after)], GapRule::Larger);
        let p = fake_paragraph_with_footnote_ref(1, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
        for _ in 0..80 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
        }
        let pages = pag.finish();
        let first = &pages[0];
        assert_near(foot() - texts(&first.footnotes)[0].1, after, "under it");
        let body = first.margins.top + first.blocks.last().expect("a body").origin().y + LINE;
        assert!(body <= first.footnotes.y + 0.01, "the body ends above it");
        first.blocks.len()
    };
    let flat = lines_on_page_one(0.0);
    assert_eq!(lines_on_page_one(3.0 * LINE), flat - 3);
}

/// Text decides what fits: a note whose lines reach the bottom margin stays
/// whole under its reference, its space is cut with the page.
#[test]
fn a_note_that_fits_but_for_its_space_stays_on_the_page() {
    let g = a4_geometry();
    let room = g.height - g.margins.top - g.margins.bottom - FOOTNOTE_SEPARATOR_HEIGHT_PT;
    let lead = 3;
    let lines = ((room - (lead + 1) as f32 * LINE) / NOTE_LINE).floor() as usize;
    let pages = page(&[note(lines, 0.0, 200.0)], GapRule::Larger, lead);
    assert_eq!(pages.len(), 1);
    let entry = &pages[0].footnotes.entries[0];
    assert!(!entry.continues_on_next && !entry.continued_from_previous);
    let (top, bottom) = texts(&pages[0].footnotes)[0];
    assert!(bottom <= foot() + 0.01, "{bottom}");
    assert!(foot() - bottom < NOTE_LINE, "only what the page has left");
    assert!(top >= g.margins.top + (lead + 1) as f32 * LINE);
}

/// A note cut at the page's end stops at its text, and what is left of it
/// keeps the space under its last line on the next page.
#[test]
fn a_cut_note_keeps_its_space_for_its_end() {
    let pages = page(
        &[note(70, 0.0, 30.0), note(1, 0.0, 0.0)],
        GapRule::Larger,
        2,
    );
    let first = &pages[0].footnotes;
    assert!(first.entries[0].continues_on_next);
    assert!(texts(first)[0].1 <= foot() + 0.01);
    assert!(foot() - texts(first)[0].1 < NOTE_LINE);
    let rest = &pages[1].footnotes;
    assert!(rest.entries[0].continued_from_previous);
    let at = texts(rest);
    assert_eq!(at.len(), 2);
    assert_near(at[1].0 - at[0].1, 30.0, "the next note");
    assert_near(at[1].1, foot(), "its end");
}

/// Endnotes the same, and the text behind them starts below their space.
#[test]
fn endnotes_stand_apart_too() {
    let mut pag = paginator(&[], GapRule::Larger);
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    let notes = [note(1, 0.0, 10.0), note(2, 4.0, 18.0)];
    let notes = notes.into_iter().enumerate().map(|(i, body)| {
        let id = i as u32 + 1;
        (anchor(id, engine::NoteKind::Endnote), id.to_string(), body)
    });
    pag.push_trailing_notes(notes.collect());
    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    let at = texts(&pages[0].endnotes);
    assert_near(at[1].0 - at[0].1, 10.0, "between them");
    let next = pages[0].margins.top + pages[0].blocks[1].origin().y;
    assert_near(next - at[1].1, 18.0, "behind them");
}

/// A hidden paragraph (issue #857) at a note's end changes nothing.
#[test]
fn a_hidden_paragraph_ends_no_note() {
    let shown = [note(1, 0.0, 10.0), note(1, 0.0, 6.0)];
    let hidden = shown.clone().map(|mut blocks| {
        let mut p = ParagraphBox::collapsed(200.0, text_pipeline::ShapingDirection::Ltr);
        p.origin.y = stacked_height(&blocks);
        blocks.push(LayoutBlock::Paragraph(p));
        blocks
    });
    let at = |notes: &[NoteBody]| {
        let pages = page(notes, GapRule::Larger, 0);
        texts(&pages[0].footnotes)
    };
    assert_eq!(at(&shown), at(&hidden));
}

/// Issue #817 — a note of several paragraphs that is cut keeps the space
/// between them on both pages. The part on the next page opens without the
/// space before its first paragraph, as a page does.
#[test]
fn a_cut_note_keeps_the_space_between_its_paragraphs() {
    let mut body: NoteBody = Vec::new();
    let mut at = StackCursor::default();
    for _ in 0..7 {
        let mut block = LayoutBlock::Paragraph(fake_paragraph(10, NOTE_LINE));
        at.place(body.last_mut(), &mut block, 20.0, 12.0);
        body.push(block);
    }
    let pages = page(&[body], GapRule::Larger, 2);
    let parts: Vec<&FootnoteEntry> = pages[..2].iter().map(|p| &p.footnotes.entries[0]).collect();
    let paragraphs: Vec<usize> = parts.iter().map(|e| e.blocks.len()).collect();
    assert!(paragraphs.iter().all(|n| *n > 1), "{paragraphs:?}");
    for entry in &parts {
        for pair in entry.blocks.windows(2) {
            let end = pair[0].origin().y + pair[0].size().height;
            assert_near(pair[1].origin().y - end, 20.0, "between two of them");
        }
    }
    assert_near(parts[0].blocks[0].origin().y, 20.0, "on top of the note");
    assert_near(parts[1].blocks[0].origin().y, 0.0, "on top of the rest");
    /* The room counts the spaces: neither part leaves its page. */
    for (page, entry) in pages.iter().zip(&parts) {
        let band = &page.footnotes;
        let bottom = band.y + entry.origin.y + blocks_height(&entry.blocks);
        assert!(bottom <= foot() + 0.01, "{bottom}");
    }
    let lines = parts.iter().flat_map(|e| &e.blocks);
    let lines = lines.filter_map(LayoutBlock::as_paragraph);
    assert_eq!(lines.map(|p| p.lines.len()).sum::<usize>(), 70);
}
