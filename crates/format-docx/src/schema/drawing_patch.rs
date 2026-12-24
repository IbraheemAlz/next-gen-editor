//! Issue #191 - a resized or dragged picture keeps its source markup.
//!
//! A picture's `<w:drawing>` holds far more than the typed model does: its
//! alternative text, outline and effects, the crop, the rotation, `a:extLst`
//! data. Regenerating the element from the typed fields because the user
//! pulled a handle would drop all of it, so the writer first tries to change
//! only the numbers the edit changed, inside the source bytes:
//!
//! - a resize: `<wp:extent>`, the picture's own `<a:ext>`, the part of
//!   `<wp:effectExtent>` a rotation needs, and a RELATIVE size
//!   (`<wp14:sizeRelH>` / `sizeRelV`) the fixed one replaces;
//! - a drag: `<wp:positionH>` / `<wp:positionV>` and `simplePos`.
//!
//! A shape or a group (issue #856) is patched the same way, its own
//! transform's `<a:ext>` in proportion (a group's members scale with it). It
//! has no typed regeneration, so where the patch does not read back its old
//! bytes are written. Word keeps one in an `<mc:AlternateContent>`: the branch
//! a reader takes is patched, the VML twin for Word 2007 keeps the old numbers.
//!
//! The result is a prediction like every other splice: the writer re-scans it
//! ([`super::drawing::scan_drawing`]) and regenerates from the typed fields
//! when it does not read back as exactly the live object.

use engine::{ImageFraming, InlineKind, InlineObject};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

use super::drawing::scan_drawing;
use super::mce::select_branch;
use super::wp_anchor::{emit_position_h, emit_position_v};

/// One replacement in the source: bytes `start..end` become `text`.
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

/// `src` (a `<w:drawing>`) with the extents and the fixed offsets of `obj`;
/// `None` when it is not a plain drawing of the same picture or shape, or
/// something besides its size and position changed.
pub fn patch_drawing(obj: &InlineObject, src: &[u8]) -> Option<String> {
    if obj.drawing.is_none() || !src.starts_with(b"<mc:AlternateContent") {
        return patch_element(obj, src);
    }
    let text = core::str::from_utf8(src).ok()?;
    let (start, end) = select_branch(src)?;
    let start = end - text.get(start..end)?.trim_start().len();
    let patched = patch_element(obj, src.get(start..end)?)?;
    Some([text.get(..start)?, &patched, text.get(end..)?].concat())
}

/// [`patch_drawing`] of one `<w:drawing>`.
fn patch_element(obj: &InlineObject, src: &[u8]) -> Option<String> {
    let InlineKind::Image {
        rel_id,
        width_emu,
        height_emu,
        framing,
        ..
    } = &obj.kind
    else {
        return None;
    };
    /* An `mc:AlternateContent` carries a VML twin the patch would leave
    stale, and VML itself has no extents to patch. */
    if !src.starts_with(b"<w:drawing") {
        return None;
    }
    let text = core::str::from_utf8(src).ok()?;
    let scan = scan_drawing(src);
    /* A shape names no picture; one inside a group is not the object's. */
    let same = !rel_id.is_empty() && scan.rel_id.as_deref() == Some(rel_id);
    if !(same || rel_id.is_empty() && obj.drawing.is_some()) || scan.framing != *framing {
        return None;
    }
    /* An extent the reader could not use (garbage) is the 0 the model shows;
    a drawing with no `<wp:extent>` to write into fails the re-scan. */
    let (_, old_w, old_h) = scan.image_fields();
    let old = (old_w, old_h);
    let new = (*width_emu, *height_emu);
    let plan = Plan {
        framing,
        old,
        new,
        extent: if scan.extent_is_bounds {
            framing.bounds_emu(new.0, new.1)
        } else {
            new
        },
    };
    let (was, now) = (scan.anchor.as_deref(), obj.anchor.as_deref());
    if was.is_some() != now.is_some() {
        return None;
    }
    let moved = was.zip(now).map_or((false, false, false), |(was, now)| {
        (
            was.position_h != now.position_h,
            was.position_v != now.position_v,
            was.simple_pos != now.simple_pos,
        )
    });

    let mut edits: Vec<Edit> = Vec::new();
    let mut reader = Reader::from_reader(src);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut path: Vec<Vec<u8>> = Vec::new();
    /* Start of the open `<wp:positionH>` / `V` / `<wp14:sizeRel*>`. */
    let mut element_start = 0usize;
    let mut prev = 0usize;
    loop {
        let ev = reader.read_event_into(&mut buf).ok()?;
        let pos = reader.buffer_position() as usize;
        let tag = text.get(prev..pos)?;
        match ev {
            Event::Eof => break,
            Event::Start(e) => {
                path.push(e.name().as_ref().to_vec());
                if path.len() == 3 {
                    element_start = prev;
                }
                if path.len() == 2 && moved.2 {
                    let on = now.is_some_and(|a| a.simple_pos);
                    edits.push(Edit {
                        start: prev,
                        end: pos,
                        text: with_attr(tag, "simplePos", if on { "1" } else { "0" }),
                    });
                }
                if let Some(text) = plan.tag(&path, tag) {
                    edits.push(Edit {
                        start: prev,
                        end: pos,
                        text,
                    });
                }
            }
            Event::Empty(e) => {
                path.push(e.name().as_ref().to_vec());
                if let Some(text) = plan.tag(&path, tag) {
                    edits.push(Edit {
                        start: prev,
                        end: pos,
                        text,
                    });
                }
                path.pop();
            }
            Event::End(_) => {
                let name = path.pop()?;
                if path.len() == 2 {
                    let element = text.get(element_start..pos)?;
                    let mut out = String::new();
                    let replaced = match (name.as_slice(), now) {
                        (b"wp:positionH", Some(a)) if moved.0 => {
                            emit_position_h(a, &mut out);
                            true
                        }
                        (b"wp:positionV", Some(a)) if moved.1 => {
                            emit_position_v(a, &mut out);
                            true
                        }
                        /* A size relative to the page would win over the
                        fixed one the user just set. */
                        (b"wp14:sizeRelH", _) => old.0 != new.0 && is_relative(element),
                        (b"wp14:sizeRelV", _) => old.1 != new.1 && is_relative(element),
                        _ => false,
                    };
                    if replaced {
                        edits.push(Edit {
                            start: element_start,
                            end: pos,
                            text: out,
                        });
                    }
                }
            }
            _ => {}
        }
        prev = pos;
        buf.clear();
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut cursor = 0usize;
    for e in edits {
        out.push_str(text.get(cursor..e.start)?);
        out.push_str(&e.text);
        cursor = e.end;
    }
    out.push_str(text.get(cursor..)?);
    Some(out)
}

/// A `<wp14:sizeRelH>` / `sizeRelV` naming a percentage other than 0 (0 is
/// Word's "no relative size").
fn is_relative(element: &str) -> bool {
    let inner = element
        .split_once('>')
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(_, rest)| rest.split('<').next());
    inner.is_some_and(|v| v.trim().parse::<i64>() != Ok(0))
}

/// The size change of one drawing.
struct Plan<'a> {
    framing: &'a ImageFraming,
    old: (i64, i64),
    new: (i64, i64),
    /// What `<wp:extent>` says after the change.
    extent: (i64, i64),
}

impl Plan<'_> {
    /// The start (or empty) tag at `path` re-written for the new size, when
    /// it carries one.
    fn tag(&self, path: &[Vec<u8>], tag: &str) -> Option<String> {
        if self.old == self.new {
            return None;
        }
        let leaf = path.last()?.as_slice();
        let sized = |(w, h): (i64, i64)| {
            let wide = with_attr(tag, "cx", &w.to_string());
            Some(with_attr(&wide, "cy", &h.to_string()))
        };
        match (path.len(), leaf) {
            (3, b"wp:extent") => sized(self.extent),
            (3, b"wp:effectExtent") if self.framing.rotation != 0 => Some(self.effect_extent(tag)),
            (8, b"a:ext") if is_own_transform(path) => {
                /* The two extents agree in Word's files; elsewhere the
                picture's own keeps its proportion to the drawing's, inside
                the bound every drawing measure has. */
                let scaled = |name: &str, old: i64, new: i64| match int_attr(tag, name) {
                    Some(v) if v != old && old > 0 => {
                        let v = i128::from(v) * i128::from(new) / i128::from(old);
                        v.clamp(0, i128::from(engine::MAX_DRAWING_EMU)) as i64
                    }
                    _ => new,
                };
                sized((
                    scaled("cx", self.old.0, self.new.0),
                    scaled("cy", self.old.1, self.new.1),
                ))
            }
            _ => None,
        }
    }

    /// `<wp:effectExtent>` with the rotation's share exchanged: what an
    /// effect (a shadow) adds on top stays, and an edge a producer left at 0
    /// although the turned frame reaches past it stays 0.
    fn effect_extent(&self, tag: &str) -> String {
        let (was_h, was_v) = self.framing.effect_extent_emu(self.old.0, self.old.1);
        let (now_h, now_v) = self.framing.effect_extent_emu(self.new.0, self.new.1);
        let mut out = tag.to_string();
        for (edge, was, now) in [
            ("l", was_h, now_h),
            ("t", was_v, now_v),
            ("r", was_h, now_h),
            ("b", was_v, now_v),
        ] {
            let Some(v) = int_attr(&out, edge) else {
                continue;
            };
            if v == 0 && was > 0 {
                continue;
            }
            let v = v.saturating_sub(was).saturating_add(now).max(0);
            out = with_attr(&out, edge, &v.to_string());
        }
        out
    }
}

/// `path` is the `<a:ext>` of the `<a:xfrm>` of the drawing's own picture,
/// shape or group.
fn is_own_transform(path: &[Vec<u8>]) -> bool {
    let path: Vec<&[u8]> = path[2..].iter().map(Vec::as_slice).collect();
    matches!(
        path.as_slice(),
        [
            b"a:graphic",
            b"a:graphicData",
            object,
            properties,
            b"a:xfrm",
            b"a:ext",
        ] if matches!(
            (*object, *properties),
            (b"pic:pic", b"pic:spPr") | (b"wps:wsp", b"wps:spPr") | (b"wpg:wgp", b"wpg:grpSpPr")
        )
    )
}

/// The byte range of attribute `name`'s value in a start tag.
fn attr_value_range(tag: &str, name: &str) -> Option<core::ops::Range<usize>> {
    let bytes = tag.as_bytes();
    let ws = |b: u8| b.is_ascii_whitespace();
    /* Past the element's name. */
    let mut i = bytes
        .iter()
        .position(|&b| ws(b) || b == b'>' || b == b'/')?;
    loop {
        while i < bytes.len() && ws(bytes[i]) {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && !ws(bytes[i]) && !matches!(bytes[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let key = tag.get(key_start..i)?;
        if key.is_empty() {
            return None;
        }
        while i < bytes.len() && (ws(bytes[i]) || bytes[i] == b'=') {
            i += 1;
        }
        let quote = *bytes.get(i).filter(|q| matches!(q, b'"' | b'\''))?;
        let start = i + 1;
        let end = start + bytes.get(start..)?.iter().position(|&b| b == quote)?;
        if key == name {
            return Some(start..end);
        }
        i = end + 1;
    }
}

fn int_attr(tag: &str, name: &str) -> Option<i64> {
    tag.get(attr_value_range(tag, name)?)?.trim().parse().ok()
}

/// `tag` with attribute `name` set to `value` (a number: nothing to escape),
/// its spelling and place kept; appended when the tag does not have it.
fn with_attr(tag: &str, name: &str, value: &str) -> String {
    let mut out = tag.to_string();
    match attr_value_range(tag, name) {
        Some(r) => out.replace_range(r, value),
        None => {
            let close = if tag.ends_with("/>") {
                tag.len() - 2
            } else {
                tag.len() - 1
            };
            out.insert_str(
                tag[..close].trim_end().len(),
                &format!(" {name}=\"{value}\""),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{FloatOffset, HRelativeFrom, ImageCrop, VRelativeFrom};

    /// A Word-shaped anchored picture, cropped and lying on its side.
    fn drawing(open: &str, close: &str, effect: &str) -> String {
        format!(
            concat!(
                r#"<w:drawing>{open}<wp:extent cx="1828800" cy="914400"/>{effect}"#,
                r#"<wp:wrapSquare wrapText="bothSides"/>"#,
                r#"<wp:docPr id="7" name="Picture 7" descr="a red &gt; blue sample"/>"#,
                r#"<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
                r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>"#,
                r#"<pic:nvPicPr><pic:cNvPr id="7" name="x.png"/><pic:cNvPicPr/></pic:nvPicPr>"#,
                r#"<pic:blipFill><a:blip r:embed="rId5"><a:extLst><a:ext uri="{{28A0092B-C50C-407E-A947-70E740481C1C}}"/></a:extLst></a:blip>"#,
                r#"<a:srcRect l="25000" r="12500"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                r#"<pic:spPr><a:xfrm rot="5400000" flipH="1"><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm>"#,
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="9525"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></pic:spPr>"#,
                r#"</pic:pic></a:graphicData></a:graphic>{close}</w:drawing>"#
            ),
            open = open,
            close = close,
            effect = effect
        )
    }

    const ANCHOR: &str = concat!(
        r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="1" relativeHeight="251658240" "#,
        r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1" wp14:anchorId="1A2B3C4D"><wp:simplePos x="5" y="6"/>"#,
        r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>"#,
        r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>12700</wp:posOffset></wp:positionV>"#
    );
    const EFFECT: &str = r#"<wp:effectExtent l="0" t="457200" r="19050" b="438150"/>"#;

    fn object(src: &str) -> InlineObject {
        let scan = scan_drawing(src.as_bytes());
        let (rel_id, width_emu, height_emu) = scan.image_fields();
        InlineObject {
            at: 0,
            kind: InlineKind::Image {
                rel_id,
                width_emu,
                height_emu,
                media_key: None,
                framing: scan.framing,
            },
            anchor: scan.anchor,
            source_xml: Some(src.as_bytes().to_vec()),
            drawing: None,
        }
    }

    fn resize(obj: &mut InlineObject, w: i64, h: i64) {
        if let InlineKind::Image {
            width_emu,
            height_emu,
            ..
        } = &mut obj.kind
        {
            (*width_emu, *height_emu) = (w, h);
        }
    }

    /// Every byte but the changed numbers stays: alternative text, outline,
    /// `a:extLst` (whose `<a:ext uri>` is no extent), crop and rotation.
    #[test]
    fn a_resize_changes_only_the_extents() {
        let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
        let mut obj = object(&src);
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        /* The turned 2 x 1 in frame reaches 0.5 in past its top and bottom;
        the 1 x 0.5 in one 0.25 in. What was on top of that (-19050) stays. */
        let want = src
            .replace(r#"cx="1828800" cy="914400""#, r#"cx="914400" cy="457200""#)
            .replace(
                r#"l="0" t="457200" r="19050" b="438150""#,
                r#"l="0" t="228600" r="19050" b="209550""#,
            );
        assert_eq!(got, want);
        let scan = scan_drawing(got.as_bytes());
        assert_eq!((scan.cx, scan.cy), (Some(914_400), Some(457_200)));
        assert_eq!(scan.framing.rotation, 5_400_000);
        assert_eq!(
            scan.framing.crop,
            ImageCrop {
                left: 25_000,
                right: 12_500,
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_drag_changes_only_the_positions() {
        let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
        let mut obj = object(&src);
        let a = obj.anchor.as_mut().expect("anchor");
        a.simple_pos = false;
        a.position_h.relative_from = HRelativeFrom::Page;
        a.position_h.offset = FloatOffset::Emu(-5);
        a.position_v.relative_from = VRelativeFrom::Page;
        a.position_v.offset = FloatOffset::Emu(77);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        let want = src
            .replace(r#"simplePos="1""#, r#"simplePos="0""#)
            .replace(
                r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>"#,
                r#"<wp:positionH relativeFrom="page"><wp:posOffset>-5</wp:posOffset></wp:positionH>"#,
            )
            .replace(
                r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>12700</wp:posOffset></wp:positionV>"#,
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>77</wp:posOffset></wp:positionV>"#,
            );
        assert_eq!(got, want);
        assert_eq!(scan_drawing(got.as_bytes()).anchor, obj.anchor);
    }

    /// `sizeRelH` / `sizeRelV` percentages would override the new size in
    /// Word: the axis that changed loses its own, a 0 % one is Word's "none".
    #[test]
    fn a_relative_size_gives_way_to_the_new_one() {
        let rel_h = r#"<wp14:sizeRelH relativeFrom="margin"><wp14:pctWidth>50000</wp14:pctWidth></wp14:sizeRelH>"#;
        let rel_v = r#"<wp14:sizeRelV relativeFrom="margin"><wp14:pctHeight>0</wp14:pctHeight></wp14:sizeRelV>"#;
        let src = drawing(ANCHOR, &format!("{rel_h}{rel_v}</wp:anchor>"), EFFECT);
        let mut obj = object(&src);
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        assert!(!got.contains("sizeRelH"), "{got}");
        assert!(got.contains(rel_v), "{got}");
        /* A height-only change leaves the relative width alone. */
        resize(&mut obj, 1_828_800, 457_200);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        assert!(got.contains(rel_h), "{got}");
    }

    /// A producer that spells the bounding box in `<wp:extent>` gets the new
    /// bounding box back, and its `effectExtent` zeros stay zeros.
    #[test]
    fn a_bounding_box_extent_stays_one() {
        let zero = r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#;
        let src = drawing(
            r#"<wp:inline distT="0" distB="0" distL="0" distR="0">"#,
            "</wp:inline>",
            zero,
        )
        .replacen(
            r#"<wp:extent cx="1828800" cy="914400"/>"#,
            r#"<wp:extent cx="914400" cy="1828800"/>"#,
            1,
        );
        let mut obj = object(&src);
        assert_eq!(
            scan_drawing(src.as_bytes()).image_fields().1,
            1_828_800,
            "the frame is the picture's own extent"
        );
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        assert!(
            got.contains(r#"<wp:extent cx="457200" cy="914400"/>"#),
            "{got}"
        );
        assert!(got.contains(r#"<a:ext cx="914400" cy="457200"/>"#), "{got}");
        assert!(got.contains(zero), "{got}");
        assert_eq!(scan_drawing(got.as_bytes()).image_fields().1, 914_400);
    }

    /// An extent no reader can use is replaced like any other, and hostile
    /// `effectExtent` numbers cannot overflow; without a `<wp:extent>` there
    /// is nothing to write into and the picture regenerates.
    #[test]
    fn an_unusable_extent_is_replaced() {
        let src = drawing(
            ANCHOR,
            "</wp:anchor>",
            r#"<wp:effectExtent l="9223372036854775807" t="-9223372036854775808" r="x" b="0"/>"#,
        )
        .replace(
            r#"cx="1828800" cy="914400""#,
            r#"cx="not_a_number" cy="-1e30""#,
        );
        let mut obj = object(&src);
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, src.as_bytes()).expect("patched");
        let scan = scan_drawing(got.as_bytes());
        assert_eq!((scan.cx, scan.cy), (Some(914_400), Some(457_200)), "{got}");
        assert!(got.contains(r#"<a:ext cx="914400" cy="457200"/>"#), "{got}");
        assert!(got.contains("a red &gt; blue sample"), "{got}");

        /* Nor can the picture's own extent run away. */
        let huge = drawing(ANCHOR, "</wp:anchor>", EFFECT).replace(
            r#"<wp:extent cx="1828800" cy="914400"/>"#,
            r#"<wp:extent cx="1" cy="914400"/>"#,
        );
        let huge = huge.replace(
            r#"<a:ext cx="1828800" "#,
            r#"<a:ext cx="9223372036854775807" "#,
        );
        let mut obj = object(&huge);
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, huge.as_bytes()).expect("patched");
        assert!(
            got.contains(r#"<a:ext cx="20116800" cy="457200"/>"#),
            "{got}"
        );

        let bare = src.replace(r#"<wp:extent cx="not_a_number" cy="-1e30"/>"#, "");
        let mut obj = object(&bare);
        resize(&mut obj, 914_400, 457_200);
        let got = patch_drawing(&obj, bare.as_bytes()).expect("a prediction");
        assert_ne!(
            scan_drawing(got.as_bytes()).image_fields().1,
            914_400,
            "the writer's re-scan refuses it"
        );
    }

    #[test]
    fn anything_else_is_not_patched() {
        let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
        let obj = object(&src);
        /* Another picture, another rotation, no longer floating. */
        let mut other = obj.clone();
        if let InlineKind::Image { rel_id, .. } = &mut other.kind {
            *rel_id = "rId6".into();
        }
        assert_eq!(patch_drawing(&other, src.as_bytes()), None);
        let mut other = obj.clone();
        if let InlineKind::Image { framing, .. } = &mut other.kind {
            framing.rotation = 0;
        }
        assert_eq!(patch_drawing(&other, src.as_bytes()), None);
        let mut other = obj.clone();
        other.anchor = None;
        assert_eq!(patch_drawing(&other, src.as_bytes()), None);
        /* VML and an AlternateContent have no single set of extents. */
        let pict = r#"<w:pict><v:shape style="width:72pt;height:36pt"><v:imagedata r:id="rId5"/></v:shape></w:pict>"#;
        assert_eq!(patch_drawing(&object(pict), pict.as_bytes()), None);
    }

    #[test]
    fn attributes_are_set_in_place() {
        assert_eq!(
            with_attr("<a:ext  cx = '1' cy=\"2\" />", "cx", "9"),
            "<a:ext  cx = '9' cy=\"2\" />"
        );
        assert_eq!(
            with_attr("<a:ext cy=\"2\"/>", "cx", "9"),
            "<a:ext cy=\"2\" cx=\"9\"/>"
        );
        assert_eq!(with_attr("<a:ext>", "cx", "9"), "<a:ext cx=\"9\">");
        /* A name inside a value, or a longer name, is no match. */
        assert_eq!(
            with_attr("<p a=\"cx='3'\" ccx=\"4\" cx=\"5\">", "cx", "9"),
            "<p a=\"cx='3'\" ccx=\"4\" cx=\"9\">"
        );
    }
}
