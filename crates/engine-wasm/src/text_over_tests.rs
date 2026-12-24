//! Issue #123 - a press on a letter over an object behind the text is the
//! text's; beside the letters it is the object's.

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    match Box::pin(fut).as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// A rectangle of 300 x 100 pt at the start of its paragraph, turned by
/// `degrees`; with `text` in it a text box.
fn object(behind: bool, degrees: i64, text: &str) -> String {
    let (w, h) = (300 * 12_700, 100 * 12_700);
    let story = if text.is_empty() {
        String::new()
    } else {
        format!(
            "<wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx>",
            line("", text)
        )
    };
    format!(
        "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" \
         behindDoc=\"{}\" relativeHeight=\"5\" simplePos=\"0\" locked=\"0\" layoutInCell=\"1\" \
         allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"column\"><wp:posOffset>0</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"{w}\" cy=\"{h}\"/><wp:wrapNone/><wp:docPr id=\"9\" name=\"box\"/>\
         <a:graphic><a:graphicData uri=\"s\"><wps:wsp><wps:spPr>\
         <a:xfrm rot=\"{}\"><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FFEE00\"/></a:solidFill>\
         </wps:spPr>{story}<wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>\
         </wp:anchor></w:drawing></w:r>",
        u8::from(behind),
        degrees * 60_000,
    )
}

/// A paragraph of `text`; `first` are the runs in front of it.
fn line(first: &str, text: &str) -> String {
    format!("<w:p>{first}<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// Margins of 60 pt on a page of 600 x 800 pt; `header` is its header's text.
fn open(body: &str, header: &str) -> Engine {
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let part = format!("{}{header}</w:hdr>", head.replace("w:document", "w:hdr"));
    let xml = format!(
        "{head}<w:body>{body}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/>\
         <w:pgSz w:w=\"12000\" w:h=\"16000\"/><w:pgMar w:top=\"1200\" w:right=\"1200\" \
         w:bottom=\"1200\" w:left=\"1200\" w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>"
    );
    let docx = docx_of(
        &xml,
        &[("word/header1.xml", part.as_bytes())],
        &[("rId1", &format!("{REL}/header"), "header1.xml")],
    );
    let doc = format_docx::read_docx(&docx).expect("read").document;
    let mut e = tests::test_engine_with_doc(doc);
    let cfg = e.layout_cfg.as_mut().expect("a config");
    (cfg.scale, cfg.base_scale) = (1.0, 1.0);
    e
}

/// The one object of the page.
fn only(e: &Engine) -> bridge::ImageRect {
    let list = e.image_geometry().expect("a layout");
    assert_eq!(list.len(), 1, "one object");
    list.into_iter().next().expect("one")
}

fn press(e: &mut Engine, x: f32, y: f32) {
    let at = BridgePoint { x, y };
    let evt = block_on(e.apply(Command::PlaceCaretAtPoint { page: 0, at }));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Three short lines, the object behind them as high as five.
fn three_lines(object: &str) -> String {
    let rest = line("", "second") + &line("", "the third line");
    line(object, "one") + &rest
}

#[test]
fn an_object_behind_the_text_names_the_lines_over_it() {
    let behind = only(&open(&three_lines(&object(true, 0, "")), "<w:p/>"));
    let over = &behind.text_over;
    assert_eq!(over.len(), 3, "{over:?}");
    for (i, r) in over.iter().enumerate() {
        assert_eq!(r.x, 60.0, "line {i} begins at the margin");
        assert!(
            r.w > 15.0 && r.w < 120.0,
            "line {i} ends with its letters: {r:?}"
        );
        assert!(r.h > 12.0 && r.h < 30.0, "line {i}: {r:?}");
    }
    assert!(over[0].w < over[1].w && over[1].w < over[2].w);
    /* In front of the text no letter is over it. */
    let front = only(&open(&three_lines(&object(false, 0, "")), "<w:p/>"));
    assert!(front.text_over.is_empty());
    /* A turned one: what stands over the box around it, 100 pt wide, 100 pt
    further right and as high as the page's text. */
    let far = three_lines(&object(true, 90, "")) + &line("", &"far right ".repeat(8));
    let turned = only(&open(&far, "<w:p/>"));
    let widths: Vec<f32> = turned.text_over.iter().map(|r| r.w).collect();
    assert_eq!(widths.len(), 1, "{widths:?}");
    assert!(widths[0] > 200.0);
}

#[test]
fn letters_in_a_table_and_in_a_header_count_where_they_stand() {
    let cell = |blocks: &str| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{blocks}</w:tc>")
    };
    let table = format!(
        "<w:tbl><w:tblPr><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>",
        cell(&line("", "left")),
        cell(&(line("", "right") + &line("", "right again"))),
    );
    let e = open(&(line(&object(true, 0, ""), "over") + &table), "<w:p/>");
    let over = only(&e).text_over;
    assert_eq!(over.len(), 4, "{over:?}");
    assert!(over[1].x < 70.0 && over[2].x > 250.0 && over[3].x > 250.0);

    /* Of a header its own lines, while it is edited; the body's lie over it
    too, but a press there leaves the header. */
    let mut e = open(&line("", "body"), &three_lines(&object(true, 0, "")));
    assert!(e.image_geometry().expect("a layout").is_empty());
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    assert!(!matches!(block_on(e.apply(enter)), Event::Error { .. }));
    let over = only(&e).text_over;
    assert_eq!(over.len(), 3, "{over:?}");
    assert!((over[0].y - 30.0).abs() < 0.1, "{over:?}");
}

#[test]
fn a_press_on_a_letter_over_a_text_box_stays_in_the_text() {
    let mut e = open(&three_lines(&object(true, 0, "inside")), "<w:p/>");
    let over = only(&e).text_over;
    let second = over[1];
    let on_letter = (second.x + second.w / 2.0, second.y + second.h / 2.0);
    press(&mut e, on_letter.0, on_letter.1);
    assert!(matches!(e.active_story, StoryTarget::Body));
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    assert_eq!(caret.path, bpos_top(1, 0).path);
    /* Beside the letter the box is entered, and left again by one. */
    press(&mut e, second.x + 200.0, on_letter.1);
    assert!(matches!(e.active_story, StoryTarget::TextBox { .. }));
    press(&mut e, on_letter.0, on_letter.1);
    assert!(matches!(e.active_story, StoryTarget::Body));
    /* One in front of the text takes the press everywhere. */
    let mut e = open(&three_lines(&object(false, 0, "inside")), "<w:p/>");
    press(&mut e, on_letter.0, on_letter.1);
    assert!(matches!(e.active_story, StoryTarget::TextBox { .. }));
}
