//! Issue #1089 — what other programs are told about a picture.

use super::{corners_of, picture_place};
use crate::drawing::{LineStripes, Shape, ShapeFill, ShapeGeometry, ShapeLine};
use crate::{
    Block, DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HPosition, HRelativeFrom,
    InlineKind, InlineObject, Paragraph, WrapKind, WrapText,
};

const INCH: i64 = 914_400;

/// A picture two inches wide.
fn picture(anchor: Option<FloatAnchor>, look: Option<Shape>) -> InlineObject {
    InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rId7".into(),
            width_emu: 2 * INCH,
            height_emu: INCH,
            media_key: None,
            framing: Default::default(),
        },
        anchor: anchor.map(Box::new),
        source_xml: None,
        drawing: None,
        look: look.map(std::sync::Arc::new),
    }
}

fn beside(wrap: WrapKind, from: HRelativeFrom, offset: FloatOffset) -> FloatAnchor {
    FloatAnchor {
        wrap,
        position_h: HPosition {
            relative_from: from,
            offset,
        },
        dist_top_emu: 0,
        dist_bottom_emu: 45_720,
        dist_left_emu: 114_300,
        dist_right_emu: 228_600,
        ..FloatAnchor::default()
    }
}

fn css(object: &InlineObject) -> (Option<&'static str>, String) {
    let place = picture_place(object, Some(&DocumentTree::default()));
    (place.align, place.css)
}

#[test]
fn text_runs_beside_it_where_the_page_has_it() {
    let square = |from, offset| css(&picture(Some(beside(WrapKind::Square, from, offset)), None));
    let left = (Some("left"), "float:left;margin:0 18pt 3.6pt 0".to_string());
    let right = (
        Some("right"),
        "float:right;margin:0 0 3.6pt 9pt".to_string(),
    );
    use FloatOffset::{Align, Emu};
    use HRelativeFrom::{Column, Page, RightMargin};
    assert_eq!(square(Column, Align(FloatAlign::Left)), left);
    assert_eq!(square(Column, Align(FloatAlign::Right)), right);
    /* The middle of the picture says which half of the text it is in. */
    assert_eq!(square(Column, Emu(INCH)), left);
    assert_eq!(square(Column, Emu(4 * INCH)), right);
    assert_eq!(square(Page, Emu(5 * INCH)), right);
    assert_eq!(square(RightMargin, Emu(0)), right);
    /* The side the text may run on goes first. */
    let mut one_side = beside(WrapKind::Tight, Column, Align(FloatAlign::Left));
    one_side.wrap_text = WrapText::Left;
    assert_eq!(css(&picture(Some(one_side), None)), right);
}

#[test]
fn between_the_lines_and_over_them() {
    let at = |wrap, align| beside(wrap, HRelativeFrom::Column, FloatOffset::Align(align));
    let of = |wrap, align| css(&picture(Some(at(wrap, align)), None));
    let line = |margin: &str| (None, format!("display:block;margin:0 {margin}"));
    let between = WrapKind::TopAndBottom;
    assert_eq!(of(between, FloatAlign::Center), line("auto 3.6pt auto"));
    assert_eq!(of(between, FloatAlign::Right), line("0 3.6pt auto"));
    assert_eq!(of(between, FloatAlign::Left), line("auto 3.6pt 0"));
    assert_eq!(of(WrapKind::None, FloatAlign::Left), (None, String::new()));
    assert_eq!(css(&picture(None, None)), (None, String::new()));
}

#[test]
fn a_border_has_its_width_colour_and_dashes() {
    let red = ShapeFill::Solid([0xC0, 0, 0, 255]);
    let border = |line: ShapeLine| {
        let look = Shape {
            line: Some(line),
            ..Shape::default()
        };
        css(&picture(None, Some(look))).1
    };
    let line = |width_emu| ShapeLine {
        width_emu,
        paint: red.clone(),
        ..ShapeLine::default()
    };
    assert_eq!(border(line(19_050)), "border:2px solid #c00000");
    let dashed = |dash: &[i64]| ShapeLine {
        dash: dash.to_vec(),
        ..line(38_100)
    };
    assert_eq!(border(dashed(&[8_000, 3_000])), "border:4px dashed #c00000");
    assert_eq!(border(dashed(&[1_000, 1_000])), "border:4px dotted #c00000");
    let frame = ShapeLine {
        stripes: LineStripes::ThickThin,
        ..line(57_150)
    };
    assert_eq!(border(frame), "border:6px double #c00000");
    /* No line, and an outline that is no border. */
    let round = Shape {
        geometry: ShapeGeometry::preset("ellipse"),
        ..Shape::default()
    };
    assert_eq!(css(&picture(None, Some(round))).1, "border-radius:50%");
    assert_eq!(border(ShapeLine::default()), "");
}

/// Issue #869 — a picture cut to a shape CSS can round.
#[test]
fn a_shape_css_knows_has_its_corners() {
    let object = |name: &str, adjust: &[(&str, i64)], border: i64| {
        let look = Shape {
            geometry: ShapeGeometry::Preset {
                name: name.into(),
                adjust: adjust.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            },
            line: (border > 0).then(|| ShapeLine {
                width_emu: border,
                paint: ShapeFill::Solid([0, 0, 0, 255]),
                ..ShapeLine::default()
            }),
            ..Shape::default()
        };
        picture(None, Some(look))
    };
    /* A sixth of the shorter side, one inch; the border is outside of it. */
    let round = object("roundRect", &[], 19_050);
    assert_eq!(
        css(&round).1,
        "border:2px solid #000000;border-radius:13.5pt"
    );
    assert_eq!(corners_of(&round, false).as_deref(), Some("12pt"));
    let own = object("roundRect", &[("adj", 90_000)], 0);
    assert_eq!(css(&own).1, "border-radius:36pt");
    assert_eq!(css(&object("star5", &[], 0)).1, "");
    /* A cropped and a turned one are cut by the frame around the `<img>`. */
    let mut framed = object("ellipse", &[], 19_050);
    let html = |object: &InlineObject| {
        let doc = DocumentTree::from_blocks([Block::Paragraph(Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![object.clone()],
            ..Paragraph::default()
        })]);
        crate::html::to_clipboard_html(&[doc.blocks[0].clone()], &doc).html
    };
    let mut set = |crop: i32, rotation: i32| {
        if let InlineKind::Image { framing, .. } = &mut framed.kind {
            framing.crop.left = crop;
            framing.rotation = rotation;
        }
        html(&framed)
    };
    let cropped = set(25_000, 0);
    assert!(
        cropped.contains("overflow:hidden;border-radius:50%\""),
        "{cropped}"
    );
    assert!(
        cropped.contains("solid #000000;border-radius:50%\""),
        "{cropped}"
    );
    let turned = set(0, 5_400_000);
    assert!(
        turned.contains("overflow:hidden;border-radius:50%;transform:"),
        "{turned}"
    );
    assert!(!turned.contains("solid #000000;border-radius"), "{turned}");
}

#[test]
fn a_copy_and_its_paste_elsewhere_say_so() {
    let float = beside(
        WrapKind::Square,
        HRelativeFrom::Column,
        FloatOffset::Align(FloatAlign::Right),
    );
    let mut object = picture(Some(float), None);
    let doc = |object: &InlineObject| {
        DocumentTree::from_blocks([Block::Paragraph(Paragraph {
            text: "\u{FFFC}text".into(),
            inline_objects: vec![object.clone()],
            ..Paragraph::default()
        })])
    };
    let html =
        |doc: &DocumentTree| crate::html::to_clipboard_html(&[doc.blocks[0].clone()], doc).html;
    let said = html(&doc(&object));
    assert!(
        said.contains(" align=\"right\" style=\"float:right;"),
        "{said}"
    );
    /* One in a frame of its own: the frame stands there. */
    if let InlineKind::Image { framing, .. } = &mut object.kind {
        framing.rotation = 5_400_000;
    }
    let said = html(&doc(&object));
    assert!(
        said.contains("<span style=\"display:inline-block;float:right;"),
        "{said}"
    );
    assert!(!said.contains("align="), "{said}");
}
