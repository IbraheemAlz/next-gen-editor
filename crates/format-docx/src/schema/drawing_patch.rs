//! Issues #191 / #853 / #869 - an edited picture keeps its source markup.
//!
//! A picture's `<w:drawing>` holds far more than the typed model does: its
//! alternative text, outline and effects, `a:extLst` data. Regenerating the
//! element from the typed fields because the user pulled a handle would drop
//! all of it, so the writer first tries to change only what the edit changed,
//! inside the source bytes:
//!
//! - the size: `<wp:extent>`, the picture's own `<a:ext>`, and a RELATIVE size
//!   (`<wp14:sizeRelH>` / `sizeRelV`) the fixed one replaces;
//! - the framing: `<a:srcRect>` (crop), the attributes of the picture's
//!   `<a:xfrm>` (rotation, mirror), and the part of `<wp:effectExtent>` a
//!   turned frame needs;
//! - the place and the text wrap: the attributes of `<wp:anchor>`, its two
//!   positions, its wrap element - and the whole placement element when the
//!   picture went from "in line with text" to floating or back.
//!
//! A shape or a group (issue #856) is patched the same way, its own
//! transform's `<a:ext>` in proportion (a group's members scale with it) and
//! its turn and mirrors in that transform (issue #1099), and so are a chart
//! and a text box (issue #167). None of them has a typed regeneration, so
//! where the patch does not read back their old bytes are written. Word keeps
//! one in an `<mc:AlternateContent>`: the branch a reader takes is patched,
//! and so is the VML twin for Word 2007 ([`super::vml_patch`], issue #941),
//! which also patches what is VML alone.
//!
//! The result is a prediction like every other splice: the writer reads it
//! back ([`is_current`]) and regenerates from the typed fields when it does
//! not say exactly what the live object is.

use core::ops::Range;

use engine::{FloatAnchor, ImageCrop, ImageFraming, InlineKind, InlineObject};

use super::drawing::{DrawingScan, scan_drawing};
use super::drawing_places::{Places, attr, foreign_attrs, int_attr, with_attr, without_attr};
use super::mce::{branches, select_branch};
use super::vml_patch::{self, Look, is_vml};
use super::wp_anchor::{
    anchor_attrs, emit_effect_extent, emit_placement, emit_position_h, emit_position_v,
    emit_simple_pos, same_placement, wrap_element,
};
use crate::parts::shape::turn_of;
use crate::parts::shape_vml::Turn;
use crate::parts::textbox::VML_BOX;

/// The replacements to make in the source, and the source.
pub(crate) struct Edits<'a> {
    text: &'a str,
    /// Bytes `range` become `text`; an empty range inserts.
    list: Vec<(Range<usize>, String)>,
}

impl<'a> Edits<'a> {
    pub fn of(text: &'a str) -> Self {
        Edits {
            text,
            list: Vec::new(),
        }
    }

    /// The bytes at `at` become `new`, when that is a change.
    pub fn set(&mut self, at: &Range<usize>, new: String) {
        if self.text.get(at.clone()) != Some(new.as_str()) {
            self.list.push((at.clone(), new));
        }
    }

    pub fn insert(&mut self, at: usize, new: String) {
        self.list.push((at..at, new));
    }

    /// The source with every edit made; `None` when two of them overlap.
    pub fn apply(mut self) -> Option<String> {
        /* Stable: two insertions at one place stay in the order made. */
        engine::sort::by_key(&mut self.list, |(at, _)| (at.start, at.end));
        let mut out = String::with_capacity(self.text.len() + 64);
        let mut cursor = 0usize;
        for (at, new) in &self.list {
            out.push_str(self.text.get(cursor..at.start)?);
            out.push_str(new);
            cursor = at.end;
        }
        out.push_str(self.text.get(cursor..)?);
        Some(out)
    }
}

/// The bytes a reader takes of an object: the selected branch of an
/// `<mc:AlternateContent>`, else all of them.
pub(crate) fn taken(src: &[u8]) -> Option<Range<usize>> {
    if !src.starts_with(b"<mc:AlternateContent") {
        return Some(0..src.len());
    }
    let (start, end) = select_branch(src)?;
    Some(trimmed(src, start..end))
}

/// `at` without the white space at its two ends.
pub(crate) fn trimmed(src: &[u8], at: Range<usize>) -> Range<usize> {
    let whole = src.get(at.clone()).unwrap_or_default();
    let front = whole.len() - whole.trim_ascii_start().len();
    let from = at.start + front;
    from..from + whole.trim_ascii().len()
}

/// The look of a VML object that is no picture, by the reader of shapes
/// (`parts::shape`): the scan of the bytes knows no place for one. `None` for
/// every other object.
fn vml_shape(obj: &InlineObject, src: &[u8]) -> Option<Option<Look>> {
    let unnamed = match &obj.kind {
        InlineKind::TextBox { .. } => VML_BOX,
        /* What the reader made no drawing of has the size of the scan. */
        InlineKind::Image { rel_id, .. } if rel_id.is_empty() && obj.drawing.is_some() => (0, 0),
        _ => return None,
    };
    let bytes = src.get(taken(src)?)?;
    is_vml(bytes).then(|| vml_patch::look(bytes, unnamed))
}

/// How a framing turns and mirrors, as VML names it.
fn turn(framing: &ImageFraming) -> Turn {
    (framing.rotation, framing.flip_h, framing.flip_v)
}

/// What `obj` says of its crop, its turn and its mirrors: a shape or a group
/// (issue #1099) in its drawing. `None` for an object without a word on it.
fn framing_of(obj: &InlineObject) -> Option<ImageFraming> {
    match (&obj.kind, &obj.drawing) {
        (InlineKind::Image { .. } | InlineKind::TextBox { .. }, Some(d)) => d.turn(),
        (InlineKind::Image { framing, .. }, None) => Some(*framing),
        _ => None,
    }
}

/// The scan of `src`, the bytes of `obj`; how a shape or a group is turned is
/// no part of a scan and is read by itself.
fn scan_of(obj: &InlineObject, src: &[u8]) -> DrawingScan {
    let mut scan = scan_drawing(src);
    if obj.drawing.as_ref().is_some_and(|d| d.turn().is_some())
        && let Some(said) = taken(src).and_then(|at| turn_of(src.get(at)?))
    {
        scan.framing = said;
    }
    scan
}

/// What `obj` is to look like in VML; what the model does not hold of it
/// (`read` does) stays.
fn look_of(obj: &InlineObject, read: &Look) -> Option<Look> {
    let (size, turn) = match &obj.kind {
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            ..
        } => {
            let says = framing_of(obj).filter(|_| obj.drawing.is_some() || !rel_id.is_empty());
            let turn = says.as_ref().map_or(read.turn, turn);
            ((*width_emu, *height_emu), turn)
        }
        InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        } => ((*width_emu, *height_emu), read.turn),
        _ => return None,
    };
    Some(Look {
        size,
        anchor: obj.anchor.clone(),
        turn,
    })
}

/// The look a scan of an object's bytes gives.
fn scanned(obj: &InlineObject, src: &[u8]) -> Look {
    let scan = scan_of(obj, src);
    let (_, w, h) = scan.image_fields();
    Look {
        size: (w, h),
        turn: turn(&scan.framing),
        anchor: scan.anchor,
    }
}

/// Issue #119 - `true` when the object's verbatim source element still
/// describes it: the same picture, extent, framing (issue #191: crop,
/// rotation, flips) and (typed) anchor come out of a re-scan of the bytes.
/// An edit of any of them makes the model diverge: the writer then changes
/// only that in the bytes ([`patch_drawing`], checked by this same re-scan)
/// and regenerates from the typed fields when it cannot. An object that is no
/// picture (issue #856), a text box included (#167), is held to its size, its
/// place and how it is turned (#1099).
pub(crate) fn is_current(obj: &InlineObject, src: &[u8]) -> bool {
    if let Some(read) = vml_shape(obj, src) {
        return read.is_some_and(|read| {
            look_of(obj, &read).is_some_and(|live| vml_patch::same(&read, &live))
        });
    }
    let scan = scan_of(obj, src);
    let (rel_id, cx, cy) = scan.image_fields();
    let turned = || framing_of(obj).is_some_and(|live| live != scan.framing);
    let same = match &obj.kind {
        InlineKind::Image {
            rel_id: r,
            width_emu: w,
            height_emu: h,
            ..
        } => (r.is_empty() || *r == rel_id) && (*w, *h) == (cx, cy) && !turned(),
        InlineKind::TextBox {
            width_emu: w,
            height_emu: h,
            ..
        } => (*w, *h) == (cx, cy),
        _ => false,
    };
    /* VML has no words for all of an anchor; a picture's is held to those. */
    let place = || match taken(src).and_then(|at| src.get(at)).is_some_and(is_vml) {
        true => {
            let read = scanned(obj, src);
            look_of(obj, &read).is_some_and(|live| vml_patch::same(&read, &live))
        }
        false => same_placement(scan.anchor.as_deref(), obj.anchor.as_deref()),
    };
    same && place()
}

/// `src` (a `<w:drawing>`, or VML) with the size, framing and placement of
/// `obj`; `None` when it is not a plain drawing of the same picture or shape.
pub fn patch_drawing(obj: &InlineObject, src: &[u8]) -> Option<String> {
    let text = core::str::from_utf8(src).ok()?;
    let at = taken(src)?;
    let whole = at == (0..src.len());
    let boxed = matches!(obj.kind, InlineKind::TextBox { .. });
    /* A picture in an `mc:AlternateContent` is made anew. */
    if !whole && obj.drawing.is_none() && !boxed {
        return None;
    }
    let inner = src.get(at.clone())?;
    let patched = match is_vml(inner) {
        true => {
            let read = match vml_shape(obj, inner) {
                Some(read) => read?,
                None => scanned(obj, inner),
            };
            vml_patch::patch(text.get(at.clone())?, &read, &look_of(obj, &read)?)?
        }
        false => patch_element(obj, inner)?,
    };
    if whole {
        return Some(patched);
    }
    let mut edits = Edits::of(text);
    /* The twin says what the drawing says. One that cannot keeps its bytes:
    only Word 2007 reads them. */
    if !is_vml(inner) {
        let was = scanned(obj, inner);
        let now = look_of(obj, &was)?;
        for (start, end) in branches(src) {
            let twin = trimmed(src, start..end);
            if twin != at
                && is_vml(src.get(twin.clone())?)
                && let Some(new) = vml_patch::patch(text.get(twin.clone())?, &was, &now)
            {
                edits.set(&twin, new);
            }
        }
    }
    edits.set(&at, patched);
    edits.apply()
}

/// [`patch_drawing`] of one `<w:drawing>`.
fn patch_element(obj: &InlineObject, src: &[u8]) -> Option<String> {
    if !src.starts_with(b"<w:drawing") {
        return None;
    }
    let text = core::str::from_utf8(src).ok()?;
    let scan = scan_of(obj, src);
    let framing = framing_of(obj).unwrap_or(scan.framing);
    let new = match &obj.kind {
        InlineKind::Image {
            rel_id,
            width_emu,
            height_emu,
            ..
        } => {
            /* A shape or a chart names no picture; one inside a group is not
            the object's. */
            let same = match rel_id.is_empty() {
                true => obj.drawing.is_some() || scan.rel_id.is_none(),
                false => scan.rel_id.as_deref() == Some(rel_id),
            };
            if !same || scan.framing.washout != framing.washout {
                return None;
            }
            (*width_emu, *height_emu)
        }
        InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        } => (*width_emu, *height_emu),
        _ => return None,
    };
    let at = Places::of(text)?;
    /* An extent the reader could not use (garbage) is the 0 the model shows;
    a drawing with no `<wp:extent>` to write into fails the re-scan. */
    let (_, old_w, old_h) = scan.image_fields();
    let plan = Plan {
        scan: &scan,
        picture: obj.is_picture(),
        now: &framing,
        old: (old_w, old_h),
        new,
        at: &at,
    };
    let mut edits = Edits::of(text);
    plan.size(&mut edits);
    plan.framing(&mut edits);
    match (scan.anchor.as_deref(), obj.anchor.as_deref()) {
        (None, None) => {}
        (Some(was), Some(now)) => move_anchor(was, now, &at, &mut edits),
        (None, Some(now)) => float(now, &at, &mut edits),
        (Some(_), None) => set_in_line(&at, &mut edits),
    }
    edits.apply()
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

/// The change of one drawing's size and framing.
struct Plan<'a> {
    /// What the source says.
    scan: &'a DrawingScan,
    /// It shows a picture: a shape's own size is no sign of how it is turned.
    picture: bool,
    /// The framing it is to say.
    now: &'a ImageFraming,
    old: (i64, i64),
    new: (i64, i64),
    at: &'a Places,
}

/// `tag` with the two numbers of a size.
fn sized(tag: &str, (w, h): (i64, i64)) -> String {
    with_attr(&with_attr(tag, "cx", &w.to_string()), "cy", &h.to_string())
}

/// The space a group's members of `(w, h)` stand in.
fn member_space((w, h): (i64, i64)) -> String {
    format!("<a:chExt cx=\"{w}\" cy=\"{h}\"/>")
}

impl Plan<'_> {
    fn turned(&self) -> bool {
        self.scan.framing.rotation != self.now.rotation
    }

    fn resized(&self) -> bool {
        self.old != self.new
    }

    fn size(&self, edits: &mut Edits) {
        let (text, at) = (edits.text, self.at);
        if !self.resized() && !self.turned() {
            return;
        }
        if let Some(c) = at.child(text, "wp:extent") {
            /* What `<wp:extent>` says: the frame, or the turned frame's box
            for a producer that spelled that. */
            let says = |framing: &ImageFraming, (w, h): (i64, i64)| {
                if self.scan.extent_is_bounds {
                    framing.bounds_emu(w, h)
                } else {
                    (w, h)
                }
            };
            let new = says(self.now, self.new);
            if new != says(&self.scan.framing, self.old) {
                edits.set(&c.tag, sized(&text[c.tag.clone()], new));
            }
        }
        if let Some(tag) = &at.extent {
            /* The two extents agree in Word's files; elsewhere the picture's
            own keeps its proportion to the drawing's, inside the bound every
            drawing measure has. A turned frame is told from its bounding box
            by the two being equal, so a new turn writes the size itself. */
            let source = &text[tag.clone()];
            let scaled = |name: &str, old: i64, new: i64| match int_attr(source, name) {
                Some(v) if v != old && old > 0 && !(self.picture && self.turned()) => {
                    let v = i128::from(v) * i128::from(new) / i128::from(old);
                    v.clamp(0, i128::from(engine::MAX_DRAWING_EMU)) as i64
                }
                _ => new,
            };
            let new = (
                scaled("cx", self.old.0, self.new.0),
                scaled("cy", self.old.1, self.new.1),
            );
            edits.set(tag, sized(source, new));
            /* The members of a group that names no space for them stand in one
            of its size: named now, or they would not grow with it. */
            if at.group
                && self.resized()
                && let Some(end) = at.member_space
            {
                let was = (int_attr(source, "cx"), int_attr(source, "cy"));
                edits.insert(end, member_space((was.0.unwrap_or(0), was.1.unwrap_or(0))));
            }
        }
        /* A size relative to the page would win over the fixed one the user
        just set. */
        for (name, changed) in [
            ("wp14:sizeRelH", self.old.0 != self.new.0),
            ("wp14:sizeRelV", self.old.1 != self.new.1),
        ] {
            if changed
                && let Some(c) = at.child(text, name)
                && is_relative(&text[c.span.clone()])
            {
                edits.set(&c.span, String::new());
            }
        }
        self.effect_extent(edits);
    }

    /// `<wp:effectExtent>` with the rotation's share exchanged: what an
    /// effect (a shadow) adds on top stays. While the angle stays, an edge a
    /// producer left at 0 although the turned frame reaches past it stays 0.
    fn effect_extent(&self, edits: &mut Edits) {
        let was = self.scan.framing.effect_extent_emu(self.old.0, self.old.1);
        let now = self.now.effect_extent_emu(self.new.0, self.new.1);
        if was == now {
            return;
        }
        let Some(c) = self.at.child(edits.text, "wp:effectExtent") else {
            /* Optional, right behind the extent. A resize alone goes by the
            source, which said nothing. */
            if self.turned()
                && let Some(c) = self.at.child(edits.text, "wp:extent")
            {
                let mut new = String::new();
                emit_effect_extent(now, &mut new);
                edits.insert(c.span.end, new);
            }
            return;
        };
        let mut out = edits.text[c.tag.clone()].to_string();
        for (edge, was, now) in [
            ("l", was.0, now.0),
            ("t", was.1, now.1),
            ("r", was.0, now.0),
            ("b", was.1, now.1),
        ] {
            let v = match int_attr(&out, edge) {
                Some(0) | None if !self.turned() && was > 0 => continue,
                Some(v) => v.saturating_sub(was),
                None if self.turned() => 0,
                None => continue,
            };
            /* A new turn starts from what the old one did not account for. */
            let v = if self.turned() { v.max(0) } else { v };
            out = with_attr(&out, edge, &v.saturating_add(now).max(0).to_string());
        }
        edits.set(&c.tag, out);
    }

    fn framing(&self, edits: &mut Edits) {
        let (was, now) = (&self.scan.framing, self.now);
        let (text, at) = (edits.text, self.at);
        if was.crop != now.crop {
            match (&at.src_rect, &at.blip) {
                (Some(tag), _) => edits.set(tag, cropped(&text[tag.clone()], &now.crop)),
                (None, Some(blip)) => edits.insert(blip.end, source_rect(&now.crop)),
                (None, None) => {}
            }
        }
        let same = (was.rotation, was.flip_h, was.flip_v) == (now.rotation, now.flip_h, now.flip_v);
        match (&at.transform, &at.properties) {
            (Some(_), _) if same => {}
            (Some(tag), _) => {
                let mut out = text[tag.clone()].to_string();
                for (name, was, now) in [
                    ("rot", was.rotation, now.rotation),
                    ("flipH", was.flip_h.into(), now.flip_h.into()),
                    ("flipV", was.flip_v.into(), now.flip_v.into()),
                ] {
                    if was != now {
                        out = if now == 0 {
                            without_attr(&out, name)
                        } else {
                            with_attr(&out, name, &now.to_string())
                        };
                    }
                }
                edits.set(tag, out);
            }
            /* No transform: it comes first in the picture's properties. */
            (None, Some(tag)) if !same || at.group && self.resized() => {
                let (cx, cy) = self.new;
                let space = match at.group && self.resized() {
                    true => member_space(self.old),
                    false => String::new(),
                };
                let transform = format!(
                    "<a:xfrm{}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
                     {space}</a:xfrm>",
                    transform_attrs(now)
                );
                match text[tag.clone()].strip_suffix("/>") {
                    Some(open) => {
                        let name = open.split_whitespace().next().unwrap_or(open);
                        edits.set(
                            tag,
                            format!("{}>{transform}</{}>", open.trim_end(), &name[1..]),
                        );
                    }
                    None => edits.insert(tag.end, transform),
                }
            }
            (None, _) => {}
        }
    }
}

/// `<a:srcRect>` of a cropped picture.
pub(crate) fn source_rect(crop: &ImageCrop) -> String {
    cropped("<a:srcRect/>", crop)
}

/// The `<a:xfrm>` attributes of a turned or mirrored picture.
pub(crate) fn transform_attrs(framing: &ImageFraming) -> String {
    let mut out = String::new();
    if framing.rotation != 0 {
        out.push_str(&format!(" rot=\"{}\"", framing.rotation));
    }
    if framing.flip_h {
        out.push_str(" flipH=\"1\"");
    }
    if framing.flip_v {
        out.push_str(" flipV=\"1\"");
    }
    out
}

/// An `<a:srcRect>` tag saying `crop`; an edge that neither cuts nor pads is
/// left out. The source's percent sign (ISO 29500 Strict) is kept.
fn cropped(tag: &str, crop: &ImageCrop) -> String {
    let percent = tag.contains('%');
    let mut out = tag.to_string();
    for (edge, v) in [
        ("l", crop.left),
        ("t", crop.top),
        ("r", crop.right),
        ("b", crop.bottom),
    ] {
        if v == 0 {
            out = without_attr(&out, edge);
        } else if attr(&out, edge).and_then(|v| v.trim().parse().ok()) != Some(v) {
            let v = if percent {
                format!("{}%", f64::from(v) / 1_000.0)
            } else {
                v.to_string()
            };
            out = with_attr(&out, edge, &v);
        }
    }
    out
}

/// A floating object stays one: what `now` says otherwise than `was`.
fn move_anchor(was: &FloatAnchor, now: &FloatAnchor, at: &Places, edits: &mut Edits) {
    let text = edits.text;
    let mut open = text[at.open.clone()].to_string();
    for ((name, was), (_, now)) in anchor_attrs(was).iter().zip(anchor_attrs(now)) {
        if *was != now {
            open = with_attr(&open, name, &now);
        }
    }
    edits.set(&at.open, open);
    let mut child = |name: &str, changed: bool, emit: &dyn Fn(&mut String)| {
        if changed && let Some(c) = at.child(text, name) {
            let mut new = String::new();
            emit(&mut new);
            edits.set(&c.span, new);
        }
    };
    child(
        "wp:simplePos",
        (was.simple_pos_x_emu, was.simple_pos_y_emu)
            != (now.simple_pos_x_emu, now.simple_pos_y_emu),
        &|out| emit_simple_pos(now, out),
    );
    child("wp:positionH", was.position_h != now.position_h, &|out| {
        emit_position_h(now, out)
    });
    child("wp:positionV", was.position_v != now.position_v, &|out| {
        emit_position_v(now, out)
    });
    match (at.wrap(), at.child(text, "wp:docPr")) {
        (Some(c), _) => edits.set(&c.span, wrap_element(now)),
        /* Required by the schema. A file without one gets it with the first
        change, in front of the element it has to precede. */
        (None, Some(c)) if was.wrap != now.wrap => edits.insert(c.span.start, wrap_element(now)),
        _ => {}
    }
}

/// "In line with text" becomes floating (issue #137): the start tag with the
/// two positions, the wrap element, the end tag. The attributes the anchor
/// does not own (`wp14:anchorId`, a namespace) stay.
fn float(now: &FloatAnchor, at: &Places, edits: &mut Edits) {
    let mut open = String::new();
    emit_placement(now, &foreign_attrs(&edits.text[at.open.clone()]), &mut open);
    edits.set(&at.open, open);
    if let Some(c) = at.child(edits.text, "wp:docPr") {
        edits.insert(c.span.start, wrap_element(now));
    }
    edits.set(&at.close, "</wp:anchor>".into());
}

/// Floating becomes "in line with text": the elements only an anchor has go.
/// Word writes the four distances of an in-line object as 0.
fn set_in_line(at: &Places, edits: &mut Edits) {
    let text = edits.text;
    let open = format!(
        "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"{}>",
        foreign_attrs(&text[at.open.clone()])
    );
    edits.set(&at.open, open);
    let gone = [
        "wp:simplePos",
        "wp:positionH",
        "wp:positionV",
        "wp14:sizeRelH",
        "wp14:sizeRelV",
    ];
    for c in gone
        .iter()
        .filter_map(|name| at.child(text, name))
        .chain(at.wrap())
    {
        edits.set(&c.span, String::new());
    }
    edits.set(&at.close, "</wp:inline>".into());
}

#[cfg(test)]
pub(in crate::schema) mod tests {
    use super::*;
    use engine::{FloatOffset, HRelativeFrom, VRelativeFrom};

    /// A Word-shaped anchored picture, cropped and lying on its side.
    pub(in crate::schema) fn drawing(open: &str, close: &str, effect: &str) -> String {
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

    pub(in crate::schema) const ANCHOR: &str = concat!(
        r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="1" relativeHeight="251658240" "#,
        r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1" wp14:anchorId="1A2B3C4D"><wp:simplePos x="5" y="6"/>"#,
        r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH>"#,
        r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>12700</wp:posOffset></wp:positionV>"#
    );
    pub(in crate::schema) const EFFECT: &str =
        r#"<wp:effectExtent l="0" t="457200" r="19050" b="438150"/>"#;

    pub(in crate::schema) fn object(src: &str) -> InlineObject {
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

    pub(in crate::schema) fn resize(obj: &mut InlineObject, w: i64, h: i64) {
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
        /* Another picture; the pale look, which is an effect of the blip. */
        let mut other = obj.clone();
        if let InlineKind::Image { rel_id, .. } = &mut other.kind {
            *rel_id = "rId6".into();
        }
        assert_eq!(patch_drawing(&other, src.as_bytes()), None);
        let mut other = obj.clone();
        if let InlineKind::Image { framing, .. } = &mut other.kind {
            framing.washout = true;
        }
        assert_eq!(patch_drawing(&other, src.as_bytes()), None);
        /* A picture an `mc:AlternateContent` holds is made anew. */
        let both = format!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps">{src}</mc:Choice></mc:AlternateContent>"#
        );
        assert_eq!(patch_drawing(&obj, both.as_bytes()), None);
        /* What says it already says it again. */
        let pict = r#"<w:pict><v:shape style="width:72pt;height:36pt"><v:imagedata r:id="rId5"/></v:shape></w:pict>"#;
        let same = patch_drawing(&object(pict), pict.as_bytes());
        assert_eq!(same.as_deref(), Some(pict));
    }
}
