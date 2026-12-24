//! Issue #928 — the separator over a page's notes is the document's own
//! paragraph, from the `.docx` to the page and back.

use super::shared_page_tests::{apply, at_scale_1};
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

/// Arial 10: a line, in points.
const LINE: f32 = 11.5;

/// A page of `size` twips with margins of 30 pt.
fn sect(size: (u32, u32)) -> String {
    format!(
        "<w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\"/><w:pgMar w:top=\"600\" w:right=\"600\" \
         w:bottom=\"600\" w:left=\"600\" w:header=\"250\" w:footer=\"250\" w:gutter=\"0\"/>\
         </w:sectPr>",
        size.0, size.1
    )
}

const SMALL: (u32, u32) = (8000, 5000);

/// One paragraph with a note of `words` words on it, under separators whose
/// `<w:pPr>` holds `ppr`.
fn one_note(size: (u32, u32), ppr: &str, words: usize) -> Vec<u8> {
    let body = format!(
        "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{}",
        note_reference("footnote", 1),
        sect(size)
    );
    let notes =
        note_separators("footnote", ppr) + &note_xml("footnote", 1, "", &"word ".repeat(words));
    notes_docx(&body, &notes, "", "", "")
}

fn pages_at(docx: &[u8], scale: f32) -> Vec<PageBox> {
    let doc = format_docx::read_docx(docx).expect("read").document;
    let e = at_scale_1(doc);
    let (pages, _, _, info) = e.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.02, "{what}: {got}, not {want}");
}

/// Word's page: 2 inches, 3.9 pt above the notes, whatever the paper and the
/// zoom; it takes one line, and the notes end at the bottom margin.
#[test]
fn the_line_is_two_inches_long_on_every_page() {
    for (size, scale) in [(SMALL, 1.0), ((15840, 12240), 1.0), (SMALL, 2.0)] {
        let pages = pages_at(&one_note(size, "", 3), scale);
        let page = &pages[0];
        let (x, top, width, _) = page.footnotes.separator_rule(page).expect("a line");
        near(x, 30.0 * scale, "at the left margin");
        near(width, 144.0 * scale, "2 inches");
        near(page.footnotes.y - top, 3.9 * scale, "above the notes");
        near(page.footnotes.separator.height, LINE * scale, "one line");
        let bottom = page.footnotes.y + page.footnotes.content_height();
        near(bottom, page.size.height - 30.0 * scale, "bottom margin");
    }
}

/// A page too narrow for it: as wide as the text.
#[test]
fn the_line_never_leaves_the_text() {
    let pages = pages_at(&one_note((3200, 5000), "", 3), 1.0);
    let (x, _, width, _) = pages[0].footnotes.separator_rule(&pages[0]).expect("line");
    near(x, 30.0, "x");
    near(width, 100.0, "the text's width");
}

/// The paragraph's own spacing is the room: "Normal" of Word's older
/// template, and one of exactly 4 pt, whose line stands closer to the notes.
#[test]
fn the_separator_takes_the_room_of_its_paragraph() {
    let older = "<w:spacing w:after=\"200\" w:line=\"276\" w:lineRule=\"auto\"/>";
    let exact = "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"80\" w:lineRule=\"exact\"/>";
    for (ppr, height, rise) in [
        (older, LINE * 1.15 + 10.0, 13.9),
        (exact, 4.0, 2.4),
        ("<w:spacing w:before=\"100\"/>", LINE + 5.0, 3.9),
    ] {
        let pages = pages_at(&one_note(SMALL, ppr, 3), 1.0);
        let band = &pages[0].footnotes;
        near(band.separator.height, height, ppr);
        let (_, top, ..) = band.separator_rule(&pages[0]).expect("a line");
        near(band.y - top, rise, ppr);
    }
}

/// Issue #931 — the space in front of a first note counts whole, below the
/// space behind the separator, whatever the separator's height. Measured on
/// Word's pages: how far the line stands above the page's edge, here against
/// Word's ordinary separator over a note of one line without space.
#[test]
fn the_space_before_the_first_note_counts_whole() {
    let exactly = |twips: u32, after: u32| {
        format!(
            "<w:spacing w:before=\"0\" w:after=\"{after}\" w:line=\"{twips}\" w:lineRule=\"exact\"/>"
        )
    };
    let word = String::new();
    let spaces = [0, 6, 12, 20, 40];
    let measured: [(String, u32, &[f32]); 7] = [
        (word.clone(), 12, &[26.6, 32.6, 38.6, 46.3, 66.0]),
        (word, 20, &[34.4, 40.6, 46.6, 54.3, 74.5]),
        (exactly(80, 0), 12, &[25.1, 31.1, 37.1, 44.8]),
        (exactly(80, 0), 20, &[32.9, 39.1, 45.1, 52.8, 72.9]),
        (exactly(480, 0), 12, &[29.4, 35.3, 41.3, 48.8, 69.3]),
        (exactly(480, 0), 20, &[37.1, 43.1]),
        (exactly(240, 200), 12, &[36.6, 42.6, 48.6, 56.3]),
    ];
    let above_the_edge = |separator: &str, line: u32, before: u32| {
        let body = format!(
            "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{}",
            note_reference("footnote", 1),
            sect(SMALL)
        );
        let ppr = format!(
            "<w:spacing w:before=\"{}\" w:after=\"0\" w:line=\"{}\" w:lineRule=\"exact\"/>",
            before * 20,
            line * 20
        );
        let notes = note_separators("footnote", separator) + &note_xml("footnote", 1, &ppr, "note");
        let pages = pages_at(&notes_docx(&body, &notes, "", "", ""), 1.0);
        let (_, top, ..) = pages[0].footnotes.separator_rule(&pages[0]).expect("line");
        pages[0].size.height - top
    };
    let ordinary = above_the_edge("", 12, 0);
    for (separator, line, word) in &measured {
        for (&before, &there) in spaces.iter().zip(*word) {
            let ours = above_the_edge(separator, *line, before) - ordinary;
            let theirs = there - measured[0].2[0];
            assert!(
                (ours - theirs).abs() < 0.7,
                "{separator} {line} {before}: {ours}, not {theirs}"
            );
        }
    }
}

/// How many lines a page has room for follows from it: 190 pt less a note of
/// one line and the separator.
#[test]
fn the_text_ends_above_the_separator() {
    for (ppr, lines) in [("", 14), ("<w:spacing w:after=\"300\"/>", 13)] {
        let line = |refer: &str| format!("<w:p><w:r><w:t>line</w:t></w:r>{refer}</w:p>");
        let mut body = line(&note_reference("footnote", 1));
        for _ in 0..20 {
            body += &line("");
        }
        body += &sect(SMALL);
        let notes = note_separators("footnote", ppr) + &note_xml("footnote", 1, "", "note");
        let pages = pages_at(&notes_docx(&body, &notes, "", "", ""), 1.0);
        assert_eq!(pages[0].blocks.len(), lines, "{ppr}");
    }
}

/// The side is the paragraph's: Arabic documents have it on the right.
#[test]
fn the_line_stands_where_its_paragraph_begins() {
    let right = 30.0 + 340.0 - 144.0;
    for (ppr, want) in [
        ("<w:bidi/>", right),
        ("<w:bidi/><w:jc w:val=\"right\"/>", 30.0),
        ("<w:jc w:val=\"right\"/>", right),
        ("<w:jc w:val=\"center\"/>", 30.0 + 98.0),
        ("<w:jc w:val=\"both\"/>", 30.0),
        ("<w:ind w:left=\"200\" w:firstLine=\"400\"/>", 60.0),
        (
            "<w:bidi/><w:ind w:left=\"200\" w:firstLine=\"400\"/>",
            right - 30.0,
        ),
    ] {
        let pages = pages_at(&one_note(SMALL, ppr, 3), 1.0);
        let (x, _, width, _) = pages[0].footnotes.separator_rule(&pages[0]).expect("line");
        near(width, 144.0, ppr);
        near(x, want, ppr);
    }
}

/// Over a note that goes on from the page before: as wide as the text, and it
/// is another paragraph.
#[test]
fn a_continued_note_has_the_continuation_separator() {
    let mut docx = one_note(SMALL, "", 400);
    let mut pages = pages_at(&docx, 1.0);
    assert!(pages.len() > 1);
    let (x, _, width, _) = pages[1].footnotes.separator_rule(&pages[1]).expect("line");
    assert!(pages[1].footnotes.continuation);
    near(x, 30.0, "x");
    near(width, 340.0, "the text's width");
    near(pages[1].footnotes.separator.height, LINE, "its height");

    let tall = "<w:spacing w:before=\"400\"/>";
    let plain = note_separators("footnote", "");
    let (fresh, _) = plain.split_once("<w:footnote w:type=\"cont").expect("two");
    let of_tall = note_separators("footnote", tall);
    let (_, continued) = of_tall.split_once("<w:footnote w:type=\"cont").expect("2");
    let body = format!(
        "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{}",
        note_reference("footnote", 1),
        sect(SMALL)
    );
    let notes = format!(
        "{fresh}<w:footnote w:type=\"cont{continued}{}",
        note_xml("footnote", 1, "", &"word ".repeat(400))
    );
    docx = notes_docx(&body, &notes, "", "", "");
    pages = pages_at(&docx, 1.0);
    near(pages[0].footnotes.separator.height, LINE, "page 1");
    near(pages[1].footnotes.separator.height, LINE + 20.0, "page 2");
}

/// A document may take the line out of the separator: its paragraph keeps the
/// room, the notes stay.
#[test]
fn a_separator_without_its_line_shows_none() {
    let body = format!(
        "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{}",
        note_reference("footnote", 1),
        sect(SMALL)
    );
    let separators = note_separators("footnote", "")
        .replace("<w:separator/>", "<w:t></w:t>")
        .replace("<w:continuationSeparator/>", "");
    let notes = separators + &note_xml("footnote", 1, "", "note");
    let pages = pages_at(&notes_docx(&body, &notes, "", "", ""), 1.0);
    let page = &pages[0];
    assert_eq!(page.footnotes.separator_rule(page), None);
    near(page.footnotes.separator.height, LINE, "the room");
    let painted = |pages: &[PageBox]| render::scene::build_document_scene(pages, 0.0).cmds.len();
    let mut without = pages.clone();
    without[0].footnotes = layout::NoteBand::default();
    assert!(painted(&pages) > painted(&without), "the note is painted");
}

/// Endnotes have separators of their own.
#[test]
fn endnotes_have_their_own_separator() {
    let body = format!(
        "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{}",
        note_reference("endnote", 1),
        sect(SMALL)
    );
    let notes = note_separators(
        "endnote",
        "<w:jc w:val=\"center\"/><w:spacing w:after=\"100\"/>",
    ) + &note_xml("endnote", 1, "", "note");
    let pages = pages_at(&notes_docx(&body, "", &notes, "", ""), 1.0);
    let page = &pages[0];
    let (x, top, ..) = page.endnotes.separator_rule(page).expect("a line");
    near(x, 30.0 + 98.0, "centred");
    near(page.endnotes.y, 30.0 + LINE + LINE + 5.0, "below the text");
    near(page.endnotes.y - top, 8.9, "above the notes");
}

/// A document typed here has no separators until it is saved: the page is the
/// same before and after, also when its "Normal" has spacing.
#[test]
fn a_typed_document_keeps_its_separator_through_a_save() {
    let spaced = "<w:spacing w:before=\"60\" w:after=\"200\" w:line=\"276\" w:lineRule=\"auto\"/>";
    for normal in ["", spaced, "<w:bidi/>"] {
        let body = format!("<w:p><w:r><w:t>text</w:t></w:r></w:p>{}", sect(SMALL));
        let docx = notes_docx(&body, "", "", normal, "");
        let archive = format_docx::read_docx(&docx).expect("read");
        let mut e = at_scale_1(archive.document.clone());
        let at = BridgeLogicalPos {
            path: BridgeBlockPath::top(0),
            offset: 4,
        };
        apply(&mut e, Command::InsertFootnote { at: Some(at) });
        let text = "a note".into();
        apply(&mut e, Command::InsertText { at: None, text });
        let (before, ..) = e.build_pages(1.0, false, None).expect("layout");
        assert_eq!(before[0].footnotes.entries.len(), 1);
        let saved = format_docx::write_docx(&archive, e.undo.current()).expect("write");
        let after = pages_at(&saved, 1.0);
        assert_eq!(before[0].footnotes.separator, after[0].footnotes.separator);
        near(before[0].footnotes.y, after[0].footnotes.y, normal);
    }
}
