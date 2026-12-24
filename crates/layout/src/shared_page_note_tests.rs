//! Issue #1183 — nothing stands where something else does: the endnotes of a
//! section, the text of the next one on the same page and its endnotes, the
//! footnotes below the text.

use super::tests::{fake_note_bodies, fake_paragraph, fake_paragraph_with_footnote_ref};
use super::*;
use engine::{NotePosition, PageVAlign};

const LINE: f32 = 20.0;
const NOTE_LINE: f32 = 10.0;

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

fn flow(columns: u8) -> Paginator<'static> {
    let mut pag = Paginator::with_default_bands(page(), None, None)
        .with_strict_watchdog(true)
        .with_note_bodies(fake_note_bodies(&[(1, 1, NOTE_LINE)]));
    pag.set_columns(columns, 20.0);
    pag
}

fn lines(pag: &mut Paginator, n: usize) {
    for _ in 0..n {
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, LINE)), 0.0, 0.0);
    }
}

/// The section's endnotes: their numbers, and how many lines each has.
fn endnotes(pag: &mut Paginator, notes: &[(u32, usize)]) {
    let note = |(id, lines): &(u32, usize)| {
        let anchor = NoteAnchor {
            kind: engine::NoteKind::Endnote,
            id: *id,
        };
        let body = LayoutBlock::Paragraph(fake_paragraph(*lines, NOTE_LINE));
        (anchor, id.to_string(), vec![body])
    };
    pag.push_trailing_notes(notes.iter().map(note).collect());
}

/// The next section begins on the page the last one ends on.
fn next_section(pag: &mut Paginator, columns: u8) {
    pag.balance_current_section_columns();
    pag.set_section_cursor(page());
    pag.set_columns(columns, 20.0);
}

/// What stands on a page from its top down, `(what, left, top)`: `T` a
/// paragraph of the text, `E` an endnote, `F` a footnote, `-` a separator.
/// Checks that nothing stands where something else does.
fn read(page: &PageBox) -> Vec<(char, f32, f32)> {
    let mut all: Vec<(char, f32, f32, f32)> = Vec::new();
    for b in &page.blocks {
        let top = page.margins.top + b.origin().y;
        all.push(('T', b.origin().x, top, top + b.size().height));
    }
    for (what, band) in [('E', &page.endnotes), ('F', &page.footnotes)] {
        for e in &band.entries {
            let top = band.y + e.origin.y;
            all.push((what, e.origin.x, top, top + e.content_height()));
        }
        for (x, top, _, height) in band.separator_rules(page) {
            all.push(('-', x - page.margins.left, top, top + height));
        }
    }
    all.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.1.total_cmp(&b.1)));
    let foot = page.size.height - page.margins.bottom;
    for (i, a) in all.iter().enumerate() {
        assert!(a.3 <= foot + 0.01, "{a:?} reaches into the margin");
        for b in &all[i + 1..] {
            let beside = a.0 == 'T' && b.0 == 'T' && a.1 != b.1;
            assert!(beside || a.3 <= b.2 + 0.01, "{a:?} and {b:?}: {all:?}");
        }
    }
    all.iter()
        .map(|(what, x, top, _)| (*what, *x, *top))
        .collect()
}

/// Three sections on one page, the first two with endnotes.
fn three_sections(align: PageVAlign) -> Vec<PageBox> {
    let mut pag = flow(1);
    pag.set_vertical_alignment(align);
    lines(&mut pag, 2);
    endnotes(&mut pag, &[(1, 1), (2, 1)]);
    next_section(&mut pag, 1);
    pag.set_vertical_alignment(align);
    lines(&mut pag, 1);
    endnotes(&mut pag, &[(3, 1)]);
    next_section(&mut pag, 1);
    pag.set_vertical_alignment(align);
    lines(&mut pag, 1);
    pag.finish()
}

#[test]
fn each_section_on_a_page_has_its_endnotes_below_its_text() {
    let pages = three_sections(PageVAlign::Top);
    assert_eq!(pages.len(), 1);
    let expected = [
        ('T', 0.0, 30.0),
        ('T', 0.0, 50.0),
        ('-', 0.0, 76.0),
        ('E', 0.0, 82.0),
        ('E', 0.0, 92.0),
        ('T', 0.0, 102.0),
        ('-', 0.0, 128.0),
        ('E', 0.0, 134.0),
        ('T', 0.0, 144.0),
    ];
    assert_eq!(read(&pages[0]), expected);
}

/// Issue #1080 — text at the foot of its page takes all of them along.
#[test]
fn the_bands_go_with_the_text_of_the_page() {
    let lowered = |down: f32| {
        let top = read(&three_sections(PageVAlign::Top)[0]);
        let lower = |(what, x, y)| (what, x, y + down);
        top.into_iter().map(lower).collect::<Vec<_>>()
    };
    /* The last line ends at 164, the page's text at 270. */
    let bottom = three_sections(PageVAlign::Bottom);
    assert_eq!(read(&bottom[0]), lowered(106.0));
    let center = three_sections(PageVAlign::Center);
    assert_eq!(read(&center[0]), lowered(53.0));
}

/// Measured in Word: the columns are evened out first, the notes stand below,
/// whatever kind of break follows.
#[test]
fn text_in_columns_is_levelled_above_its_endnotes() {
    let section = || {
        let mut pag = flow(2);
        lines(&mut pag, 5);
        endnotes(&mut pag, &[(1, 1)]);
        pag
    };
    let expected = [
        ('T', 0.0, 30.0),
        ('T', 170.0, 30.0),
        ('T', 0.0, 50.0),
        ('T', 170.0, 50.0),
        ('T', 0.0, 70.0),
        ('-', 0.0, 96.0),
        ('E', 0.0, 102.0),
        ('T', 0.0, 112.0),
    ];
    let mut pag = section();
    next_section(&mut pag, 1);
    lines(&mut pag, 1);
    assert_eq!(read(&pag.finish()[0]), expected);
    assert_eq!(read(&section().finish()[0]), expected[..7], "the last one");
}

/// Behind a column break the text stays where it stands (issue #871).
#[test]
fn endnotes_stand_below_the_deepest_column() {
    let mut pag = flow(2);
    lines(&mut pag, 1);
    pag.force_column_break();
    lines(&mut pag, 3);
    endnotes(&mut pag, &[(1, 1)]);
    next_section(&mut pag, 2);
    lines(&mut pag, 2);
    let expected = [
        ('T', 0.0, 30.0),
        ('T', 170.0, 30.0),
        ('T', 170.0, 50.0),
        ('T', 170.0, 70.0),
        ('-', 0.0, 96.0),
        ('E', 0.0, 102.0),
        ('T', 0.0, 112.0),
        ('T', 0.0, 132.0),
    ];
    assert_eq!(read(&pag.finish()[0]), expected);
}

/// The next section goes on below the rest of a note cut by the page.
#[test]
fn text_stands_below_the_rest_of_an_endnote() {
    let mut pag = flow(1);
    lines(&mut pag, 8);
    endnotes(&mut pag, &[(1, 10)]);
    next_section(&mut pag, 1);
    lines(&mut pag, 1);
    endnotes(&mut pag, &[(2, 1)]);
    let pages = pag.finish();
    assert_eq!(pages.len(), 2);
    assert_eq!(read(&pages[0])[8..], [('-', 0.0, 196.0), ('E', 0.0, 202.0)]);
    let expected = [
        ('-', 0.0, 36.0),
        ('E', 0.0, 42.0),
        ('T', 0.0, 82.0),
        ('-', 0.0, 108.0),
        ('E', 0.0, 114.0),
    ];
    assert_eq!(read(&pages[1]), expected);
    /* As wide as the text over a note that goes on, 144 over a new one. */
    let rules = pages[1].endnotes.separator_rules(&pages[1]);
    let widths: Vec<f32> = rules.iter().map(|rule| rule.2).collect();
    assert_eq!(widths, [320.0, 144.0]);
}

/// Which of the two comes first there is not measured in Word.
#[test]
fn footnotes_below_the_text_stand_below_the_endnotes() {
    let mut pag = flow(1);
    pag.set_footnote_position(NotePosition::BeneathText);
    let line = fake_paragraph_with_footnote_ref(1, 1, LINE);
    pag.push_block(LayoutBlock::Paragraph(line), 0.0, 0.0);
    endnotes(&mut pag, &[(1, 2), (2, 1)]);
    let expected = [
        ('T', 0.0, 30.0),
        ('-', 0.0, 56.0),
        ('E', 0.0, 62.0),
        ('E', 0.0, 82.0),
        ('-', 0.0, 98.0),
        ('F', 0.0, 104.0),
    ];
    assert_eq!(read(&pag.finish()[0]), expected);
}
