//! Issue #840 — `<w:widowControl w:val="0"/>` in a paragraph lets one line of
//! it stand alone at a page's edge.

use super::*;
use format_docx::test_fixtures::docx_with_body;

fn open(bytes: &[u8]) -> Engine {
    let doc = format_docx::read_docx(bytes).expect("read").document;
    super::tests::test_engine_with_doc(doc)
}

/// `filler` one-line paragraphs, then one of several lines whose `<w:pPr>` is
/// `ppr`.
fn break_docx(filler: usize, ppr: &str) -> Vec<u8> {
    let short = "<w:p><w:r><w:t>short</w:t></w:r></w:p>".repeat(filler);
    let long = "sphinx of black quartz judge my vow ".repeat(12);
    docx_with_body(&format!(
        "{short}<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{long}</w:t></w:r></w:p>"
    ))
}

/// How many lines of the last paragraph stand on each page it is on.
fn lines_per_page(engine: &Engine) -> Vec<usize> {
    let last = engine.undo.current().blocks.len() as u32 - 1;
    let (pages, _, paths, _) = engine.build_pages(1.0, false, None).expect("pages");
    pages
        .iter()
        .zip(&paths)
        .flat_map(|(page, paths)| page.blocks.iter().zip(paths))
        .filter(|(_, path)| **path == EngineBlockPath::top(last))
        .filter_map(|(b, _)| b.as_paragraph().map(|p| p.lines.len()))
        .collect()
}

#[test]
fn a_paragraph_that_switches_widow_control_off_may_leave_one_line_alone() {
    let (mut alone, mut breaks) = (0, 0);
    for filler in 20..70 {
        let off = lines_per_page(&open(&break_docx(filler, "<w:widowControl w:val=\"0\"/>")));
        let on = lines_per_page(&open(&break_docx(filler, "")));
        assert_eq!(off.iter().sum::<usize>(), on.iter().sum::<usize>());
        assert!(on.iter().sum::<usize>() >= 4, "several lines: {on:?}");
        if on.len() > 1 {
            breaks += 1;
            assert!(on.iter().all(|n| *n > 1), "Word's default: {on:?}");
        }
        if off.len() > 1 && off.contains(&1) {
            alone += 1;
            assert_ne!(off, on, "the paragraph's own word decides");
        }
    }
    assert!(alone > 0, "the sweep never left a line alone");
    assert!(breaks > 0, "the sweep never broke the paragraph");
}
