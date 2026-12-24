//! Issue #935 — a gradient, a picture or a texture over the page colour, from
//! the opened document to the display list and the PDF.

use super::*;
use crate::tab_layout_tests::apply;
use bridge::PdfConformance;
use format_docx::test_fixtures::{flag_png, page_fill_docx};
use format_pdf::test_support::content_streams;
use render::scene::DisplayCmd;

const GRADIENT: &str = r##"color2="#ffc000" angle="-90" type="gradient""##;
const PICTURE: &str = r#"r:id="rId4" o:title="flag" recolor="t" type="frame""#;
const TEXTURE: &str = r#"r:id="rId4" o:title="flag" recolor="t" type="tile""#;

fn open_with(fill: &str, picture: &[u8]) -> Engine {
    let docx = page_fill_docx(fill, picture);
    let doc = format_docx::read_docx(&docx).expect("read").document;
    crate::tests::test_engine_with_doc(doc)
}

fn open(fill: &str) -> Engine {
    open_with(fill, &flag_png())
}

fn pages(e: &Engine, scale: f32) -> Vec<layout::PageBox> {
    e.build_pages(scale, false, None).expect("layout").0
}

/// The size of each page, and what it paints between its card and its text.
fn under_the_text(e: &Engine, scale: f32) -> Vec<(layout::Size, Vec<DisplayCmd>)> {
    let under = |page: &layout::PageBox| {
        let scene = render::scene::build_document_scene(std::slice::from_ref(page), 0.0);
        let mut cmds = scene.cmds.into_iter();
        assert!(matches!(cmds.next(), Some(DisplayCmd::DrawPageCard { .. })));
        let under = cmds.take_while(|c| !matches!(c, DisplayCmd::DrawGlyphRun(_)));
        (page.size, under.collect())
    };
    pages(e, scale).iter().map(under).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// Each page has all of it, in its own size.
#[test]
fn a_gradient_covers_every_page() {
    let pages = under_the_text(&open(GRADIENT), 1.0);
    let sizes: Vec<_> = pages.iter().map(|(size, _)| size.width.round()).collect();
    assert_eq!(sizes, [595.0, 842.0]);
    for (size, under) in &pages {
        let [DisplayCmd::DrawPath { item, at }] = under.as_slice() else {
            panic!("{under:?}")
        };
        let [x0, y0, x1, y1] = item.bounds().expect("a box").map(f64::from);
        assert_eq!((x0 + at.x, y0 + at.y), (0.0, 0.0));
        assert!(near(x1, size.width.into()) && near(y1, size.height.into()));
        let stops = item.fill.as_ref().and_then(|f| f.stops()).expect("stops");
        assert_eq!(stops.len(), 2);
    }
}

#[test]
fn a_picture_is_stretched_and_a_texture_stands_side_by_side() {
    for (size, under) in under_the_text(&open(PICTURE), 1.0) {
        let [
            DisplayCmd::DrawImage {
                rect, media_key, ..
            },
        ] = under.as_slice()
        else {
            panic!("{under:?}")
        };
        assert_eq!(media_key, "word/media/image1.png");
        assert_eq!((rect.x0, rect.y0), (0.0, 0.0));
        assert!(near(rect.x1, size.width.into()) && near(rect.y1, size.height.into()));
    }
    for (size, under) in under_the_text(&open(TEXTURE), 1.3) {
        let [
            DisplayCmd::PushClip { rect },
            tiles @ ..,
            DisplayCmd::PopClip,
        ] = under.as_slice()
        else {
            panic!("{under:?}")
        };
        assert!(near(rect.x1, size.width.into()) && near(rect.y1, size.height.into()));
        /* 80 x 40 pixels at 96 dpi are 60 x 30 pt: whole pixels, or the page
        would shine through between two of them. */
        let (w, h) = (78.0, 39.0);
        let across = (f64::from(size.width) / w).ceil() as usize;
        let down = (f64::from(size.height) / h).ceil() as usize;
        assert_eq!(tiles.len(), across * down);
        for (i, tile) in tiles.iter().enumerate() {
            let DisplayCmd::DrawImage { rect, .. } = tile else {
                panic!("{tile:?}")
            };
            let (x, y) = ((i % across) as f64 * w, (i / across) as f64 * h);
            assert!(near(rect.x0, x) && near(rect.y0, y), "{i}: {rect:?}");
            assert!(near(rect.width(), w) && near(rect.height(), h), "{rect:?}");
        }
    }
    /* One of 2 x 2 pixels would stand there 125,000 times. */
    let mut dot = flag_png();
    dot[16..24].copy_from_slice(&[0, 0, 0, 2, 0, 0, 0, 2]);
    assert!(
        pages(&open_with(TEXTURE, &dot), 1.0)
            .iter()
            .all(|p| p.decor.fill.is_none() && p.decor.background == Some([255; 3]))
    );
}

/// A colour chosen for the page takes it away, also the one the page has under
/// it, and "No Color" does; one undo step brings it back.
#[test]
fn a_chosen_colour_takes_it_away() {
    let filled = |e: &Engine| pages(e, 1.0).iter().all(|p| p.decor.fill.is_some());
    let white = bridge::Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    for color in [Some(white), None] {
        let mut e = open(TEXTURE);
        assert!(filled(&e));
        apply(&mut e, Command::SetPageColor { color, theme: None });
        assert!(pages(&e, 1.0).iter().all(|p| p.decor.fill.is_none()));
        let saved = format_docx::save_docx(e.undo.current()).expect("save");
        let read = format_docx::read_docx(&saved).expect("read").document;
        assert_eq!(read.settings.page_fill, None);
        assert_eq!(read.settings.page_color, color.map(|c| [c.r, c.g, c.b]));
        apply(&mut e, Command::Undo);
        assert!(filled(&e));
    }
    /* A file that says not to show it. */
    let mut doc = open(TEXTURE).undo.current().clone();
    doc.settings.display_background = false;
    assert!(!filled(&crate::tests::test_engine_with_doc(doc)));
}

/// An exported PDF has it; a print has it only where the user wants the page's
/// colours on paper (issue #937).
#[test]
fn a_pdf_has_it_and_a_print_on_white_paper_does_not() {
    for (fill, paints, times) in [
        (GRADIENT, "/Pattern cs", 2),
        (PICTURE, " Do", 2),
        (TEXTURE, " Do", 590),
    ] {
        let mut e = open(fill);
        for conformance in [
            PdfConformance::Plain,
            PdfConformance::A1b,
            PdfConformance::A2u,
            PdfConformance::X3,
            PdfConformance::Ua1,
        ] {
            let mut exported = |page_background| {
                let command = Command::ExportPdf {
                    conformance,
                    page_background,
                };
                match apply(&mut e, command) {
                    Event::PdfExported { bytes, .. } => bytes,
                    other => panic!("{conformance:?}: {other:?}"),
                }
            };
            let count = |pdf: &[u8], what: &str| String::from_utf8_lossy(pdf).matches(what).count();
            let content = |pdf: &[u8]| content_streams(pdf).concat();
            for on in [None, Some(true)] {
                let shown = exported(on);
                assert_eq!(
                    count(&content(&shown), paints),
                    times,
                    "{conformance:?} {fill}"
                );
                /* The picture is in the file once. */
                let pictures = usize::from(paints == " Do");
                assert_eq!(
                    count(&shown, "/Subtype /Image"),
                    pictures,
                    "{conformance:?}"
                );
            }
            let printed = exported(Some(false));
            assert_eq!(
                count(&content(&printed), paints),
                0,
                "{conformance:?} {fill}"
            );
            assert_eq!(count(&printed, "/Subtype /Image"), 0, "{conformance:?}");
        }
    }
}
