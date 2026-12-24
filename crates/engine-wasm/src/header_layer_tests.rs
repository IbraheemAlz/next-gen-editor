//! Issue #1009 - all of a header and a footer lies under all of the body,
//! whatever its objects say about the text: on the page, in the PDF and for
//! a click (measured in Word for the web, 2026-12-24).

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};
use render::scene::DisplayCmd;

const HEADER_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
const FOOTER_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn send(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// A filled shape without wrapping, 200 pt wide and 40 pt high, its corner at
/// (100, 100) pt of the page: over the first lines of the body.
fn shape(color: &str, behind: bool, z: u32, words: &str) -> String {
    let story = if words.is_empty() {
        String::new()
    } else {
        format!("<wps:txbx><w:txbxContent>{words}</w:txbxContent></wps:txbx>")
    };
    format!(
        "<w:r><w:drawing><wp:anchor behindDoc=\"{}\" relativeHeight=\"{z}\" simplePos=\"0\" \
         locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"page\"><wp:posOffset>1270000</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"page\"><wp:posOffset>1270000</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"2540000\" cy=\"508000\"/><wp:wrapNone/><wp:docPr id=\"{z}\" name=\"s\"/>\
         <a:graphic><a:graphicData uri=\"s\"><wps:wsp><wps:spPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"508000\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill>\
         <a:ln><a:noFill/></a:ln></wps:spPr>{story}<wps:bodyPr/></wps:wsp></a:graphicData>\
         </a:graphic></wp:anchor></w:drawing></w:r>",
        u8::from(behind)
    )
}

fn words(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn paragraph(runs: &[String]) -> String {
    format!("<w:p>{}</w:p>", runs.concat())
}

/// `body`, `header` and `footer`, each the content of its part. The text
/// starts 90 pt down the page.
fn open(body: &str, header: &str, footer: &str) -> Engine {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let part = |tag: &str, content: &str| {
        let head = head.replace("w:document", tag);
        format!("{head}{content}</{tag}>")
    };
    let body = format!(
        "{head}<w:body>{body}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/>\
         <w:footerReference w:type=\"default\" r:id=\"rId2\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1800\" w:right=\"1200\" w:bottom=\"1800\" w:left=\"1200\" \
         w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let docx = docx_of(
        &body,
        &[
            ("word/header1.xml", part("w:hdr", header).as_bytes()),
            ("word/footer1.xml", part("w:ftr", footer).as_bytes()),
        ],
        &[
            ("rId1", HEADER_REL, "header1.xml"),
            ("rId2", FOOTER_REL, "footer1.xml"),
        ],
    );
    tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

/// The body's own shapes and a shaded paragraph, the bands' shapes on both
/// sides of their text; every shape in the same place.
fn letterhead() -> Engine {
    let band = |text: &str, behind: &str, front: &str| {
        /* What stands in front comes first in the file and says a height
        nobody else has: neither counts between the bands and the body. */
        paragraph(&[
            shape(front, false, 900, ""),
            shape(behind, true, 800, ""),
            words(text),
        ])
    };
    let shaded = format!(
        "<w:p><w:pPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"C0C0C0\"/></w:pPr>{}</w:p>",
        words("shaded")
    );
    let body = paragraph(&[
        shape("00FFFF", false, 2, ""),
        shape("FFFF00", true, 1, ""),
        words("body"),
    ]);
    open(
        &format!("{body}{shaded}"),
        &band("header", "00FF00", "FF0000"),
        &band("footer", "008000", "800000"),
    )
}

/// What the page paints, the lowest first: a fill by its colour, a run of
/// text by its number of letters.
fn painted(e: &Engine) -> Vec<String> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let hex = |[r, g, b, _]: [u8; 4]| format!("{r:02X}{g:02X}{b:02X}");
    let scene = render::scene::build_document_scene(&pages, 0.0).cmds;
    let names = scene.iter().filter_map(|c| match c {
        DisplayCmd::DrawPath { item, .. } => item.visible_fill()?.as_solid().map(hex),
        DisplayCmd::FillRect { paint, .. } => paint.solid_rgba8().map(hex),
        DisplayCmd::DrawGlyphRun(run) => Some(run.glyphs.len().to_string()),
        _ => None,
    });
    names.collect()
}

const ORDER: [&str; 11] = [
    "00FF00", "008000", "6", "6", "FF0000", "800000", "FFFF00", "4", "C0C0C0", "6", "00FFFF",
];

#[test]
fn a_page_paints_its_bands_whole_and_then_its_body() {
    assert_eq!(painted(&letterhead()), ORDER);
}

/// The PDF has the same order, but for the body's shadings, which it paints
/// before all of the body's text. Its fills stand as `r g b rg` before the
/// path, each stretch of text between `BT` and `ET`.
#[test]
fn the_pdf_has_the_order_of_the_page() {
    let e = letterhead();
    let (pages, fonts, _, _) = e.build_pages(1.0, false, None).expect("layout");
    let mut pdf = Vec::new();
    format_pdf::export_pdf_document(
        &pages,
        &fonts,
        &[],
        &HashMap::new(),
        &format_pdf::PdfSemantics::default(),
        format_pdf::PdfExportOptions::new(format_pdf::PdfProfile::A1b),
        &mut pdf,
    )
    .expect("export");
    let content = format_pdf::test_support::content_streams(&pdf)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .find(|s| s.contains("BT"))
        .expect("the page");
    let mut order = Vec::new();
    let mut args: Vec<&str> = Vec::new();
    let mut fill = String::new();
    for token in content.split_whitespace() {
        match token {
            "rg" | "scn" => {
                let hex = |v: &str| format!("{:02X}", (v.parse::<f32>().unwrap() * 255.0) as u8);
                fill = args.iter().map(|v| hex(v)).collect();
                args.clear();
            }
            "f" | "f*" | "B" => order.push(fill.clone()),
            "BT" => order.push("text".to_string()),
            t if t.parse::<f32>().is_ok() => args.push(t),
            _ => args.clear(),
        }
    }
    let mut expected = ORDER.map(|s| if s.len() == 6 { s } else { "text" });
    expected.swap(7, 8);
    assert_eq!(order, expected);
}

fn press(e: &mut Engine, x: f32, y: f32) {
    let scale = e.scale();
    let at = bridge::Point {
        x: x * scale,
        y: y * scale,
    };
    send(e, Command::PlaceCaretAtPoint { page: 0, at });
}

/// A press goes to what is seen on top: the body's text box although it stands
/// behind the text and the header's in front of it.
#[test]
fn a_click_reaches_the_body_through_a_header() {
    let boxed =
        |color: &str, behind: bool, text: &str| shape(color, behind, 5, &paragraph(&[words(text)]));
    let body = paragraph(&[boxed("FFFF00", true, "in the body"), words("body")]);
    let header = paragraph(&[boxed("FF0000", false, "in the header"), words("header")]);
    let mut e = open(&body, &header, "<w:p/>");
    press(&mut e, 200.0, 115.0);
    assert!(matches!(e.active_story, StoryTarget::TextBox { .. }));

    /* With nothing of the body's there, the press is the text's. */
    let mut e = open(&paragraph(&[words("body")]), &header, "<w:p/>");
    press(&mut e, 200.0, 115.0);
    assert!(e.active_story == StoryTarget::Body);
}
