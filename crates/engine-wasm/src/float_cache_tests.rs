//! Issue #870 — a wrapped float takes the layout cache from the paragraphs it
//! cuts, not from its whole page.

use super::*;
use format_docx::test_fixtures::framed_pictures_docx;

/// Five paragraphs, one wrapped float in the last one.
fn framed_pictures() -> DocumentTree {
    let docx = format_docx::read_docx(&framed_pictures_docx());
    docx.expect("the fixture").document
}

fn pages(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("a layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

#[test]
fn a_float_leaves_the_paragraphs_beside_it_in_the_cache() {
    let e = tests::test_engine_with_doc(framed_pictures());
    pages(&e);
    let before = e.layout_cache.borrow().observed();
    pages(&e);
    let after = e.layout_cache.borrow().observed();
    /* Two passes, one without and one with the float's cutouts. */
    assert_eq!(after.paragraph_hits - before.paragraph_hits, 10);
    assert_eq!(after.paragraph_misses, before.paragraph_misses);
}

#[test]
fn a_float_that_went_and_came_back_leaves_nothing_stale() {
    let doc = framed_pictures();
    let mut e = tests::test_engine_with_doc(doc.clone());
    let with_float = pages(&e);
    let last = doc.blocks.len() - 1;
    let host = doc.blocks[last].as_paragraph().expect("the host");
    let at = host.inline_objects[0].at;
    let mut without = host.clone();
    without.text.replace_range(at as usize..at as usize + 3, "");
    without.inline_objects.clear();
    without.source_markup = None;
    let mut next = doc.clone();
    next.blocks.set(last, engine::Block::Paragraph(without));
    e.undo.push(next.clone());
    let warm = pages(&e);
    assert_ne!(warm, with_float);
    assert_eq!(warm, pages(&tests::test_engine_with_doc(next)));
    e.undo.undo();
    assert_eq!(pages(&e), with_float);
}
