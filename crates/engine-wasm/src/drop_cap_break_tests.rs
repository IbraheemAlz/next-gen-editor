//! Issue #1192 — a drop cap at the foot of a page. Word does not cut it: a
//! letter without room for all its lines begins the next page, and so does
//! its paragraph (measured, letters of three and of five lines).

use super::*;

/// Lines of 12 pt exactly.
const EXACT: &str = "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"exact\"/>";

/// Pages of `room` lines, `above` of them taken in front of a letter of
/// `lines` lines and its paragraph of nine.
fn pages(room: f32, above: usize, lines: u8, columns: &str) -> Vec<PageBox> {
    let filler = format!("<w:p><w:pPr>{EXACT}</w:pPr><w:r><w:t>above</w:t></w:r></w:p>");
    let letter = format!(
        "<w:p><w:pPr><w:framePr w:dropCap=\"drop\" w:lines=\"{lines}\" w:wrap=\"around\" \
         w:vAnchor=\"text\" w:hAnchor=\"text\"/><w:spacing w:line=\"{}\" w:lineRule=\"exact\"/>\
         </w:pPr><w:r><w:rPr><w:sz w:val=\"{}\"/></w:rPr><w:t>T</w:t></w:r></w:p>",
        240 * u32::from(lines),
        28 * u32::from(lines),
    );
    let text = "words of a paragraph that is long enough for the letter ".repeat(9);
    let body = format!(
        "{}{letter}<w:p><w:pPr>{EXACT}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>",
        filler.repeat(above),
    );
    let sect = format!(
        "<w:sectPr><w:pgSz w:w=\"6240\" w:h=\"{}\"/><w:pgMar w:top=\"720\" w:right=\"720\" \
         w:bottom=\"720\" w:left=\"720\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/>{columns}\
         </w:sectPr>",
        1440 + (room * 240.0) as u32,
    );
    let docx = format_docx::test_fixtures::settings_docx(&body, &sect, "", "");
    let engine = page_decor_tests::decor_engine(&docx);
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// Every paragraph with its page.
fn paragraphs(pages: &[PageBox]) -> Vec<(usize, &ParagraphBox)> {
    let shown = |page: usize| {
        let blocks = pages[page].blocks.iter();
        blocks.filter_map(move |b| Some((page, b.as_paragraph()?)))
    };
    (0..pages.len()).flat_map(shown).collect()
}

#[test]
fn a_letter_without_room_for_its_lines_begins_the_next_page() {
    for lines in [3u8, 5] {
        for above in 3..=9 {
            for more in [0.0, 0.5] {
                let room = 10.0 + more;
                let free = room - above as f32;
                let what = format!("a letter of {lines} lines, {free} lines free");
                let pages = pages(room, above, lines, "");
                let all = paragraphs(&pages);
                let (page, letter) = all[above];
                let (with, text) = all[above + 1];
                assert_eq!(letter.size.height, 0.0, "{what}: the letter's frame");
                assert_eq!(page, with, "{what}: together");
                assert_eq!(page, usize::from(free < f32::from(lines)), "{what}");
                let line = &letter.lines[0];
                let bottom = letter.origin.y + line.origin.y + line.height;
                assert!(bottom <= room * 12.0 + 0.01, "{what}: it ends at {bottom}");
                assert!((letter.origin.y - text.origin.y).abs() < 0.01, "{what}");
                /* Beside it, and nowhere else, the lines are indented. */
                for (n, p) in &all[above + 1..] {
                    for (i, l) in p.lines.iter().enumerate() {
                        let beside = *n == page && i < usize::from(lines);
                        assert_eq!(l.origin.x > 1.0, beside, "{what}: page {n}, line {i}");
                    }
                }
            }
        }
    }
}

/// The foot of a column is one as well.
#[test]
fn it_goes_to_the_next_column_too() {
    let two = "<w:cols w:num=\"2\" w:space=\"240\"/>";
    for (above, column) in [(7, 0), (8, 1), (9, 1)] {
        let pages = pages(10.0, above, 3, two);
        let all = paragraphs(&pages);
        let (page, letter) = all[above];
        let (_, text) = all[above + 1];
        assert_eq!(page, 0, "{above} lines above");
        assert_eq!(letter.origin.x > 1.0, column == 1, "{above} lines above");
        assert_eq!(letter.origin.x, text.origin.x, "{above} lines above");
        assert_eq!(letter.origin.y == 0.0, column == 1, "{above} lines above");
    }
}
