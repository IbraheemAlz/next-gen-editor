//! Issue #1327 — two facts of `<w:vAlign>` that #1080 left open, as measured
//! in Word for the web on pages of 300 x 200 pt: one "Justified" section
//! spreads all the text of a page it shares, and an object placed on the page
//! goes down with the text.

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};

/// 20 pt around the text, which leaves 160 pt of the page's height for it.
fn section(v_align: &str) -> String {
    format!(
        "<w:sectPr><w:type w:val=\"continuous\"/><w:pgSz w:w=\"6000\" w:h=\"4000\"/>\
         <w:pgMar w:top=\"400\" w:right=\"400\" w:bottom=\"400\" w:left=\"400\" w:header=\"0\" \
         w:footer=\"0\" w:gutter=\"0\"/><w:vAlign w:val=\"{v_align}\"/></w:sectPr>"
    )
}

/// A paragraph of one line, 19 pt high; `ends` is the section it ends.
fn line(text: &str, ends: &str, runs: &str) -> String {
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"380\" \
         w:lineRule=\"exact\"/>{ends}</w:pPr>{runs}<w:r><w:t>{text}</w:t></w:r></w:p>"
    )
}

/// A shape of 60 x 30 pt, 20 pt down from the top of `frame` and 100 pt from
/// the left edge of the page.
fn shape(frame: &str, wrap: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:anchor behindDoc=\"0\" relativeHeight=\"5\" simplePos=\"0\" \
         locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
         <wp:positionH relativeFrom=\"page\"><wp:posOffset>1270000</wp:posOffset></wp:positionH>\
         <wp:positionV relativeFrom=\"{frame}\"><wp:posOffset>254000</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"762000\" cy=\"381000\"/>{wrap}<wp:docPr id=\"5\" name=\"s\"/>\
         <a:graphic><a:graphicData uri=\"s\"><wps:wsp><wps:spPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"762000\" cy=\"381000\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"4472C4\"/></a:solidFill>\
         </wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor>\
         </w:drawing></w:r>"
    )
}

fn open(body: &str, v_align: &str) -> Engine {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    let last = section(v_align);
    let body = format!("{head}<w:body>{body}{last}</w:body></w:document>");
    page_decor_tests::decor_engine(&docx_of(&body, &[], &[]))
}

/// The document's only page, one pixel per point.
fn page(e: &Engine) -> PageBox {
    let (mut pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    assert_eq!(pages.len(), 1);
    pages.remove(0)
}

fn tops(page: &PageBox) -> Vec<f32> {
    page.blocks.iter().map(|b| b.origin().y).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn one_justified_section_spreads_the_page_it_shares() {
    for (front, back, apart) in [
        ("both", "both", 47.0),
        ("both", "top", 47.0),
        ("top", "both", 47.0),
        ("both", "center", 47.0),
        ("center", "both", 47.0),
        ("both", "bottom", 47.0),
        ("top", "center", 19.0),
        ("center", "bottom", 19.0),
    ] {
        let first = line("a", "", "") + &line("b", &section(front), "");
        let e = open(&(first + &line("c", "", "") + &line("d", "", "")), back);
        let tops = tops(&page(&e));
        assert_eq!(tops.len(), 4);
        for (i, y) in tops.iter().enumerate() {
            assert!(near(*y, apart * i as f32), "{front}, {back}: {tops:?}");
        }
    }
}

/// The text goes down by 61 pt and by 122, and both shapes with it; the text
/// runs around the one placed on the page as on a page that begins at its top.
/// A drag moves it by what the mouse did.
#[test]
fn an_object_placed_on_the_page_goes_down_with_the_text() {
    let words = "words that go on beside the shape and below it ".repeat(4);
    for wrap in ["<wp:wrapNone/>", "<wp:wrapSquare wrapText=\"bothSides\"/>"] {
        let body = line(
            &words,
            "",
            &(shape("page", wrap) + &shape("paragraph", wrap)),
        );
        let lines = |page: &PageBox| -> Vec<(f32, f32)> {
            let p = page.blocks[0].as_paragraph().expect("a paragraph");
            p.lines.iter().map(|l| (l.origin.x, l.width)).collect()
        };
        let at_top = page(&open(&body, "top"));
        assert_eq!(at_top.floats.len(), 2);
        for (v_align, share) in [("center", 0.5), ("bottom", 1.0)] {
            let mut e = open(&body, v_align);
            let now = page(&e);
            let text = at_top.blocks[0].size().height;
            let down = (160.0 - text) * share;
            assert!(down > 10.0 && near(tops(&now)[0], down), "{v_align} {wrap}");
            assert_eq!(lines(&now), lines(&at_top), "{v_align} {wrap}");
            for (a, b) in at_top.floats.iter().zip(&now.floats) {
                assert!(near(b.origin.y - a.origin.y, down), "{v_align} {wrap}");
                assert_eq!(b.origin.x, a.origin.x);
            }

            let rects = |e: &mut Engine| match e.apply_sync(Command::GetImageRects) {
                Event::ImageRects { images } => images,
                other => panic!("{other:?}"),
            };
            let (before, per_pt) = (rects(&mut e), e.scale());
            let on_page = &before[0];
            assert!(near(on_page.rect.y / per_pt, 20.0 + down), "{on_page:?}");
            let emu = |px: f32| (px / per_pt * 12_700.0) as i64;
            let evt = e.apply_sync(Command::MoveImage {
                path: on_page.path.clone(),
                at: on_page.at,
                offset_h_emu: emu(on_page.rect.x - on_page.frame_x),
                offset_v_emu: emu(on_page.rect.y - on_page.frame_y + 2.0 * per_pt),
                story: Vec::new(),
            });
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
            if wrap.contains("None") {
                let after = rects(&mut e);
                let moved = (after[0].rect.y - on_page.rect.y) / per_pt;
                assert!(near(moved, 2.0), "{v_align}: {moved}");
            }
        }
    }
}
