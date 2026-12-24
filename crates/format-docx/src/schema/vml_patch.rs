//! Issues #941 / #167 - a VML object keeps its markup when it is resized,
//! moved, turned or given another wrap.
//!
//! VML says all of that in the `style` of the object's shape and in its
//! `<w10:wrap>`; a line, a polyline and a curve are as large as their points
//! reach (`parts::shape_vml`). Only what says something else than the object is
//! written anew. Every other byte stays: the OLE data of a `<w:object>`, the
//! fill, the text.
//!
//! The same patch keeps the twin of a DrawingML object up to date, the
//! `<w:pict>` in the `<mc:Fallback>` that Word 2007 reads: there "what it said"
//! is what the DrawingML said before the change, so a twin that rounds its
//! numbers its own way is left alone wherever nothing changed.
//!
//! Like every splice the result is read back before it is used.

use core::ops::Range;

use engine::{
    FloatAlign, FloatAnchor, FloatOffset, HRelativeFrom, MAX_DRAWING_EMU, VRelativeFrom, WrapKind,
};

use super::drawing_places::{attr, with_attr, without_attr};
use crate::parts::shape_tree::{self, Node};
use crate::parts::shape_vml::{self, CURVE, LINE, Turn};
use crate::parts::textbox::BEHIND_TEXT;

/// How large an object is, where it floats and how it is turned.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    pub size: (i64, i64),
    pub anchor: Option<Box<FloatAnchor>>,
    pub turn: Turn,
}

impl Look {
    fn at<T>(&self, part: impl Fn(&FloatAnchor) -> T) -> Option<T> {
        self.anchor.as_deref().map(part)
    }
}

/// What VML can say of a [`Look`], part by part.
const PARTS: [fn(&Look, &Look) -> bool; 6] = [
    |a, b| a.size == b.size,
    |a, b| a.turn == b.turn,
    |a, b| a.at(|f| f.position_h) == b.at(|f| f.position_h),
    |a, b| a.at(|f| f.position_v) == b.at(|f| f.position_v),
    |a, b| a.at(|f| f.behind_doc) == b.at(|f| f.behind_doc),
    |a, b| a.at(|f| f.wrap) == b.at(|f| f.wrap),
];

/// Do the two say the same, as far as VML can?
pub(crate) fn same(a: &Look, b: &Look) -> bool {
    PARTS.iter().all(|same| same(a, b))
}

/// `true` for an object that VML describes.
pub(crate) fn is_vml(src: &[u8]) -> bool {
    src.starts_with(b"<w:pict") || src.starts_with(b"<w:object")
}

/// What the shape of `src` says; a side its style does not name is as long as
/// that of `unnamed`. `None` for markup without a shape.
pub(crate) fn look(src: &[u8], unnamed: (i64, i64)) -> Option<Look> {
    let top = shape_tree::parse(src);
    let shape = shape_vml::first_shape(top.first()?)?;
    let ((w, h), anchor) = shape_vml::stands(shape)?;
    let or = |side: i64, unnamed: i64| if side > 0 { side } else { unnamed };
    Some(Look {
        size: (or(w, unnamed.0), or(h, unnamed.1)),
        anchor,
        turn: shape_vml::turn_of(shape),
    })
}

/// `src` (a `<w:pict>` or `<w:object>`) saying `now` where that is something
/// else than `was`; `None` when VML has no words for it.
pub(crate) fn patch(src: &str, was: &Look, now: &Look) -> Option<String> {
    let top = shape_tree::parse(src.as_bytes());
    let shape = shape_vml::first_shape(top.first()?)?;
    let at = Tag::of(src, shape)?;
    let mut style = Style::of(shape.attr("style").unwrap_or_default());
    let mut tag = src.get(at.open.clone())?.to_string();

    let points = shape_vml::is_drawn_by_points(shape);
    if points {
        tag = through_points(shape, tag, &style, was, now)?;
    } else {
        for (key, share, was, now) in [
            ("width", "mso-width-percent", was.size.0, now.size.0),
            ("height", "mso-height-percent", was.size.1, now.size.1),
        ] {
            if was != now {
                style.measure(key, now);
                /* A share of the page would win over it. */
                style.drop(share);
            }
        }
    }
    match (was.anchor.as_deref(), now.anchor.as_deref()) {
        (None, None) => {}
        (Some(was), Some(now)) => moved(&mut style, was, now, points)?,
        (None, Some(now)) => floated(&mut style, now, points)?,
        (Some(_), None) => set_in_line(&mut style),
    }
    if was.turn != now.turn {
        turned(&mut style, now.turn);
    }
    let style = style.text();
    if shape.attr("style").unwrap_or_default() != style {
        tag = match style.is_empty() {
            true => without_attr(&tag, "style"),
            false => with_attr(&tag, "style", &escaped(&style)),
        };
    }
    let mut out = Out {
        src,
        at,
        tag,
        gone: Vec::new(),
        inside: String::new(),
    };
    wrapped(&mut out, shape, was, now);
    let patched = out.written()?;
    /* What was to change has changed. */
    let read = look(patched.as_bytes(), now.size)?;
    PARTS
        .iter()
        .all(|same| same(was, now) || same(&read, now))
        .then_some(patched)
}

/* ------------------------------------------------------------------ */
/* The bytes                                                           */
/* ------------------------------------------------------------------ */

/// Where the start tag of a shape stands, and its end tag (none when the start
/// tag closes itself).
pub(crate) struct Tag {
    pub open: Range<usize>,
    pub close: Option<Range<usize>>,
}

impl Tag {
    pub fn of(src: &str, shape: &Node) -> Option<Self> {
        let whole = src.get(shape.range.clone())?;
        /* A `>` may stand in a value. */
        let mut quote = None;
        let end = whole.bytes().position(|b| {
            match quote {
                Some(q) if q == b => quote = None,
                Some(_) => {}
                None if matches!(b, b'"' | b'\'') => quote = Some(b),
                None => return b == b'>',
            }
            false
        })? + 1;
        let from = shape.range.start;
        let close = match whole.get(..end)?.ends_with("/>") {
            true => None,
            false => Some(from + whole.rfind("</")?..shape.range.end),
        };
        Some(Tag {
            open: from..from + end,
            close,
        })
    }
}

/// The source with the new start tag, without what is `gone`, and with
/// `inside` as the shape's last child.
struct Out<'a> {
    src: &'a str,
    at: Tag,
    tag: String,
    gone: Vec<Range<usize>>,
    inside: String,
}

impl Out<'_> {
    fn written(mut self) -> Option<String> {
        if self.src.get(self.at.open.clone()) != Some(self.tag.as_str())
            || !self.gone.is_empty()
            || !self.inside.is_empty()
        {
            /* The same shape in DrawingML, packed: it says the old numbers. */
            self.tag = without_attr(&self.tag, "o:gfxdata");
        }
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        match &self.at.close {
            Some(close) => edits.push((close.start..close.start, self.inside)),
            /* A shape that closes itself opens for its first child. */
            None if !self.inside.is_empty() => {
                let open = self.tag.strip_suffix("/>")?.trim_end().to_string();
                let name = open.get(1..)?.split_whitespace().next()?;
                self.tag = format!("{open}>{}</{name}>", self.inside);
            }
            None => {}
        }
        edits.push((self.at.open.clone(), self.tag));
        edits.extend(self.gone.into_iter().map(|at| (at, String::new())));
        engine::sort::by_key(&mut edits, |(at, _)| (at.start, at.end));
        let mut out = String::with_capacity(self.src.len() + 64);
        let mut cursor = 0usize;
        for (at, new) in edits {
            out.push_str(self.src.get(cursor..at.start)?);
            out.push_str(&new);
            cursor = at.end;
        }
        out.push_str(self.src.get(cursor..)?);
        Some(out)
    }
}

/// The entries of a `style`, in the order and the spelling of the file.
pub(crate) struct Style {
    entries: Vec<String>,
}

impl Style {
    pub fn of(text: String) -> Self {
        let entries = match text.is_empty() {
            true => Vec::new(),
            false => text.split(';').map(str::to_string).collect(),
        };
        Style { entries }
    }

    fn is(entry: &str, key: &str) -> bool {
        entry
            .split_once(':')
            .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
    }

    fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|e| Self::is(e, key))
    }

    pub fn drop(&mut self, key: &str) {
        self.entries.retain(|e| !Self::is(e, key));
    }

    /// `key` says `value`: in its place, else behind the last entry.
    pub fn set(&mut self, key: &str, value: &str) {
        let new = format!("{key}:{value}");
        if !self.has(key) {
            /* An empty entry at the end is the semicolon there. */
            let end = match self.entries.last() {
                Some(last) if last.trim().is_empty() => self.entries.len() - 1,
                _ => self.entries.len(),
            };
            self.entries.insert(end, new);
            return;
        }
        for e in self.entries.iter_mut().filter(|e| Self::is(e, key)) {
            *e = new.clone();
        }
    }

    /// `key` is `emu` long, in the unit it had.
    fn measure(&mut self, key: &str, emu: i64) {
        let old = self.entries.iter().find(|e| Self::is(e, key));
        let old = old.and_then(|e| e.split_once(':')).map(|(_, v)| v.trim());
        let unit = UNITS.iter().find(|(name, _)| {
            let number = old.and_then(|v| v.strip_suffix(name));
            number.is_some_and(|n| n.trim().parse::<f64>().is_ok())
        });
        self.set(key, &length_in(emu, unit.unwrap_or(&UNITS[0])));
    }

    pub fn text(&self) -> String {
        self.entries.join(";")
    }
}

/// `style` as the value of an attribute in either kind of quotes.
pub(crate) fn escaped(style: &str) -> String {
    let mut out = String::with_capacity(style.len());
    for c in style.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The units a length is written in, and their EMU; the first where the file
/// had none of them.
const UNITS: [(&str, f64); 5] = [
    ("pt", 12_700.0),
    ("in", 914_400.0),
    ("cm", 360_000.0),
    ("mm", 36_000.0),
    ("px", 9_525.0),
];

/// `emu` with the fewest digits that are read back as it is.
fn length_in(emu: i64, (unit, per): &(&str, f64)) -> String {
    let v = emu as f64 / per;
    let digits = |n: usize| format!("{v:.n$}");
    let exact = |s: &String| {
        s.parse::<f64>()
            .is_ok_and(|v| (v * per).round() == emu as f64)
    };
    match (0..8).map(digits).find(exact) {
        _ if emu == 0 => "0".to_string(),
        Some(v) => v + unit,
        None => digits(8) + unit,
    }
}

pub(crate) fn length(emu: i64) -> String {
    length_in(emu, &UNITS[0])
}

fn decimal(v: f64) -> String {
    let v = format!("{v:.5}");
    let v = v.trim_end_matches('0').trim_end_matches('.');
    if matches!(v, "" | "-0") { "0" } else { v }.to_string()
}

/* ------------------------------------------------------------------ */
/* What changed                                                        */
/* ------------------------------------------------------------------ */

/// The words one axis of a place has in a style.
struct Axis {
    offset: &'static str,
    align: &'static str,
    relative: &'static str,
    share: &'static str,
}

const ACROSS: Axis = Axis {
    offset: "margin-left",
    align: "mso-position-horizontal",
    relative: "mso-position-horizontal-relative",
    share: "mso-left-percent",
};
const DOWN: Axis = Axis {
    offset: "margin-top",
    align: "mso-position-vertical",
    relative: "mso-position-vertical-relative",
    share: "mso-top-percent",
};

impl Axis {
    /// `points`: the shape stands where its points do, the style says no more.
    fn place(&self, style: &mut Style, to: FloatOffset, points: bool) -> Option<()> {
        match to {
            FloatOffset::Emu(v) => {
                if !points {
                    style.measure(self.offset, v);
                }
                /* A word there would win over the number. */
                if style.has(self.align) {
                    style.set(self.align, "absolute");
                }
            }
            FloatOffset::Align(to) => {
                if style.has(self.offset) {
                    style.set(self.offset, "0");
                }
                style.set(self.align, align_name(to));
            }
            /* The reader has no such place. */
            FloatOffset::PercentMilli(_) => return None,
        }
        style.drop(self.share);
        Some(())
    }
}

fn align_name(a: FloatAlign) -> &'static str {
    match a {
        FloatAlign::Left => "left",
        FloatAlign::Right => "right",
        FloatAlign::Center => "center",
        FloatAlign::Inside => "inside",
        FloatAlign::Outside => "outside",
        FloatAlign::Top => "top",
        FloatAlign::Bottom => "bottom",
    }
}

fn across_from(from: HRelativeFrom) -> &'static str {
    match from {
        HRelativeFrom::Page => "page",
        HRelativeFrom::Margin => "margin",
        HRelativeFrom::Column => "text",
        HRelativeFrom::Character => "char",
        HRelativeFrom::LeftMargin => "left-margin-area",
        HRelativeFrom::RightMargin => "right-margin-area",
        HRelativeFrom::InsideMargin => "inner-margin-area",
        HRelativeFrom::OutsideMargin => "outer-margin-area",
    }
}

fn down_from(from: VRelativeFrom) -> &'static str {
    match from {
        VRelativeFrom::Page => "page",
        VRelativeFrom::Margin => "margin",
        VRelativeFrom::Paragraph => "text",
        VRelativeFrom::Line => "line",
        VRelativeFrom::TopMargin => "top-margin-area",
        VRelativeFrom::BottomMargin => "bottom-margin-area",
        VRelativeFrom::InsideMargin => "inner-margin-area",
        VRelativeFrom::OutsideMargin => "outer-margin-area",
    }
}

/// The stacking number of an anchor: below zero behind the text.
fn layer(a: &FloatAnchor) -> String {
    let layer = i64::from(a.relative_height);
    match a.behind_doc {
        true => (layer - BEHIND_TEXT).min(-1),
        false => layer,
    }
    .to_string()
}

/// A style entry and the wrap distance it holds.
type Distance = (&'static str, fn(&FloatAnchor) -> i64);

const DISTANCES: [Distance; 4] = [
    ("mso-wrap-distance-left", |a| a.dist_left_emu),
    ("mso-wrap-distance-top", |a| a.dist_top_emu),
    ("mso-wrap-distance-right", |a| a.dist_right_emu),
    ("mso-wrap-distance-bottom", |a| a.dist_bottom_emu),
];

/// It floats and goes on floating.
fn moved(style: &mut Style, was: &FloatAnchor, now: &FloatAnchor, points: bool) -> Option<()> {
    if was.position_h.offset != now.position_h.offset {
        ACROSS.place(style, now.position_h.offset, points)?;
    }
    if was.position_h.relative_from != now.position_h.relative_from {
        style.set(ACROSS.relative, across_from(now.position_h.relative_from));
    }
    if was.position_v.offset != now.position_v.offset {
        DOWN.place(style, now.position_v.offset, points)?;
    }
    if was.position_v.relative_from != now.position_v.relative_from {
        style.set(DOWN.relative, down_from(now.position_v.relative_from));
    }
    if (was.behind_doc, was.relative_height) != (now.behind_doc, now.relative_height) {
        style.set("z-index", &layer(now));
    }
    for (key, of) in DISTANCES {
        if of(was) != of(now) {
            style.measure(key, of(now));
        }
    }
    Some(())
}

/// It leaves the line of text.
fn floated(style: &mut Style, now: &FloatAnchor, points: bool) -> Option<()> {
    /* Word's spelling of "in line" goes, then its order of a floating shape. */
    set_in_line(style);
    let kept = core::mem::take(&mut style.entries);
    style.set("position", "absolute");
    ACROSS.place(style, now.position_h.offset, points)?;
    DOWN.place(style, now.position_v.offset, points)?;
    style.entries.extend(kept);
    style.set("z-index", &layer(now));
    for (key, of) in DISTANCES {
        style.measure(key, of(now));
    }
    style.set(ACROSS.relative, across_from(now.position_h.relative_from));
    style.set(DOWN.relative, down_from(now.position_v.relative_from));
    Some(())
}

/// It goes into the line of text: what only a floating shape says goes.
fn set_in_line(style: &mut Style) {
    for key in ["position", "left", "top", "z-index"] {
        style.drop(key);
    }
    for axis in [ACROSS, DOWN] {
        for key in [axis.offset, axis.align, axis.relative, axis.share] {
            style.drop(key);
        }
    }
    for (key, _) in DISTANCES {
        style.drop(key);
    }
}

fn turned(style: &mut Style, (rotation, across, down): Turn) {
    match rotation {
        0 => style.drop("rotation"),
        v => style.set("rotation", &decimal(f64::from(v) / 60_000.0)),
    }
    match (across, down) {
        (false, false) => style.drop("flip"),
        (true, false) => style.set("flip", "x"),
        (false, true) => style.set("flip", "y"),
        (true, true) => style.set("flip", "x y"),
    }
}

/// The start tag of a line, a polyline or a curve with its points where `now`
/// has them: they are its size and, floating, its place.
fn through_points(
    shape: &Node,
    tag: String,
    style: &Style,
    was: &Look,
    now: &Look,
) -> Option<String> {
    let points = shape_vml::points(shape, true)?;
    let frame = shape_vml::frame_of(&points)?;
    let says = shape_vml::style_of(shape);
    /* The margins of a style are added to the points; the ones of a shape in
    the line of text go when it leaves it. */
    let margin = |key: &str| match was.anchor.is_some() && style.has(key) {
        true => says.len(key, super::measure::EMU_COORD).unwrap_or(0),
        false => 0,
    };
    let from = |part: fn(&FloatAnchor) -> FloatOffset, key: &str, stands: i64| match now.at(part) {
        Some(FloatOffset::Emu(v)) if was.at(part) != now.at(part) => v - margin(key),
        _ => stands,
    };
    let to = (
        from(|a| a.position_h.offset, "margin-left", frame.x_emu),
        from(|a| a.position_v.offset, "margin-top", frame.y_emu),
    );
    /* A side that did not change keeps what the points say. */
    let side = |was: i64, now: i64, stands: i64| if was == now { stands } else { now };
    let size = (
        side(was.size.0, now.size.0, frame.width_emu),
        side(was.size.1, now.size.1, frame.height_emu),
    );
    if to == (frame.x_emu, frame.y_emu) && size == (frame.width_emu, frame.height_emu) {
        return Some(tag);
    }
    let last = points.len().checked_sub(1)?;
    let place = |i: usize, v: i64, (v0, old): (i64, i64), (new0, new): (i64, i64)| {
        let along = match old {
            /* A level line that gets a height falls to its end. */
            0 => i64::from(i == last) * new,
            _ => (i128::from(v - v0) * i128::from(new) / i128::from(old)) as i64,
        };
        (new0 + along).clamp(-MAX_DRAWING_EMU, MAX_DRAWING_EMU)
    };
    let pairs = points.iter().enumerate().map(|(i, &(x, y))| {
        let x = place(i, x, (frame.x_emu, frame.width_emu), (to.0, size.0));
        let y = place(i, y, (frame.y_emu, frame.height_emu), (to.1, size.1));
        format!("{},{}", length(x), length(y))
    });
    if shape.is("polyline") {
        let list = pairs.collect::<Vec<_>>().join(",");
        return Some(with_attr(&tag, "points", &list));
    }
    let named = if shape.is("line") { LINE } else { CURVE };
    let mut out = tag;
    for ((name, _), pair) in named.iter().zip(pairs) {
        out = with_attr(&out, name, &pair);
    }
    Some(out)
}

fn wrap_name(wrap: WrapKind) -> Option<&'static str> {
    match wrap {
        WrapKind::None => None,
        WrapKind::Square => Some("square"),
        WrapKind::Tight => Some("tight"),
        WrapKind::Through => Some("through"),
        WrapKind::TopAndBottom => Some("topAndBottom"),
    }
}

/// The `<w10:wrap>` of the shape: how the text goes around it, and once more
/// what its place is measured from.
fn wrapped(out: &mut Out, shape: &Node, was: &Look, now: &Look) {
    let says = |look: &Look| {
        look.at(|a| {
            (
                a.wrap,
                a.position_h.relative_from,
                a.position_v.relative_from,
            )
        })
    };
    if says(was) == says(now) {
        return;
    }
    let old = shape.child("wrap");
    if let Some(old) = old {
        out.gone.push(old.range.clone());
    }
    let Some(now) = now.anchor.as_deref() else {
        return;
    };
    /* Only a shape in the line of text is locked to its place there. */
    if was.anchor.is_none()
        && let Some(lock) = shape.child("anchorlock")
    {
        out.gone.push(lock.range.clone());
    }
    /* A part that never had such an element may not know its namespace. */
    let stock = match out.src.contains("<w10:") {
        true => "<w10:wrap/>",
        false => "<w10:wrap xmlns:w10=\"urn:schemas-microsoft-com:office:word\"/>",
    };
    let mut tag = old
        .and_then(|n| out.src.get(n.range.clone()))
        .filter(|tag| tag.ends_with("/>"))
        .unwrap_or(stock)
        .to_string();
    let across = match now.position_h.relative_from {
        HRelativeFrom::Page => Some("page"),
        HRelativeFrom::Margin => Some("margin"),
        HRelativeFrom::Character => Some("char"),
        _ => None,
    };
    let down = match now.position_v.relative_from {
        VRelativeFrom::Page => Some("page"),
        VRelativeFrom::Margin => Some("margin"),
        VRelativeFrom::Line => Some("line"),
        _ => None,
    };
    let words = [
        ("type", wrap_name(now.wrap)),
        ("anchorx", across),
        ("anchory", down),
    ];
    for (name, value) in words {
        tag = match value {
            Some(v) => with_attr(&tag, name, v),
            None => without_attr(&tag, name),
        };
    }
    if words.iter().any(|(name, _)| attr(&tag, name).is_some()) {
        out.inside = tag;
    }
}
