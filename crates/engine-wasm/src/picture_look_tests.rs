//! Issues #1338 / #869 / #942 — the border of a picture, the shape it is cut to,
//! its shadow: on the page, at 100 % and 200 %, turned with it, and in the PDF.

use crate::foreign_pictures::tests::swap;
use crate::*;
use format_docx::test_fixtures::{
    border_look, pictures_in_looks_docx, shape_look, vml_pictures_docx,
};
use kurbo::{Affine, Rect};
use render::scene::DisplayCmd;

/// 6 pt of red.
const RED: &str = r#"<a:ln w="76200"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill><a:miter lim="800000"/></a:ln>"#;
const RED_RGBA: [u8; 4] = [0xC0, 0, 0, 255];

fn open(looks: &[(&str, &str)]) -> Engine {
    let doc = format_docx::read_docx(&pictures_in_looks_docx(looks))
        .expect("read")
        .document;
    crate::tests::test_engine_with_doc(crate::tests::with_config_look(doc))
}

fn page(e: &Engine, scale: f32) -> Vec<DisplayCmd> {
    let (pages, _, _, info) = e.build_pages(scale, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    render::scene::build_document_scene(&pages, 0.0).cmds
}

/// What a page shows of a picture, each with the turn it stands under: the
/// frame of its pixels, and the lines drawn (middle of the line, width,
/// colour).
#[derive(Default)]
struct Shown {
    pixels: Vec<(Rect, Affine)>,
    lines: Vec<(Rect, f32, [u8; 4], Affine)>,
}

fn shown(cmds: &[DisplayCmd]) -> Shown {
    let mut turn = Affine::IDENTITY;
    let mut out = Shown::default();
    for c in cmds {
        match c {
            DisplayCmd::PushTransform(t) => turn = *t,
            DisplayCmd::PopTransform => turn = Affine::IDENTITY,
            DisplayCmd::DrawImage { rect, .. } => out.pixels.push((*rect, turn)),
            DisplayCmd::DrawPath { item, at } if let Some(s) = item.visible_stroke() => {
                let [x0, y0, x1, y1] = item.transform.map_rect(item.path.bounds().unwrap());
                let rect = Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
                let color = s.paint.as_solid().expect("one colour");
                out.lines.push((rect + at.to_vec2(), s.width, color, turn));
            }
            _ => {}
        }
    }
    out
}

fn close(a: Rect, b: Rect) -> bool {
    [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1]
        .iter()
        .all(|d| d.abs() < 0.1)
}

/// Measured in Word for the web: the picture keeps its size, the border lies
/// around it.
#[test]
fn a_border_lies_around_the_picture_at_every_zoom() {
    let e = open(&[("", &border_look(RED))]);
    for scale in [1.0_f32, 2.0] {
        let Shown { pixels, lines } = shown(&page(&e, scale));
        let ([(picture, _)], [(middle, width, color, _)]) = (&pixels[..], &lines[..]) else {
            panic!("{pixels:?} {lines:?}");
        };
        let zoom = f64::from(scale);
        assert!((picture.width() - 144.0 * zoom).abs() < 0.1, "{picture:?}");
        assert!((picture.height() - 72.0 * zoom).abs() < 0.1, "{picture:?}");
        assert_eq!((*width, *color), (6.0 * scale, RED_RGBA));
        assert!(close(*middle, picture.inset(3.0 * zoom)), "{middle:?}");
    }
}

#[test]
fn a_border_is_turned_with_its_picture() {
    let e = open(&[(" rot=\"1800000\" flipH=\"1\"", &border_look(RED))]);
    let Shown { pixels, lines } = shown(&page(&e, 1.0));
    let ((picture, turn), (middle, _, _, of_line)) = (pixels[0], lines[0]);
    assert_ne!(turn, Affine::IDENTITY);
    assert_eq!(turn, of_line);
    assert!(close(middle, picture.inset(3.0)), "{middle:?}");
}

#[test]
fn a_compound_border_is_several_lines() {
    let double = RED.replacen("w=", "cmpd=\"dbl\" w=", 1);
    let e = open(&[("", &border_look(&double)), ("", &border_look(""))]);
    let Shown { pixels, lines } = shown(&page(&e, 1.0));
    assert_eq!(
        (pixels.len(), lines.len()),
        (2, 2),
        "none around the second"
    );
    let picture = pixels[0].0;
    for ((middle, width, ..), out) in lines.iter().zip([5.0, 1.0]) {
        assert!((width - 2.0).abs() < 0.01, "a third of it: {width}");
        assert!(close(*middle, picture.inset(out)), "{middle:?}");
    }
}

/// A file nobody decodes has the border of the file too.
#[test]
fn a_named_picture_has_its_border() {
    let mut e = open(&[("", &border_look(RED))]);
    let data = vec![0; 600].into();
    let pict = engine::ImageBlob {
        content_type: "image/pict".to_string(),
        data,
    };
    swap(&mut e, &pict);
    let Shown { pixels, lines } = shown(&page(&e, 1.0));
    assert!(pixels.is_empty());
    assert!(lines.iter().any(|l| l.2 == RED_RGBA), "{lines:?}");
}

#[test]
fn another_border_is_another_layout() {
    let mut e = open(&[("", &border_look(RED))]);
    let red = shown(&page(&e, 1.0)).lines.len();
    let mut doc = e.undo.current().clone();
    doc.blocks = doc
        .blocks
        .iter()
        .map(|b| {
            let mut b = b.clone();
            if let engine::Block::Paragraph(p) = &mut b {
                p.inline_objects.iter_mut().for_each(|o| o.look = None);
            }
            b
        })
        .collect();
    e.push_edit(doc);
    assert_eq!((red, shown(&page(&e, 1.0)).lines.len()), (1, 0));
}

#[test]
fn the_pdf_has_the_border() {
    let e = open(&[
        ("", &border_look(RED)),
        (" rot=\"1800000\"", &border_look(RED)),
        ("", &border_look("<a:ln><a:noFill/></a:ln>")),
    ]);
    for profile in [format_pdf::PdfProfile::A2u, format_pdf::PdfProfile::A1b] {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("export");
        };
        let text: String = format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        assert_eq!(text.matches(" Do\n").count(), 3, "{text}");
        assert_eq!(text.matches("0.7529412 0 0 RG\n").count(), 2, "{text}");
        assert_eq!(text.matches("6 w\n").count(), 2, "{text}");
        /* 30 degrees clockwise. */
        assert!(text.contains("0.8660254 -0.5 0.5 0.8660254 "), "{text}");
    }
}

/// Issue #1376 — a picture in VML, as files that came from Word 97 to 2003 have
/// it, shows the border its shape says, on the page and in the PDF.
#[test]
fn a_picture_in_vml_has_its_border() {
    let red = r##"stroked="t" strokecolor="#c00000" strokeweight="6pt""##;
    let docx = vml_pictures_docx(true, &[(red, ""), ("", "")]);
    let doc = format_docx::read_docx(&docx).expect("read").document;
    let e = crate::tests::test_engine_with_doc(crate::tests::with_config_look(doc));
    let Shown { pixels, lines } = shown(&page(&e, 1.0));
    let ([(picture, _), _], [(middle, width, color, _)]) = (&pixels[..], &lines[..]) else {
        panic!("{pixels:?} {lines:?}");
    };
    assert_eq!((*width, *color), (6.0, RED_RGBA));
    assert!(close(*middle, picture.inset(3.0)), "{middle:?}");
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A2u) else {
        panic!("export");
    };
    let text: String = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    assert_eq!(text.matches(" Do\n").count(), 2, "{text}");
    assert_eq!(text.matches("0.7529412 0 0 RG\n").count(), 1, "{text}");
}

/// Issue #869 — a picture cut to an ellipse shows as one, its border too.
#[test]
fn a_picture_is_cut_to_its_shape() {
    let look = shape_look("ellipse", RED);
    let e = open(&[
        ("", look.as_str()),
        (" rot=\"1800000\"", look.as_str()),
        ("", shape_look("rect", "").as_str()),
    ]);
    let cmds = page(&e, 1.0);
    let clips: Vec<usize> = (0..cmds.len())
        .filter(|i| matches!(cmds[*i], DisplayCmd::PushClipPath { .. }))
        .collect();
    assert_eq!(clips.len(), 2, "the third is a rectangle");
    for at in clips {
        let [
            DisplayCmd::PushClipPath { item, at },
            DisplayCmd::DrawImage { rect, .. },
            DisplayCmd::PopClip,
            DisplayCmd::DrawPath { item: border, .. },
        ] = &cmds[at..at + 4]
        else {
            panic!("{:?}", &cmds[at..at + 4]);
        };
        let (outline, bounds) = render::path::clip_outline(item, *at);
        assert!(close(bounds, *rect), "{bounds:?} for {rect:?}");
        /* The corners are outside, the middle inside. */
        use kurbo::Shape;
        assert!(outline.contains(rect.center()));
        assert!(!outline.contains(rect.origin() + (8.0, 8.0)));
        assert_eq!(border.path.segs().len(), item.path.segs().len());
    }
    let turned = cmds
        .iter()
        .position(|c| matches!(c, DisplayCmd::PushTransform(_)))
        .expect("the second is turned");
    assert!(matches!(cmds[turned + 1], DisplayCmd::PushClipPath { .. }));
}

/// A PDF cuts it too: the outline, then the picture, inside one saved state.
#[test]
fn the_pdf_cuts_the_picture_to_its_shape() {
    let shape = |name| shape_look(name, "");
    let e = open(&[("", &shape("ellipse")), ("", &shape("rect"))]);
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("export");
    };
    let text: String = format_pdf::test_support::content_streams(&bytes)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    assert_eq!(text.matches(" Do\n").count(), 2, "{text}");
    let (before, _) = text.split_once(" Do\n").expect("a picture");
    let cut = before.rfind("W*\nn\n").expect("cut to an outline");
    assert!(before[..cut].contains(" c\n"), "with curves: {before}");
    assert_eq!(text.matches("W*\n").count(), 1, "{text}");
}

/// Word's "Offset: Bottom Right": 4 pt of blur, 3 pt away, black at 40 %.
const SHADOW: &str = r#"<a:effectLst><a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl" rotWithShape="0"><a:prstClr val="black"><a:alpha val="40000"/></a:prstClr></a:outerShdw></a:effectLst>"#;

/// Issue #942 — where the fills of a page lie, the turn they stand under, and
/// how dark each is.
fn fills(cmds: &[DisplayCmd]) -> Vec<(Rect, Affine, u8)> {
    let mut turn = Affine::IDENTITY;
    let mut out = Vec::new();
    for c in cmds {
        match c {
            DisplayCmd::PushTransform(t) => turn = *t,
            DisplayCmd::PopTransform => turn = Affine::IDENTITY,
            DisplayCmd::DrawPath { item, at } if let Some(fill) = item.visible_fill() => {
                let [x0, y0, x1, y1] = item.transform.map_rect(item.path.bounds().unwrap());
                let rect = Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
                let alpha = fill.as_solid().expect("one colour")[3];
                out.push((rect + at.to_vec2(), turn, alpha));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn a_shadow_lies_under_its_picture_to_the_bottom_right() {
    let look = border_look(SHADOW);
    let e = open(&[("", &look), (" rot=\"5400000\"", &look)]);
    let cmds = page(&e, 1.0);
    let Shown { pixels, .. } = shown(&cmds);
    let all = fills(&cmds);
    let first = cmds
        .iter()
        .position(|c| matches!(c, DisplayCmd::DrawImage { .. }));
    let before = fills(&cmds[..first.expect("a picture")]);
    assert!(before.len() >= 8, "the shadow is painted first: {before:?}");
    assert_eq!(all.len(), 2 * before.len());
    /* Its middle is 3 pt down the diagonal from the picture's, on the page of
    the turned one too: this kind does not turn. */
    for (pixels, fills) in pixels.iter().zip(all.chunks(before.len())) {
        let (rect, turn) = *pixels;
        let middle = turn * rect.center();
        for (fill, of_fill, _) in fills {
            assert_eq!(*of_fill, turn);
            let away = turn * fill.center() - middle;
            assert!((away.x - 2.12).abs() < 0.05, "{away:?}");
            assert!((away.y - 2.12).abs() < 0.05, "{away:?}");
        }
        let soft = fills[0].0.width() - rect.width();
        assert!((soft - 7.0).abs() < 0.1, "nearly 4 pt around it: {soft}");
        let light: f64 = fills.iter().map(|f| 1.0 - f64::from(f.2) / 255.0).product();
        assert!((light - 0.6).abs() < 0.01, "{light}");
    }
}

/// The border of a picture throws the shadow too.
#[test]
fn a_shadow_is_as_large_as_the_border() {
    let e = open(&[("", &border_look(&format!("{RED}{SHADOW}")))]);
    let cmds = page(&e, 1.0);
    let picture = shown(&cmds).pixels[0].0;
    let soft = fills(&cmds)[0].0.width() - picture.width();
    assert!(
        (soft - 19.0).abs() < 0.1,
        "6 pt of border, 4 of blur: {soft}"
    );
}

#[test]
fn the_pdf_has_the_shadow() {
    let e = open(&[("", &border_look(SHADOW))]);
    let export = |profile| {
        let Event::PdfExported { bytes, .. } = e.do_export_pdf(profile) else {
            panic!("export");
        };
        let text: String = format_pdf::test_support::content_streams(&bytes)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        let whole = format_pdf::test_support::searchable_text(&bytes);
        (text, whole.contains("/ca "))
    };
    let (text, transparent) = export(format_pdf::PdfProfile::A2u);
    let before = text.split(" Do\n").next().expect("a picture");
    assert!(before.matches("f*\n").count() >= 8, "{before}");
    assert!(transparent && before.contains(" gs\n"));
    /* Nothing transparent in PDF/A-1b: each fill has the colour of all of them
    on white paper, down to black at 40 %. */
    let (text, transparent) = export(format_pdf::PdfProfile::A1b);
    let before = text.split(" Do\n").next().expect("a picture");
    assert!(!transparent && !before.contains(" gs\n"));
    let greys: Vec<f32> = before
        .lines()
        .filter_map(|l| l.strip_suffix(" rg")?.split(' ').next()?.parse().ok())
        .collect();
    assert!(greys.len() >= 5, "{before}");
    assert!(greys.windows(2).all(|g| g[0] >= g[1]), "{greys:?}");
    assert!((greys[greys.len() - 1] - 0.6).abs() < 0.02, "{greys:?}");
    assert!(greys[0] < 0.96, "what is hardly to be seen hides nothing");
}
