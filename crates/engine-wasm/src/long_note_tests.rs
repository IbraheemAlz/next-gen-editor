//! Issue #1079 — a footnote longer than a page, from the file to the page: the
//! pages between are its own, the text begins again on the one where it ends
//! (Word's pages, oracle nge-57).

use super::shared_page_tests::at_scale_1;
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, notes_docx};

const SECT: &str = "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"3600\"/><w:pgMar w:top=\"400\" \
     w:right=\"400\" w:bottom=\"400\" w:left=\"400\" w:header=\"100\" w:footer=\"100\" \
     w:gutter=\"0\"/></w:sectPr>";

/// Fifteen lines, the first with a note of `words` words, the fifth with a
/// short one.
fn docx(words: usize) -> Vec<u8> {
    let line = |n: usize| {
        let refer = match n {
            1 => note_reference("footnote", 1),
            5 => note_reference("footnote", 2),
            _ => String::new(),
        };
        format!("<w:p><w:r><w:t>line</w:t></w:r>{refer}</w:p>")
    };
    let long = note_xml("footnote", 1, "", &vec!["word"; words].join(" "));
    let short = note_xml("footnote", 2, "", "short");
    let part = note_separators("footnote", "") + &long + &short;
    let body = (1..=15).map(line).collect::<String>() + SECT;
    notes_docx(&body, &part, "", "", "")
}

fn lines(blocks: &[LayoutBlock]) -> usize {
    let paragraphs = blocks.iter().filter_map(LayoutBlock::as_paragraph);
    paragraphs.map(|p| p.lines.len()).sum()
}

#[test]
fn the_text_begins_again_where_the_note_ends() {
    let mut between = 0;
    for words in (300..700).step_by(23) {
        let read = format_docx::read_docx(&docx(words)).expect("read");
        let e = at_scale_1(read.document);
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        assert_eq!(pages.iter().map(|p| lines(&p.blocks)).sum::<usize>(), 15);
        assert_eq!(lines(&pages[0].blocks), 1);
        let goes_on = |p: &&PageBox| p.footnotes.entries.iter().any(|e| e.continues_on_next);
        let long = pages.iter().take_while(goes_on).count();
        let alone = |p: &PageBox| p.blocks.is_empty();
        assert!(pages[1..long].iter().all(alone), "{words}");
        between += long - 1;
        let entries = pages.iter().flat_map(|p| &p.footnotes.entries);
        let ids: Vec<u32> = entries.map(|e| e.id).collect();
        assert!(
            ids.is_sorted() && ids.ends_with(&[1, 2]),
            "{words}: {ids:?}"
        );
        /* Nothing is printed over the notes. */
        for p in pages.iter().filter(|p| !p.footnotes.is_empty()) {
            let ends = p.blocks.iter().map(|b| b.origin().y + b.size().height);
            let bottom = p.margins.top + ends.fold(0.0, f32::max);
            let top = p.footnotes.y - p.footnotes.separator.height;
            assert!(bottom <= top + 0.01, "{words}: {bottom} below {top}");
        }
    }
    assert!(between > 18, "{between} pages of notes alone");
}
