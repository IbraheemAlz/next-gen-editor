//! Paginator audit fixes, end to end through the engine's layout
//! (`build_pages`), on the DEFAULT test-thread stack:
//!
//! - #666 — a block spanning about a thousand pages used to be paginated
//!   by recursion, one level per page: the wasm stack (1 MB) trapped and
//!   crash recovery replayed the trap. A paragraph of 1200 forced page
//!   breaks and one long paragraph of over a thousand pages now lay out.
//! - #665 — a line taller than the page (a character at a huge size)
//!   clips alone; the rest of its paragraph continues on the next page.
//! - #669 — a two-column section closed by a continuous section break is
//!   balanced without running a column past the page.

use super::*;
use crate::tests::test_engine_with_doc;

/// A one-paragraph document whose bytes `range` carry `size` pt.
fn sized_paragraph(text: &str, range: std::ops::Range<u32>, size: f32) -> DocumentTree {
    let mut d = DocumentTree::from_text(text);
    if let Some(p) = d.blocks.get_mut(0).and_then(|b| b.as_paragraph_mut()) {
        p.spans.push(engine::StyleRun {
            start: range.start,
            end: range.end,
            style: engine::SpanStyle {
                font_size: Some(size),
                font_size_cs: Some(size),
                ..Default::default()
            },
        });
    }
    d
}

/// The full layout's pages and degradation reasons.
fn full_layout(engine: &Engine) -> (Vec<PageBox>, Vec<LayoutDegradeReason>) {
    let (pages, _, _, info) = engine
        .build_pages(engine.scale(), false, None)
        .expect("layout");
    let reasons = info.degradations.iter().map(|d| d.reason).collect();
    (pages, reasons)
}

/// The paragraph fragments on `page`.
fn fragments(page: &PageBox) -> Vec<&ParagraphBox> {
    page.blocks
        .iter()
        .filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(_) => None,
        })
        .collect()
}

/// Issue #666 — 1200 pages from ONE paragraph: every `U+000C` page break
/// is one round of the paginator's flow loop, not a recursion level.
#[test]
fn a_paragraph_of_1200_page_breaks_lays_out_on_the_default_test_stack() {
    let text = (1..=1200)
        .map(|i| format!("Page {i}"))
        .collect::<Vec<_>>()
        .join("\u{000C}");
    let engine = test_engine_with_doc(DocumentTree::from_text(&text));
    let (pages, reasons) = full_layout(&engine);
    assert_eq!(pages.len(), 1200);
    assert!(reasons.is_empty(), "a nominal document: {reasons:?}");
    assert!(pages.iter().all(|p| fragments(p).len() == 1));
}

/// Issue #666 — one paragraph of over a thousand pages (300 pt text: a
/// couple of lines per page): the flow loop takes it page by page and
/// every line lands on a page.
#[test]
fn a_paragraph_spanning_a_thousand_pages_lays_out_on_the_default_test_stack() {
    let text = "i ".repeat(6000);
    let len = text.len() as u32;
    let engine = test_engine_with_doc(sized_paragraph(&text, 0..len, 300.0));
    let (pages, reasons) = full_layout(&engine);
    assert!(pages.len() >= 1000, "{} pages", pages.len());
    assert!(reasons.is_empty(), "a nominal document: {reasons:?}");
    for (i, page) in pages.iter().enumerate() {
        let budget = page.size.height - page.margins.top - page.margins.bottom;
        for p in fragments(page) {
            assert!(
                p.origin.y + p.size.height <= budget + 0.01,
                "page {i}: a fragment runs past the bottom margin"
            );
        }
    }
}

/// Issue #665 — a character set at 1000 pt makes its line taller than the
/// page. That line clips alone on page 1 (one `OversizeLine` note); the
/// two lines after it (soft line breaks, the same paragraph) open page 2.
#[test]
fn a_page_tall_line_clips_alone_and_its_paragraph_continues_on_the_next_page() {
    let engine = test_engine_with_doc(sized_paragraph(
        "i\u{2028}alpha beta gamma\u{2028}delta epsilon",
        0..1,
        1000.0,
    ));
    let (pages, reasons) = full_layout(&engine);
    assert_eq!(pages.len(), 2, "the lines after the tall one move on");
    let first = fragments(&pages[0]);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].lines.len(), 1, "page 1: the tall line alone");
    let second = fragments(&pages[1]);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].lines.len(), 2, "page 2: the two lines after it");
    assert_eq!(second[0].origin.y, 0.0, "they open the page");
    assert_eq!(reasons, vec![LayoutDegradeReason::OversizeLine]);
}

/// Words enough for a paragraph of about `chars` bytes, every word group
/// `tag` + a digit + two short words.
fn long_paragraph(tag: &str, chars: usize) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while words.join(" ").len() < chars {
        words.push(format!("{tag}{} lorem ipsum", i % 10));
        i += 1;
    }
    words.join(" ")
}

/// `heading`, two long paragraphs and "After the columns", the first three
/// in a two-column section closed by a continuous section break before the
/// last (what the Breaks menu + the Columns select build).
fn balanced_columns_doc(heading: &str, p1: &str, p2: &str) -> DocumentTree {
    let mut d = DocumentTree::from_text(heading);
    for text in [p1, p2, "After the columns"] {
        d.blocks
            .push_back(engine::Block::Paragraph(engine::Paragraph {
                text: text.to_string(),
                ..Default::default()
            }));
    }
    let d = d.insert_section_break_at(
        engine::LogicalPos::new(engine::BlockPath::top(3), 0),
        engine::SectionType::Continuous,
    );
    d.set_section_columns_at(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        2,
        36.0,
    )
}

/// Issue #669 — the e2e shape (`paginator-flow.spec.ts`): a heading taller
/// than the empty paragraph the break leaves behind, then two equal long
/// paragraphs. The old greedy target was half the section, the heading and
/// the first paragraph together exceed it, so the first paragraph went to
/// column 2 as well — and column 2 ran far past the bottom margin.
#[test]
fn a_balanced_two_column_section_stays_on_its_page() {
    let long = long_paragraph("alpha", 500);
    let doc = balanced_columns_doc("A heading of three lines in a column", &long, &long);
    let engine = test_engine_with_doc(doc);
    let (pages, reasons) = full_layout(&engine);
    assert!(reasons.is_empty(), "{reasons:?}");
    let page = &pages[0];
    let budget = page.size.height - page.margins.top - page.margins.bottom;
    let column_x: Vec<f32> = page.blocks.iter().map(|b| b.origin().x).collect();
    assert!(
        column_x[..2].iter().all(|&x| x == 0.0) && column_x[2] > 0.0,
        "the heading and the first paragraph fill column 1: {column_x:?}"
    );
    for b in &page.blocks {
        let bottom = b.origin().y + b.size().height;
        assert!(
            bottom <= budget + 0.01,
            "a block at x {} ends at {bottom}, past the {budget} text area",
            b.origin().x
        );
    }
}
