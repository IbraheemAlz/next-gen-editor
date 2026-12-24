//! Issue #937 — a print leaves the page colour out unless the user wants it on
//! paper, and text that is white only because of that colour is black then.

use super::*;
use crate::tab_layout_tests::apply;
use bridge::PdfConformance;
use format_pdf::test_support::content_streams;

/// The page's colour and that of a shaded paragraph, as a content stream says
/// them.
const PAGE: &str = "0.1254902 0.1882353 0.2509804 rg";
const SHADED: &str = "0.0627451 0.0627451 0.0627451 rg";
const WHITE: &str = "1 1 1 rg";
const BLACK: &str = "0 0 0 rg";

/// A dark page with one line of text; `shaded`: the line has a dark colour of
/// its own behind it.
fn dark_page(shaded: bool) -> Engine {
    let mut doc = DocumentTree::from_text("plain text");
    doc.settings.page_color = Some([0x20, 0x30, 0x40]);
    doc.settings.display_background = true;
    if shaded {
        let mut p = doc.blocks[0].as_paragraph().expect("a paragraph").clone();
        p.props.shading = Some([0x10, 0x10, 0x10, 255]);
        doc.blocks.set(0, engine::Block::Paragraph(p));
    }
    crate::tests::test_engine_with_doc(doc)
}

/// What the export paints, as text.
fn painted(e: &mut Engine, conformance: PdfConformance, page_background: Option<bool>) -> String {
    let command = Command::ExportPdf {
        conformance,
        page_background,
    };
    match apply(e, command) {
        Event::PdfExported { bytes, .. } => {
            String::from_utf8_lossy(&content_streams(&bytes).concat()).into_owned()
        }
        other => panic!("{conformance:?}: {other:?}"),
    }
}

#[test]
fn a_print_on_white_paper_has_black_text() {
    let mut e = dark_page(false);
    for conformance in [
        PdfConformance::Plain,
        PdfConformance::A1b,
        PdfConformance::A2u,
        PdfConformance::X3,
        PdfConformance::Ua1,
    ] {
        let shown = painted(&mut e, conformance, None);
        assert!(shown.contains(PAGE) && shown.contains(WHITE), "{shown}");
        assert_eq!(shown, painted(&mut e, conformance, Some(true)));

        let printed = painted(&mut e, conformance, Some(false));
        assert!(!printed.contains(PAGE), "{conformance:?}: {printed}");
        assert!(printed.contains(BLACK), "{conformance:?}: {printed}");
        assert!(!printed.contains(WHITE), "{conformance:?}: {printed}");

        /* The page on the screen and the next export have the colour still. */
        assert_eq!(shown, painted(&mut e, conformance, None));
    }
    assert!(e.undo.current().settings.shown_page_color().is_some());
}

/// Only the PAGE's colour stays away: a shaded paragraph is part of the text,
/// and the white text on it stays white.
#[test]
fn colours_inside_the_text_are_printed() {
    let mut e = dark_page(true);
    let printed = painted(&mut e, PdfConformance::Plain, Some(false));
    assert!(!printed.contains(PAGE), "{printed}");
    assert!(printed.contains(SHADED), "{printed}");
    assert!(printed.contains(WHITE), "{printed}");
}

/// A document without a page colour is the same file either way.
#[test]
fn a_white_page_does_not_change() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("plain text"));
    let shown = painted(&mut e, PdfConformance::A1b, None);
    assert_eq!(shown, painted(&mut e, PdfConformance::A1b, Some(false)));
}
