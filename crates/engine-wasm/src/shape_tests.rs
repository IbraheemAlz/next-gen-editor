//! Issue #856 — shapes from the opened document to the display list, the PDF,
//! the commands that act on a picture, and the saved file
//! (`format_docx::test_fixtures::shapes_docx`: the rows of the reference
//! document, then text in shapes, a freeform, a turned group, floats).

use super::*;
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of, shapes_docx};
use layout::PathItem;
use render::scene::DisplayCmd;

/// The page's text area, pt: 1 200 twips at each side of A4.
const LEFT: f64 = 60.0;
/// 1 080 000 EMU in pt.
const SHAPE_WIDTH: f64 = 85.04;

const BLUE: [u8; 4] = [0x44, 0x72, 0xC4, 255];

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn open(docx: &[u8]) -> Engine {
    crate::tests::test_engine_with_doc(format_docx::read_docx(docx).expect("read").document)
}

/// `body` in a document that binds the usual prefixes.
pub(super) fn document(body: &str) -> String {
    let (head, _) = SHAPES_DOCUMENT_XML.split_once("<w:body>").expect("a body");
    format!("{head}<w:body>{body}</w:body></w:document>")
}

pub(super) fn scene(e: &Engine) -> Vec<DisplayCmd> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    render::scene::build_document_scene(&pages, 0.0).cmds
}

/// The shapes a page paints: the item, and the rectangle its path covers on
/// the page (its line left out).
pub(super) fn painted(cmds: &[DisplayCmd]) -> Vec<(Arc<PathItem>, kurbo::Rect)> {
    cmds.iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawPath { item, at } => {
                let [x0, y0, x1, y1] = item.transform.map_rect(item.path.bounds()?);
                let rect = kurbo::Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
                Some((Arc::clone(item), rect + at.to_vec2()))
            }
            _ => None,
        })
        .collect()
}

fn solid(item: &PathItem) -> Option<[u8; 4]> {
    item.visible_fill().and_then(|f| f.as_solid())
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.1
}

/// Every row of the page is painted, nothing stands in for a shape.
#[test]
fn the_shapes_of_a_page_are_painted_in_their_places() {
    let e = open(&shapes_docx());
    let cmds = scene(&e);
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, DisplayCmd::DrawImage { .. })),
        "no placeholder"
    );
    let all = painted(&cmds);
    let blue: Vec<_> = all
        .iter()
        .filter(|(i, _)| solid(i) == Some(BLUE))
        .map(|(_, r)| *r)
        .collect();
    /* Five shapes side by side, flush, on one line; then the ellipse and
    the round rectangle that take the theme's first accent. */
    assert_eq!(blue.len(), 7);
    for (i, r) in blue[..5].iter().enumerate() {
        assert!(near(r.x0, LEFT + SHAPE_WIDTH * i as f64), "{i}: {r:?}");
        assert!(near(r.width(), SHAPE_WIDTH), "{i}: {r:?}");
        assert!(
            near(r.y1, blue[0].y1) && near(r.height(), 56.69),
            "{i}: {r:?}"
        );
    }
    /* A group at half scale: 900 000 EMU of ellipse, its line unscaled. */
    let (grey, r) = all
        .iter()
        .find(|(i, _)| solid(i) == Some([0xA5, 0xA5, 0xA5, 255]))
        .expect("the ellipse of the group");
    assert!(near(r.width(), 70.87) && near(r.x0, LEFT), "{r:?}");
    assert_eq!(grey.visible_stroke().map(|s| s.width), Some(1.0));
    /* Drawn at the size of the extent, then turned: past its own box. */
    let (_, r) = all
        .iter()
        .find(|(i, _)| solid(i) == Some([0xFF, 0xC0, 0x00, 255]))
        .expect("the turned rectangle");
    let (w, h) = (78.74, 66.93);
    let (sin, cos) = 30_f64.to_radians().sin_cos();
    assert!(near(r.width(), w * cos + h * sin), "{r:?}");
    assert!(
        near(r.center().x, LEFT + 2.0 * SHAPE_WIDTH + w / 2.0),
        "{r:?}"
    );
}

/// Text stands inside its shape, in the colour of the shape's style: in a
/// text box as in a group.
#[test]
fn text_is_painted_inside_its_shape() {
    let e = open(&shapes_docx());
    let cmds = scene(&e);
    let all = painted(&cmds);
    let blue: Vec<kurbo::Rect> = all
        .iter()
        .filter(|(i, _)| solid(i) == Some(BLUE))
        .map(|(_, r)| *r)
        .collect();
    let mut moved = kurbo::Affine::IDENTITY;
    let mut white = Vec::new();
    for c in &cmds {
        match c {
            DisplayCmd::PushTransform(t) => moved = *t,
            DisplayCmd::PopTransform => moved = kurbo::Affine::IDENTITY,
            DisplayCmd::DrawGlyphRun(run) if run.paint.solid_rgba8() == Some([255; 4]) => {
                white.extend(
                    run.glyphs
                        .iter()
                        .map(|g| moved * kurbo::Point::new(g.x, g.y)),
                );
            }
            _ => {}
        }
    }
    for (name, r) in [("Ellipse", blue[5]), ("Group", blue[6])] {
        assert!(
            white.iter().any(|p| r.contains(*p)),
            "{name}: {white:?} in {r:?}"
        );
    }
}

fn rects(e: &mut Engine) -> Vec<bridge::ImageRect> {
    let Event::ImageRects { images } = apply(e, Command::GetImageRects) else {
        panic!("rects");
    };
    images
}

/// A shape is selected, resized and deleted as a picture is; undo brings it
/// back, and the file is the source's again.
#[test]
fn a_shape_is_resized_and_deleted_like_a_picture() {
    let mut e = open(&shapes_docx());
    let first = |e: &Engine| {
        painted(&scene(e))
            .into_iter()
            .find(|(i, _)| solid(i) == Some(BLUE))
            .expect("the first rectangle")
            .1
    };
    let shapes = rects(&mut e).len();
    let im = rects(&mut e)
        .into_iter()
        .find(|im| (im.width_emu, im.height_emu) == (1_080_000, 720_000))
        .expect("the first rectangle");
    let (path, at) = (im.path, im.at);
    apply(
        &mut e,
        Command::ResizeImage {
            path: path.clone(),
            at,
            width_emu: 2_160_000,
            height_emu: 360_000,
            story: Vec::new(),
        },
    );
    let r = first(&e);
    assert!(
        near(r.width(), 2.0 * SHAPE_WIDTH) && near(r.height(), 28.35),
        "{r:?}"
    );
    apply(&mut e, Command::Undo);
    assert!(near(first(&e).width(), SHAPE_WIDTH));
    apply(
        &mut e,
        Command::DeleteRange {
            range: bridge::LogicalRange {
                start: bridge::LogicalPos {
                    path: path.clone(),
                    offset: at,
                },
                end: bridge::LogicalPos {
                    path,
                    offset: at + 3,
                },
            },
        },
    );
    assert_eq!(rects(&mut e).len(), shapes - 1);
    apply(&mut e, Command::Undo);
    assert_eq!(rects(&mut e).len(), shapes);
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("save");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("word/document.xml").expect("part"),
        &mut xml,
    )
    .expect("utf-8");
    assert_eq!(xml, SHAPES_DOCUMENT_XML);
}

/// Issue #941 - a new wrap of a floating shape is in the file: opened again,
/// the shape has it, and is painted as before.
#[test]
fn a_new_wrap_of_a_shape_is_saved() {
    let mut e = open(&shapes_docx());
    let floating = |e: &mut Engine| {
        let all = rects(e).into_iter();
        all.filter(|im| im.floating && im.media_key.is_empty())
            .collect::<Vec<_>>()
    };
    let before = floating(&mut e);
    assert!(!before.is_empty());
    let wrap = bridge::ImageWrapMode::TopAndBottom;
    for im in &before {
        assert_ne!(im.wrap, Some(wrap));
        apply(
            &mut e,
            Command::SetImageWrap {
                path: im.path.clone(),
                at: im.at,
                wrap,
                story: im.story.clone(),
                place: None,
            },
        );
    }
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("save");
    };
    let mut again = open(&bytes);
    let after = floating(&mut again);
    assert_eq!(after.len(), before.len());
    for (im, was) in after.iter().zip(&before) {
        assert_eq!(im.wrap, Some(wrap), "{im:?}");
        let size = |im: &bridge::ImageRect| (im.width_emu, im.height_emu, im.rotation_deg);
        assert_eq!(size(im), size(was));
    }
    let fills = |e: &Engine| {
        let shapes = painted(&scene(e)).into_iter();
        shapes.map(|(i, _)| solid(&i)).collect::<Vec<_>>()
    };
    assert_eq!(fills(&again), fills(&e));
}

/// Letterheads: the shapes of a header, and one in a table cell.
#[test]
fn shapes_stand_in_headers_and_cells() {
    let shape = |color: &str| {
        format!(
            "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"914400\" cy=\"127000\"/><a:graphic>\
             <a:graphicData uri=\"s\"><wps:wsp><wps:spPr><a:prstGeom prst=\"rect\"/><a:solidFill>\
             <a:srgbClr val=\"{color}\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
        )
    };
    let body = document(&format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>\
         <w:p/><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/></w:sectPr>",
        shape("00FF00")
    ));
    let header = document(&shape("FF0000"))
        .replace("w:document", "w:hdr")
        .replace("<w:body>", "")
        .replace("</w:body>", "");
    let e = open(&docx_of(
        &body,
        &[("word/header1.xml", header.as_bytes())],
        &[(
            "rId1",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header",
            "header1.xml",
        )],
    ));
    let all = painted(&scene(&e));
    let of = |c: [u8; 4]| {
        all.iter()
            .find(|(i, _)| solid(i) == Some(c))
            .map(|(_, r)| *r)
    };
    let (red, green) = (of([255, 0, 0, 255]), of([0, 255, 0, 255]));
    let (red, green) = (red.expect("in the header"), green.expect("in the cell"));
    assert!(red.y1 < green.y0, "{red:?} {green:?}");
    assert!(near(red.width(), 72.0) && near(green.width(), 72.0));
}

/// What nothing can draw yet says what it is, in a light box of its size.
#[test]
fn a_drawing_that_is_not_understood_is_labelled() {
    let body = document(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1828800\" cy=\"914400\"/><a:graphic>\
         <a:graphicData uri=\"x\"><w14:contentPart xmlns:w14=\"w\" r:id=\"rId1\"/></a:graphicData></a:graphic>\
         </wp:inline></w:drawing></w:r></w:p>",
    );
    let e = open(&docx_of(&body, &[], &[]));
    let cmds = scene(&e);
    let all = painted(&cmds);
    assert_eq!(all.len(), 1);
    assert!(near(all[0].1.width(), 144.0) && near(all[0].1.height(), 72.0));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, DisplayCmd::DrawGlyphRun(_)))
    );
}

/// The text of a grouped shape is set with its host paragraph: a change of
/// the styles it takes its look from lays it out again.
#[test]
fn the_layout_caches_see_the_styles_of_grouped_text() {
    let group = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"914400\" cy=\"914400\"/><a:graphic>\
        <a:graphicData uri=\"g\"><wpg:wgp><wpg:grpSpPr/><wps:wsp><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
        <a:ext cx=\"914400\" cy=\"914400\"/></a:xfrm><a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx>\
        <w:txbxContent><w:p><w:r><w:t>Styled</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/>\
        </wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>";
    let mut e = open(&docx_of(&document(group), &[], &[]));
    let sizes = |e: &Engine| -> Vec<f32> {
        scene(e)
            .iter()
            .filter_map(|c| match c {
                DisplayCmd::DrawGlyphRun(run) => Some(run.px_size),
                _ => None,
            })
            .collect()
    };
    let small = sizes(&e);
    assert!(!small.is_empty() && small == sizes(&e), "{small:?}");
    let mut doc = e.undo.current().clone();
    doc.style_run_defaults.font_size = Some(30.0);
    e.undo.push(doc);
    let large = sizes(&e);
    assert!(large.iter().all(|s| *s == 30.0), "{large:?}");
}

/// The PDF draws the same shapes, in every profile; those that forbid
/// transparency say what they flattened.
#[test]
fn the_pdf_draws_the_shapes() {
    use format_pdf::PdfProfile;
    let e = open(&shapes_docx());
    for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::Ua1] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("export");
        };
        let text: String = format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        let blue = format!(
            "{} {} {} rg",
            68.0_f32 / 255.0,
            114.0_f32 / 255.0,
            196.0_f32 / 255.0
        );
        assert!(text.contains(&blue), "{profile:?}: no `{blue}`");
        assert!(text.matches(" c\n").count() > 30, "{profile:?}: curves");
    }
}

/// The texts of a group with several text boxes cannot be typed into yet
/// (#940), but they are text: a screen reader and the exports have them all,
/// without what is hidden in them (#857).
#[test]
fn the_texts_of_a_group_are_read_and_exported() {
    let shape = |t: &str| {
        format!(
            "<wps:wsp><wps:spPr><a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx><w:txbxContent>\
             <w:p><w:r><w:t>{t}</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t></w:r></w:p>\
             </w:txbxContent></wps:txbx></wps:wsp>"
        )
    };
    let body = format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1000000\" cy=\"500000\"/>\
         <wp:docPr id=\"1\" name=\"Chart of the office\"/><a:graphic><a:graphicData uri=\"g\"><wpg:wgp>\
         <wpg:grpSpPr/>{}{}</wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
        shape("Director"),
        shape("Sales")
    );
    let e = open(&docx_of(&document(&body), &[], &[]));
    let regions: Vec<(String, Option<String>, String)> = e
        .build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            bridge::A11yNode::TextBox(b) => {
                let text = b.nodes.iter().filter_map(|n| match n {
                    bridge::A11yNode::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str())),
                    _ => None,
                });
                Some((b.id.clone(), b.name.clone(), text.flatten().collect()))
            }
            _ => None,
        })
        .collect();
    let name = Some("Chart of the office".to_string());
    assert_eq!(
        regions,
        [
            ("0@0".to_string(), name.clone(), "Director".to_string()),
            ("0@0.1".to_string(), name, "Sales".to_string()),
        ]
    );
    let doc = e.undo.current();
    assert_eq!(doc.to_plain_text(), "Director\nSales");
    assert_eq!(doc.word_count(), 0, "Word counts no text box (#788)");
    let html = format_html::to_html(doc);
    assert!(
        html.contains("Director") && html.contains("Sales"),
        "{html}"
    );
    assert!(!html.contains("secret") && !html.contains("cid:"), "{html}");
}

/// One red shape of `cx` x `cy` EMU turned by `rot`, in line with the text;
/// with `text` (it may be empty) it is a text box.
fn turned_shape(preset: &str, rot: i64, (cx, cy): (i64, i64), text: Option<&str>) -> String {
    let story = text.map_or_else(String::new, |t| {
        format!(
            "<wps:txbx><w:txbxContent><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:txbxContent></wps:txbx>"
        )
    });
    document(&format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><a:graphic>\
         <a:graphicData uri=\"s\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm rot=\"{rot}\">\
         <a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"{preset}\"/>\
         <a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr>{story}<wps:bodyPr/></wps:wsp>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    ))
}

/// A turned shape answers with its angle, so its outline, its handles and a
/// click follow what is painted, as for a picture (issue #191).
#[test]
fn a_turned_shape_says_how_far_it_is_turned() {
    let arrow = turned_shape("rightArrow", 5_400_000, (3_657_600, 914_400), None);
    let mut e = open(&docx_of(&arrow, &[], &[]));
    let all = rects(&mut e);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].rotation_deg, 90.0);
    assert!(all[0].rect.w > all[0].rect.h, "the frame before the turn");
    let (_, r) = &painted(&scene(&e))[0];
    assert!(near(r.width(), 72.0) && near(r.height(), 288.0), "{r:?}");

    let upright = turned_shape("rightArrow", 0, (3_657_600, 914_400), None);
    let mut e = open(&docx_of(&upright, &[], &[]));
    assert_eq!(rects(&mut e)[0].rotation_deg, 0.0);
}

/// The text of a text box does not turn yet (issue #166): its outline waits
/// for it, or the text would stand outside. An empty one turns.
#[test]
fn a_turned_text_box_keeps_its_text_inside_its_outline() {
    let of = |text: &str| {
        let label = turned_shape("rect", 16_200_000, (1_828_800, 457_200), Some(text));
        let cmds = scene(&open(&docx_of(&label, &[], &[])));
        let (_, r) = painted(&cmds)
            .into_iter()
            .find(|(i, _)| solid(i) == Some([255, 0, 0, 255]))
            .expect("the outline");
        (cmds, r)
    };
    let (_, r) = of("");
    assert!(near(r.width(), 36.0) && near(r.height(), 144.0), "{r:?}");
    let (cmds, r) = of("Chapter");
    assert!(near(r.width(), 144.0) && near(r.height(), 36.0), "{r:?}");
    let glyphs: Vec<kurbo::Point> = cmds
        .iter()
        .filter_map(|c| match c {
            DisplayCmd::DrawGlyphRun(run) => Some(run),
            _ => None,
        })
        .flat_map(|run| run.glyphs.iter().map(|g| kurbo::Point::new(g.x, g.y)))
        .collect();
    assert!(
        !glyphs.is_empty() && glyphs.iter().all(|p| r.contains(*p)),
        "{glyphs:?} in {r:?}"
    );
}
