//! Issue #1089 — what other programs are told about a picture.

use super::picture_place;
use crate::{
    Block, DocumentTree, FloatAlign, FloatAnchor, FloatOffset, HPosition, HRelativeFrom,
    InlineKind, InlineObject, Paragraph, WrapKind, WrapText,
};

const INCH: i64 = 914_400;

/// A picture two inches wide.
fn picture(anchor: Option<FloatAnchor>, look: Option<&str>) -> InlineObject {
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
        source_xml: look.map(|look| {
            format!("<w:drawing><pic:spPr bwMode=\"auto\">{look}</pic:spPr></w:drawing>").into()
        }),
        drawing: None,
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
    let border = |line: &str| css(&picture(None, Some(line))).1;
    let red = "<a:solidFill><a:srgbClr val=\"C00000\"/></a:solidFill>";
    assert_eq!(
        border(&format!("<a:ln w=\"19050\">{red}</a:ln>")),
        "border:2px solid #c00000"
    );
    assert_eq!(
        border(&format!(
            "<a:ln w=\"38100\" cap=\"sq\">{red}<a:prstDash val=\"lgDash\"/></a:ln>"
        )),
        "border:4px dashed #c00000"
    );
    assert_eq!(
        border(&format!(
            "<a:ln w=\"57150\" cmpd=\"thickThin\">{red}</a:ln>"
        )),
        "border:6px double #c00000"
    );
    /* A colour of the theme; none; a line that is not the picture's. */
    let theme = "<a:ln><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill></a:ln>";
    assert_eq!(border(theme), "border:1px solid #000000");
    assert_eq!(border("<a:ln><a:noFill/></a:ln>"), "");
    assert_eq!(border("<a:ln w=\"9525\"/><a:effectLst/>"), "");
    assert_eq!(border("<a:lnRef idx=\"1\"></a:lnRef>"), "");
    /* The border of a picture in a group is not the group's. */
    let mut group = picture(None, Some(&format!("<a:ln w=\"19050\">{red}</a:ln>")));
    if let InlineKind::Image { rel_id, .. } = &mut group.kind {
        rel_id.clear();
    }
    assert_eq!(css(&group), (None, String::new()));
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
