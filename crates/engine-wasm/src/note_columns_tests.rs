//! Issue #722 — the footnotes of a section in columns, from the `.docx` to the
//! page, the click and the caret. The first test is Word's own page (oracle
//! nge-9, "F1").

use super::shared_page_tests::{at_scale_1, caret_at};
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

/// Arial 10: a line, in points.
const LINE: f32 = 11.5;

/// 400 x 250 pt with margins of 30 and two columns, 25 pt apart, a line
/// between them: 157.5 pt each.
const COLUMNS: &str = "<w:cols w:num=\"2\" w:space=\"500\" w:sep=\"1\"/>";

fn sect(columns: &str, bidi: &str) -> String {
    format!(
        "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"5000\"/><w:pgMar w:top=\"600\" w:right=\"600\" \
         w:bottom=\"600\" w:left=\"600\" w:header=\"250\" w:footer=\"250\" w:gutter=\"0\"/>\
         {columns}{bidi}</w:sectPr>"
    )
}

/// A line for each of `notes` that refers to it, `more` lines, and the notes
/// of so many words.
fn docx(columns: &str, bidi: &str, notes: &[usize], more: usize) -> Vec<u8> {
    let line = |refer: &str| format!("<w:p><w:r><w:t>line</w:t></w:r>{refer}</w:p>");
    let mut body = String::new();
    let mut part = note_separators("footnote", "");
    for (id, words) in (1..).zip(notes) {
        body += &line(&note_reference("footnote", id));
        part += &note_xml("footnote", id, "", &vec!["word"; *words].join(" "));
    }
    body += &line("").repeat(more);
    body += &sect(columns, bidi);
    notes_docx(&body, &part, "", "", "")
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

/// Note, x, y, lines of every entry.
fn entries(page: &PageBox) -> Vec<(u32, f32, f32, usize)> {
    let lines = |e: &layout::FootnoteEntry| {
        let paragraphs = e.blocks.iter().filter_map(LayoutBlock::as_paragraph);
        paragraphs.map(|p| p.lines.len()).sum()
    };
    let notes = page.footnotes.entries.iter();
    notes
        .map(|e| (e.id, e.origin.x, e.origin.y, lines(e)))
        .collect()
}

#[test]
fn words_page_with_four_notes_under_two_columns() {
    let e = engine(&docx(COLUMNS, "", &[10, 10, 10, 10], 20));
    let pages = pages(&e);
    let page = &pages[0];
    let second = 157.5 + 25.0;
    let want = [
        (1, 0.0, 0.0),
        (2, 0.0, 2.0 * LINE),
        (3, second, 0.0),
        (4, second, 2.0 * LINE),
    ];
    for (got, want) in entries(page).iter().zip(want) {
        assert_eq!((got.0, got.3), (want.0, 2), "a note of two lines");
        near(got.1, want.1, "x");
        near(got.2, want.2, "y");
    }
    let band = &page.footnotes;
    near(band.y + 4.0 * LINE, 220.0, "the notes end at the margin");
    let (x, _, width, _) = band.separator_rule(page).expect("a separator");
    near(x, 30.0, "over the first column");
    near(width, 144.0, "2 inches");
    let rules = band.column_rules(page);
    assert_eq!(rules.len(), 1);
    let (x, y, width, height) = rules[0];
    near(x + width / 2.0, 30.0 + 157.5 + 12.5, "between the columns");
    near(y, band.y, "beside the notes");
    near(height, 4.0 * LINE, "as high as they are");
    /* 190 pt less the notes and the separator's line: 11 lines a column. */
    let left = page.blocks.iter().filter(|b| b.origin().x < 1.0).count();
    assert_eq!((left, page.blocks.len()), (11, 22));
}

/// The lines between columns of notes are painted and grow with the zoom;
/// without `w:sep` there are none.
#[test]
fn the_line_between_the_columns_is_the_sections() {
    let plain = "<w:cols w:num=\"2\" w:space=\"500\"/>";
    let with = pages(&engine(&docx(COLUMNS, "", &[10, 10], 2)));
    let without = pages(&engine(&docx(plain, "", &[10, 10], 2)));
    assert_eq!(with[0].footnotes.column_rules(&with[0]).len(), 1);
    assert!(without[0].footnotes.column_rules(&without[0]).is_empty());
    let painted = |pages: &[PageBox]| render::scene::build_document_scene(pages, 0.0).cmds.len();
    /* The text itself stands in one column. */
    assert_eq!(painted(&with), painted(&without) + 1);
    let e = engine(&docx(COLUMNS, "", &[10, 10], 2));
    let (big, ..) = e.build_pages(3.0, false, None).expect("layout");
    let (one, three) = (
        with[0].footnotes.column_rules(&with[0])[0],
        big[0].footnotes.column_rules(&big[0])[0],
    );
    near(three.0, one.0 * 3.0, "x");
    near(three.2, one.2 * 3.0, "width");
    near(three.3, one.3 * 3.0, "height");
}

/// Right to left: the first note on the right.
#[test]
fn an_arabic_section_starts_its_notes_on_the_right() {
    let pages = pages(&engine(&docx(COLUMNS, "<w:bidi/>", &[10, 10], 2)));
    let at = entries(&pages[0]);
    assert_eq!((at[0].0, at[1].0), (1, 2));
    near(at[0].1, 157.5 + 25.0, "the first one");
    near(at[1].1, 0.0, "the second one");
}

/// Notes of a long document: every line of every note is on a page, in the
/// order of the references, and no page is over its margins.
#[test]
fn no_line_of_a_note_is_lost() {
    let words = [3, 90, 5, 400, 12, 1, 250, 30, 8, 8, 700, 2];
    let e = engine(&docx(COLUMNS, "", &words, 60));
    let pages = pages(&e);
    let mut found = vec![0; words.len()];
    let mut last = 0;
    for page in &pages {
        let band = &page.footnotes;
        let bottom = band.y + band.content_height();
        assert!(bottom < 220.0 + 0.1, "over the margin: {bottom}");
        for entry in &band.entries {
            assert!(entry.id >= last, "in order");
            last = entry.id;
            for p in entry.blocks.iter().filter_map(LayoutBlock::as_paragraph) {
                let glyphs = p.lines.iter().flat_map(|l| l.runs.iter());
                let words = glyphs.flat_map(|r| &r.glyphs).count();
                found[entry.id as usize - 1] += words;
            }
        }
    }
    let whole = pages_of(&words);
    assert_eq!(found, whole, "as many glyphs as in one column");
}

/// The glyphs of the same notes under one column.
fn pages_of(words: &[usize]) -> Vec<usize> {
    let e = engine(&docx("", "", words, 60));
    let mut found = vec![0; words.len()];
    for page in &pages(&e) {
        for entry in &page.footnotes.entries {
            for p in entry.blocks.iter().filter_map(LayoutBlock::as_paragraph) {
                let glyphs = p.lines.iter().flat_map(|l| l.runs.iter());
                found[entry.id as usize - 1] += glyphs.flat_map(|r| &r.glyphs).count();
            }
        }
    }
    found
}

/// The note the caret is in.
fn active(e: &Engine) -> Option<i32> {
    match &e.active_story {
        StoryTarget::Note { id, .. } => Some(*id),
        _ => None,
    }
}

/// Between the columns, and below the shorter one, a click goes to the nearest
/// note; above the notes and in the margin it goes to the text.
#[test]
fn a_click_beside_a_note_stays_among_the_notes() {
    let mut e = engine(&docx(COLUMNS, "", &[10, 10, 10], 20));
    let y = pages(&e)[0].footnotes.y;
    for (x, line, id) in [
        (190.0, 0.5, Some(1)),
        (210.0, 0.5, Some(3)),
        (300.0, 3.5, Some(3)),
        (190.0, 2.5, Some(2)),
        (300.0, -1.5, None),
        (10.0, 0.5, None),
        (395.0, 0.5, None),
    ] {
        caret_at(&mut e, x, y + line * LINE);
        assert_eq!(active(&e), id, "at {x}, line {line}");
    }
}

/// A click into the second column of the notes finds the note there, and the
/// caret stands where the click was.
#[test]
fn a_click_reaches_the_note_in_the_second_column() {
    let mut e = engine(&docx(COLUMNS, "", &[10, 10, 10, 10], 20));
    let y = pages(&e)[0].footnotes.y;
    for (x, line, id) in [(40.0, 0, 1), (220.0, 0, 3), (220.0, 2, 4), (40.0, 3, 2)] {
        let (_, caret) = caret_at(&mut e, x, y + (line as f32 + 0.5) * LINE);
        assert_eq!(active(&e), Some(id), "at {x}, line {line}");
        assert!((caret.x - x).abs() < 12.0, "{} is not {x}", caret.x);
        let top = y + line as f32 * LINE;
        assert!((caret.y - top).abs() < 1.0, "{} is not {top}", caret.y);
    }
}
