//! Issue #1003 — sections that share a page (`continuous`), end to end from a
//! `.docx`: each keeps its own side margins and columns on it, the page keeps
//! the size, the top and bottom margins and the header it was opened with.

use super::*;
use format_docx::test_fixtures::settings_docx;

pub(super) fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

pub(super) fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

pub(super) fn at_scale_1(doc: DocumentTree) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.scale = 1.0;
        cfg.base_scale = 1.0;
        cfg.zoom = 1.0;
    }
    e
}

/// A document of `sections` (`<w:sectPr>` and the lines above it), opened at
/// one layout unit per point.
pub(super) fn open(sections: &[(String, &[&str])]) -> Engine {
    let (last, front) = sections.split_last().expect("a section");
    let line = |text: &str, sect: &str| {
        format!("<w:p><w:pPr>{sect}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let mut body = String::new();
    for (sect, lines) in front {
        for (i, text) in lines.iter().enumerate() {
            let ends = i + 1 == lines.len();
            body += &line(text, if ends { sect } else { "" });
        }
    }
    for text in last.1 {
        body += &line(text, "");
    }
    let mut e = at_scale_1(DocumentTree::from_text(""));
    apply(
        &mut e,
        Command::OpenDocument {
            bytes: settings_docx(&body, &last.0, "", ""),
            format: DocFormat::Docx,
            name: Some("sections.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

/// Margins `[left, right, top]` in twips, the rest an inch.
pub(super) fn sect(front: &str, size: (u32, u32), margins: [u32; 3], back: &str) -> String {
    let (w, h) = size;
    let [left, right, top] = margins;
    format!(
        "<w:sectPr>{front}<w:pgSz w:w=\"{w}\" w:h=\"{h}\"/>\
         <w:pgMar w:top=\"{top}\" w:right=\"{right}\" w:bottom=\"1440\" w:left=\"{left}\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>{back}</w:sectPr>"
    )
}

pub(super) const LETTER: (u32, u32) = (12240, 15840);
pub(super) const INCH: [u32; 3] = [1440, 1440, 1440];
pub(super) const CONTINUOUS: &str = "<w:type w:val=\"continuous\"/>";

pub(super) fn build(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// `(left edge from the page's, top in the text area)` of every block.
pub(super) fn places(page: &PageBox) -> Vec<(f32, f32)> {
    let place = |b: &LayoutBlock| (page.margins.left + b.origin().x, b.origin().y);
    page.blocks.iter().map(place).collect()
}

/// The issue's document: 1-inch margins, then a continuous section of 2-inch
/// ones and a deeper top.
fn two_margins(lines: &[&str]) -> Engine {
    open(&[
        (sect("", LETTER, INCH, ""), &["one", "two"]),
        (sect(CONTINUOUS, LETTER, [2880, 2880, 2160], ""), lines),
    ])
}

#[test]
fn each_section_keeps_its_side_margins_on_the_page_they_share() {
    let e = two_margins(&["three", "four"]);
    let pages = build(&e);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    let xs: Vec<f32> = places(page).iter().map(|p| p.0).collect();
    assert_eq!(xs, [72.0, 72.0, 144.0, 144.0]);
    let widths: Vec<f32> = page.blocks.iter().map(|b| b.size().width).collect();
    assert_eq!(widths, [468.0, 468.0, 324.0, 324.0]);
    assert_eq!((page.margins.left, page.margins.top), (72.0, 72.0));
}

/// The deeper top margin counts from the next page on.
#[test]
fn the_page_behind_has_the_sections_own_setup() {
    let e = two_margins(&["line"; 60]);
    let pages = build(&e);
    assert_eq!(pages.len(), 2);
    assert_eq!(
        (pages[0].margins.top, pages[1].margins.top),
        (72.0, 108.0),
        "top margins"
    );
    assert_eq!(places(&pages[1])[0], (144.0, 0.0));
}

/// One page has one size: a continuous section on other paper starts a page.
#[test]
fn another_paper_starts_a_page() {
    let e = open(&[
        (sect("", LETTER, INCH, ""), &["upright"]),
        (
            sect(CONTINUOUS, (LETTER.1, LETTER.0), INCH, ""),
            &["across"],
        ),
        (sect(CONTINUOUS, LETTER, INCH, ""), &["upright again"]),
    ]);
    let sizes: Vec<(f32, f32)> = build(&e)
        .iter()
        .map(|p| (p.size.width, p.size.height))
        .collect();
    assert_eq!(sizes, [(612.0, 792.0), (792.0, 612.0), (612.0, 792.0)]);
}

/// A title over two columns: both of them start below it.
#[test]
fn both_columns_start_below_the_title() {
    let columns = "<w:cols w:num=\"2\" w:space=\"720\"/>";
    let e = open(&[
        (sect("", LETTER, INCH, ""), &["Title"]),
        (sect(CONTINUOUS, LETTER, INCH, columns), &["line"; 120]),
    ]);
    let pages = build(&e);
    let page = &pages[0];
    let at = places(page);
    let first = |x: f32| at[1..].iter().find(|p| (p.0 - x).abs() < 0.1).unwrap().1;
    let title = page.blocks[0].size().height;
    assert_eq!((first(72.0), first(324.0)), (title, title));
    /* On the next page they start at its top. */
    assert_eq!(places(&pages[1])[0], (72.0, 0.0));
}

pub(super) fn caret_at(e: &mut Engine, x: f32, y: f32) -> (BridgeLogicalPos, bridge::Rect) {
    let at = bridge::Point { x, y };
    match apply(e, Command::PlaceCaretAtPoint { page: 0, at }) {
        Event::SelectionChanged { range, caret, .. } => (range.end, caret),
        other => panic!("{other:?}"),
    }
}

/// A click and its caret, on both halves of the page: at a line's start, in
/// the margin beside it and past its end.
#[test]
fn a_click_lands_in_the_section_under_it() {
    let mut e = two_margins(&["three", "four"]);
    let at = places(&build(&e)[0]);
    for (block, left) in [(1_u32, 72.0), (2, 144.0)] {
        let y = 72.0 + at[block as usize].1 + 6.0;
        for x in [left + 0.5, 10.0] {
            let (pos, caret) = caret_at(&mut e, x, y);
            assert_eq!(pos.path.steps, [BridgePathStep::Block { idx: block }]);
            assert_eq!(pos.offset, 0);
            assert!((caret.x - left).abs() < 1.0, "{caret:?}");
        }
        let (pos, _) = caret_at(&mut e, 590.0, y);
        assert_eq!(pos.path.steps, [BridgePathStep::Block { idx: block }]);
        assert!(pos.offset > 2, "the end of the line");
    }
}

fn header(text: &str) -> Vec<engine::Block> {
    vec![engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })]
}

/// `two_margins` with a header for each section.
fn with_headers(lines: &[&str]) -> Engine {
    let mut doc = two_margins(lines).undo.current().clone();
    doc.headers.insert("h1".into(), header("front"));
    doc.headers.insert("h2".into(), header("back"));
    let refs = |rid: &str| engine::HeaderFooterRefs {
        default: Some(rid.into()),
        ..Default::default()
    };
    let mut end = doc.blocks[1].as_paragraph().unwrap().clone();
    end.section_end.as_mut().unwrap().header_refs = refs("h1");
    doc.blocks.set(1, engine::Block::Paragraph(end));
    doc.body_section.header_refs = refs("h2");
    at_scale_1(doc)
}

/// The header is that of the section at the top of the page: on the shared
/// page the one in front, behind it the new one. Going into it edits what is
/// shown.
#[test]
fn a_page_shows_the_header_of_the_section_at_its_top() {
    let mut e = with_headers(&["line"; 60]);
    let shown = |p: &PageBox| {
        let band = p.header.as_ref().expect("a header");
        band.blocks[0].as_paragraph().unwrap().lines[0]
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .count()
    };
    let pages = build(&e);
    assert_eq!(
        [shown(&pages[0]), shown(&pages[1])],
        ["front".len(), "back".len()]
    );
    for (page, rid) in [(0, "h1"), (1, "h2")] {
        apply(
            &mut e,
            Command::EnterHeaderFooter {
                page,
                area: bridge::HeaderFooterArea::Header,
                slot: None,
            },
        );
        assert!(
            matches!(&e.active_story, StoryTarget::Header { rid: open, .. } if open == rid),
            "page {page}"
        );
        apply(&mut e, Command::ExitHeaderFooter);
    }
}

/// A picture placed from the margin stands at its own section's margin.
#[test]
fn a_float_is_placed_from_its_own_sections_margin() {
    let mut doc = two_margins(&["three", "four"]).undo.current().clone();
    let picture = |align| engine::InlineObject {
        at: 0,
        kind: engine::InlineKind::Image {
            rel_id: "rIdPic".into(),
            width_emu: 914_400,
            height_emu: 457_200,
            media_key: None,
            framing: Default::default(),
        },
        anchor: Some(Box::new(engine::FloatAnchor {
            position_h: engine::HPosition {
                relative_from: engine::HRelativeFrom::Margin,
                offset: engine::FloatOffset::Align(align),
            },
            wrap: engine::WrapKind::None,
            ..Default::default()
        })),
        source_xml: None,
        drawing: None,
        look: None,
    };
    for (block, align) in [
        (0, engine::FloatAlign::Right),
        (2, engine::FloatAlign::Left),
        (3, engine::FloatAlign::Right),
    ] {
        let mut p = doc.blocks[block].as_paragraph().unwrap().clone();
        p.text = format!("\u{fffc}{}", p.text);
        p.inline_objects = vec![picture(align)];
        p.spans.clear();
        doc.blocks.set(block, engine::Block::Paragraph(p));
    }
    let pages = build(&at_scale_1(doc));
    let xs: Vec<f32> = pages[0].floats.iter().map(|f| f.origin.x).collect();
    assert_eq!(xs, [612.0 - 72.0 - 72.0, 144.0, 612.0 - 144.0 - 72.0]);
}
