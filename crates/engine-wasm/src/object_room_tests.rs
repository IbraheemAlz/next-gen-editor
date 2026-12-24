//! Issues #945 / #1276 - the room an object makes in its line: the cases of a
//! page Word for the web laid out on 24 December 2026, each a line `aaa
//! [object] bbb` of 10 pt text, for shapes, pictures and text boxes alike.

use super::shape_tests::document;
use super::*;
use format_docx::test_fixtures::{docx_of, flag_png};
use kurbo::{Affine, Point, Rect};
use layout::PageBox;
use render::scene::DisplayCmd;

const BLUE: [u8; 4] = [0x44, 0x72, 0xC4, 255];
/// EMU of a point.
const PT: f64 = 12_700.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Shape,
    Picture,
    TextBox,
}
use What::{Picture, Shape, TextBox};

/// An object in line with the text, in points: its extent, its turn in
/// degrees, its outline and its `<wp:effectExtent>` (left, top, right, bottom).
#[derive(Debug, Clone, Copy)]
struct Object {
    size: (f64, f64),
    degrees: i32,
    outline: f64,
    past: [f64; 4],
}

fn object(size: (f64, f64), degrees: i32, outline: f64, past: [f64; 4]) -> Object {
    Object {
        size,
        degrees,
        outline,
        past,
    }
}

/// The cases of the page, and how high Word makes the line of each.
fn measured() -> Vec<(Object, f64)> {
    let square = (40.0, 40.0);
    let long = (80.0, 20.0);
    vec![
        (object(square, 0, 0.0, [0.0; 4]), 42.4),
        (object(square, 30, 0.0, [7.3; 4]), 56.5),
        (object(square, 30, 0.0, [0.0; 4]), 42.0),
        (object(square, 0, 12.0, [6.0; 4]), 54.1),
        (object(square, 0, 12.0, [0.0; 4]), 42.0),
        (object(square, 0, 0.0, [20.0; 4]), 81.9),
        (object(long, 90, 0.0, [0.0; 4]), 81.9),
        (object(long, 90, 0.0, [0.0, 30.0, 0.0, 30.0]), 142.1),
        /* Not measured: four different edges. */
        (object(long, 0, 0.0, [3.0, 5.0, 7.0, 11.0]), 38.1),
    ]
}

fn emu(pt: f64) -> i64 {
    (pt * PT).round() as i64
}

fn drawing(o: &Object, what: What) -> String {
    let (cx, cy) = (emu(o.size.0), emu(o.size.1));
    let [l, t, r, b] = o.past.map(emu);
    let turn = match o.degrees {
        0 => String::new(),
        d => format!(" rot=\"{}\"", d * 60_000),
    };
    let line = match emu(o.outline) {
        0 => "<a:ln><a:noFill/></a:ln>".to_string(),
        w => {
            format!("<a:ln w=\"{w}\"><a:solidFill><a:srgbClr val=\"C00000\"/></a:solidFill></a:ln>")
        }
    };
    let look = format!(
        "<a:xfrm{turn}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>"
    );
    let blue = "<a:solidFill><a:srgbClr val=\"4472C4\"/></a:solidFill>";
    let text = match what {
        TextBox => {
            "<wps:txbx><w:txbxContent><w:p><w:r><w:t>x</w:t></w:r></w:p></w:txbxContent></wps:txbx>"
        }
        _ => "",
    };
    let content = match what {
        Picture => format!(
            "<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <pic:nvPicPr><pic:cNvPr id=\"7\" name=\"flag.png\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"rId7\"/><a:stretch><a:fillRect/></a:stretch>\
             </pic:blipFill><pic:spPr>{look}{line}</pic:spPr></pic:pic>"
        ),
        _ => format!(
            "<wps:wsp><wps:cNvSpPr/><wps:spPr>{look}{blue}{line}</wps:spPr>{text}<wps:bodyPr/>\
             </wps:wsp>"
        ),
    };
    format!(
        "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>\
         <wp:docPr id=\"7\" name=\"It\"/><a:graphic><a:graphicData uri=\"u\">{content}\
         </a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

/// A paragraph of 10 pt text, single lines, nothing around it.
fn paragraph(runs: &[String]) -> String {
    let small = "<w:rPr><w:sz w:val=\"20\"/></w:rPr>";
    let runs: String = runs
        .iter()
        .map(|run| format!("<w:r>{small}{run}</w:r>"))
        .collect();
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>\
         </w:pPr>{runs}</w:p>"
    )
}

fn words(text: &str) -> String {
    format!("<w:t xml:space=\"preserve\">{text}</w:t>")
}

fn page_of(paragraphs: &[String]) -> Engine {
    let png = flag_png();
    let image = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    let docx = docx_of(
        &document(&paragraphs.concat()),
        &[("word/media/image1.png", png.as_slice())],
        &[("rId7", image, "media/image1.png")],
    );
    crate::tests::test_engine_with_doc(format_docx::read_docx(&docx).expect("read").document)
}

fn pages(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// The line of paragraph `at`: its object from the pen in front of it to the
/// pen behind it, the baseline, and how high the line is.
#[derive(Debug, Clone, Copy)]
struct Line {
    from: f64,
    to: f64,
    baseline: f64,
    height: f64,
}

/// Each paragraph's page and line.
fn lines(pages: &[PageBox]) -> Vec<(usize, Line)> {
    let mut out = Vec::new();
    for (n, page) in pages.iter().enumerate() {
        for block in &page.blocks {
            let p = block.as_paragraph().expect("a paragraph");
            assert_eq!(p.lines.len(), 1, "one line");
            let line = &p.lines[0];
            let mut pen = page.margins.left + p.origin.x + line.origin.x;
            let mut found = (0.0, 0.0);
            for g in line.runs.iter().flat_map(|r| &r.glyphs) {
                if g.is_object_in_line() {
                    found = (pen, pen + g.x_advance);
                }
                pen += g.x_advance;
            }
            let top = page.margins.top + p.origin.y + line.origin.y;
            out.push((
                n,
                Line {
                    from: found.0.into(),
                    to: found.1.into(),
                    baseline: (top + line.baseline).into(),
                    height: line.height.into(),
                },
            ));
        }
    }
    out
}

/// What the pages paint of the objects, in order: each one's unturned frame
/// and its turn.
fn frames(pages: &[PageBox]) -> Vec<(Rect, Affine)> {
    let mut out = Vec::new();
    for page in pages {
        let mut turn = Affine::IDENTITY;
        for c in render::scene::build_document_scene(std::slice::from_ref(page), 0.0).cmds {
            match c {
                DisplayCmd::PushTransform(t) => turn = t,
                DisplayCmd::PopTransform => turn = Affine::IDENTITY,
                DisplayCmd::DrawImage { rect, .. } => out.push((rect, turn)),
                DisplayCmd::DrawPath { item, at }
                    if item.visible_fill().and_then(|f| f.as_solid()) == Some(BLUE) =>
                {
                    let [x0, y0, x1, y1] = item.path.bounds().expect("a path");
                    let own = item.transform.0.map(f64::from);
                    let rect = Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
                    out.push((rect, Affine::translate(at.to_vec2()) * Affine::new(own)));
                }
                _ => {}
            }
        }
    }
    out
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

/// The box of `o` in Word: on its side from 45 to 135 and from 225 to 315
/// degrees.
fn box_of(o: &Object, on_its_side: bool) -> (f64, f64) {
    match on_its_side {
        true => (o.size.1, o.size.0),
        false => o.size,
    }
}

/// Lays `objects` out, a paragraph each, and holds every line and every object
/// on it to `box_of` and what the file adds.
#[track_caller]
fn hold(objects: &[(Object, bool)], what: What) -> Vec<Line> {
    let paragraphs: Vec<String> = objects
        .iter()
        .map(|(o, _)| paragraph(&[words("aaa "), drawing(o, what), words(" bbb")]))
        .collect();
    let e = page_of(&paragraphs);
    let pages = pages(&e);
    let lines = lines(&pages);
    assert_eq!(lines.len(), objects.len());
    let boxes: Vec<_> = pages.iter().flat_map(|p| &p.floats).collect();
    let frames = match what {
        TextBox => boxes
            .iter()
            .map(|f| {
                let from = Point::new(f.origin.x.into(), f.origin.y.into());
                let size = (f64::from(f.size.width), f64::from(f.size.height));
                (Rect::from_origin_size(from, size), Affine::IDENTITY)
            })
            .collect(),
        _ => frames(&pages),
    };
    assert_eq!(frames.len(), objects.len());
    for (((o, side), (_, line)), (frame, turn)) in objects.iter().zip(&lines).zip(&frames) {
        let [l, t, r, b] = o.past;
        let (w, h) = box_of(o, *side);
        assert!(
            near(line.to - line.from, l + w + r, 0.02),
            "{what:?} {o:?}: {line:?}"
        );
        /* 10 pt of Liberation Sans go 2.12 pt below the baseline. */
        assert!(
            near(line.height, t + h + b + 2.12, 0.02),
            "{what:?} {o:?}: {line:?}"
        );
        /* The object: the middle of its box, at its own size, turned. */
        let middle = *turn * frame.center();
        assert!(
            near(middle.x, line.from + l + w / 2.0, 0.02)
                && near(middle.y, line.baseline - b - h / 2.0, 0.02),
            "{what:?} {o:?}: {middle:?} on {line:?}"
        );
        assert!(
            near(frame.width(), o.size.0, 0.02) && near(frame.height(), o.size.1, 0.02),
            "{what:?} {o:?}: {frame:?}"
        );
        let angle = turn.as_coeffs()[1].atan2(turn.as_coeffs()[0]).to_degrees();
        let off = (angle - f64::from(o.degrees)).rem_euclid(360.0);
        assert!(
            near(off.min(360.0 - off), 0.0, 0.01),
            "{what:?} {o:?}: {angle}"
        );
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// The table: a line is as high as Word makes it, whatever the object is, and
/// the object stands where the file leaves room for it. The outline makes no
/// room, the turn makes none; the file does.
#[test]
fn a_line_is_as_high_as_the_file_asks_for() {
    for what in [Shape, Picture, TextBox] {
        /* A box with text stands upright here, whatever its file says (#166). */
        let cases: Vec<_> = measured()
            .into_iter()
            .filter(|(o, _)| what != TextBox || o.degrees == 0)
            .collect();
        let objects: Vec<_> = cases.iter().map(|(o, _)| (*o, o.degrees == 90)).collect();
        for (line, (o, word)) in hold(&objects, what).iter().zip(&cases) {
            assert!(
                near(line.height, *word, 0.4),
                "{what:?} {o:?}: {} pt, in Word {word}",
                line.height
            );
        }
    }
}

/// Where Word lays the box on its side, a degree to each side of the limits.
#[test]
fn an_object_on_its_side_has_its_box_on_its_side() {
    let turns = |degrees: &[i32], side: bool| -> Vec<(Object, bool)> {
        degrees
            .iter()
            .map(|d| (object((80.0, 20.0), *d, 0.0, [0.0; 4]), side))
            .collect()
    };
    let mut objects = turns(&[0, 44, 136, 180, 224, 316], false);
    objects.extend(turns(&[46, 90, 134, 226, 270, 314], true));
    for what in [Shape, Picture] {
        hold(&objects, what);
    }
}

/// The template of the issue: a line of no height alone in its paragraph, whose
/// file asks for 1.5 pt below. It stands that much above the lower edge of its
/// line of text.
#[test]
fn an_object_alone_on_its_line_keeps_its_room_below() {
    let flat = object((80.0, 0.0), 0, 3.5, [0.0, 0.0, 0.0, 1.5]);
    let high = object((80.0, 17.0), 0, 6.0, [0.0, 0.0, 0.0, 2.5]);
    let alone: Vec<String> = [flat, high]
        .iter()
        .map(|o| paragraph(&[drawing(o, Shape)]))
        .collect();
    let pages = pages(&page_of(&alone));
    let lines = lines(&pages);
    let below: Vec<f64> = frames(&pages)
        .iter()
        .zip(&lines)
        .map(|((frame, turn), (_, line))| {
            /* Never lower than a line of the paragraph's own letters. */
            assert!(line.height > 11.0, "{line:?}");
            let foot = *turn * Point::new(frame.x0, frame.y1);
            /* Nothing hangs below the baseline of a line without text. */
            line.baseline - foot.y
        })
        .collect();
    assert!(
        near(below[0], 1.5, 0.02) && near(below[1], 2.5, 0.02),
        "{below:?}"
    );
}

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

/// A turn and a new size change the line at once, to what it is when the saved
/// file is opened again; the page never says something else than the file.
#[test]
fn an_edited_object_has_the_line_of_its_saved_file() {
    let bordered = object((80.0, 20.0), 0, 6.0, [3.0; 4]);
    let turned = object((80.0, 20.0), 30, 0.0, [0.0; 4]);
    for what in [Shape, Picture] {
        for o in [bordered, turned] {
            let mut e = page_of(&[paragraph(&[
                words("aaa "),
                drawing(&o, what),
                words(" bbb"),
            ])]);
            let mut heights = vec![lines(&pages(&e))[0].1.height];
            for (degrees, (w, h)) in [(20, (80.0, 20.0)), (90, (60.0, 30.0)), (0, (60.0, 30.0))] {
                let framing = bridge::PictureFraming {
                    rotation: degrees * 60_000,
                    ..Default::default()
                };
                let (width_emu, height_emu) = (emu(w), emu(h));
                apply(
                    &mut e,
                    Command::SetImageFraming {
                        path: bridge::BlockPath::top(0),
                        at: 4,
                        framing,
                        size: Some(bridge::PictureSize {
                            width_emu,
                            height_emu,
                        }),
                        offset: None,
                        story: Vec::new(),
                    },
                );
                let line = lines(&pages(&e))[0].1;
                let bytes = format_docx::save_docx(e.undo.current()).expect("saves");
                let doc = format_docx::read_docx(&bytes).expect("reads").document;
                let again = crate::tests::test_engine_with_doc(doc);
                let saved = lines(&self::pages(&again))[0].1;
                assert!(
                    near(line.height, saved.height, 0.01)
                        && near(line.to - line.from, saved.to - saved.from, 0.01),
                    "{what:?} {o:?} at {degrees}: {line:?}, reopened {saved:?}"
                );
                heights.push(line.height);
            }
            let same = |a: f64, b: f64| near(a, b, 0.01);
            assert!(!same(heights[0], heights[1]) && !same(heights[1], heights[2]));
        }
    }
}

/// Issue #1447 - an outline set here makes its room in the line at once, all
/// around the object, also of one on its side: as much as the saved file asks
/// for. A thinner one gives a part of it back, and none all of it.
#[test]
fn an_outline_set_here_makes_its_room_and_gives_it_back() {
    let red = bridge::Color {
        r: 192,
        g: 0,
        b: 0,
        a: 255,
    };
    let red = bridge::ShapePaint::Color { color: red };
    for (what, degrees) in [(Shape, 0), (Shape, 90), (TextBox, 0)] {
        let bare = object((80.0, 20.0), degrees, 0.0, [0.0; 4]);
        let text = [words("aaa "), drawing(&bare, what), words(" bbb")];
        let mut e = page_of(&[paragraph(&text)]);
        let before = lines(&pages(&e))[0].1;
        /* What is set, how wide the outline is then, and its room. */
        for (outline, wide, room) in [
            (Some(red), Some(12.0), 5.5),
            (None, Some(6.0), 2.5),
            (Some(bridge::ShapePaint::None), None, 0.0),
        ] {
            let look = bridge::ShapeLookPatch {
                outline,
                outline_width_emu: wide.map(emu),
                ..Default::default()
            };
            apply(
                &mut e,
                Command::SetShapeLook {
                    path: bridge::BlockPath::top(0),
                    at: 4,
                    look,
                    story: Vec::new(),
                },
            );
            let bytes = format_docx::save_docx(e.undo.current()).expect("saves");
            let doc = format_docx::read_docx(&bytes).expect("reads").document;
            let again = crate::tests::test_engine_with_doc(doc);
            for line in [lines(&pages(&e))[0].1, lines(&pages(&again))[0].1] {
                let higher = line.height - before.height;
                let wider = (line.to - line.from) - (before.to - before.from);
                assert!(
                    near(higher, 2.0 * room, 0.02) && near(wider, 2.0 * room, 0.02),
                    "{what:?} at {degrees}, {outline:?} {wide:?}: {before:?}, now {line:?}"
                );
            }
        }
    }
}

/// The list the page draws its handles from and the PDF have the picture where
/// the page paints it.
#[test]
fn the_handles_and_the_pdf_have_the_same_place() {
    let o = object((80.0, 20.0), 0, 0.0, [3.0, 5.0, 7.0, 11.0]);
    let mut e = page_of(&[paragraph(&[
        words("aaa "),
        drawing(&o, Picture),
        words(" bbb"),
    ])]);
    let pages = pages(&e);
    let (frame, _) = frames(&pages)[0];
    let Event::ImageRects { images, .. } = apply(&mut e, Command::GetImageRects) else {
        panic!("the list of pictures");
    };
    /* Two pixels to the point there. */
    let rect = images[0].rect;
    let listed = [rect.x, rect.y, rect.w, rect.h].map(|v| f64::from(v) / 2.0);
    let painted = [frame.x0, frame.y0, frame.width(), frame.height()];
    for (a, b) in listed.iter().zip(painted) {
        assert!(near(*a, b, 0.02), "{listed:?} is not {painted:?}");
    }

    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A2u) else {
        panic!("export");
    };
    let streams = format_pdf::test_support::content_streams(&bytes);
    let placed = streams.iter().find_map(|s| {
        let text = String::from_utf8_lossy(s).into_owned();
        let numbers = |l: &str| -> Vec<f64> {
            l.split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect()
        };
        let mut matrices = text.lines().filter(|l| l.ends_with(" cm")).map(numbers);
        matrices.find(|m| near(m[0], 80.0, 0.02) && near(m[3], 20.0, 0.02))
    });
    let m = placed.expect("the picture's matrix");
    let foot = f64::from(pages[0].size.height) - frame.y1;
    assert!(
        near(m[4], frame.x0, 0.02) && near(m[5], foot, 0.02),
        "{m:?} is not {frame:?}"
    );
}
