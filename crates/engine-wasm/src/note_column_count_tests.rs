//! Issue #929 — footnotes in as many columns as their section says
//! (`<w15:footnoteColumns>`) and endnotes in the columns of their section,
//! from the `.docx` to the page and the click. Word's pages: oracle nge-57,
//! 400 x 180 pt with margins of 20, notes of one line.

use super::shared_page_tests::{at_scale_1, caret_at};
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

/// Arial 10: a line, in points.
const LINE: f32 = 11.5;
const TWO: &str = "<w:cols w:num=\"2\" w:space=\"400\"/>";
const SECT_END: &str = "<w:endnotePr><w:pos w:val=\"sectEnd\"/></w:endnotePr>";

fn sect(own: &str) -> String {
    format!(
        "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"3600\"/><w:pgMar w:top=\"400\" w:right=\"400\" \
         w:bottom=\"400\" w:left=\"400\" w:header=\"100\" w:footer=\"100\" w:gutter=\"0\"/>\
         {own}</w:sectPr>"
    )
}

/// `n` lines, the first ones with a reference to each of `notes`; the last
/// one ends a section.
fn lines(part: &str, notes: std::ops::RangeInclusive<u32>, n: usize, end: &str) -> String {
    let mut out = String::new();
    let mut notes = notes.map(|id| note_reference(part, id));
    for i in 1..=n {
        let refer = notes.next().unwrap_or_default();
        let ppr = if i == n { end } else { "" };
        out += &format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>line</w:t></w:r>{refer}</w:p>");
    }
    out
}

/// The notes part: each of `words` words.
fn part(name: &str, words: &[usize]) -> String {
    let notes = (1..).zip(words);
    let note = |(id, n): (u32, &usize)| note_xml(name, id, "", &vec!["word"; *n].join(" "));
    note_separators(name, "") + &notes.map(note).collect::<String>()
}

fn engine(docx: &[u8]) -> Engine {
    at_scale_1(format_docx::read_docx(docx).expect("read").document)
}

fn pages(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.05, "{what}: {got}, not {want}");
}

/// Column by column its left edge, its width and the notes in it.
fn columns(band: &layout::NoteBand) -> Vec<(f32, f32, Vec<u32>)> {
    let mut out: Vec<(f32, f32, Vec<u32>)> = Vec::new();
    for e in &band.entries {
        match out.last_mut().filter(|(x, ..)| *x == e.origin.x) {
            Some((.., ids)) => ids.push(e.id),
            None => out.push((e.origin.x, e.width, vec![e.id])),
        }
    }
    out
}

fn assert_columns(band: &layout::NoteBand, want: &[(f32, f32, &[u32])]) {
    let got = columns(band);
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (got, want) in got.iter().zip(want) {
        near(got.0, want.0, "left edge");
        near(got.1, want.1, "width");
        assert_eq!(got.2, want.2);
    }
}

fn footnotes(own: &str, words: &[usize]) -> Vec<u8> {
    let last = words.len() as u32;
    let body = lines("footnote", 1..=last, words.len(), "") + &sect(own);
    notes_docx(&body, &part("footnote", words), "", "", "")
}

#[test]
fn footnotes_stand_in_the_columns_the_file_names() {
    let count = |n: u8| format!("<w15:footnoteColumns w:val=\"{n}\"/>");
    type Columns = &'static [(f32, f32, &'static [u32])];
    let expected: [(String, Columns); 4] = [
        (
            count(3),
            &[
                (0.0, 96.0, &[1, 2]),
                (132.0, 96.0, &[3, 4]),
                (264.0, 96.0, &[5]),
            ],
        ),
        (
            count(2),
            &[(0.0, 162.0, &[1, 2, 3]), (198.0, 162.0, &[4, 5])],
        ),
        (
            format!("{TWO}{}", count(1)),
            &[(0.0, 360.0, &[1, 2, 3, 4, 5])],
        ),
        (
            format!("{TWO}{}", count(0)),
            &[(0.0, 170.0, &[1, 2, 3]), (190.0, 170.0, &[4, 5])],
        ),
    ];
    for (own, want) in expected {
        let pages = pages(&engine(&footnotes(&own, &[1; 5])));
        assert_columns(&pages[0].footnotes, want);
        let rules = pages[0].footnotes.separator_rules(&pages[0]);
        assert_eq!(rules.len(), 1, "one separator");
        near(rules[0].0, 20.0, "at the left");
        near(rules[0].2, 144.0, "2 inches, however narrow the columns");
    }
}

/// The notes are laid out as wide as their columns, not as the text's.
#[test]
fn a_note_wraps_in_its_column() {
    let own = "<w15:footnoteColumns w:val=\"3\"/>";
    let pages = pages(&engine(&footnotes(own, &[12])));
    let entries = &pages[0].footnotes.entries;
    let paragraphs = entries.iter().flat_map(|e| &e.blocks);
    let lines: Vec<f32> = paragraphs
        .filter_map(LayoutBlock::as_paragraph)
        .flat_map(|p| &p.lines)
        .map(|l| l.width)
        .collect();
    assert!(lines.len() > 2, "{lines:?}");
    /* The space a line ends with hangs. */
    assert!(lines.iter().all(|w| *w <= 96.0 + 2.8), "{lines:?}");
}

fn levelled(page: &PageBox) -> (usize, usize) {
    let left = page.blocks.iter().filter(|b| b.origin().x < 1.0).count();
    (left, page.blocks.len() - left)
}

/// Two sections on pages of their own, `n` lines and five endnotes each.
fn two_sections(n: usize, settings: &str) -> Vec<u8> {
    let own = TWO.to_owned() + "<w:docGrid/>";
    let body =
        lines("endnote", 1..=5, n, &sect(&own)) + &lines("endnote", 6..=10, n, "") + &sect(&own);
    notes_docx(&body, "", &part("endnote", &[1; 10]), "", settings)
}

#[test]
fn endnotes_of_a_section_stand_in_its_columns() {
    let pages = pages(&engine(&two_sections(13, SECT_END)));
    assert_eq!(pages.len(), 2);
    for (page, notes) in pages.iter().zip([[1, 2, 3, 4, 5], [6, 7, 8, 9, 10]]) {
        assert_eq!(levelled(page), (7, 6));
        let want: [(f32, f32, &[u32]); 2] =
            [(0.0, 170.0, &notes[..3]), (190.0, 170.0, &notes[3..])];
        assert_columns(&page.endnotes, &want);
        assert_eq!(page.endnotes.separator_rules(page).len(), 1);
    }
}

/// Only the text endnotes stand below is levelled.
#[test]
fn endnotes_of_the_document_stand_in_the_columns_of_its_last_section() {
    let pages = pages(&engine(&two_sections(9, "")));
    assert_eq!(pages.len(), 2);
    assert_eq!(levelled(&pages[0]).1, 0, "all lines in the first column");
    assert!(pages[0].endnotes.is_empty());
    assert_eq!(levelled(&pages[1]), (5, 4));
    let want: [(f32, f32, &[u32]); 2] = [
        (0.0, 170.0, &[1, 2, 3, 4, 5]),
        (190.0, 170.0, &[6, 7, 8, 9, 10]),
    ];
    assert_columns(&pages[1].endnotes, &want);
}

/// A click finds the note in the second column.
#[test]
fn a_click_reaches_an_endnote_in_the_second_column() {
    let mut e = engine(&two_sections(13, SECT_END));
    let y = pages(&e)[0].endnotes.y;
    for (x, line, id) in [(40.0, 0, 1), (230.0, 0, 4), (230.0, 1, 5), (40.0, 2, 3)] {
        caret_at(&mut e, x, y + (line as f32 + 0.5) * LINE);
        let StoryTarget::Note { id: at, kind, .. } = &e.active_story else {
            panic!("no note at {x}, line {line}");
        };
        assert_eq!((*at, *kind), (id, engine::NoteKind::Endnote));
    }
}

#[test]
fn the_columns_grow_with_the_zoom() {
    let e = engine(&two_sections(13, SECT_END));
    let (one, ..) = e.build_pages(1.0, false, None).expect("layout");
    let (three, ..) = e.build_pages(3.0, false, None).expect("layout");
    let (one, three) = (columns(&one[0].endnotes), columns(&three[0].endnotes));
    for (a, b) in one.iter().zip(&three) {
        near(b.0, a.0 * 3.0, "left edge");
        near(b.1, a.1 * 3.0, "width");
        assert_eq!(a.2, b.2);
    }
}
