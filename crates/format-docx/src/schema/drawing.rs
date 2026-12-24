//! Issue #119 — run-level drawing objects, scanned from their verbatim
//! source element.
//!
//! A run can carry one of four object elements: `<w:drawing>` (DrawingML:
//! a picture, a shape, a text box, a chart, SmartArt), `<mc:AlternateContent>`
//! (a DrawingML choice plus its VML fallback), `<w:pict>` (VML: a legacy
//! picture, a `<v:textbox>`, Word's horizontal rule) or `<w:object>` (an
//! embedded OLE object with a VML preview). The reader used to walk the
//! DrawingML subtree inline in `parts::document`'s state machine and keep
//! only what the typed model represents — a picture's blip + extent (+
//! anchor) — so a text box, shape or VML object left NOTHING behind and an
//! edited paragraph regenerated without it (7 drawings lost on
//! `shapes-with-text.docx`).
//!
//! Now the reader captures the whole element ([`capture_subtree`]) and
//! [`scan_drawing`] lifts the modeled facts out of the bytes; the bytes
//! ride `InlineObject::source_xml`. The `.docx` writer runs the SAME scan
//! on those bytes at save time and re-emits them verbatim while the model
//! still agrees with them (a *verified* passthrough — the object was not
//! resized, moved or re-wrapped). Issue #191 — a resized or dragged picture's
//! bytes are patched ([`super::drawing_patch`]); any other change, such as a
//! new wrap mode, regenerates the picture from the typed fields. An object
//! with no picture (`rel_id` empty) has no regeneration path and is always
//! written from its bytes, so the text box / shape / OLE object survives every
//! edit around it. This is the ground issue #83 (text-box stories) builds on:
//! the emitter is general — whatever the model does not fully represent stays
//! in the preserved subtree.

use engine::{FloatAnchor, ImageCrop, ImageFraming};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::ct_rpr::attr_val;
use super::grab_bag::slice_fragment;
use super::measure::{
    EMU_COORD, EMU_EXTENT, attr_angle, attr_crop_edge, attr_emu, attr_vml_crop_edge,
    css_length_emu, vml_angle,
};
use super::wp_anchor::{
    AnchorAxis, AnchorOffsetKind, anchor_from_start_tag, apply_wrap_fragment, h_relative_from,
    is_wrap_element, on_off, parse_offset, v_relative_from, wrap_kind_of,
};

/// EMU per point (ECMA-376 §20.1.2.1: 914 400 EMU per inch, 72 pt per
/// inch).
const EMU_PER_PT: f64 = 12_700.0;

/// The modeled facts of one run-level object element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrawingScan {
    /// `<a:blip r:embed>` of the drawing's OWN picture (a text box's
    /// inner story is skipped), or the VML `<v:imagedata r:id>`. `None`
    /// for a shape / text box / chart / OLE object without a preview —
    /// the object then has no typed regeneration.
    pub rel_id: Option<String>,
    /// `<wp:extent cx>` in EMU, or the VML `style` width. `None` when the
    /// element declares no size.
    pub cx: Option<i64>,
    /// `<wp:extent cy>` in EMU, or the VML `style` height.
    pub cy: Option<i64>,
    /// `<wp:anchor>` placement (typed, wrap + docPr verbatim inside);
    /// `None` for `<wp:inline>` and for VML.
    pub anchor: Option<Box<FloatAnchor>>,
    /// `true` when the fragment holds a DrawingML `<w:drawing>` (possibly
    /// inside an `<mc:Choice>`); `false` for VML-only markup.
    pub drawing_ml: bool,
    /// Issue #191 — the picture's crop (`<a:srcRect>`), rotation and flips
    /// (its `<a:xfrm>`), or their VML twins. The default for an object with
    /// no picture and for one inside a group (whose extent is the GROUP's:
    /// the picture's own frame is not modelled).
    pub framing: ImageFraming,
    /// Issue #191 — `<wp:extent>` spells the turned frame's BOUNDING box, not
    /// the frame ([`settle_rotated_extent`]); [`Self::cx`] / [`Self::cy`] are
    /// the frame's.
    pub extent_is_bounds: bool,
}

impl DrawingScan {
    /// `(rel_id, cx, cy)` as the typed `InlineKind::Image` carries them:
    /// an object without a picture gets an empty `rel_id`, an object
    /// without a declared size a 0×0 extent (layout reserves nothing).
    pub fn image_fields(&self) -> (String, i64, i64) {
        (
            self.rel_id.clone().unwrap_or_default(),
            self.cx.unwrap_or(0),
            self.cy.unwrap_or(0),
        )
    }
}

/// Scan one run-level object element (`<w:drawing>`, `<mc:AlternateContent>`,
/// `<w:pict>`, `<w:object>`) for the facts the typed model carries. Never
/// fails: an unparseable fragment scans as "no picture, no size" and is
/// preserved opaquely.
///
/// Issue #351 — an `<mc:AlternateContent>` scans only the branch a
/// consumer selects (`schema::mce::select_branch`: the first choice whose
/// `Requires` the reader understands, else the fallback). The decision is
/// made from the fragment's own bytes, so the writer's verified re-scan of
/// the same bytes agrees with the reader.
pub fn scan_drawing(fragment: &[u8]) -> DrawingScan {
    if fragment.starts_with(b"<mc:AlternateContent") {
        return super::mce::selected_content(fragment)
            .map(scan_element)
            .unwrap_or_default();
    }
    scan_element(fragment)
}

/// [`scan_drawing`] of one element (never an `AlternateContent`).
fn scan_element(fragment: &[u8]) -> DrawingScan {
    let mut out = DrawingScan::default();
    let mut reader = Reader::from_reader(fragment);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut prev_pos: usize = 0;
    /* The first `<w:drawing>` is THE object (the `mc:Choice` in an
    AlternateContent); everything after its end tag — the `mc:Fallback`
    duplicate — is ignored. */
    let mut in_drawing = false;
    let mut drawing_done = false;
    let mut in_anchor = false;
    let mut axis: Option<AnchorAxis> = None;
    let mut offset: Option<(AnchorOffsetKind, String)> = None;
    /* VML sizing applies only when no DrawingML object was found. */
    let mut vml_seen = false;
    let mut vml_absolute = false;
    let mut vml_style = None;
    let mut vml_wrap = engine::WrapKind::None;
    let mut pic = PicFrame::default();

    while let Ok(ev) = reader.read_event_into(&mut buf) {
        let pos = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                let name = e.name();
                let n = name.as_ref();
                match n {
                    /* A text box's story and the VML fallback are not
                    facts about THIS object — skip them whole so an inner
                    picture cannot masquerade as the object's blip. */
                    b"w:txbxContent" | b"mc:Fallback" => {
                        let end_tag = e.to_end().into_owned();
                        let mut skip = Vec::new();
                        if reader.read_to_end_into(end_tag.name(), &mut skip).is_err() {
                            break;
                        }
                    }
                    b"w:drawing" if !in_drawing && !drawing_done => {
                        in_drawing = true;
                        out.drawing_ml = true;
                    }
                    b"wp:anchor" if in_drawing => {
                        in_anchor = true;
                        out.anchor = Some(Box::new(anchor_from_start_tag(&e)));
                    }
                    b"wp:positionH" if in_anchor => {
                        axis = Some(AnchorAxis::H);
                        if let Some(a) = out.anchor.as_mut() {
                            a.position_h.relative_from =
                                h_relative_from(attr_val(&e, b"relativeFrom").as_deref());
                        }
                    }
                    b"wp:positionV" if in_anchor => {
                        axis = Some(AnchorAxis::V);
                        if let Some(a) = out.anchor.as_mut() {
                            a.position_v.relative_from =
                                v_relative_from(attr_val(&e, b"relativeFrom").as_deref());
                        }
                    }
                    b"wp:posOffset" if axis.is_some() => {
                        offset = Some((AnchorOffsetKind::PosOffset, String::new()));
                    }
                    b"wp:align" if axis.is_some() => {
                        offset = Some((AnchorOffsetKind::Align, String::new()));
                    }
                    b"wp14:pctPosHOffset" | b"wp14:pctPosVOffset" if axis.is_some() => {
                        offset = Some((AnchorOffsetKind::Percent, String::new()));
                    }
                    n if in_anchor && is_wrap_element(n) => {
                        let end_tag = e.to_end().into_owned();
                        let mut skip = Vec::new();
                        if reader.read_to_end_into(end_tag.name(), &mut skip).is_err() {
                            break;
                        }
                        let end = reader.buffer_position() as usize;
                        if let Some(a) = out.anchor.as_mut() {
                            a.wrap = wrap_kind_of(n).unwrap_or_default();
                            a.wrap_xml = slice_fragment(fragment, prev_pos, end)
                                .and_then(|f| String::from_utf8(f).ok());
                            apply_wrap_fragment(a);
                        }
                    }
                    b"wp:docPr" if in_anchor => {
                        let end_tag = e.to_end().into_owned();
                        let mut skip = Vec::new();
                        if reader.read_to_end_into(end_tag.name(), &mut skip).is_err() {
                            break;
                        }
                        let end = reader.buffer_position() as usize;
                        if let Some(a) = out.anchor.as_mut() {
                            a.doc_pr_xml = slice_fragment(fragment, prev_pos, end)
                                .and_then(|f| String::from_utf8(f).ok());
                        }
                    }
                    b"wp:extent" if in_drawing => apply_extent(&e, &mut out),
                    b"a:blip" if in_drawing && out.rel_id.is_none() => {
                        out.rel_id = attr_val(&e, b"r:embed");
                    }
                    n if in_drawing && pic.reads(n) => pic.start(&e, &mut out),
                    n if !in_drawing && !drawing_done && is_vml_shape(n) && !vml_seen => {
                        vml_seen = true;
                        pic.grouped = n == b"v:group";
                        apply_vml_style(&e, &mut out, &mut vml_absolute);
                        vml_style = attr_val(&e, b"style");
                    }
                    b"v:imagedata" if !in_drawing && !drawing_done && out.rel_id.is_none() => {
                        apply_vml_imagedata(&e, &mut out);
                    }
                    b"a:lum" if in_drawing => pic.lum(&e, &mut out),
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                let n = name.as_ref();
                match n {
                    b"wp:extent" if in_drawing => apply_extent(&e, &mut out),
                    b"a:blip" if in_drawing && out.rel_id.is_none() => {
                        out.rel_id = attr_val(&e, b"r:embed");
                    }
                    n if in_drawing && pic.reads(n) => pic.empty(&e, &mut out),
                    b"wp:simplePos" if in_anchor => {
                        /* Issue #407 — `ST_Coordinate` through the EMU
                        reader (unusable → 0, reported; clamped ±22 in). */
                        if let Some(a) = out.anchor.as_mut() {
                            a.simple_pos_x_emu = attr_emu(&e, b"x", EMU_COORD).unwrap_or(0);
                            a.simple_pos_y_emu = attr_emu(&e, b"y", EMU_COORD).unwrap_or(0);
                        }
                    }
                    n if in_anchor && is_wrap_element(n) => {
                        if let Some(a) = out.anchor.as_mut() {
                            a.wrap = wrap_kind_of(n).unwrap_or_default();
                            a.wrap_xml = slice_fragment(fragment, prev_pos, pos)
                                .and_then(|f| String::from_utf8(f).ok());
                            apply_wrap_fragment(a);
                        }
                    }
                    b"wp:docPr" if in_anchor => {
                        if let Some(a) = out.anchor.as_mut() {
                            a.doc_pr_xml = slice_fragment(fragment, prev_pos, pos)
                                .and_then(|f| String::from_utf8(f).ok());
                        }
                    }
                    n if !in_drawing && !drawing_done && is_vml_shape(n) && !vml_seen => {
                        vml_seen = true;
                        apply_vml_style(&e, &mut out, &mut vml_absolute);
                    }
                    b"v:imagedata" if !in_drawing && !drawing_done && out.rel_id.is_none() => {
                        apply_vml_imagedata(&e, &mut out);
                    }
                    b"a:lum" if in_drawing => pic.lum(&e, &mut out),
                    b"w10:wrap" if !in_drawing && !drawing_done => {
                        vml_wrap = match attr_val(&e, b"type").as_deref() {
                            Some("square") => engine::WrapKind::Square,
                            Some("tight") => engine::WrapKind::Tight,
                            Some("through") => engine::WrapKind::Through,
                            Some("topAndBottom") => engine::WrapKind::TopAndBottom,
                            _ => engine::WrapKind::None,
                        };
                    }
                    _ => {}
                }
            }
            Event::Text(t) => {
                if let Some((_, text)) = offset.as_mut()
                    && let Ok(s) = t.unescape()
                {
                    text.push_str(&s);
                }
            }
            Event::End(e) => {
                let name = e.name();
                match name.as_ref() {
                    b"wp:posOffset"
                    | b"wp:align"
                    | b"wp14:pctPosHOffset"
                    | b"wp14:pctPosVOffset" => {
                        if let (Some((kind, text)), Some(ax), Some(a)) =
                            (offset.take(), axis, out.anchor.as_mut())
                            && let Some(o) = parse_offset(kind, &text)
                        {
                            match ax {
                                AnchorAxis::H => a.position_h.offset = o,
                                AnchorAxis::V => a.position_v.offset = o,
                            }
                        }
                    }
                    b"wp:positionH" | b"wp:positionV" => axis = None,
                    b"wp:anchor" => in_anchor = false,
                    b"w:drawing" if in_drawing => {
                        in_drawing = false;
                        drawing_done = true;
                    }
                    n if in_drawing => pic.end(n),
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        prev_pos = reader.buffer_position() as usize;
        buf.clear();
    }
    if !out.drawing_ml && vml_absolute {
        match vml_style.filter(|_| out.rel_id.is_some() && !pic.grouped) {
            /* Issue #934 — a picture (Word's picture watermark) stands where
            its style says. */
            Some(style) => {
                let mut a = crate::parts::page_vml::picture_anchor(&style);
                a.wrap = vml_wrap;
                out.anchor = Some(Box::new(a));
            }
            /* Any other absolutely positioned VML shape floats; the inline
            model has no placement for it, so it reserves no space rather
            than pushing the line apart. Its bytes still ride the object. */
            None => {
                out.cx = Some(0);
                out.cy = Some(0);
            }
        }
    }
    if out.rel_id.is_none() || pic.grouped {
        out.framing = ImageFraming::default();
    }
    settle_rotated_extent(&mut out, pic.ext);
    out
}

/// Issue #191 — the walk's place inside the drawing's own `<pic:pic>`: its
/// crop is the `<a:srcRect>` of its `<pic:blipFill>`, its rotation and flips
/// the attributes of its `<a:xfrm>`, its frame that transform's `<a:ext>`
/// (the name `<a:ext>` is also an `<a:extLst>` entry's, so only inside the
/// transform).
#[derive(Default)]
struct PicFrame {
    /// A group, canvas or shape was opened: the pictures inside are framed
    /// by it, not by the drawing's extent.
    grouped: bool,
    in_pic: bool,
    /// The first picture is the object ([`DrawingScan::rel_id`]'s rule).
    done: bool,
    in_xfrm: bool,
    crop_read: bool,
    xfrm_read: bool,
    ext: Option<(i64, i64)>,
}

impl PicFrame {
    /// The elements [`Self::start`] / [`Self::empty`] take.
    fn reads(&self, qname: &[u8]) -> bool {
        match qname {
            b"wpg:wgp" | b"wpg:grpSp" | b"wpc:wpc" | b"wps:wsp" | b"lc:lockedCanvas"
            | b"pic:pic" => true,
            b"a:srcRect" => self.in_pic && !self.crop_read,
            b"a:xfrm" => self.in_pic && !self.xfrm_read,
            b"a:ext" => self.in_xfrm && self.ext.is_none(),
            _ => false,
        }
    }

    fn start(&mut self, e: &BytesStart, out: &mut DrawingScan) {
        match e.name().as_ref() {
            b"pic:pic" => self.in_pic = !self.grouped && !self.done,
            b"a:xfrm" => {
                self.in_xfrm = true;
                self.read(e, out);
            }
            b"a:srcRect" | b"a:ext" => self.read(e, out),
            _ => self.grouped = true,
        }
    }

    /// A self-closing element: read, but nothing opens.
    fn empty(&mut self, e: &BytesStart, out: &mut DrawingScan) {
        if matches!(e.name().as_ref(), b"a:srcRect" | b"a:xfrm" | b"a:ext") {
            self.read(e, out);
        }
    }

    fn end(&mut self, qname: &[u8]) {
        match qname {
            b"pic:pic" => {
                self.done |= self.in_pic;
                self.in_pic = false;
            }
            b"a:xfrm" => self.in_xfrm = false,
            _ => {}
        }
    }

    /// Issue #934 — `<a:lum bright="70000" contrast="-70000"/>` in the
    /// picture's `<a:blip>`: the DrawingML spelling of Word's washout.
    fn lum(&self, e: &BytesStart, out: &mut DrawingScan) {
        let near = |name: &[u8], want: i64| {
            attr_val(e, name)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .is_some_and(|v| (v - want).abs() <= 1_000)
        };
        if self.in_pic {
            out.framing.washout = near(b"bright", 70_000) && near(b"contrast", -70_000);
        }
    }

    fn read(&mut self, e: &BytesStart, out: &mut DrawingScan) {
        match e.name().as_ref() {
            b"a:srcRect" => {
                self.crop_read = true;
                out.framing.crop = ImageCrop {
                    left: attr_crop_edge(e, b"l"),
                    top: attr_crop_edge(e, b"t"),
                    right: attr_crop_edge(e, b"r"),
                    bottom: attr_crop_edge(e, b"b"),
                };
            }
            b"a:xfrm" => {
                self.xfrm_read = true;
                out.framing.rotation = attr_angle(e, b"rot");
                out.framing.flip_h = on_off(attr_val(e, b"flipH"));
                out.framing.flip_v = on_off(attr_val(e, b"flipV"));
            }
            /* Only a rotated frame has a second opinion to settle. */
            b"a:ext" if out.framing.rotation != 0 => {
                self.ext = attr_emu(e, b"cx", EMU_EXTENT).zip(attr_emu(e, b"cy", EMU_EXTENT));
            }
            _ => {}
        }
    }
}

/// Issue #191 — which size a rotated picture's frame has. `<wp:extent>` is
/// "the size of the actual DrawingML object" (20.4.2.7), and Word writes the
/// UNROTATED frame there: the numbers of the picture's own `<a:ext>`. A
/// producer that spells the turned frame's bounding box instead is
/// recognised by `<a:ext>` (by definition the frame before its rotation)
/// turning into exactly that box, within 1 %: then `<a:ext>` is the size.
fn settle_rotated_extent(out: &mut DrawingScan, ext: Option<(i64, i64)>) {
    let (Some(cx), Some(cy), Some((w, h))) = (out.cx, out.cy, ext) else {
        return;
    };
    if out.framing.rotation == 0 || w <= 0 || h <= 0 {
        return;
    }
    let near = |a: i64, b: i64| (a - b).abs() <= b.abs() / 100;
    let (bw, bh) = out.framing.bounds_emu(w, h);
    if near(cx, bw) && near(cy, bh) && !(near(cx, w) && near(cy, h)) {
        (out.cx, out.cy) = (Some(w), Some(h));
        out.extent_is_bounds = true;
    }
}

/// Issue #191 — the VML picture `<v:imagedata>`: its relationship and crop.
fn apply_vml_imagedata(e: &BytesStart, out: &mut DrawingScan) {
    out.rel_id = attr_val(e, b"r:id");
    out.framing.crop = ImageCrop {
        left: attr_vml_crop_edge(e, b"cropleft"),
        top: attr_vml_crop_edge(e, b"croptop"),
        right: attr_vml_crop_edge(e, b"cropright"),
        bottom: attr_vml_crop_edge(e, b"cropbottom"),
    };
    /* Issue #934 — Word's washout: `gain="19661f" blacklevel="22938f"`
    (65 536ths, or plain fractions). Any other pair is not modelled. */
    let near = |name: &[u8], want: f32| {
        attr_val(e, name)
            .and_then(|v| match v.trim().strip_suffix('f') {
                Some(n) => n.parse::<f32>().ok().map(|n| n / 65_536.0),
                None => v.trim().parse::<f32>().ok(),
            })
            .is_some_and(|v| (v - want).abs() < 0.01)
    };
    out.framing.washout = near(b"gain", 0.3) && near(b"blacklevel", 0.35);
}

fn apply_extent(e: &BytesStart, out: &mut DrawingScan) {
    if out.cx.is_none() && out.cy.is_none() {
        /* Issue #358 — `cx` / `cy` are `ST_PositiveCoordinate`: a hostile
        extent never reaches layout as a negative or absurd size. Issue
        #407 — through the EMU reader: a negative / NaN / garbage extent is
        unusable (the object declares no size, reserving nothing) and an
        extent past Word's 22 in shape limit is clamped, both reported. */
        out.cx = attr_emu(e, b"cx", EMU_EXTENT);
        out.cy = attr_emu(e, b"cy", EMU_EXTENT);
    }
}

/// The VML shape elements whose `style` carries the object's size.
fn is_vml_shape(qname: &[u8]) -> bool {
    matches!(
        qname,
        b"v:shape" | b"v:rect" | b"v:oval" | b"v:roundrect" | b"v:line" | b"v:group" | b"v:image"
    )
}

/// Lift `width:` / `height:` (and `position:absolute`) out of a VML
/// `style` attribute (`"width:468pt;height:1.5pt"`). Units: pt, in, cm,
/// mm, px, emu; a bare number is points. Issue #407 — a non-finite or
/// negative size is unusable and an out-of-range one clamped, both
/// reported (`v:shape/@style width`). Issue #191 — and `rotation:` /
/// `flip:` (`x`, `y`, `xy`), which mirror and turn the shape like
/// DrawingML's `<a:xfrm>`.
fn apply_vml_style(e: &BytesStart, out: &mut DrawingScan, absolute: &mut bool) {
    let Some(style) = attr_val(e, b"style") else {
        return;
    };
    for decl in style.split(';') {
        let Some((key, value)) = decl.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "width" | "height" => {
                let len = vml_length_emu(value, || {
                    format!(
                        "{}/@style {key}",
                        String::from_utf8_lossy(e.name().as_ref())
                    )
                });
                if key == "width" {
                    out.cx = len;
                } else {
                    out.cy = len;
                }
            }
            "position" if value.eq_ignore_ascii_case("absolute") => *absolute = true,
            "rotation" => {
                out.framing.rotation = vml_angle(value, || {
                    format!(
                        "{}/@style rotation",
                        String::from_utf8_lossy(e.name().as_ref())
                    )
                });
            }
            "flip" => {
                let axes = value.to_ascii_lowercase();
                out.framing.flip_h = axes.contains('x');
                out.framing.flip_v = axes.contains('y');
            }
            _ => {}
        }
    }
}

/// A CSS-style VML size to EMU (a bare number is points), reported to
/// the reader as `attr` when unusable or clamped — issue #407: the old
/// `as i64` cast turned `NaN` into 0 and `inf` into `i64::MAX`.
pub(crate) fn vml_length_emu(value: &str, attr: impl FnOnce() -> String) -> Option<i64> {
    css_length_emu(value, EMU_PER_PT, EMU_EXTENT, attr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{FloatAlign, FloatOffset, HRelativeFrom, VRelativeFrom, WrapKind, WrapText};

    const PIC: &str = concat!(
        r#"<wp:cNvGraphicFramePr/><a:graphic>"#,
        r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
        r#"<pic:pic><pic:blipFill><a:blip r:embed="rId5"/></pic:blipFill></pic:pic>"#,
        r#"</a:graphicData></a:graphic>"#,
    );

    #[test]
    fn inline_picture_scans_blip_and_extent() {
        let xml = format!(
            r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="1" name="Picture 1"/>{PIC}</wp:inline></w:drawing>"#
        );
        let s = scan_drawing(xml.as_bytes());
        assert_eq!(s.rel_id.as_deref(), Some("rId5"));
        assert_eq!((s.cx, s.cy), (Some(914_400), Some(457_200)));
        assert!(s.anchor.is_none());
        assert!(s.drawing_ml);
        assert_eq!(s.image_fields(), ("rId5".into(), 914_400, 457_200));
    }

    #[test]
    fn anchored_picture_scans_the_typed_anchor_with_verbatim_wrap_and_docpr() {
        let wrap = r#"<wp:wrapTight wrapText="left"><wp:wrapPolygon edited="1"><wp:start x="0" y="0"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="10800" y="21600"/></wp:wrapPolygon></wp:wrapTight>"#;
        let doc_pr = r#"<wp:docPr id="7" name="Picture 7" descr="a float"><a:hlinkClick r:id="rId9"/></wp:docPr>"#;
        let xml = format!(
            concat!(
                r#"<w:drawing><wp:anchor distT="10" distB="20" distL="30" distR="40" simplePos="1" relativeHeight="3" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="0">"#,
                r#"<wp:simplePos x="100" y="200"/>"#,
                r#"<wp:positionH relativeFrom="margin"><wp:align>center</wp:align></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>1828800</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
                "{wrap}{doc_pr}{pic}</wp:anchor></w:drawing>"
            ),
            wrap = wrap,
            doc_pr = doc_pr,
            pic = PIC
        );
        let s = scan_drawing(xml.as_bytes());
        assert_eq!(s.rel_id.as_deref(), Some("rId5"));
        let a = s.anchor.as_deref().expect("anchor");
        assert!(a.behind_doc && a.simple_pos && !a.allow_overlap);
        assert_eq!((a.simple_pos_x_emu, a.simple_pos_y_emu), (100, 200));
        assert_eq!(a.relative_height, 3);
        assert_eq!(
            (
                a.dist_top_emu,
                a.dist_bottom_emu,
                a.dist_left_emu,
                a.dist_right_emu
            ),
            (10, 20, 30, 40)
        );
        assert_eq!(a.position_h.relative_from, HRelativeFrom::Margin);
        assert_eq!(a.position_h.offset, FloatOffset::Align(FloatAlign::Center));
        assert_eq!(a.position_v.relative_from, VRelativeFrom::Page);
        assert_eq!(a.position_v.offset, FloatOffset::Emu(1_828_800));
        assert_eq!(a.wrap, WrapKind::Tight);
        assert_eq!(a.wrap_text, WrapText::Left);
        assert_eq!(a.wrap_polygon.as_ref().map(Vec::len), Some(3));
        assert_eq!(a.wrap_xml.as_deref(), Some(wrap));
        assert_eq!(a.doc_pr_xml.as_deref(), Some(doc_pr));
    }

    /// A text box: the inner story's picture is NOT the object's blip, the
    /// extent is the box's. An `mc:AlternateContent` scans its choice and
    /// ignores the VML fallback.
    #[test]
    fn text_box_and_alternate_content_scan_the_choice_without_the_inner_story() {
        let xml = concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>"#,
            r#"<wp:inline><wp:extent cx="100" cy="200"/><wp:docPr id="1" name="Text Box 1"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:drawing><wp:inline><wp:extent cx="999" cy="999"/>"#,
            r#"<a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdInner"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"#,
            r#"</wp:inline></w:drawing></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp>"#,
            r#"</a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict><v:shape style="width:1pt;height:1pt"><v:imagedata r:id="rIdFallback"/></v:shape></w:pict></mc:Fallback>"#,
            r#"</mc:AlternateContent>"#,
        );
        let s = scan_drawing(xml.as_bytes());
        assert_eq!(s.rel_id, None, "the inner story's picture is not the box's");
        assert_eq!((s.cx, s.cy), (Some(100), Some(200)));
        assert!(s.anchor.is_none());
        assert!(s.drawing_ml);
        assert_eq!(s.image_fields(), (String::new(), 100, 200));
    }

    #[test]
    fn vml_picture_and_horizontal_rule_scan_style_sizes() {
        let pict = r##"<w:pict><v:shape id="_x0000_i1025" type="#_x0000_t75" style="width:2in;height:36pt"><v:imagedata r:id="rId8" o:title=""/></v:shape></w:pict>"##;
        let s = scan_drawing(pict.as_bytes());
        assert_eq!(s.rel_id.as_deref(), Some("rId8"));
        assert_eq!((s.cx, s.cy), (Some(1_828_800), Some(457_200)));
        assert!(!s.drawing_ml);
        let hr = r##"<w:pict><v:rect id="_x0000_i1026" style="width:0;height:1.5pt" o:hralign="center" o:hrstd="t" o:hr="t" fillcolor="#a0a0a0" stroked="f"/></w:pict>"##;
        let s = scan_drawing(hr.as_bytes());
        assert_eq!(s.rel_id, None);
        assert_eq!((s.cx, s.cy), (Some(0), Some(19_050)));
        /* Absolutely positioned VML reserves nothing. */
        let abs = r#"<w:pict><v:shape style="position:absolute;margin-left:10pt;width:100pt;height:50pt"><v:textbox/></v:shape></w:pict>"#;
        let s = scan_drawing(abs.as_bytes());
        assert_eq!((s.cx, s.cy), (Some(0), Some(0)));
        let ole = r#"<w:object w:dxaOrig="1440" w:dyaOrig="720"><v:shape style="width:72pt;height:36pt"><v:imagedata r:id="rId4"/></v:shape><o:OLEObject Type="Embed" r:id="rId5"/></w:object>"#;
        let s = scan_drawing(ole.as_bytes());
        assert_eq!(s.rel_id.as_deref(), Some("rId4"));
        assert_eq!((s.cx, s.cy), (Some(914_400), Some(457_200)));
    }

    #[test]
    fn vml_lengths_convert_to_emu() {
        let len = |v: &str| vml_length_emu(v, String::new);
        assert_eq!(len("72pt"), Some(914_400));
        assert_eq!(len("1in"), Some(914_400));
        assert_eq!(len("2.54cm"), Some(914_400));
        assert_eq!(len("25.4mm"), Some(914_400));
        assert_eq!(len("96px"), Some(914_400));
        assert_eq!(len("914400emu"), Some(914_400));
        assert_eq!(len("72"), Some(914_400), "a bare number is points");
        assert_eq!(len("0"), Some(0));
        assert_eq!(len("50%"), None);
        assert_eq!(len("x"), None);
        /* Issue #407 — NaN no longer becomes 0, inf no longer i64::MAX. */
        assert_eq!(len("NaN"), None);
        assert_eq!(len("infpt"), None);
        assert_eq!(len("-5pt"), None, "a size is never negative");
        assert_eq!(len("1e30pt"), Some(20_116_800), "clamped to 22 in");
    }

    /// Issue #407 — hostile DrawingML / VML numbers are validated, clamped
    /// and reported, never cast: a NaN extent declares no size, a huge one
    /// is clamped to 22 in, a NaN `simplePos` / `posOffset` / wrap
    /// distance falls back to 0, a VML `NaN` width is dropped.
    #[test]
    fn hostile_drawing_numbers_are_validated_and_reported() {
        let xml = format!(
            concat!(
                r#"<w:drawing><wp:anchor distT="NaN" distB="1e30" distL="-5" distR="40" simplePos="0" relativeHeight="3" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
                r#"<wp:simplePos x="inf" y="200"/>"#,
                r#"<wp:positionH relativeFrom="column"><wp:posOffset>NaN</wp:posOffset></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>99999999999</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="NaN" cy="99999999999"/><wp:docPr id="1" name="P"/>"#,
                "{pic}</wp:anchor></w:drawing>"
            ),
            pic = PIC
        );
        let mut warnings = Vec::new();
        let s =
            crate::error::collect_read_warnings(&mut warnings, |_| scan_drawing(xml.as_bytes()));
        assert_eq!((s.cx, s.cy), (None, Some(20_116_800)));
        let a = s.anchor.as_deref().expect("anchor");
        assert_eq!(
            (
                a.dist_top_emu,
                a.dist_bottom_emu,
                a.dist_left_emu,
                a.dist_right_emu
            ),
            (0, 20_116_800, 0, 40)
        );
        assert_eq!((a.simple_pos_x_emu, a.simple_pos_y_emu), (0, 200));
        assert_eq!(
            a.position_h.offset,
            FloatOffset::Emu(0),
            "NaN keeps the stock offset"
        );
        assert_eq!(a.position_v.offset, FloatOffset::Emu(20_116_800));
        let details: Vec<String> = warnings.iter().map(|w| w.detail()).collect();
        for want in [
            "wp:anchor/@distT = \"NaN\"",
            "wp:anchor/@distB = \"1e30\" → 20116800 EMU",
            "wp:anchor/@distL = \"-5\"",
            "wp:simplePos/@x = \"inf\"",
            "wp:posOffset = \"NaN\"",
            "wp:posOffset = \"99999999999\" → 20116800 EMU",
            "wp:extent/@cx = \"NaN\"",
            "wp:extent/@cy = \"99999999999\" → 20116800 EMU",
        ] {
            assert!(
                details.iter().any(|d| d == want),
                "missing {want:?} in {details:#?}"
            );
        }
        assert_eq!(warnings.len(), 8, "{details:#?}");

        let pict = r#"<w:pict><v:shape style="width:NaN;height:1e30pt"><v:imagedata r:id="rId8"/></v:shape></w:pict>"#;
        let mut warnings = Vec::new();
        let s =
            crate::error::collect_read_warnings(&mut warnings, |_| scan_drawing(pict.as_bytes()));
        assert_eq!((s.cx, s.cy), (None, Some(20_116_800)));
        let details: Vec<String> = warnings.iter().map(|w| w.detail()).collect();
        assert_eq!(
            details,
            [
                "v:shape/@style width = \"NaN\"",
                "v:shape/@style height = \"1e30pt\" → 20116800 EMU"
            ]
        );
    }

    /// A picture whose `<pic:blipFill>` ends with `src_rect` and whose
    /// transform is `xfrm`, in an inline drawing `extent` big.
    fn framed(extent: (i64, i64), src_rect: &str, xfrm: &str) -> String {
        format!(
            concat!(
                r#"<w:drawing><wp:inline><wp:extent cx="{}" cy="{}"/><wp:docPr id="1" name="P"/>"#,
                r#"<a:graphic><a:graphicData uri="u"><pic:pic><pic:blipFill><a:blip r:embed="rId5">"#,
                r#"<a:extLst><a:ext uri="x"/></a:extLst></a:blip>{}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                r#"<pic:spPr>{}</pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#
            ),
            extent.0, extent.1, src_rect, xfrm
        )
    }

    fn xfrm(attrs: &str, cx: i64, cy: i64) -> String {
        format!(r#"<a:xfrm{attrs}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#)
    }

    /// Issue #191 — crop (`ST_Percentage`: thousandths, or a Strict `%`),
    /// rotation and flips.
    #[test]
    fn a_picture_scans_its_crop_rotation_and_flips() {
        let s = scan_drawing(
            framed(
                (200, 100),
                r#"<a:srcRect l="25000" t="-10000" b="12.5%"/>"#,
                &xfrm(r#" rot="-5400000" flipV="1""#, 200, 100),
            )
            .as_bytes(),
        );
        assert_eq!(
            s.framing,
            ImageFraming {
                crop: ImageCrop {
                    left: 25_000,
                    top: -10_000,
                    right: 0,
                    bottom: 12_500,
                },
                rotation: 16_200_000,
                flip_h: false,
                flip_v: true,
                washout: false,
            }
        );
        assert_eq!((s.cx, s.cy), (Some(200), Some(100)));
        assert!(!s.extent_is_bounds);
        /* Word's own spelling of "no crop", and a self-closing transform. */
        let s = scan_drawing(framed((200, 100), "<a:srcRect/>", "<a:xfrm/>").as_bytes());
        assert!(s.framing.is_identity());
        /* An `<a:extLst>` entry is no extent and the picture's own `<a:ext>`
        never overrides the drawing's while nothing is turned. */
        let s = scan_drawing(framed((200, 100), "", &xfrm("", 7, 7)).as_bytes());
        assert_eq!((s.cx, s.cy), (Some(200), Some(100)));
    }

    /// Issue #191 — a picture inside a group (or canvas) is framed by the
    /// group: neither its crop nor its rotation is the object's.
    #[test]
    fn a_picture_in_a_group_has_no_framing_of_its_own() {
        let xml = framed(
            (200, 100),
            r#"<a:srcRect l="25000"/>"#,
            &xfrm(r#" rot="5400000""#, 20, 10),
        )
        .replace("<pic:pic>", "<wpg:wgp><pic:pic>")
        .replace("</pic:pic>", "</pic:pic></wpg:wgp>");
        let s = scan_drawing(xml.as_bytes());
        assert_eq!(s.rel_id.as_deref(), Some("rId5"));
        assert!(s.framing.is_identity());
        assert_eq!((s.cx, s.cy), (Some(200), Some(100)));
    }

    /// Issue #191 — the frame of a rotated picture: `<wp:extent>`, unless it
    /// spells the bounding box of the turned `<a:ext>`.
    #[test]
    fn a_rotated_pictures_frame_is_unrotated() {
        let quarter = r#" rot="5400000""#;
        let scan = |extent, ext: (i64, i64)| {
            let s = scan_drawing(framed(extent, "", &xfrm(quarter, ext.0, ext.1)).as_bytes());
            (s.cx, s.cy, s.extent_is_bounds)
        };
        let word = scan((200_000, 100_000), (200_000, 100_000));
        assert_eq!(word, (Some(200_000), Some(100_000), false));
        let boxed = scan((100_000, 200_000), (200_000, 100_000));
        assert_eq!(boxed, (Some(200_000), Some(100_000), true));
        /* Neither: the drawing's extent stands. */
        let odd = scan((150_000, 150_000), (200_000, 100_000));
        assert_eq!(odd, (Some(150_000), Some(150_000), false));
        /* A square turned a quarter is its own bounding box. */
        let square = scan((100_500, 100_000), (100_000, 100_000));
        assert_eq!(square, (Some(100_500), Some(100_000), false));
    }

    /// Issue #191 — VML's spellings: crop fractions (`f` = 65 536ths),
    /// `rotation` in degrees or `fd` (65 536ths of one), `flip`.
    #[test]
    fn a_vml_picture_scans_its_crop_rotation_and_flips() {
        let pict = |style: &str, crop: &str| {
            scan_drawing(
                format!(
                    r#"<w:pict><v:shape style="width:72pt;height:36pt;{style}"><v:imagedata r:id="rId8" {crop}/></v:shape></w:pict>"#
                )
                .as_bytes(),
            )
            .framing
        };
        assert_eq!(
            pict(
                "rotation:90;flip:x",
                r#"cropleft="16384f" croptop="-.1" cropright=".25""#
            ),
            ImageFraming {
                crop: ImageCrop {
                    left: 25_000,
                    top: -10_000,
                    right: 25_000,
                    bottom: 0,
                },
                rotation: 5_400_000,
                flip_h: true,
                flip_v: false,
                washout: false,
            }
        );
        let f = pict("rotation:-5898240fd;flip:x y", "");
        assert_eq!(f.rotation, 16_200_000);
        assert!(f.flip_h && f.flip_v && f.crop.is_none());
        /* A shape without a picture has nothing to turn. */
        let shape = scan_drawing(
            br#"<w:pict><v:rect style="width:72pt;height:36pt;rotation:45"/></w:pict>"#,
        );
        assert!(shape.framing.is_identity());
    }

    /// Issue #191 — hostile crops and angles: garbage is no crop / rotation,
    /// an absurd crop is held to its bound, each reported; a whole number of
    /// extra turns is a legal angle.
    #[test]
    fn hostile_crops_and_angles_are_held_and_reported() {
        let xml = framed(
            (200, 100),
            r#"<a:srcRect l="NaN" t="1e30" r="-99999999999" b="oops"/>"#,
            &xfrm(r#" rot="1e30" flipH="maybe""#, 200, 100),
        );
        let mut warnings = Vec::new();
        let s =
            crate::error::collect_read_warnings(&mut warnings, |_| scan_drawing(xml.as_bytes()));
        assert_eq!(
            s.framing,
            ImageFraming {
                crop: ImageCrop {
                    left: 0,
                    top: engine::MAX_CROP,
                    right: engine::MIN_CROP,
                    bottom: 0,
                },
                ..Default::default()
            }
        );
        assert_eq!(s.framing.beyond_bound(), None);
        let details: Vec<String> = warnings.iter().map(|w| w.detail()).collect();
        assert_eq!(
            details,
            [
                "a:srcRect/@l = \"NaN\"",
                "a:srcRect/@t = \"1e30\" → 100 %",
                "a:srcRect/@r = \"-99999999999\" → -10000 %",
                "a:srcRect/@b = \"oops\"",
                "a:xfrm/@rot = \"1e30\"",
            ]
        );
        let turns = framed((200, 100), "", &xfrm(r#" rot="64860000""#, 200, 100));
        let mut warnings = Vec::new();
        let s =
            crate::error::collect_read_warnings(&mut warnings, |_| scan_drawing(turns.as_bytes()));
        assert_eq!(s.framing.rotation, 60_000, "3 x 360 + 1 degrees");
        assert!(warnings.is_empty());
        let pict = r#"<w:pict><v:shape style="width:72pt;height:36pt;rotation:inf"><v:imagedata r:id="rId8" cropleft="NaN" croptop="9f9"/></v:shape></w:pict>"#;
        let mut warnings = Vec::new();
        let s =
            crate::error::collect_read_warnings(&mut warnings, |_| scan_drawing(pict.as_bytes()));
        assert!(s.framing.is_identity());
        assert_eq!(warnings.len(), 3, "{warnings:?}");
    }

    #[test]
    fn garbage_scans_as_an_opaque_object() {
        let s = scan_drawing(b"<w:drawing><broken");
        assert_eq!(
            s,
            DrawingScan {
                drawing_ml: true,
                ..DrawingScan::default()
            }
        );
        assert_eq!(s.image_fields(), (String::new(), 0, 0));
    }
}
