//! Issue #856 — where a page's drawings land in the display list, and what
//! the Vello back end encodes for them.

use crate::scene::{DisplayCmd, build_single_page_scene};
use crate::vello_backend::render_vello;
use kurbo::{Point, Rect};
use layout::paragraph::InlineObjectInfoKind;
use layout::{
    DrawingBox, DrawingImage, DrawingItem, DrawingText, FloatAnchorRef, FloatBox, FloatWrap,
    GradientStop, InlineObjectInfo, InlinePicture, LayoutBlock, Margins, PageBox, ParagraphBox,
    ParagraphConfig, PathItem, Size, StyleSpan, TextBoxFrame, TextBoxGlyph, Transform, VectorPaint,
    VectorPath, VectorStroke, layout_paragraph,
};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const TEXT: &str = "ab\u{FFFC}cd";
const RED: [u8; 4] = [200, 0, 0, 255];

fn stack() -> FontStack {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let face = LoadedFont::parse("lib".to_string(), bytes).expect("font");
    let faces = [("lib".to_string(), Arc::new(face))];
    FontStack::from_faces(faces.into_iter().collect(), "lib")
}

pub(super) fn paragraph(
    text: &str,
    objects: &[InlineObjectInfo],
    highlight: Option<[u8; 4]>,
    fonts: &FontStack,
) -> ParagraphBox {
    let span = StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: 20.0,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: highlight,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    };
    layout_paragraph(ParagraphConfig {
        text,
        fonts,
        spans: &[span],
        base_direction: ShapingDirection::Ltr,
        max_width: 400.0,
        line_height: 26.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 20.0,
        inline_objects: objects,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    })
}

pub(super) fn page(blocks: Vec<LayoutBlock>, floats: Vec<FloatBox>) -> PageBox {
    PageBox {
        size: Size {
            width: 500.0,
            height: 600.0,
        },
        margins: Margins::uniform(50.0),
        scale: 1.0,
        blocks,
        header: None,
        footer: None,
        header_offset: 20.0,
        footer_offset: 20.0,
        footnotes: layout::NoteBand::default(),
        endnotes: layout::NoteBand::default(),
        hf_role: layout::HeaderRole::Default,
        page_number: 1,
        floats,
        decor: Default::default(),
    }
}

fn drawing(items: Vec<DrawingItem>, width: f32, height: f32) -> Arc<DrawingBox> {
    Arc::new(DrawingBox {
        size: Size { width, height },
        items,
        key: 7,
        live: None,
    })
}

fn red_rect(width: f32, height: f32) -> DrawingItem {
    DrawingItem::Path(Arc::new(PathItem::filled(
        VectorPath::rect(0.0, 0.0, width, height),
        RED,
    )))
}

fn float(drawing: Option<Arc<DrawingBox>>, size: Size, behind: bool, z: u32) -> FloatBox {
    FloatBox {
        framing: Default::default(),
        origin: layout::Point { x: 120.0, y: 90.0 },
        size,
        rel_id: String::new(),
        at: 0,
        anchor: FloatAnchorRef::Body {
            block: 0,
            cell: None,
        },
        z_order: z,
        behind_doc: behind,
        hidden: false,
        frame_origin: layout::Point { x: 0.0, y: 0.0 },
        wrap: FloatWrap::default(),
        text_box: None,
        drawing,
    }
}

fn scene(p: &PageBox) -> Vec<DisplayCmd> {
    build_single_page_scene(p).cmds
}

fn index(cmds: &[DisplayCmd], what: impl Fn(&DisplayCmd) -> bool) -> usize {
    cmds.iter().position(what).expect("in the scene")
}

fn is_path(c: &DisplayCmd) -> bool {
    matches!(c, DisplayCmd::DrawPath { .. })
}

fn is_text(c: &DisplayCmd) -> bool {
    matches!(c, DisplayCmd::DrawGlyphRun(_))
}

/// An in-line drawing stands on the baseline at the pen, exactly where a
/// picture of its size would, and the run's highlight stays under it.
#[test]
fn an_inline_drawing_stands_where_a_picture_would() {
    let fonts = stack();
    let object = |picture: InlinePicture| InlineObjectInfo {
        at: 2,
        width_px: 40.0,
        height_px: 30.0,
        kind: InlineObjectInfoKind::Image {
            picture,
            foot: Default::default(),
        },
    };
    let yellow = Some([255, 255, 0, 255]);
    let picture = page(
        vec![LayoutBlock::Paragraph(paragraph(
            TEXT,
            &[object(InlinePicture::Media("k".into()))],
            yellow,
            &fonts,
        ))],
        Vec::new(),
    );
    let cmds = scene(&picture);
    let image = index(&cmds, |c| matches!(c, DisplayCmd::DrawImage { .. }));
    let DisplayCmd::DrawImage { rect, .. } = &cmds[image] else {
        unreachable!()
    };
    let shaped = page(
        vec![LayoutBlock::Paragraph(paragraph(
            TEXT,
            &[object(InlinePicture::Drawing(drawing(
                vec![red_rect(40.0, 30.0)],
                40.0,
                30.0,
            )))],
            yellow,
            &fonts,
        ))],
        Vec::new(),
    );
    let with_shape = scene(&shaped);
    assert_eq!(cmds.len(), with_shape.len());
    let path = index(&with_shape, is_path);
    assert_eq!(path, image, "the same place in the paint order");
    let DisplayCmd::DrawPath { item, at } = &with_shape[path] else {
        unreachable!()
    };
    let painted = crate::path::painted_rect(item, *at).expect("paints");
    for (a, b) in [
        (painted.x0, rect.x0),
        (painted.y0, rect.y0),
        (painted.x1, rect.x1),
        (painted.y1, rect.y1),
    ] {
        assert!((a - b).abs() < 1e-3, "{painted:?} vs {rect:?}");
    }
    let highlight = with_shape[..path]
        .iter()
        .rposition(|c| matches!(c, DisplayCmd::FillRect { .. }))
        .expect("the highlight comes first");
    let DisplayCmd::FillRect { rect: band, .. } = &with_shape[highlight] else {
        unreachable!()
    };
    assert!(
        band.x0 <= painted.x0 && band.x1 >= painted.x1,
        "{band:?} is the run's band, {painted:?} the drawing on it"
    );
}

/// Behind the text, in front of it, by z-order; hidden ones not at all.
#[test]
fn a_floating_drawing_paints_in_its_z_group() {
    let fonts = stack();
    let blocks = || vec![LayoutBlock::Paragraph(paragraph("text", &[], None, &fonts))];
    let size = Size {
        width: 40.0,
        height: 30.0,
    };
    let d = || Some(drawing(vec![red_rect(40.0, 30.0)], 40.0, 30.0));
    let back = scene(&page(blocks(), vec![float(d(), size, true, 1)]));
    assert!(index(&back, is_path) < index(&back, is_text));
    let front = scene(&page(blocks(), vec![float(d(), size, false, 1)]));
    assert!(index(&front, is_path) > index(&front, is_text));
    let DisplayCmd::DrawPath { at, .. } = &front[index(&front, is_path)] else {
        unreachable!()
    };
    assert_eq!(*at, Point::new(120.0, 90.0));
    let mut hidden = float(d(), size, false, 1);
    hidden.hidden = true;
    assert!(!scene(&page(blocks(), vec![hidden])).iter().any(is_path));
}

/// A straight horizontal line has no height; it still paints. A picture of
/// no height does not.
#[test]
fn a_flat_drawing_paints_and_a_flat_picture_does_not() {
    let flat = Size {
        width: 80.0,
        height: 0.0,
    };
    let line = DrawingItem::Path(Arc::new(PathItem::stroked(
        VectorPath::line(
            layout::Point { x: 0.0, y: 0.0 },
            layout::Point { x: 80.0, y: 0.0 },
        ),
        VectorStroke::solid(RED, 2.0),
    )));
    let cmds = scene(&page(
        Vec::new(),
        vec![float(Some(drawing(vec![line], 80.0, 0.0)), flat, false, 1)],
    ));
    let DisplayCmd::DrawPath { item, at } = &cmds[index(&cmds, is_path)] else {
        unreachable!()
    };
    let painted = crate::path::painted_rect(item, *at).expect("paints");
    assert!(painted.contains_rect(Rect::new(120.0, 89.0, 200.0, 91.0)));
    let cmds = scene(&page(Vec::new(), vec![float(None, flat, false, 1)]));
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, DisplayCmd::DrawImage { .. }))
    );
}

/// Items paint in their order. What only moves is placed; what turns goes
/// between a push and a pop of its transform.
#[test]
fn text_and_pictures_of_a_drawing_follow_its_transforms() {
    let fonts = stack();
    let label = |transform: Transform| {
        DrawingItem::Text(DrawingText {
            blocks: vec![LayoutBlock::Paragraph(paragraph("12", &[], None, &fonts))],
            texts: vec!["12".into()],
            transform,
        })
    };
    let picture = |transform: Transform| {
        DrawingItem::Image(DrawingImage {
            media_key: "k".into(),
            rect: [1.0, 2.0, 11.0, 12.0],
            crop: Default::default(),
            transform,
            washout: false,
        })
    };
    let quarter = Transform::rotate(std::f32::consts::FRAC_PI_2);
    let d = drawing(
        vec![
            red_rect(40.0, 30.0),
            label(Transform::translate(5.0, 6.0)),
            picture(Transform::translate(3.0, 4.0)),
            label(quarter),
        ],
        40.0,
        30.0,
    );
    let size = d.size;
    let cmds = scene(&page(Vec::new(), vec![float(Some(d), size, false, 1)]));
    let path = index(&cmds, is_path);
    let rest = &cmds[path + 1..];
    let DisplayCmd::DrawGlyphRun(run) = &rest[0] else {
        panic!("the moved label: {:?}", rest[0])
    };
    assert!((run.glyphs[0].x - 125.0).abs() < 1e-3);
    assert_eq!(
        rest[1],
        DisplayCmd::DrawImage {
            rect: Rect::new(124.0, 96.0, 134.0, 106.0),
            media_key: "k".into(),
            crop: Default::default(),
            washout: false,
        }
    );
    let DisplayCmd::PushTransform(t) = &rest[2] else {
        panic!("the turned label: {:?}", rest[2])
    };
    /* A quarter turn clockwise about the text's corner, at the drawing's. */
    assert!((*t * Point::new(10.0, 0.0) - Point::new(120.0, 100.0)).hypot() < 1e-4);
    let DisplayCmd::DrawGlyphRun(run) = &rest[3] else {
        panic!("the turned label's text: {:?}", rest[3])
    };
    assert!(run.glyphs[0].x.abs() < 1e-3);
    assert_eq!(rest[4], DisplayCmd::PopTransform);
    assert_eq!(rest.len(), 5);
}

/// A text box that is no plain rectangle: its shape first, its story over it.
#[test]
fn a_text_boxs_shape_paints_under_its_story() {
    let fonts = stack();
    let size = Size {
        width: 100.0,
        height: 60.0,
    };
    let mut f = float(
        Some(drawing(vec![red_rect(100.0, 60.0)], 100.0, 60.0)),
        size,
        false,
        1,
    );
    f.text_box = Some(Box::new(TextBoxFrame {
        source: TextBoxGlyph {
            story: Arc::new(engine::TextBoxStory::default()),
            key: 1,
            insets: [5.0; 4],
            v_align: engine::TextBoxVAlign::Top,
            fill: None,
            outline: None,
            inline: false,
            note_anchors: Vec::new(),
            text_color: None,
            ground: None,
        },
        blocks: vec![LayoutBlock::Paragraph(paragraph("in", &[], None, &fonts))],
        floats: Vec::new(),
    }));
    let cmds = scene(&page(Vec::new(), vec![f]));
    let path = index(&cmds, is_path);
    assert!(path < index(&cmds, is_text));
    assert_eq!(cmds.iter().filter(|c| is_path(c)).count(), 1);
    assert!(!cmds[path..].iter().any(|c| matches!(
        c,
        DisplayCmd::FillRect { .. } | DisplayCmd::StrokeRect { .. }
    )));
}

fn stops() -> Vec<GradientStop> {
    vec![
        GradientStop {
            offset: 0.0,
            color: [255, 255, 255, 255],
        },
        GradientStop {
            offset: 1.0,
            color: [0x70, 0xAD, 0x47, 255],
        },
    ]
}

fn encoded(items: Vec<PathItem>, before: &[DisplayCmd]) -> vello::Scene {
    let mut cmds = before.to_vec();
    cmds.extend(items.into_iter().map(|i| DisplayCmd::DrawPath {
        item: Arc::new(i),
        at: Point::new(100.0, 50.0),
    }));
    let mut scene = vello::Scene::new();
    render_vello(&mut scene, &cmds, |_| None);
    scene
}

/// Vello's encoding names what it was given: a colour, a linear and a radial
/// gradient, a fill rule, a pen, the transforms.
#[test]
fn vello_encodes_fills_gradients_and_pens() {
    const COLOR: u32 = 0x44;
    const LINEAR: u32 = 0x114;
    const RADIAL: u32 = 0x29c;
    const STROKE: u32 = 0x8000_0000;
    const EVEN_ODD: u32 = 0x4000_0000;
    let rect = || VectorPath::rect(0.0, 0.0, 40.0, 20.0);
    let mut line = VectorStroke::solid([0, 0, 0, 255], 3.0);
    line.miter_limit = 8.0;
    let mut hollow = PathItem::filled(rect(), RED);
    hollow.even_odd = true;
    let mut linear = PathItem::filled(rect(), RED);
    linear.fill = Some(VectorPaint::Linear {
        from: layout::Point { x: 0.0, y: 0.0 },
        to: layout::Point { x: 0.0, y: 20.0 },
        stops: stops(),
    });
    let mut radial = PathItem::filled(rect(), RED);
    radial.fill = Some(VectorPaint::Radial {
        center: layout::Point { x: 20.0, y: 10.0 },
        radii: Size {
            width: 20.0,
            height: 10.0,
        },
        stops: stops(),
    });
    let scene = encoded(
        vec![
            PathItem::filled(rect(), RED).with_stroke(line),
            hollow,
            linear,
            radial,
        ],
        &[],
    );
    let e = scene.encoding();
    let tags: Vec<u32> = e.draw_tags.iter().map(|t| t.0).collect();
    assert_eq!(tags, [COLOR, COLOR, COLOR, LINEAR, RADIAL]);
    let flags: Vec<u32> = e
        .styles
        .iter()
        .map(|s| s.flags_and_miter_limit & (STROKE | EVEN_ODD))
        .collect();
    assert!(flags.contains(&STROKE), "{flags:x?}");
    assert!(flags.contains(&EVEN_ODD), "{flags:x?}");
    assert!(e.styles.iter().any(|s| s.line_width == 3.0));
    let moved = e.transforms[0];
    assert_eq!(moved.translation, [100.0, 50.0]);
}

/// Nothing visible, or a number no encoder takes: nothing is encoded.
#[test]
fn vello_never_sees_what_does_not_paint() {
    let clear = PathItem::filled(VectorPath::rect(0.0, 0.0, 4.0, 4.0), [1, 2, 3, 0]);
    let broken = PathItem::filled(VectorPath::rect(0.0, 0.0, f32::INFINITY, 4.0), RED);
    let empty = PathItem::filled(VectorPath::new(), RED);
    let scene = encoded(vec![clear, broken, empty], &[]);
    assert_eq!(scene.encoding().n_paths, 0);
}
