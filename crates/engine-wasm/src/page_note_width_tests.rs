//! Issue #235 — all notes of a page stand in the margins of the section the
//! page begins with. Measured in Word for the web: 400 pt of paper, margins of
//! 20 and of 100 pt, a continuous break between them, a note in each section.

use super::shared_page_tests::{CONTINUOUS, at_scale_1, build};
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

/// Side margins, in points.
const WIDE: f32 = 20.0;
const NARROW: f32 = 100.0;

fn width_between(margin: f32) -> f32 {
    400.0 - 2.0 * margin
}

/// 400 x 300 pt.
fn sect(front: &str, margin: f32) -> String {
    let side = margin * 20.0;
    format!(
        "<w:sectPr>{front}<w:pgSz w:w=\"8000\" w:h=\"6000\"/><w:pgMar w:top=\"600\" \
         w:right=\"{side}\" w:bottom=\"600\" w:left=\"{side}\" w:header=\"250\" \
         w:footer=\"250\" w:gutter=\"0\"/></w:sectPr>"
    )
}

/// Two sections, the second on the page the first one is on. `lines` are
/// theirs, each with the notes it refers to; the notes have so many words.
pub(super) fn document(margins: [f32; 2], lines: [&[&[u32]]; 2], notes: &[usize]) -> DocumentTree {
    let mut body = String::new();
    let sections = [sect("", margins[0]), sect(CONTINUOUS, margins[1])];
    for (nr, lines) in lines.into_iter().enumerate() {
        for (i, refs) in lines.iter().enumerate() {
            let ends = nr == 0 && i + 1 == lines.len();
            let ppr = if ends { &sections[0][..] } else { "" };
            let refs: String = refs
                .iter()
                .map(|n| note_reference("footnote", *n))
                .collect();
            body += &format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>line</w:t></w:r>{refs}</w:p>");
        }
    }
    let mut part = note_separators("footnote", "");
    for (i, words) in notes.iter().enumerate() {
        part += &note_xml("footnote", i as u32 + 1, "", &"word ".repeat(*words));
    }
    let docx = notes_docx(&(body + &sections[1]), &part, "", "", "");
    format_docx::read_docx(&docx).expect("read").document
}

/// The notes on a page: the number of each, its left edge on the paper and its
/// width, which is the one it was laid out for.
fn notes(page: &PageBox) -> Vec<(u32, f32, f32)> {
    let of = |e: &layout::FootnoteEntry| {
        for block in &e.blocks {
            assert_eq!(block.size().width, e.width, "note {}", e.id);
        }
        (e.id, page.margins.left + e.origin.x, e.width)
    };
    page.footnotes.entries.iter().map(of).collect()
}

/// A line without a note.
pub(super) const PLAIN: &[u32] = &[];

#[test]
fn all_notes_of_a_page_stand_in_the_margins_it_begins_with() {
    for [first, second] in [[WIDE, NARROW], [NARROW, WIDE]] {
        let mut behind = vec![PLAIN; 30];
        behind[0] = &[2];
        behind[29] = &[3];
        let doc = document([first, second], [&[&[1]], &behind], &[30, 30, 30]);
        let pages = build(&at_scale_1(doc));
        assert!(pages.len() > 1);
        let (page, next) = (&pages[0], pages.last().expect("a page"));
        let here = width_between(first);
        assert_eq!(notes(page), [(1, first, here), (2, first, here)]);
        let (x, _, rule, _) = page.footnotes.separator_rule(page).expect("a line");
        assert_eq!((x, rule), (first, 144.0));
        assert_eq!(notes(next), [(3, second, width_between(second))]);
        let (x, ..) = next.footnotes.separator_rule(next).expect("a line");
        assert_eq!(x, second);
    }
}

/// Not measured: what goes on to the next page has that page's width, from
/// the word it was cut at, and so has a note that waits behind it. Whichever
/// section the long note belongs to.
#[test]
fn a_note_goes_on_in_the_width_of_the_next_page() {
    for [first, second] in [[WIDE, NARROW], [NARROW, WIDE]] {
        for [front, behind] in [[&[1_u32, 2][..], PLAIN], [PLAIN, &[1, 2]]] {
            let words = 260;
            let doc = document([first, second], [&[front], &[behind, PLAIN]], &[words, 12]);
            let e = at_scale_1(doc);
            let pages = build(&e);
            assert!(pages.len() > 1);
            let mut at = 0;
            let mut filled = Vec::new();
            for (i, page) in pages.iter().enumerate() {
                let margin = if i == 0 { first } else { second };
                for (id, x, width) in notes(page) {
                    assert_eq!((x, width), (margin, width_between(margin)), "note {id}");
                }
                let long = page.footnotes.entries.iter().filter(|entry| entry.id == 1);
                for line in long.flat_map(|entry| &entry.blocks[0].as_paragraph().unwrap().lines) {
                    filled.push((line.width, width_between(margin)));
                    let bytes = line.runs.iter().map(|r| &r.source_range);
                    let begins = bytes.clone().map(|r| r.start).min().expect("text");
                    assert_eq!(begins, at, "no word twice, none left out");
                    at = bytes.map(|r| r.end).max().expect("text");
                }
            }
            /* A word is some 25 points long, the space behind the last one of a
            line hangs over its end. */
            filled.pop();
            for (line, width) in filled {
                assert!(
                    (width - 40.0..width + 5.0).contains(&line),
                    "{line} of {width}"
                );
            }
            let anchor = engine::NoteAnchor {
                kind: engine::NoteKind::Footnote,
                id: 1,
            };
            let story = e.undo.current().note_story(anchor).expect("the note");
            let text = &story.body[0].as_paragraph().expect("text").text;
            assert_eq!(at as usize, text.len());
            let last = pages.last().expect("a page");
            assert!(notes(last).iter().any(|n| n.0 == 2), "it waited");
        }
    }
}

/// The columns of the footnotes, too, are measured on the page.
#[test]
fn columns_of_notes_divide_the_page_they_stand_on() {
    let doc = document([WIDE, NARROW], [&[PLAIN], &[&[1, 2], PLAIN]], &[8, 8]);
    let mut doc = doc;
    doc.body_section.note_columns = 2;
    let pages = build(&at_scale_1(doc));
    let column = (width_between(WIDE) - 36.0) / 2.0;
    let expected = [(1, WIDE, column), (2, WIDE + column + 36.0, column)];
    assert_eq!(notes(&pages[0]), expected);
}
