//! Issue #929 — the columns of notes that are not those of the text: as many
//! as the section says for its footnotes (`<w15:footnoteColumns>`), and the
//! section's own for its endnotes. The numbers are Word's pages (oracle
//! nge-57): 400 x 180 pt, 360 pt of text, lines of 12 pt.

use super::tests::{fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;

const LINE: f32 = 12.0;

fn page(height: f32) -> PageGeometry {
    PageGeometry {
        width: 400.0,
        height,
        margins: Margins::uniform(20.0),
        header_offset: 5.0,
        footer_offset: 5.0,
        exact: Default::default(),
    }
}

/// A flow in `columns` of text, 20 apart, with five footnotes of a line.
fn flow(columns: u8, height: f32) -> Paginator<'static> {
    let bodies: Vec<(u32, usize, f32)> = (1..=5).map(|id| (id, 1, LINE)).collect();
    let mut pag = Paginator::with_default_bands(page(height), None, None)
        .with_strict_watchdog(true)
        .with_note_bodies(fake_note_bodies(&bodies));
    pag.set_columns(columns, 20.0);
    pag
}

fn text(pag: &mut Paginator, lines: usize) {
    for _ in 0..lines {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

/// Where the notes of `band` stand: column by column its left edge and the
/// numbers in it.
fn columns(band: &NoteBand) -> Vec<(f32, Vec<u32>)> {
    let mut out: Vec<(f32, Vec<u32>)> = Vec::new();
    for e in &band.entries {
        match out.last_mut().filter(|(x, _)| *x == e.origin.x) {
            Some((_, ids)) => ids.push(e.id),
            None => out.push((e.origin.x, vec![e.id])),
        }
    }
    out
}

/// The five footnotes under text in `text_columns`, in `own` columns of theirs.
fn footnotes(text_columns: u8, own: Option<u8>) -> PageBox {
    let mut pag = flow(text_columns, 180.0);
    let spec = own.map(|n| ColumnSpec::equal(n, engine::NOTE_COLUMN_SPACE_PT));
    pag.set_footnote_columns(spec, 1.0, false);
    for id in 1..=5 {
        let line = fake_paragraph_with_footnote_ref(id, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    }
    pag.finish().remove(0)
}

#[test]
fn footnotes_stand_in_as_many_columns_as_the_section_says() {
    type Columns = &'static [(f32, &'static [u32])];
    let expected: [(u8, Option<u8>, Columns); 6] = [
        (1, Some(2), &[(0.0, &[1, 2, 3]), (198.0, &[4, 5])]),
        (
            1,
            Some(3),
            &[(0.0, &[1, 2]), (132.0, &[3, 4]), (264.0, &[5])],
        ),
        (
            1,
            Some(4),
            &[(0.0, &[1, 2]), (99.0, &[3, 4]), (198.0, &[5])],
        ),
        (2, Some(1), &[(0.0, &[1, 2, 3, 4, 5])]),
        (
            2,
            Some(3),
            &[(0.0, &[1, 2]), (132.0, &[3, 4]), (264.0, &[5])],
        ),
        (2, None, &[(0.0, &[1, 2, 3]), (190.0, &[4, 5])]),
    ];
    for (of_text, own, want) in expected {
        let page = footnotes(of_text, own);
        let got = columns(&page.footnotes);
        let want: Vec<(f32, Vec<u32>)> = want.iter().map(|(x, n)| (*x, n.to_vec())).collect();
        assert_eq!(got, want, "{of_text} of text, {own:?} of notes");
        let deepest = want.iter().map(|(_, n)| n.len()).max().unwrap_or(0) as f32;
        assert_eq!(page.footnotes.y, 160.0 - deepest * LINE);
        /* One separator, 2 inches at the left, however narrow the columns. */
        let rules = page.footnotes.separator_rules(&page);
        let rules: Vec<(f32, f32)> = rules.iter().map(|r| (r.0, r.2)).collect();
        assert_eq!(rules, [(20.0, 144.0)]);
    }
}

/// The next section says nothing about its footnotes: they stand as its text.
#[test]
fn the_columns_of_the_notes_end_with_their_section() {
    let mut pag = flow(1, 180.0);
    pag.set_footnote_columns(Some(ColumnSpec::equal(3, 36.0)), 1.0, false);
    text(&mut pag, 1);
    pag.start_new_section(
        page(180.0),
        HeaderBands::default(),
        HeaderBands::default(),
        false,
    );
    for id in 1..=2 {
        let line = fake_paragraph_with_footnote_ref(id, 1, LINE);
        pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    }
    let pages = pag.finish();
    assert_eq!(columns(&pages[1].footnotes), [(0.0, vec![1, 2])]);
}

/// Endnotes of so many lines each, behind the text.
fn endnotes(pag: &mut Paginator, notes: &[(u32, usize)]) {
    let note = |(id, lines): &(u32, usize)| {
        let anchor = NoteAnchor {
            kind: engine::NoteKind::Endnote,
            id: *id,
        };
        let body = LayoutBlock::Paragraph(fake_paragraph(*lines, LINE));
        (anchor, id.to_string(), vec![body])
    };
    pag.push_trailing_notes(notes.iter().map(note).collect());
}

/// How many lines of text stand in the left and in the right column.
fn levelled(page: &PageBox) -> (usize, usize) {
    let left = page.blocks.iter().filter(|b| b.origin().x < 1.0).count();
    (left, page.blocks.len() - left)
}

/// Thirteen lines and five notes: 7 and 6 lines, below them 1 2 3 and 4 5.
#[test]
fn endnotes_stand_in_the_columns_of_the_section() {
    let mut pag = flow(2, 180.0);
    text(&mut pag, 13);
    endnotes(&mut pag, &[1, 2, 3, 4, 5].map(|id| (id, 1)));
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_eq!(levelled(page), (7, 6));
    let band = &page.endnotes;
    assert_eq!(columns(band), [(0.0, vec![1, 2, 3]), (190.0, vec![4, 5])]);
    assert!(band.entries.iter().all(|e| e.width == 170.0));
    let sep = FOOTNOTE_SEPARATOR_HEIGHT_PT;
    assert_eq!(band.y, 20.0 + 7.0 * LINE + sep);
    let rules = band.separator_rules(page);
    let rules: Vec<(f32, f32)> = rules.iter().map(|r| (r.0, r.2)).collect();
    assert_eq!(rules, [(20.0, 144.0)]);
}

/// Notes the page has no room for go on in the columns of the next ones, and
/// no line of them is lost, wherever the page ends.
#[test]
fn endnotes_in_columns_fill_page_after_page() {
    for lines_of_text in 0..22 {
        let mut pag = flow(2, 180.0);
        text(&mut pag, lines_of_text);
        endnotes(&mut pag, &[(1, 3), (2, 50), (3, 1), (4, 9)]);
        let pages = pag.finish();
        let mut lines = [0; 5];
        for page in &pages {
            let foot = page.size.height - page.margins.bottom;
            for e in &page.endnotes.entries {
                let bottom = page.endnotes.y + e.origin.y + e.content_height();
                assert!(bottom <= foot + 0.01, "{lines_of_text}: {bottom}");
                assert!([0.0, 190.0].contains(&e.origin.x));
                let paragraphs = e.blocks.iter().filter_map(LayoutBlock::as_paragraph);
                lines[e.id as usize] += paragraphs.map(|p| p.lines.len()).sum::<usize>();
            }
        }
        assert_eq!(lines, [0, 3, 50, 1, 9], "{lines_of_text} lines above");
        let order = pages.iter().flat_map(|p| &p.endnotes.entries).map(|e| e.id);
        assert!(order.is_sorted(), "{lines_of_text}");
        assert_eq!(levelled(&pages[0]).0, lines_of_text.div_ceil(2));
        /* A page the notes go on from is full in both columns. */
        for page in &pages[..pages.len() - 1] {
            let xs: Vec<f32> = columns(&page.endnotes).iter().map(|c| c.0).collect();
            assert!(
                xs.is_empty() || xs == [0.0, 190.0],
                "{lines_of_text}: {xs:?}"
            );
        }
    }
}

/// The next section goes on below the deeper column of them; its own endnotes
/// have a separator of their own.
#[test]
fn text_goes_on_below_endnotes_in_columns() {
    let mut pag = flow(2, 300.0);
    text(&mut pag, 3);
    endnotes(&mut pag, &[(1, 1), (2, 1), (3, 1)]);
    pag.balance_current_section_columns();
    pag.set_section_cursor(page(300.0));
    pag.set_columns(3, 30.0);
    text(&mut pag, 1);
    endnotes(&mut pag, &[(4, 1), (5, 1)]);
    let pages = pag.finish();
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    let sep = FOOTNOTE_SEPARATOR_HEIGHT_PT;
    let first = 20.0 + 2.0 * LINE + sep;
    assert_eq!(page.endnotes.y, first);
    let last = page.blocks.last().expect("text").origin();
    assert_eq!(20.0 + last.y, first + 2.0 * LINE);
    let below = 20.0 + last.y + LINE + sep;
    let at = |e: &FootnoteEntry| (e.id, e.origin.x, page.endnotes.y + e.origin.y);
    let got: Vec<_> = page.endnotes.entries.iter().map(at).collect();
    let expected = [
        (1, 0.0, first),
        (2, 0.0, first + LINE),
        (3, 190.0, first),
        (4, 0.0, below),
        (5, 130.0, below),
    ];
    assert_eq!(got, expected);
    assert_eq!(page.endnotes.separator_rules(page).len(), 2);
}

/// Past the page cap nothing breaks any more and nothing is lost.
#[test]
fn endnotes_in_columns_end_with_the_page_cap() {
    let mut pag = flow(2, 180.0).with_page_cap(2).with_strict_watchdog(false);
    text(&mut pag, 4);
    endnotes(&mut pag, &[(1, 400), (2, 1)]);
    let pages = pag.finish();
    assert!(pages.len() <= 3, "{}", pages.len());
    let notes = pages.iter().flat_map(|p| &p.endnotes.entries);
    let blocks = notes.flat_map(|e| &e.blocks);
    let lines = blocks.filter_map(|b| Some(b.as_paragraph()?.lines.len()));
    assert_eq!(lines.sum::<usize>(), 401);
}

/// Issue #1442 — a page looks for its part of a long note among the lines that
/// can have room, not among all that are left.
#[test]
fn a_long_note_in_columns_is_searched_near_its_cut() {
    const LINES: usize = 3_000;
    let mut pag = Paginator::with_default_bands(page(180.0), None, None)
        .with_note_bodies(fake_note_bodies(&[(1, LINES, LINE)]));
    let spec = ColumnSpec::equal(2, engine::NOTE_COLUMN_SPACE_PT);
    pag.set_footnote_columns(Some(spec), 1.0, false);
    column_balance::LINES_SET.with(|n| n.set(0));
    let line = fake_paragraph_with_footnote_ref(1, 1, LINE);
    pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    let pages = pag.finish();
    let set = column_balance::LINES_SET.with(|n| n.get());
    let entries = pages.iter().flat_map(|p| &p.footnotes.entries);
    let shown = entries.flat_map(|e| &e.blocks).map(|b| match b {
        LayoutBlock::Paragraph(p) => p.lines.len(),
        LayoutBlock::Table(_) => 0,
    });
    assert_eq!(shown.sum::<usize>(), LINES, "every line has its page");
    /* 22 lines a page; it was 40,000 on the first page alone. */
    assert!(
        set < 2_000 * pages.len(),
        "{set} lines set, {} pages",
        pages.len()
    );
}
