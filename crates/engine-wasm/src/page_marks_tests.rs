//! Issue #860 — page colour, watermarks and horizontal lines from the opened
//! document to the display list and the PDF (`page_marks_docx`: three pages,
//! a default, an even and a first header with a watermark each, five lines).

use super::*;
use format_docx::test_fixtures::{PAGE_COLOR, page_marks_docx};
use render::scene::DisplayCmd;

fn open() -> Engine {
    let doc = format_docx::read_docx(&page_marks_docx())
        .expect("read")
        .document;
    let mut e = crate::tests::test_engine_with_doc(doc);
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let amiri = LoadedFont::parse("amiri".into(), amiri).expect("an Arabic face");
    e.fonts.insert("amiri".into(), Arc::new(amiri));
    /* The shell's declared defaults (`fonts.json`). */
    for script in [text_pipeline::Script::Latin, text_pipeline::Script::Common] {
        e.font_priority.insert(script, vec!["test-latin".into()]);
    }
    e
}

fn pages(e: &Engine) -> Vec<layout::PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// The painted box and colour of every path a page draws.
fn paths(page: &layout::PageBox) -> Vec<([f32; 4], [u8; 4])> {
    let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
    scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawPath { item, at } => {
                let [x0, y0, x1, y1] = item.bounds()?;
                let (x, y) = (at.x as f32, at.y as f32);
                let color = item.fill.as_ref().and_then(|f| f.as_solid())?;
                Some(([x0 + x, y0 + y, x1 + x, y1 + y], color))
            }
            _ => None,
        })
        .collect()
}

/// The box of every horizontal line on the first page, in points. It covers
/// whole pixels (#1372): ten to a point say where it is.
fn bars(e: &Engine) -> Vec<[f32; 4]> {
    let (pages, ..) = e.build_pages(10.0, false, None).expect("layout");
    let scene = render::scene::build_document_scene(&pages[..1], 0.0);
    let bars = scene.cmds.iter().filter_map(|c| match c {
        /* What is higher is the colour of the page. */
        DisplayCmd::FillRect { rect, .. } if rect.height() < 200.0 => {
            Some([rect.x0, rect.y0, rect.x1, rect.y1].map(|v| v as f32 / 10.0))
        }
        _ => None,
    });
    bars.collect()
}

fn near(a: f32, b: f32, by: f32) -> bool {
    (a - b).abs() <= by
}

const A4: (f32, f32) = (595.3, 841.9);
/// The text area of an A4 page with one-inch margins.
const LEFT: f32 = 72.0;
const WIDTH: f32 = 451.3;

#[test]
fn every_page_has_the_colour_and_its_own_watermark_under_its_text() {
    let e = open();
    let pages = pages(&e);
    assert_eq!(pages.len(), 3);
    for (i, (want, page)) in [
        ([0xC0, 0xC0, 0xC0, 128], &pages[0]),
        ([0xC0, 0xC0, 0xC0, 128], &pages[1]),
        ([0xC0, 0, 0, 128], &pages[2]),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(page.decor.background, Some(PAGE_COLOR));
        let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
        /* The paper, then the watermark, then everything else. */
        let first = scene
            .cmds
            .iter()
            .filter(|c| !matches!(c, DisplayCmd::PushTransform(_) | DisplayCmd::PopTransform))
            .take(2)
            .collect::<Vec<_>>();
        let [r, g, b] = PAGE_COLOR.map(|c| f32::from(c) / 255.0);
        match first[0] {
            DisplayCmd::DrawPageCard { rect, color } => {
                assert!(near(rect.width() as f32, A4.0, 0.2), "{rect:?}");
                assert!(near(rect.height() as f32, A4.1, 0.2), "{rect:?}");
                let c = color.components;
                assert!(near(c[0], r, 0.01) && near(c[1], g, 0.01) && near(c[2], b, 0.01));
            }
            other => panic!("page {i} starts with {other:?}"),
        }
        assert!(matches!(first[1], DisplayCmd::DrawPath { .. }), "page {i}");
        let ([x0, y0, x1, y1], color) = paths(page)[0];
        assert_eq!(color, want, "page {i}");
        /* In the middle of the margins, whatever the header's own height. */
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        assert!(near(cx, A4.0 / 2.0, 14.0), "page {i}: {cx}");
        assert!(near(cy, A4.1 / 2.0, 22.0), "page {i}: {cy}");
    }
    /* A diagonal one reaches as far up as across. */
    let ([x0, y0, x1, y1], _) = paths(&pages[0])[0];
    assert!(
        (x1 - x0) > 330.0 && (y1 - y0) > 330.0,
        "{x0} {y0} {x1} {y1}"
    );
    /* The upright one is as wide as its shape: 380 x 70 pt, stretched. */
    let ([x0, y0, x1, y1], _) = paths(&pages[2])[0];
    assert!(near(x1 - x0, 372.0, 10.0), "{}", x1 - x0);
    assert!(near(y1 - y0, 46.0, 8.0), "{}", y1 - y0);
}

/// A watermark takes no room: the header is one line high, the body starts
/// at the top margin, and it is no picture a click selects.
#[test]
fn a_watermark_takes_no_room() {
    let e = open();
    let with = pages(&e);
    let mut bare = e.undo.current().clone();
    bare = bare.try_set_watermark(None).expect("a change");
    let bare = crate::tests::test_engine_with_doc(bare);
    let without = pages(&bare);
    for (a, b) in with.iter().zip(&without) {
        let height = |p: &layout::PageBox| p.header.as_ref().map(|h| h.blocks[0].size().height);
        assert_eq!(height(a), height(b));
        assert_eq!(a.blocks[0].origin(), b.blocks[0].origin());
        assert_eq!(a.margins.top, b.margins.top);
    }
    /* What a click selects: the five lines, never the watermark. */
    let rects = e.image_geometry().expect("geometry");
    assert_eq!(rects.len(), 5, "{rects:?}");
    /* The bar, not the whole text line it stands in. */
    let half = &rects[1];
    let scale = e.scale();
    assert!(
        near(half.rect.x / scale, LEFT + WIDTH / 4.0, 0.5),
        "{half:?}"
    );
    assert!(near(half.rect.w / scale, WIDTH / 2.0, 0.5), "{half:?}");
    assert!(near(engine::emu_to_pt(half.width_emu), WIDTH / 2.0, 0.5));
    assert_eq!(half.height_emu, 38_100);
}

/// The table of issue #860, measured in Word's page rendering.
#[test]
fn a_line_is_as_wide_as_word_draws_it() {
    let e = open();
    let page = &pages(&e)[0];
    let bars = bars(&e);
    let want = [
        (LEFT, WIDTH, 1.5),
        (LEFT + WIDTH / 4.0, WIDTH / 2.0, 3.0),
        (LEFT + WIDTH / 2.0, WIDTH / 2.0, 6.0),
        (LEFT, 200.0, 12.0),
        (LEFT, WIDTH, 1.5),
    ];
    assert_eq!(bars.len(), want.len());
    for ([x0, y0, x1, y1], (x, w, h)) in bars.iter().zip(want) {
        assert!(near(*x0, x, 0.1), "x {x0} {x}");
        assert!(near(x1 - x0, w, 0.2), "width {} {w}", x1 - x0);
        assert!(near(y1 - y0, h, 0.01), "height {} {h}", y1 - y0);
    }
    /* Each stands alone on its line: the paragraphs keep their number. */
    for b in page.blocks.iter() {
        if let LayoutBlock::Paragraph(p) = b {
            assert_eq!(p.lines.len(), 1, "one line per paragraph");
        }
    }
}

/// The line keeps to the indents of its paragraph: half of the text there,
/// at the text's right edge.
#[test]
fn a_line_keeps_to_the_indents_of_its_paragraph() {
    let mut p = engine::Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![engine::InlineObject {
            at: 0,
            kind: engine::InlineKind::HorizontalLine(engine::horizontal_line::HorizontalLine {
                width: engine::horizontal_line::HorizontalLineWidth::PerMille(500),
                align: engine::horizontal_line::HorizontalLineAlign::Right,
                ..Default::default()
            }),
            source_xml: None,
            drawing: None,
            look: None,
            anchor: None,
        }],
        ..Default::default()
    };
    p.props.indent.set_start(1_440);
    let mut doc = engine::DocumentTree::new();
    doc.blocks = vec![engine::Block::Paragraph(p)].into();
    let e = crate::tests::test_engine_with_doc(doc);
    let bars = bars(&e);
    let [[x0, _, x1, _]] = bars[..] else {
        panic!("one bar: {bars:?}");
    };
    assert!(near(x1 - x0, (WIDTH - 72.0) / 2.0, 0.2), "{x0} {x1}");
    assert!(near(x1, LEFT + WIDTH, 0.2), "{x0} {x1}");
}

fn pdf(e: &Engine, options: format_pdf::PdfExportOptions) -> Vec<u8> {
    let (pages, fonts, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let doc = e.undo.current();
    let mut out = Vec::new();
    format_pdf::export_pdf_document(
        &pages,
        &fonts,
        &[],
        &doc.media,
        &Default::default(),
        options,
        &mut out,
    )
    .expect("export");
    out
}

#[test]
fn the_pdf_shows_what_the_page_shows() {
    use format_pdf::{PdfExportOptions, PdfProfile};
    let e = open();
    let fill = "1 0.9490196 0.8 rg";
    let whole = "0 0 595.3 841.9 re";
    let count = |bytes: &[u8], what: &str| {
        format_pdf::test_support::content_streams(bytes)
            .iter()
            .filter(|c| String::from_utf8_lossy(c).contains(what))
            .count()
    };
    let bytes = pdf(&e, PdfExportOptions::new(PdfProfile::Plain));
    assert_eq!(count(&bytes, fill), 3, "every page is filled");
    assert_eq!(count(&bytes, whole), 3);
    let bare = pdf(
        &e,
        PdfExportOptions::new(PdfProfile::Plain).with_page_background(false),
    );
    assert_eq!(count(&bare, fill), 0);
}

/// The watermark and the lines are paths: no word of theirs is text, and a
/// tagged export has no figure to describe.
#[test]
fn the_pdf_reads_only_the_documents_text() {
    use format_pdf::{PdfProfile, test_support};
    let e = open();
    let export = |profile| match e.do_export_pdf(profile) {
        Event::PdfExported { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let bytes = export(PdfProfile::Plain);
    let text = test_support::extracted_text(&bytes).concat();
    assert!(text.contains("Text after line 5."), "{text}");
    for mark in format_docx::test_fixtures::WATERMARK_TEXTS {
        assert!(!text.contains(mark), "{mark} in {text}");
    }
    let page: String = test_support::content_streams(&bytes)
        .iter()
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .find(|c| c.contains("0.7529412 0.7529412 0.7529412 rg"))
        .expect("the silver watermark");
    /* Paper, watermark, text, then the lines. */
    let at = |what: &str| {
        page.find(what)
            .unwrap_or_else(|| panic!("{what} in {page}"))
    };
    assert!(at("0.9490196 0.8 rg") < at("0.7529412 0.7529412 0.7529412 rg"));
    assert!(at("0.7529412 0.7529412 0.7529412 rg") < at("Tj"));
    assert_eq!(page.matches("0.627451 0.627451 0.627451 rg").count(), 1);

    for c in test_support::content_streams(&export(PdfProfile::Ua1)) {
        assert!(!String::from_utf8_lossy(&c).contains("/Figure"));
    }
}

/// Issue #934 — a picture watermark: pale, in the middle of the margins,
/// under the text, no room taken in the header; the PDF's image object does
/// the paling itself, so every profile takes it.
#[test]
fn a_picture_watermark_stands_pale_behind_the_text() {
    let png = format_pdf::test_images::png_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
    let bytes = format_docx::test_fixtures::picture_watermark_docx(&png);
    let doc = format_docx::read_docx(&bytes).expect("read").document;
    let e = crate::tests::test_engine_with_doc(doc);
    let pages = pages(&e);
    let page = &pages[0];
    let [f] = page.floats.as_slice() else {
        panic!("one float: {:?}", page.floats);
    };
    assert!(f.behind_doc && f.framing.washout, "{f:?}");
    let centre = (
        f.origin.x + f.size.width / 2.0,
        f.origin.y + f.size.height / 2.0,
    );
    assert!(near(f.size.width, 200.0, 0.5) && near(f.size.height, 100.0, 0.5));
    let area = (
        (page.margins.left + (page.size.width - page.margins.right)) / 2.0,
        (page.margins.top + (page.size.height - page.margins.bottom)) / 2.0,
    );
    assert!(
        near(centre.0, area.0, 1.0) && near(centre.1, area.1, 1.0),
        "{centre:?} {area:?}"
    );
    let scene = render::scene::build_document_scene(&pages, 0.0);
    let image = scene
        .cmds
        .iter()
        .position(|c| matches!(c, DisplayCmd::DrawImage { washout: true, .. }));
    let text = scene
        .cmds
        .iter()
        .position(|c| matches!(c, DisplayCmd::DrawGlyphRun(_)));
    assert!(image.expect("the picture") < text.expect("the text"));
    for profile in [format_pdf::PdfProfile::A1b, format_pdf::PdfProfile::A2u] {
        let out = pdf(&e, format_pdf::PdfExportOptions::new(profile));
        let pale = [255, 205, 205, 205, 205, 255];
        let streams = format_pdf::test_support::inflated_streams(&out);
        assert!(streams.iter().any(|s| s == &pale), "{profile:?}");
    }
}
