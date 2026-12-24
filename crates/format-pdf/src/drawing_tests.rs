//! Issue #856 — drawings in the exported PDF, read back from its operators
//! and objects.

use super::semantic_tests::{contains, count, export_with, object, page, para, ref_of, stack};
use super::*;
use layout::{
    DrawingImage, DrawingItem, DrawingText, FloatAnchorRef, FloatBox, FloatWrap, GradientStop,
    InlinePicture, LineCap, LineJoin, PathItem, Point, Size, Transform, VectorPaint, VectorPath,
    VectorStroke,
};
use std::sync::Arc;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const PAGE_H: f32 = 842.0;

/// One painting operator with what was in force: the path in PAGE points
/// (`cm` applied), the pen and the colours as written.
#[derive(Debug, Clone, Default)]
struct Painted {
    op: String,
    points: Vec<(f32, f32)>,
    width: String,
    dash: String,
    cap: String,
    join: String,
    fill: String,
    stroke: String,
    gs: Vec<String>,
}

fn mul(m: [f32; 6], n: [f32; 6]) -> [f32; 6] {
    Transform(m).then(Transform(n)).0
}

/// Run a content stream's graphics operators.
fn painted(content: &str) -> Vec<Painted> {
    #[derive(Clone)]
    struct State {
        ctm: [f32; 6],
        at: Painted,
    }
    let mut now = State {
        ctm: Transform::IDENTITY.0,
        at: Painted::default(),
    };
    let mut stack = Vec::new();
    let mut out = Vec::new();
    let mut args: Vec<String> = Vec::new();
    for token in content.split_whitespace() {
        let nums = || -> Vec<f32> { args.iter().filter_map(|a| a.parse().ok()).collect() };
        let mut keep = false;
        match token {
            "q" => stack.push(now.clone()),
            "Q" => now = stack.pop().expect("a matching q"),
            "cm" => now.ctm = mul(nums().try_into().expect("six"), now.ctm),
            "m" | "l" | "c" => {
                for p in nums().chunks(2) {
                    let q = Transform(now.ctm).apply(Point { x: p[0], y: p[1] });
                    now.at.points.push((q.x, q.y));
                }
            }
            "w" => now.at.width = args.join(" "),
            "d" => now.at.dash = args.join(" "),
            "J" => now.at.cap = args.join(" "),
            "j" => now.at.join = args.join(" "),
            "rg" | "scn" => now.at.fill = args.join(" "),
            "RG" | "SCN" => now.at.stroke = args.join(" "),
            "gs" => now.at.gs.push(args.join(" ")),
            "f" | "f*" | "B" | "B*" | "S" => {
                let mut done = now.at.clone();
                done.op = token.to_string();
                out.push(done);
                now.at.points.clear();
            }
            "h" | "cs" | "CS" | "M" | "BT" | "ET" | "Tf" | "Tm" | "Tj" | "Do" | "BMC" | "BDC"
            | "EMC" | "W" | "n" | "re" => {}
            _ => {
                args.push(token.to_string());
                keep = true;
            }
        }
        if !keep {
            args.clear();
        }
    }
    assert!(stack.is_empty(), "every q has its Q");
    out
}

fn drawing(items: Vec<DrawingItem>, size: Size) -> Arc<DrawingBox> {
    Arc::new(DrawingBox {
        size,
        items,
        key: 1,
        live: None,
    })
}

const SIZE: Size = Size {
    width: 40.0,
    height: 20.0,
};

/// A page with `items` as one drawing in front of the text, its corner at
/// (100, 50).
fn page_with(items: Vec<DrawingItem>) -> PageBox {
    let mut p = page(Vec::new());
    p.floats = vec![float(Some(drawing(items, SIZE)))];
    p
}

fn float(drawing: Option<Arc<DrawingBox>>) -> FloatBox {
    FloatBox {
        framing: Default::default(),
        origin: Point { x: 100.0, y: 50.0 },
        size: SIZE,
        rel_id: String::new(),
        at: 0,
        anchor: FloatAnchorRef::Body {
            block: 0,
            cell: None,
        },
        z_order: 1,
        behind_doc: false,
        hidden: false,
        frame_origin: Point { x: 0.0, y: 0.0 },
        wrap: FloatWrap::default(),
        text_box: None,
        drawing,
    }
}

fn path(item: PathItem) -> DrawingItem {
    DrawingItem::Path(Arc::new(item))
}

fn rect() -> VectorPath {
    VectorPath::rect(0.0, 0.0, 40.0, 20.0)
}

fn stops(from: [u8; 4], to: [u8; 4]) -> Vec<GradientStop> {
    vec![
        GradientStop {
            offset: 0.0,
            color: from,
        },
        GradientStop {
            offset: 1.0,
            color: to,
        },
    ]
}

fn export(pages: &[PageBox], profile: PdfProfile) -> (Vec<u8>, PdfExportReport) {
    export_media(pages, profile, &HashMap::new())
}

fn export_media(
    pages: &[PageBox],
    profile: PdfProfile,
    media: &HashMap<String, engine::ImageBlob>,
) -> (Vec<u8>, PdfExportReport) {
    let mut out = Vec::new();
    let report = export_pdf_document(
        pages,
        &stack(),
        &[],
        media,
        &PdfSemantics::default(),
        PdfExportOptions::new(profile),
        &mut out,
    )
    .expect("export");
    (out, report)
}

/// The content stream of the only page: object 4 (catalog, pages, page,
/// content).
fn content(pdf: &[u8]) -> String {
    let at = pdf
        .windows(9)
        .position(|w| w == b"\n4 0 obj\n")
        .expect("the content stream");
    let start = at
        + pdf[at..]
            .windows(8)
            .position(|w| w == b"\nstream\n")
            .expect("a stream")
        + 8;
    let mut text = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::ZlibDecoder::new(&pdf[start..]),
        &mut text,
    )
    .expect("inflate");
    text
}

fn near(a: &[(f32, f32)], b: &[(f32, f32)]) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (p, q) in a.iter().zip(b) {
        assert!(
            (p.0 - q.0).abs() < 1e-2 && (p.1 - q.1).abs() < 1e-2,
            "{a:?} vs {b:?}"
        );
    }
}

/// The page's y axis points up: a shape 50 pt under the top edge ends up
/// 50 pt under it in the file, and its pen is the shape's own.
#[test]
fn a_shape_is_written_right_side_up_with_its_pen() {
    let mut line = VectorStroke::solid(BLACK, 3.0);
    line.dash = vec![12.0, 9.0];
    line.cap = LineCap::Round;
    line.join = LineJoin::Bevel;
    let p = page_with(vec![path(PathItem::filled(rect(), RED).with_stroke(line))]);
    let (pdf, report) = export(&[p], PdfProfile::Plain);
    assert_eq!(report.warnings, []);
    let ops = painted(&content(&pdf));
    assert_eq!(ops.len(), 1, "one path, filled and stroked: {ops:?}");
    let top = PAGE_H - 50.0;
    near(
        &ops[0].points,
        &[
            (100.0, top),
            (140.0, top),
            (140.0, top - 20.0),
            (100.0, top - 20.0),
        ],
    );
    assert_eq!(ops[0].op, "B");
    assert_eq!((&*ops[0].fill, &*ops[0].stroke), ("1 0 0", "0 0 0"));
    assert_eq!((&*ops[0].width, &*ops[0].dash), ("3", "[12 9] 0"));
    assert_eq!((&*ops[0].cap, &*ops[0].join), ("1", "2"));
    assert!(ops[0].gs.is_empty(), "opaque: no graphics state");
}

/// Turned by its transform about the shape's centre, on a page that turns y
/// over: clockwise stays clockwise. Quadratics become cubics.
#[test]
fn a_turned_shape_and_a_quadratic_land_where_layout_put_them() {
    let quarter = Transform::translate(-20.0, -10.0)
        .then(Transform::rotate(std::f32::consts::FRAC_PI_2))
        .then(Transform::translate(20.0, 10.0));
    let mut curve = VectorPath::new();
    curve.move_to(0.0, 0.0).quad_to(30.0, 0.0, 30.0, 30.0);
    let p = page_with(vec![
        path(PathItem::filled(rect(), RED).with_transform(quarter)),
        path(PathItem::stroked(curve, VectorStroke::solid(BLACK, 1.0))),
    ]);
    let ops = painted(&content(&export(&[p], PdfProfile::Plain).0));
    /* The rectangle's top-left corner goes to its top-right. */
    near(
        &ops[0].points[..2],
        &[(130.0, PAGE_H - 40.0), (130.0, PAGE_H - 80.0)],
    );
    let y = PAGE_H - 50.0;
    near(
        &ops[1].points,
        &[(100.0, y), (120.0, y), (130.0, y - 10.0), (130.0, y - 30.0)],
    );
}

/// See-through colours: one graphics state per alpha, shared, and only where
/// a profile may blend.
#[test]
fn alpha_goes_through_a_graphics_state_or_is_mixed_with_paper() {
    let half = [255, 0, 0, 128];
    let p = || {
        page_with(vec![
            path(PathItem::filled(rect(), half)),
            path(PathItem::stroked(rect(), VectorStroke::solid(half, 2.0))),
        ])
    };
    for profile in [PdfProfile::Plain, PdfProfile::A2u] {
        let (pdf, report) = export(&[p()], profile);
        assert_eq!(report.warnings, [], "{profile:?}");
        let ops = painted(&content(&pdf));
        assert_eq!(ops[0].fill, "1 0 0");
        assert_eq!(ops[0].gs, ["/Gs0"]);
        assert_eq!(ops[1].gs, ["/Gs0"], "the fill's state ended with it");
        let page_dict = object(&pdf, 3);
        let gs = object(&pdf, ref_of(&page_dict, "Gs0"));
        assert!(
            gs.contains("/ca 0.50196") && gs.contains("/CA 0.50196"),
            "{gs}"
        );
        assert_eq!(count(&pdf, b"/Type /ExtGState"), 1);
    }
    for profile in [PdfProfile::A1b, PdfProfile::X3] {
        let (pdf, report) = export(&[p()], profile);
        assert_eq!(
            report.warnings,
            [PdfWarning::TransparencyFlattened { count: 2 }],
            "{profile:?}"
        );
        let ops = painted(&content(&pdf));
        assert_eq!(ops[0].fill, "1 0.49803922 0.49803922");
        assert_eq!(ops[1].stroke, "1 0.49803922 0.49803922");
        assert!(ops.iter().all(|o| o.gs.is_empty()));
        for key in [&b"/ExtGState"[..], b"/SMask", b"/ca ", b"/CA "] {
            assert!(!contains(&pdf, key), "{profile:?}");
        }
    }
}

/// A gradient is a shading pattern whose matrix puts it where the path is,
/// y turned over; its colour function runs through every stop.
#[test]
fn gradients_are_shading_patterns_in_page_space() {
    let mut three = stops([255, 255, 255, 255], [0, 0, 255, 255]);
    three.insert(
        1,
        GradientStop {
            offset: 0.25,
            color: RED,
        },
    );
    let mut item = PathItem::filled(rect(), RED);
    item.fill = Some(VectorPaint::Linear {
        from: Point { x: 0.0, y: 0.0 },
        to: Point { x: 0.0, y: 20.0 },
        stops: three,
    });
    let mut round = PathItem::filled(rect(), RED);
    round.fill = Some(VectorPaint::Radial {
        center: Point { x: 20.0, y: 10.0 },
        radii: Size {
            width: 20.0,
            height: 10.0,
        },
        stops: stops([255, 255, 255, 255], RED),
    });
    for profile in [
        PdfProfile::Plain,
        PdfProfile::A1b,
        PdfProfile::A2u,
        PdfProfile::X3,
    ] {
        let p = page_with(vec![path(item.clone()), path(round.clone())]);
        let (pdf, report) = export(&[p], profile);
        assert_eq!(report.warnings, [], "{profile:?}");
        let c = content(&pdf);
        assert_eq!(c.matches("/Pattern cs").count(), 2, "{c}");
        let ops = painted(&c);
        assert_eq!((&*ops[0].fill, &*ops[1].fill), ("/Pt0", "/Pt1"));
        let page_dict = object(&pdf, 3);
        let axial = object(&pdf, ref_of(&page_dict, "Pt0"));
        for part in [
            "/PatternType 2",
            "/Matrix [1 0 0 -1 100 792]",
            "/ShadingType 2",
            "/ColorSpace /DeviceRGB",
            "/Coords [0 0 0 20]",
            "/Extend [true true]",
        ] {
            assert!(axial.contains(part), "{part} in {axial}");
        }
        let f = object(&pdf, ref_of(&axial, "Function"));
        assert!(f.contains("/FunctionType 3"), "{f}");
        assert!(f.contains("/Bounds [0.25]"), "{f}");
        assert!(f.contains("/Encode [0 1 0 1]"), "{f}");
        let radial = object(&pdf, ref_of(&page_dict, "Pt1"));
        assert!(radial.contains("/ShadingType 3"), "{radial}");
        /* A circle about (20, 10), squeezed to half its height. */
        assert!(radial.contains("/Coords [20 10 0 20 10 20]"), "{radial}");
        assert!(radial.contains("/Matrix [1 0 0 -0.5 100 787]"), "{radial}");
        let f = object(&pdf, ref_of(&radial, "Function"));
        assert!(
            f.contains("/FunctionType 2") && f.contains("/C1 [1 0 0]"),
            "{f}"
        );
    }
}

/// Issue #1021 — a watermark stands behind the text on bare paper: mixed with
/// the paper it looks as on the page, so nothing is missing. Over another
/// object, or in front of the text, something is.
#[test]
fn a_see_through_paint_on_bare_paper_is_not_reported() {
    let float_at = |x: f32, behind: bool, alpha: u8| {
        let fill = PathItem::filled(rect(), [255, 0, 0, alpha]);
        let mut f = float(Some(drawing(vec![path(fill)], SIZE)));
        f.origin.x = x;
        f.behind_doc = behind;
        f
    };
    let picture = || {
        let mut f = float(None);
        f.behind_doc = true;
        f.z_order = 0;
        f
    };
    /* A shape that holds text: its own geometry under its story. */
    let with_text = |x: f32| {
        let mut f = float_at(x, true, 128);
        f.text_box = Some(Box::new(layout::TextBoxFrame {
            source: layout::TextBoxGlyph {
                story: Arc::new(engine::TextBoxStory::default()),
                key: 1,
                insets: [2.0; 4],
                v_align: engine::TextBoxVAlign::Top,
                fill: None,
                outline: None,
                inline: false,
                note_anchors: Vec::new(),
                text_color: None,
                ground: None,
            },
            blocks: Vec::new(),
            floats: Vec::new(),
        }));
        f
    };
    for profile in [PdfProfile::A1b, PdfProfile::X3] {
        let lost = |floats: Vec<FloatBox>| {
            /* Every page starts on bare paper again. */
            let pages = [0, 1].map(|_| {
                let mut p = page(Vec::new());
                p.floats = floats.clone();
                p
            });
            let warnings = export(&pages, profile).1.warnings;
            warnings.iter().find_map(|w| match w {
                PdfWarning::TransparencyFlattened { count } => Some(*count),
                _ => None,
            })
        };
        let mark = || float_at(100.0, true, 128);
        assert_eq!(lost(vec![mark()]), None, "alone");
        assert_eq!(
            lost(vec![mark(), float_at(200.0, true, 128)]),
            None,
            "side by side"
        );
        assert_eq!(
            lost(vec![mark(), float_at(120.0, true, 128)]),
            Some(2),
            "over another"
        );
        assert_eq!(lost(vec![picture(), mark()]), Some(2), "over a picture");
        assert_eq!(lost(vec![with_text(100.0)]), None, "a shape with text");
        assert_eq!(
            lost(vec![with_text(100.0), mark()]),
            Some(2),
            "over a shape with text"
        );
        assert_eq!(lost(vec![float_at(100.0, false, 128)]), Some(2), "in front");
        assert_eq!(
            lost(vec![float_at(100.0, false, 255)]),
            None,
            "nothing to see through"
        );
    }
}

/// A gradient that fades out blends through a soft mask, and is mixed with
/// paper where nothing may blend.
#[test]
fn a_fading_gradient_gets_a_soft_mask() {
    let mut item = PathItem::filled(rect(), RED);
    item.fill = Some(VectorPaint::Linear {
        from: Point { x: 0.0, y: 0.0 },
        to: Point { x: 40.0, y: 0.0 },
        stops: stops(RED, [255, 0, 0, 0]),
    });
    let p = || page_with(vec![path(item.clone())]);
    let (pdf, report) = export(&[p()], PdfProfile::A2u);
    assert_eq!(report.warnings, []);
    let page_dict = object(&pdf, 3);
    let gs = object(&pdf, ref_of(&page_dict, "Gs0"));
    assert!(gs.contains("/S /Luminosity"), "{gs}");
    let group = object(&pdf, ref_of(&gs, "G"));
    for part in [
        "/Subtype /Form",
        "/BBox [0 0 40 20]",
        "/S /Transparency",
        "/CS /DeviceGray",
    ] {
        assert!(group.contains(part), "{part} in {group}");
    }
    let shading = object(&pdf, ref_of(&group, "Sh"));
    assert!(shading.contains("/DeviceGray"), "{shading}");
    let f = object(&pdf, ref_of(&shading, "Function"));
    assert!(f.contains("/C0 [1]") && f.contains("/C1 [0]"), "{f}");

    let (pdf, report) = export(&[p()], PdfProfile::A1b);
    assert_eq!(
        report.warnings,
        [PdfWarning::TransparencyFlattened { count: 1 }]
    );
    let pattern = object(&pdf, ref_of(&object(&pdf, 3), "Pt0"));
    let f = object(&pdf, ref_of(&pattern, "Function"));
    assert!(f.contains("/C1 [1 1 1]"), "fades to paper: {f}");
    assert!(!contains(&pdf, b"/SMask"));
}

/// One figure with the document's alternate text; the text inside is the
/// figure's, not a paragraph. A decorative drawing is an artifact.
#[test]
fn a_tagged_drawing_is_one_figure() {
    let fonts = stack();
    let anchor = "Anchor";
    let label = DrawingItem::Text(DrawingText {
        blocks: vec![LayoutBlock::Paragraph(para(
            &fonts, "Sales", 0, None, false,
        ))],
        texts: vec!["Sales".into()],
        transform: Transform::translate(2.0, 1.0),
    });
    let doc = || {
        let mut p = page(vec![LayoutBlock::Paragraph(para(
            &fonts, anchor, 0, None, false,
        ))]);
        p.floats = vec![float(Some(drawing(
            vec![path(PathItem::filled(rect(), RED)), label.clone()],
            SIZE,
        )))];
        p
    };
    let sem = |object: ObjectSemantics| PdfSemantics {
        paragraphs: vec![ParagraphSemantics {
            objects: vec![object],
            ..Default::default()
        }],
        ..Default::default()
    };
    let export = |s: &PdfSemantics| {
        let pdf = export_with(
            &[doc()],
            &fonts,
            &[anchor],
            s,
            PdfExportOptions::new(PdfProfile::Ua1),
        );
        let c: String = test_support::content_streams(&pdf)
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        (test_support::searchable_text(&pdf), c)
    };
    let (text, c) = export(&sem(ObjectSemantics {
        at: 0,
        alt: Some("A red box".into()),
        decorative: false,
    }));
    assert!(text.contains("/Alt (A red box)"));
    assert_eq!(c.matches("/Figure <<").count(), 1, "{c}");
    let figure = &c[c.find("/Figure <<").unwrap()..];
    let figure = &figure[..figure.find("EMC").unwrap()];
    assert!(figure.contains("\nf"), "the shape: {figure}");
    assert!(figure.contains("Tj"), "and its label: {figure}");
    assert_eq!(c.matches("/P <<").count(), 1, "only the anchor: {c}");
    let (_, c) = export(&sem(ObjectSemantics {
        at: 0,
        alt: None,
        decorative: true,
    }));
    assert!(!c.contains("/Figure"), "{c}");
    assert!(c.contains("/Artifact BMC"), "{c}");
}

/// Issue #856 — a page with every paint a drawing knows, for veraPDF
/// (`tools/pdf-validate --native`): solid and see-through colours, linear,
/// radial and fading gradients, lines with dashes, a turned label, a picture.
pub(crate) fn every_paint(profile: PdfProfile) -> Vec<u8> {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let face = LoadedFont::parse("liberation".into(), bytes).expect("face");
    let fonts = FontStack::from_faces(
        HashMap::from([("liberation".to_string(), Arc::new(face))]),
        "liberation",
    );
    let gradient = |radial: bool, last: [u8; 4]| {
        let stops = stops([255, 255, 255, 255], last);
        if radial {
            VectorPaint::Radial {
                center: Point { x: 40.0, y: 25.0 },
                radii: Size {
                    width: 40.0,
                    height: 25.0,
                },
                stops,
            }
        } else {
            VectorPaint::Linear {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 80.0, y: 50.0 },
                stops,
            }
        }
    };
    let blue = [0x44, 0x72, 0xC4, 255];
    let mut dashed = VectorStroke::solid([0x1F, 0x38, 0x64, 255], 2.0);
    dashed.dash = vec![8.0, 6.0];
    dashed.cap = LineCap::Round;
    dashed.join = LineJoin::Round;
    let fills = [
        VectorPaint::Solid(blue),
        VectorPaint::Solid([0x44, 0x72, 0xC4, 100]),
        gradient(false, blue),
        gradient(true, blue),
        gradient(false, [0x44, 0x72, 0xC4, 0]),
    ];
    let mut items: Vec<DrawingItem> = fills
        .into_iter()
        .enumerate()
        .map(|(i, fill)| {
            let mut item = PathItem::filled(VectorPath::ellipse(40.0, 25.0, 40.0, 25.0), RED)
                .with_stroke(dashed.clone())
                .with_transform(Transform::translate(i as f32 * 60.0, i as f32 * 8.0));
            item.fill = Some(fill);
            path(item)
        })
        .collect();
    let mut shaded_line = VectorStroke::solid(BLACK, 4.0);
    shaded_line.paint = gradient(false, [200, 0, 0, 40]);
    items.push(path(PathItem::stroked(
        VectorPath::line(Point { x: 0.0, y: 120.0 }, Point { x: 300.0, y: 140.0 }),
        shaded_line,
    )));
    items.push(DrawingItem::Text(DrawingText {
        blocks: vec![LayoutBlock::Paragraph(para(
            &fonts,
            "A turned label",
            0,
            None,
            false,
        ))],
        texts: vec!["A turned label".into()],
        transform: Transform::rotate(0.4).then(Transform::translate(30.0, 150.0)),
    }));
    items.push(DrawingItem::Image(DrawingImage {
        media_key: "k".into(),
        rect: [0.0, 0.0, 40.0, 40.0],
        crop: Default::default(),
        transform: Transform::rotate(-0.3).then(Transform::translate(220.0, 170.0)),
        washout: false,
    }));
    let anchor = "A paragraph with a drawing.";
    let mut p = page(vec![LayoutBlock::Paragraph(para(
        &fonts, anchor, 0, None, false,
    ))]);
    p.floats = vec![float(Some(drawing(
        items,
        Size {
            width: 320.0,
            height: 220.0,
        },
    )))];
    let media = HashMap::from([(
        "k".to_string(),
        engine::ImageBlob {
            content_type: "image/png".into(),
            data: image::test_images::png(2, 2, png::ColorType::Rgba, &[90u8; 16]).into(),
        },
    )]);
    let sem = PdfSemantics {
        paragraphs: vec![ParagraphSemantics {
            objects: vec![ObjectSemantics {
                at: 0,
                alt: Some("Five ellipses, a line, a label and a picture".into()),
                decorative: false,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut out = Vec::new();
    export_pdf_document(
        &[p],
        &fonts,
        &[anchor],
        &media,
        &sem,
        PdfExportOptions::new(profile),
        &mut out,
    )
    .expect("export");
    out
}

/// A drawing's text brings its own fonts and its own source text: an Arabic
/// label reads back as typed, whatever the body's paragraphs say.
#[test]
fn a_drawings_text_is_embedded_and_reads_back() {
    let fonts = stack();
    let bytes = fonts.face("liberation").expect("face").data().to_vec();
    let latin = LoadedFont::parse("liberation".into(), bytes).expect("face");
    let latin_only = FontStack::from_faces(
        HashMap::from([("liberation".to_string(), Arc::new(latin))]),
        "liberation",
    );
    let arabic = "بَيْت";
    let label = |text: &str, rtl: bool, transform: Transform| {
        let faces = if rtl { &fonts } else { &latin_only };
        DrawingItem::Text(DrawingText {
            blocks: vec![LayoutBlock::Paragraph(para(faces, text, 0, None, rtl))],
            texts: vec![text.to_string()],
            transform,
        })
    };
    let quarter = Transform::rotate(std::f32::consts::FRAC_PI_2);
    let mut p = page(vec![LayoutBlock::Paragraph(para(
        &fonts, "Body", 0, None, false,
    ))]);
    p.floats = vec![float(Some(drawing(
        vec![
            label(arabic, true, Transform::translate(5.0, 0.0)),
            label("Q", false, quarter),
        ],
        SIZE,
    )))];
    let pdf = export_with(
        &[p],
        &fonts,
        &["Body"],
        &PdfSemantics::default(),
        PdfExportOptions::new(PdfProfile::Plain),
    );
    let embedded = test_support::embedded_font_names(&pdf);
    assert_eq!(embedded, ["amiri", "liberation"]);
    let text = test_support::extracted_text(&pdf).concat();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!((lines[0], lines[2]), ("Body", "Q"), "{lines:?}");
    /* Visual order: the same letters and marks, each once. */
    let sorted = |t: &str| {
        let mut c: Vec<char> = t.chars().collect();
        c.sort_unstable();
        c
    };
    assert_eq!(sorted(lines[1]), sorted(arabic), "{lines:?}");
    /* The turned label: the text object sits under a quarter turn about the
    drawing's corner. */
    let c = content_of(&pdf);
    let at = PAGE_H - 50.0;
    let turn = c
        .lines()
        .filter(|l| l.ends_with(" cm"))
        .map(|l| {
            l.split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect::<Vec<f32>>()
        })
        .find(|m| m.len() == 6 && m[0].abs() < 1e-3)
        .expect("the turned label's matrix");
    /* Its origin on the page (0, page height) goes to the corner. */
    let q = Transform(turn.try_into().unwrap()).apply(Point { x: 0.0, y: PAGE_H });
    near(&[(q.x, q.y)], &[(100.0, at)]);
}

fn content_of(pdf: &[u8]) -> String {
    test_support::content_streams(pdf)
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// A picture inside a group is embedded once and placed by the group.
#[test]
fn a_picture_in_a_drawing_is_embedded_and_placed() {
    let png = image::test_images::png(2, 2, png::ColorType::Rgb, &[7u8; 12]);
    let media = HashMap::from([(
        "k".to_string(),
        engine::ImageBlob {
            content_type: "image/png".into(),
            data: png.into(),
        },
    )]);
    let picture = DrawingItem::Image(DrawingImage {
        media_key: "k".into(),
        rect: [0.0, 0.0, 10.0, 20.0],
        crop: Default::default(),
        transform: Transform::translate(5.0, 1.0),
        washout: false,
    });
    let p = page_with(vec![picture.clone(), picture]);
    let (pdf, report) = export_media(&[p], PdfProfile::Plain, &media);
    assert_eq!((report.images_embedded, &report.warnings[..]), (1, &[][..]));
    let c = content(&pdf);
    /* 10 x 20 with its lower-left corner 71 pt under the page's top. */
    assert_eq!(c.matches("10 0 0 20 105 771 cm\n/Im0 Do").count(), 2, "{c}");
    assert!(object(&pdf, 3).contains("/Im0 "));
}

/// The shape of a text box lies under its story; a drawing is never taken
/// for a picture without bytes.
#[test]
fn a_shape_is_no_missing_picture() {
    let p = page_with(vec![path(PathItem::filled(rect(), RED))]);
    let (_, report) = export(&[p], PdfProfile::Plain);
    assert_eq!(report.warnings, []);
    let mut empty = page(Vec::new());
    empty.floats = vec![float(None)];
    let (_, report) = export(&[empty], PdfProfile::Plain);
    assert_eq!(report.warnings.len(), 1, "that one is");
}

/// One bad number costs its item, not the page.
#[test]
fn a_non_finite_item_is_left_out_and_counted() {
    let p = page_with(vec![
        path(PathItem::filled(
            VectorPath::rect(0.0, 0.0, f32::NAN, 20.0),
            RED,
        )),
        path(PathItem::filled(rect(), RED)),
    ]);
    let (pdf, report) = export(&[p], PdfProfile::Plain);
    assert_eq!(
        report.warnings,
        [PdfWarning::NonFiniteGeometry { count: 1 }]
    );
    let c = content(&pdf);
    assert!(!c.contains("NaN") && !c.contains("inf"), "{c}");
    assert_eq!(painted(&c).len(), 1);
}

/// A page names only what it uses; a document without drawings names
/// nothing.
#[test]
fn resources_belong_to_the_page_that_uses_them() {
    let half = [0, 0, 255, 100];
    let with = page_with(vec![path(PathItem::filled(rect(), half))]);
    let without = page(Vec::new());
    let (pdf, _) = export(&[without.clone(), with], PdfProfile::Plain);
    /* Pages are objects 3 and 5. */
    assert!(!object(&pdf, 3).contains("/ExtGState"));
    assert!(object(&pdf, 5).contains("/ExtGState"));
    let (pdf, _) = export(&[without], PdfProfile::Plain);
    assert!(!contains(&pdf, b"/ExtGState") && !contains(&pdf, b"/Pattern"));
}

/// A gradient inside turned text turns with it: a pattern stands on the page
/// whatever the current matrix is.
#[test]
fn a_gradient_in_turned_text_turns_with_it() {
    let mut item = PathItem::filled(rect(), RED);
    item.fill = Some(VectorPaint::Linear {
        from: Point { x: 0.0, y: 0.0 },
        to: Point { x: 40.0, y: 0.0 },
        stops: stops(RED, BLACK),
    });
    let mut host = para(&stack(), "x", 0, None, false);
    let g = &mut host.lines[0].runs[0].glyphs[0];
    g.inline_picture = Some(InlinePicture::Drawing(drawing(vec![path(item)], SIZE)));
    (g.x_advance, g.inline_object_height) = (SIZE.width, SIZE.height);
    let p = page_with(vec![DrawingItem::Text(DrawingText {
        blocks: vec![LayoutBlock::Paragraph(host)],
        texts: vec!["x".to_string()],
        transform: Transform::rotate(std::f32::consts::FRAC_PI_2),
    })]);
    let (pdf, _) = export(&[p], PdfProfile::Plain);
    let ops = painted(&content_of(&pdf));
    let shape = ops.iter().find(|o| o.fill == "/Pt0").expect("the shape");
    let pattern = object(&pdf, ref_of(&object(&pdf, 3), "Pt0"));
    let numbers = pattern
        .split_once("/Matrix [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .expect("a matrix")
        .0;
    let matrix: Vec<f32> = numbers
        .split_whitespace()
        .map(|n| n.parse().expect("a number"))
        .collect();
    let matrix = Transform(matrix.try_into().expect("six"));
    /* The ends of the gradient lie on the ends of the shape's upper edge. */
    let ends = [0.0, 40.0].map(|x| matrix.apply(Point { x, y: 0.0 }));
    near(&ends.map(|q| (q.x, q.y)), &shape.points[..2]);
}

/// Issue #1060 — a striped shading: its paper, then every stripe in the colour
/// of the pattern, from the page's top on.
#[test]
fn a_striped_shading_is_its_paper_and_its_lines() {
    let pattern = engine::ShadingPattern {
        val: "horzStripe".to_string(),
        color: Some(RED),
        ..Default::default()
    };
    let shade = engine::Shade::of(Some([255, 255, 0, 255]), Some(&pattern), None);
    let mut content = Content::new();
    let area = [72.0, 100.0, 144.0, 130.0];
    let units = layout::BorderUnits::PDF;
    drawing::emit_shade(&mut content, PAGE_H, area, shade.expect("a shade"), units);
    let ops = painted(&String::from_utf8_lossy(&content.finish()));
    let colors: Vec<&str> = ops.iter().map(|op| op.fill.as_str()).collect();
    assert_eq!(colors, ["1 1 0", "1 0 0"]);
    /* 100 pt is a third of the way through a period of 3. */
    let mut tops: Vec<f32> = ops[1].points.chunks(4).map(|c| PAGE_H - c[0].1).collect();
    tops.sort_by(f32::total_cmp);
    let want: Vec<f32> = (0..11)
        .map(|i| (99.0 + 3.0 * i as f32).max(100.0))
        .collect();
    assert_eq!(tops, want);
    let inside = |&(x, y): &(f32, f32)| {
        (72.0..=144.0).contains(&x) && (PAGE_H - 130.0..=PAGE_H - 100.0).contains(&y)
    };
    assert!(ops[1].points.iter().all(inside));
}
