//! Issues #853 / #869 / #137 - what an edit of a picture changes in its
//! `<w:drawing>`: the crop, the turn and the mirror, the text wrap, and "in
//! line with text" against floating. Every other byte stays, and what comes
//! out reads back as the edited picture.

use super::drawing::scan_drawing;
use super::drawing_patch::patch_drawing;
use super::drawing_patch::tests::{ANCHOR, EFFECT, drawing, object, resize};
use super::wp_anchor::same_placement;
use engine::{
    FloatAnchor, FloatOffset, ImageCrop, ImageFraming, InlineKind, InlineObject, WrapKind,
};

const INLINE: &str = concat!(
    r#"<wp:inline distT="0" distB="0" distL="0" distR="0" wp14:anchorId="1A2B3C4D" "#,
    r#"wp14:editId="50D07946">"#
);

fn framing_of(obj: &InlineObject) -> ImageFraming {
    match &obj.kind {
        InlineKind::Image { framing, .. } => *framing,
        _ => unreachable!("a picture"),
    }
}

fn frame(obj: &mut InlineObject, change: impl FnOnce(&mut ImageFraming)) {
    if let InlineKind::Image { framing, .. } = &mut obj.kind {
        change(framing);
    }
}

/// `src` patched to say what `obj` says, checked by reading it back.
#[track_caller]
fn patched(obj: &InlineObject, src: &str) -> String {
    let out = patch_drawing(obj, src.as_bytes()).expect("a patch");
    let scan = scan_drawing(out.as_bytes());
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        framing,
        ..
    } = &obj.kind
    else {
        unreachable!("a picture")
    };
    assert_eq!(
        scan.image_fields(),
        (rel_id.clone(), *width_emu, *height_emu),
        "{out}"
    );
    assert_eq!(scan.framing, *framing, "{out}");
    assert!(
        same_placement(scan.anchor.as_deref(), obj.anchor.as_deref()),
        "{:?} is not {:?} in {out}",
        scan.anchor,
        obj.anchor
    );
    out
}

/// The crop is written into the `<a:srcRect>` that is there; an edge that is
/// whole again leaves it, and the picture's outline, alternative text and
/// extension data keep their bytes.
#[test]
fn a_crop_changes_only_its_edges() {
    let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
    let mut obj = object(&src);
    frame(&mut obj, |f| {
        f.crop = ImageCrop {
            left: 25_000,
            top: 10_000,
            right: 0,
            bottom: -5_000,
        }
    });
    let got = patched(&obj, &src);
    assert_eq!(
        got,
        src.replace(
            r#"<a:srcRect l="25000" r="12500"/>"#,
            r#"<a:srcRect l="25000" t="10000" b="-5000"/>"#
        )
    );
    /* The whole picture again: the element stays, as Word leaves it. */
    frame(&mut obj, |f| f.crop = ImageCrop::default());
    assert_eq!(
        patched(&obj, &src),
        src.replace(r#"<a:srcRect l="25000" r="12500"/>"#, "<a:srcRect/>")
    );
}

/// A picture nobody cropped may have no `<a:srcRect>` at all: it comes right
/// behind the blip, whatever the blip holds.
#[test]
fn a_first_crop_adds_the_element_behind_the_blip() {
    let src =
        drawing(ANCHOR, "</wp:anchor>", EFFECT).replace(r#"<a:srcRect l="25000" r="12500"/>"#, "");
    let mut obj = object(&src);
    frame(&mut obj, |f| f.crop.left = 33_333);
    assert_eq!(
        patched(&obj, &src),
        src.replace(
            "</a:blip><a:stretch>",
            r#"</a:blip><a:srcRect l="33333"/><a:stretch>"#
        )
    );
}

/// ISO 29500 Strict spells the edges with a percent sign; so does the patch.
#[test]
fn a_strict_percentage_stays_one() {
    let src = drawing(ANCHOR, "</wp:anchor>", EFFECT).replace(
        r#"<a:srcRect l="25000" r="12500"/>"#,
        r#"<a:srcRect l="25%" r="12.5%"/>"#,
    );
    let mut obj = object(&src);
    assert_eq!(framing_of(&obj).crop.right, 12_500);
    frame(&mut obj, |f| f.crop.bottom = 33_333);
    assert_eq!(
        patched(&obj, &src),
        src.replace(r#"r="12.5%"/>"#, r#"r="12.5%" b="33.333%"/>"#)
    );
}

/// The turn and the mirror are attributes of the picture's own transform. The
/// bounding box of the new turn goes into `<wp:effectExtent>`, on top of what
/// an effect had there (-19050 at the bottom, 19050 at the right).
#[test]
fn a_turn_and_a_mirror_change_the_transform_and_the_effect_extent() {
    let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
    let mut obj = object(&src);
    /* Upright again, mirrored the other way: 2 x 1 in need no extra room. */
    frame(&mut obj, |f| {
        (f.rotation, f.flip_h, f.flip_v) = (0, false, true);
    });
    assert_eq!(
        patched(&obj, &src),
        src.replace(
            r#"<a:xfrm rot="5400000" flipH="1">"#,
            r#"<a:xfrm flipV="1">"#
        )
        .replace(
            r#"l="0" t="457200" r="19050" b="438150""#,
            r#"l="0" t="0" r="19050" b="0""#
        )
    );
    /* On its other side: the same box, so the extent does not move. */
    frame(&mut obj, |f| {
        (f.rotation, f.flip_h, f.flip_v) = (16_200_000, true, false);
    });
    assert_eq!(
        patched(&obj, &src),
        src.replace(r#"rot="5400000""#, r#"rot="16200000""#)
    );
}

/// Word leaves the effect extent of a floating picture at 0 when the picture
/// lies on its side. The next turn says what it needs.
#[test]
fn a_new_turn_does_not_inherit_a_missing_effect_extent() {
    let zero = r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#;
    let src = drawing(ANCHOR, "</wp:anchor>", zero);
    let mut obj = object(&src);
    frame(&mut obj, |f| f.rotation = 1_800_000);
    let (h, v) = framing_of(&obj).effect_extent_emu(1_828_800, 914_400);
    assert!(h > 0 && v > 0);
    assert_eq!(
        patched(&obj, &src),
        src.replace(r#"rot="5400000""#, r#"rot="1800000""#).replace(
            zero,
            &format!(r#"<wp:effectExtent l="{h}" t="{v}" r="{h}" b="{v}"/>"#)
        )
    );
    /* No such element: it stands right behind the extent. */
    let src = drawing(ANCHOR, "</wp:anchor>", "");
    let mut obj = object(&src);
    frame(&mut obj, |f| f.rotation = 1_800_000);
    assert_eq!(
        patched(&obj, &src),
        src.replace(r#"rot="5400000""#, r#"rot="1800000""#).replace(
            r#"<wp:wrapSquare"#,
            &format!(r#"<wp:effectExtent l="{h}" t="{v}" r="{h}" b="{v}"/><wp:wrapSquare"#)
        )
    );
}

/// A picture without a transform of its own gets one; `<pic:spPr/>` is opened
/// up for it.
#[test]
fn a_first_turn_adds_the_transform() {
    let whole = drawing(INLINE, "</wp:inline>", "");
    let (a, b) = (
        whole.find("<a:xfrm").expect("transform"),
        whole.find("</a:xfrm>").expect("its end") + "</a:xfrm>".len(),
    );
    let src = format!("{}{}", &whole[..a], &whole[b..]);
    let mut obj = object(&src);
    frame(&mut obj, |f| f.flip_h = true);
    let transform =
        r#"<a:xfrm flipH="1"><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm>"#;
    assert_eq!(
        patched(&obj, &src),
        src.replace("<pic:spPr>", &format!("<pic:spPr>{transform}"))
    );
    let (a, b) = (
        src.find("<pic:spPr>").expect("properties"),
        src.find("</pic:spPr>").expect("their end") + "</pic:spPr>".len(),
    );
    let bare = format!("{}<pic:spPr bwMode=\"auto\" />{}", &src[..a], &src[b..]);
    assert_eq!(
        patched(&obj, &bare),
        bare.replace(
            "<pic:spPr bwMode=\"auto\" />",
            &format!("<pic:spPr bwMode=\"auto\">{transform}</pic:spPr>")
        )
    );
}

/// The size of a turned frame is told from its bounding box by the picture's
/// own extent: with a new turn the two are written equal, or the next reader
/// takes the one for the other.
#[test]
fn a_new_turn_makes_the_two_extents_agree() {
    let src = drawing(INLINE, "</wp:inline>", "")
        .replace(r#"rot="5400000" "#, "")
        .replace(
            r#"<a:ext cx="1828800" cy="914400"/>"#,
            r#"<a:ext cx="914400" cy="1828800"/>"#,
        );
    let mut obj = object(&src);
    frame(&mut obj, |f| f.rotation = 5_400_000);
    let got = patched(&obj, &src);
    assert!(
        got.contains(r#"<wp:extent cx="1828800" cy="914400"/>"#),
        "{got}"
    );
    assert!(
        got.contains(r#"<a:ext cx="1828800" cy="914400"/>"#),
        "{got}"
    );
}

/// A producer that writes the bounding box as the extent gets the box of the
/// new turn, and the plain size when the picture stands upright.
#[test]
fn a_bounding_box_extent_follows_the_turn() {
    let src = drawing(INLINE, "</wp:inline>", "").replacen(
        r#"<wp:extent cx="1828800" cy="914400"/>"#,
        r#"<wp:extent cx="914400" cy="1828800"/>"#,
        1,
    );
    let mut obj = object(&src);
    frame(&mut obj, |f| f.rotation = 0);
    let got = patched(&obj, &src);
    assert!(
        got.contains(r#"<wp:extent cx="1828800" cy="914400"/>"#),
        "{got}"
    );
}

/// Issue #869 - a new wrap is one element and one attribute.
#[test]
fn a_wrap_change_replaces_the_wrap_element() {
    let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
    let mut obj = object(&src);
    let a = obj.anchor.as_mut().expect("anchor");
    (a.wrap, a.behind_doc, a.wrap_xml) = (WrapKind::None, true, None);
    let got = patched(&obj, &src);
    assert_eq!(
        got,
        src.replace(r#"<wp:wrapSquare wrapText="bothSides"/>"#, "<wp:wrapNone/>")
            .replace(r#"behindDoc="0""#, r#"behindDoc="1""#)
    );
    /* Tight: a polygon is required, Word's own first one is the frame. */
    let a = obj.anchor.as_mut().expect("anchor");
    (a.wrap, a.behind_doc) = (WrapKind::Tight, false);
    let got = patched(&obj, &src);
    assert!(
        got.contains(r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="0">"#),
        "{got}"
    );
    /* What was edited back is the source again. */
    let a = obj.anchor.as_mut().expect("anchor");
    a.wrap = WrapKind::Square;
    assert_eq!(patched(&obj, &src), src);
}

/// Word keeps a position relative to the page size in a wrapper of its own,
/// a plain offset beside it. A drag replaces the wrapper.
#[test]
fn a_drag_replaces_a_wrapped_relative_position() {
    let relative = concat!(
        r#"<mc:AlternateContent><mc:Choice Requires="wp14"><wp:positionH relativeFrom="page">"#,
        r#"<wp14:pctPosHOffset>50000</wp14:pctPosHOffset></wp:positionH></mc:Choice><mc:Fallback>"#,
        r#"<wp:positionH relativeFrom="page"><wp:posOffset>99</wp:posOffset></wp:positionH>"#,
        r#"</mc:Fallback></mc:AlternateContent>"#
    );
    let anchor = ANCHOR.replace(
        r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>"#,
        relative,
    );
    let src = drawing(&anchor, "</wp:anchor>", EFFECT);
    let mut obj = object(&src);
    let a = obj.anchor.as_mut().expect("anchor");
    assert_eq!(a.position_h.offset, FloatOffset::PercentMilli(50_000));
    a.position_h.offset = FloatOffset::Emu(12);
    assert_eq!(
        patched(&obj, &src),
        src.replace(
            relative,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>12</wp:posOffset></wp:positionH>"#
        )
    );
}

/// Issue #137 - an in-line picture made floating: the placement element is
/// another one, the picture in it keeps its bytes, and so do the attributes
/// the placement does not own.
#[test]
fn in_line_becomes_floating() {
    let src = drawing(INLINE, "</wp:inline>", EFFECT);
    let src = src.replace(r#"<wp:wrapSquare wrapText="bothSides"/>"#, "");
    let mut obj = object(&src);
    assert!(obj.anchor.is_none());
    let mut anchor = FloatAnchor {
        dist_left_emu: 114_300,
        dist_right_emu: 114_300,
        wrap: WrapKind::Square,
        doc_pr_xml: Some(
            r#"<wp:docPr id="7" name="Picture 7" descr="a red &gt; blue sample"/>"#.into(),
        ),
        ..FloatAnchor::default()
    };
    anchor.position_h.offset = FloatOffset::Emu(1_000);
    anchor.position_v.offset = FloatOffset::Emu(-2_000);
    obj.anchor = Some(Box::new(anchor));
    let got = patched(&obj, &src);
    let want = src
        .replace(
            INLINE,
            concat!(
                r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" "#,
                r#"relativeHeight="251658240" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1" "#,
                r#"wp14:anchorId="1A2B3C4D" wp14:editId="50D07946"><wp:simplePos x="0" y="0"/>"#,
                r#"<wp:positionH relativeFrom="column"><wp:posOffset>1000</wp:posOffset></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>-2000</wp:posOffset></wp:positionV>"#
            ),
        )
        .replace(
            "<wp:docPr ",
            r#"<wp:wrapSquare wrapText="bothSides"/><wp:docPr "#,
        )
        .replace("</wp:inline>", "</wp:anchor>");
    assert_eq!(got, want);
}

/// ... and back: everything only an anchor has goes.
#[test]
fn floating_becomes_in_line() {
    let relative = concat!(
        r#"<wp14:sizeRelH relativeFrom="margin"><wp14:pctWidth>0</wp14:pctWidth></wp14:sizeRelH>"#,
        r#"<wp14:sizeRelV relativeFrom="margin"><wp14:pctHeight>0</wp14:pctHeight></wp14:sizeRelV>"#
    );
    let src = drawing(ANCHOR, &format!("{relative}</wp:anchor>"), EFFECT);
    let mut obj = object(&src);
    obj.anchor = None;
    let got = patched(&obj, &src);
    let want = src
        .replace(
            ANCHOR,
            r#"<wp:inline distT="0" distB="0" distL="0" distR="0" wp14:anchorId="1A2B3C4D">"#,
        )
        .replace(r#"<wp:wrapSquare wrapText="bothSides"/>"#, "")
        .replace(relative, "")
        .replace("</wp:anchor>", "</wp:inline>");
    assert_eq!(got, want);
    /* A size and a crop in the same save. */
    resize(&mut obj, 914_400, 457_200);
    frame(&mut obj, |f| f.crop = ImageCrop::default());
    let got = patched(&obj, &src);
    assert!(got.contains("<a:srcRect/>"), "{got}");
    assert!(got.contains(r#"descr="a red &gt; blue sample""#), "{got}");
}
