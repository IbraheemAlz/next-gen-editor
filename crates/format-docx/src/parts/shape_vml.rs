//! Issue #856 — VML (ECMA-376 part 4, 14): the shapes of older documents and
//! of the fallback branch, lowered to the model DrawingML uses. Word's
//! horizontal line and its text watermark never come here: `page_vml` reads
//! them as objects of their own (issue #860).
//!
//! A `<v:shape>` draws its `path` — its own or its `<v:shapetype>`'s, which a
//! document writes once, at the first use: [`VmlTypes`] keeps them for the
//! rest of the part.

use super::picture_border::{line_of_sides, sides_of};
use super::shape::{Lowered, PartScope, Space, frame_without_picture};
use super::shape_color::{capped, hex, named};
use super::shape_tree::Node;
use super::textbox::{VmlStyle, apply_vml_inset, may_nest};
use super::vml_path;
use crate::schema::measure::{EMU_COORD, EMU_EXTENT, css_length_emu};
use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, FULL_SCALE, GradientRun, MAX_SHAPES, Shape,
    ShapeFill, ShapeFrame, ShapeGeometry, ShapeGradient, ShapeLine, ShapeLineCap, ShapeLineJoin,
    ShapeText, UnsupportedDrawing,
};
use engine::{FloatAnchor, FloatOffset, MAX_DRAWING_EMU, TextBoxStory};
use std::collections::HashMap;

/// The `<v:shapetype>`s met so far, by id.
#[derive(Default)]
pub(crate) struct VmlTypes(HashMap<String, Node>);

/// Shape types one part may define (Word knows about 200).
const MAX_TYPES: usize = 1_000;

/// A coordinate in the units of a group: far beyond any Word writes, and its
/// sums and differences still fit an `i64`.
const MAX_UNITS: f64 = 1e12;

/// The elements that draw.
const SHAPES: [&str; 9] = [
    "shape",
    "rect",
    "roundrect",
    "oval",
    "line",
    "polyline",
    "arc",
    "curve",
    "group",
];

/// The shape a `<w:pict>` / `<w:object>` is: its first one.
pub(crate) fn first_shape(object: &Node) -> Option<&Node> {
    let draws = |c: &&Node| SHAPES.iter().any(|s| c.is(s));
    object.children.iter().find(draws)
}

/// A line, a polyline and a curve are as large as their points reach.
pub(crate) fn is_drawn_by_points(shape: &Node) -> bool {
    ["line", "polyline", "curve"].iter().any(|s| shape.is(s))
}

pub(crate) fn style_of(shape: &Node) -> VmlStyle {
    VmlStyle::parse(shape.attr("style").unwrap_or_default(), &element(shape))
}

/// How large the shape of an object is and where it floats, for the reader
/// and for the check of a save (`schema::vml_patch`).
pub(crate) type Stand = ((i64, i64), Option<Box<FloatAnchor>>);

/// What the style of `shape` says; of one that is drawn by points where they
/// stand, from the margins its style names (as a rule none). `None` for
/// points nobody can read.
pub(crate) fn stands(shape: &Node) -> Option<Stand> {
    let style = style_of(shape);
    let mut anchor = style.anchor(shape.child("wrap").and_then(|w| w.attr("type")).as_deref());
    if !is_drawn_by_points(shape) {
        let side = |k: &str| style.len(k, EMU_EXTENT).unwrap_or(0);
        return Some(((side("width"), side("height")), anchor));
    }
    let frame = frame_of(&points(shape, true)?)?;
    if let Some(a) = anchor.as_mut() {
        for (offset, by) in [
            (&mut a.position_h.offset, frame.x_emu),
            (&mut a.position_v.offset, frame.y_emu),
        ] {
            if let FloatOffset::Emu(v) = offset {
                *v = (*v + by).clamp(-MAX_DRAWING_EMU, MAX_DRAWING_EMU);
            }
        }
    }
    Some(((frame.width_emu, frame.height_emu), anchor))
}

/// Lower the first VML shape of a `<w:pict>` / `<w:object>`. `None` leaves
/// the object as it is (a picture).
pub(crate) fn lower(
    object: &Node,
    source: &[u8],
    scope: &PartScope<'_>,
    types: &mut VmlTypes,
    text_box: bool,
) -> Option<Lowered> {
    for t in object.children.iter().filter(|c| c.is("shapetype")) {
        if let Some(id) = t.attr("id")
            && types.0.len() < MAX_TYPES
        {
            types.0.insert(id, t.clone());
        }
    }
    let Some(shape) = first_shape(object) else {
        let what = if object.is("object") {
            UnsupportedDrawing::EmbeddedObject
        } else {
            UnsupportedDrawing::Other
        };
        return Some(Drawing::unsupported(what, 0, 0).into());
    };
    let vml = Vml {
        scope,
        source,
        types,
        text_box,
    };
    /* A picture is painted from its bytes (`rel_id`), an OLE object from its
    preview picture. */
    if shape.child("imagedata").is_some() {
        return None;
    }
    let style = style_of(shape);
    let (extent, anchor) = stands(shape)?;
    if shape
        .child("textpath")
        .is_some_and(|t| t.on_vml("on", true))
    {
        /* WordArt in the text (issue #944). One that floats is a watermark,
        so what floats here has no letters: it paints nothing rather than
        a box across the page. */
        let drawing = if anchor.is_some() {
            Drawing::default()
        } else {
            Drawing::unsupported(UnsupportedDrawing::WordArt, extent.0, extent.1)
        };
        return Some(Lowered {
            drawing,
            extent: Some(extent),
            anchor,
        });
    }
    let mut shapes = Vec::new();
    let frame = turned(
        ShapeFrame {
            width_emu: extent.0,
            height_emu: extent.1,
            ..Default::default()
        },
        &style,
    );
    if is_drawn_by_points(shape) {
        let (geometry, _) = vml.points(shape, true)?;
        shapes.push(vml.shape(shape, frame, geometry));
    } else if shape.is("group") {
        vml.group(shape, frame, &mut shapes);
    } else {
        shapes.push(vml.shape(shape, frame, vml.geometry(shape)));
    }
    let drawing = Drawing {
        width_emu: extent.0,
        height_emu: extent.1,
        shapes,
        ..Default::default()
    };
    Some(Lowered {
        drawing: match shape.is("group") {
            true => drawing.into_group(frame.framing()),
            false => drawing,
        },
        extent: Some(extent),
        anchor,
    })
}

/// Issue #1376 — how a picture of its own is shown: with the line around it.
/// It has one when its shape says `stroked`, or else the type of the shape.
/// Word's type for a picture says that it has none, and so has one of a type
/// the document does not define. Without it the four sides may have borders.
pub(crate) fn picture_look(
    object: &Node,
    source: &[u8],
    scope: &PartScope<'_>,
    types: &VmlTypes,
) -> Option<Shape> {
    let shape = first_shape(object).filter(|s| s.child("imagedata").is_some())?;
    let vml = Vml {
        scope,
        source,
        types,
        text_box: false,
    };
    let kind = vml.shape_type(shape);
    let mut both = [Some(shape), kind].into_iter().flatten();
    let line = match both.any(|n| n.attr("stroked").is_some()) {
        true => vml.line(shape, kind),
        false => None,
    };
    let mut look = Shape {
        line: Some(line.or_else(|| line_of_sides(&sides_of(shape)))?),
        ..Shape::default()
    };
    look.repair_bounds();
    Some(look)
}

fn element(n: &Node) -> String {
    String::from_utf8_lossy(n.start.name().as_ref()).into_owned()
}

/// What a `<v:textbox>` and the style of its shape say about the place of
/// the text inside it.
pub(crate) fn apply_text_place(shape: &Node, story: &mut TextBoxStory) {
    if let Some(inset) = shape.child("textbox").and_then(|t| t.attr("inset")) {
        apply_vml_inset(&inset, story);
    }
    story.v_align = style_of(shape).v_align();
}

/// The turn of a shape (60 000ths of a degree, clockwise) and its mirrors
/// across and down.
pub(crate) type Turn = (i32, bool, bool);

pub(crate) fn turn_of(shape: &Node) -> Turn {
    turn(&style_of(shape))
}

fn turn(style: &VmlStyle) -> Turn {
    let flip = style.get("flip").unwrap_or_default();
    (style.rotation(), flip.contains('x'), flip.contains('y'))
}

/// A frame with the `rotation` and `flip` of a style. (A line from the lower
/// left to the upper right is one from the upper left, flipped.)
fn turned(frame: ShapeFrame, style: &VmlStyle) -> ShapeFrame {
    let (rotation, flip_h, flip_v) = turn(style);
    ShapeFrame {
        rotation,
        flip_h,
        flip_v,
        ..frame
    }
}

impl Node {
    /// A VML boolean (`t`, `f`, `true`, `on`, `1` …).
    pub(crate) fn on_vml(&self, qname: &str, default: bool) -> bool {
        self.attr(qname)
            .map_or(default, |v| matches!(v.trim(), "t" | "true" | "on" | "1"))
    }
}

struct Vml<'a> {
    scope: &'a PartScope<'a>,
    source: &'a [u8],
    types: &'a VmlTypes,
    /// See `shape::Reader`.
    text_box: bool,
}

impl Vml<'_> {
    /// The `<v:shapetype>` a `<v:shape type="#…">` names, while the document
    /// may read one again ([`PartScope::again`]).
    fn shape_type(&self, shape: &Node) -> Option<&Node> {
        let id = shape.attr("type")?;
        let kind = self.types.0.get(id.trim().trim_start_matches('#'))?;
        self.scope.may_read_again().then_some(kind)
    }

    fn group(&self, g: &Node, frame: ShapeFrame, out: &mut Vec<Shape>) {
        let pair = |k: &str, d: (i64, i64)| g.attr(k).and_then(|v| numbers(&v)).unwrap_or(d);
        let space = Space {
            frame,
            origin: pair("coordorigin", (0, 0)),
            extent: pair("coordsize", (1_000, 1_000)),
        };
        for c in &g.children {
            if out.len() >= MAX_SHAPES {
                return;
            }
            if !SHAPES.iter().any(|s| c.is(s)) {
                continue;
            }
            let style = style_of(c);
            if is_drawn_by_points(c) {
                if let Some((geometry, frame)) = self.points(c, false) {
                    let frame = space.place(turned(frame, &style));
                    out.push(self.shape(c, frame, geometry));
                }
                continue;
            }
            /* In the group's units, not lengths. */
            let side = |k: &str| {
                style
                    .get(k)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .map_or(0, units)
            };
            let frame = turned(
                ShapeFrame {
                    x_emu: side("left"),
                    y_emu: side("top"),
                    width_emu: side("width").max(0),
                    height_emu: side("height").max(0),
                    ..Default::default()
                },
                &style,
            );
            let frame = space.place(frame);
            if c.is("group") {
                self.group(c, frame, out);
            } else {
                let mut shape = self.shape(c, frame, self.geometry(c));
                if let Some(im) = c.child("imagedata") {
                    let key = im
                        .attr("r:id")
                        .and_then(|rid| self.scope.media.get(&rid).cloned());
                    shape.fill = key.map_or(ShapeFill::None, |key| ShapeFill::Picture {
                        key,
                        crop: Default::default(),
                    });
                    if !c.on_vml("stroked", false) {
                        shape.line = None;
                    }
                    frame_without_picture(&mut shape);
                }
                out.push(shape);
            }
        }
    }

    fn shape(&self, s: &Node, frame: ShapeFrame, geometry: ShapeGeometry) -> Shape {
        let kind = self.shape_type(s);
        let own_story = self.text_box && s.at(&["textbox", "txbxContent"]).is_some();
        Shape {
            frame,
            geometry,
            fill: if s.is("line") {
                ShapeFill::None
            } else {
                fill(s, kind)
            },
            line: self.line(s, kind),
            text: if own_story { None } else { self.text(s) },
            shadow: None,
            text_color: None,
            own_story,
        }
    }

    fn text(&self, s: &Node) -> Option<Box<ShapeText>> {
        let content = s.at(&["textbox", "txbxContent"])?;
        if !may_nest() {
            return None;
        }
        let bytes = self.source.get(content.range.clone())?;
        let mut story = TextBoxStory {
            body: self.scope.story(bytes),
            ..Default::default()
        };
        apply_text_place(s, &mut story);
        Some(Box::new(ShapeText {
            story,
            frame: None,
            turn: 0,
        }))
    }

    fn line(&self, s: &Node, kind: Option<&Node>) -> Option<ShapeLine> {
        let both = [Some(s), kind];
        let attr = |k: &str| both.iter().flatten().find_map(|n| n.attr(k));
        /* Word's shape types say that their corners are sharp; a shape with
        a stroke of its own (dashes) still has them. */
        let strokes = || both.iter().flatten().filter_map(|n| n.child("stroke"));
        let detail = |k: &str| strokes().find_map(|d| d.attr(k));
        let on = both
            .iter()
            .flatten()
            .find(|n| n.attr("stroked").is_some())
            .is_none_or(|n| n.on_vml("stroked", true))
            && strokes()
                .find(|d| d.attr("on").is_some())
                .is_none_or(|d| d.on_vml("on", true));
        if !on {
            return None;
        }
        let [r, g, b, _] = attr("strokecolor")
            .or_else(|| detail("color"))
            .and_then(|c| color(&c))
            .unwrap_or([0, 0, 0, 255]);
        let opacity = detail("opacity").and_then(|o| fraction(&o)).unwrap_or(1.0);
        let width = attr("strokeweight")
            .or_else(|| detail("weight"))
            .and_then(|w| css_length_emu(&w, 9_525.0, EMU_EXTENT, || "strokeweight".into()))
            .unwrap_or(9_525);
        let cap = match detail("endcap").as_deref() {
            Some("round") => ShapeLineCap::Round,
            Some("square") => ShapeLineCap::Square,
            _ => ShapeLineCap::Flat,
        };
        let head = |which: &str| arrow(&detail, which);
        Some(ShapeLine {
            width_emu: width,
            paint: ShapeFill::Solid([r, g, b, (opacity.clamp(0.0, 1.0) * 255.0).round() as u8]),
            dash: detail("dashstyle").map_or_else(Vec::new, |d| capped(dash(&d), cap)),
            cap,
            join: match detail("joinstyle").as_deref() {
                Some("miter") => ShapeLineJoin::Miter,
                Some("bevel") => ShapeLineJoin::Bevel,
                _ => ShapeLineJoin::Round,
            },
            head: head("start"),
            tail: head("end"),
            stripes: Default::default(),
        })
    }

    /// The outline of anything but a line of points.
    fn geometry(&self, s: &Node) -> ShapeGeometry {
        let with = |name: &str, adjust: Vec<(String, i64)>| ShapeGeometry::Preset {
            name: name.into(),
            adjust,
        };
        if s.is("rect") {
            return ShapeGeometry::default();
        }
        if s.is("oval") {
            return ShapeGeometry::preset("ellipse");
        }
        if s.is("roundrect") {
            let arc = s.attr("arcsize").and_then(|a| fraction(&a)).unwrap_or(0.2);
            let arc = (arc.clamp(0.0, 0.5) * 100_000.0).round() as i64;
            return with("roundRect", vec![("adj".into(), arc)]);
        }
        if s.is("arc") {
            /* From the top, clockwise. */
            let angle = |k: &str, d: f64| {
                let v = s.attr(k).and_then(|v| v.trim().parse::<f64>().ok());
                (((v.unwrap_or(d) - 90.0).rem_euclid(360.0)) * 60_000.0) as i64
            };
            return with(
                "arc",
                vec![
                    ("adj1".into(), angle("startangle", 0.0)),
                    ("adj2".into(), angle("endangle", 90.0)),
                ],
            );
        }
        let kind = self.shape_type(s);
        if let Some(path) = vml_path::outline(s, kind) {
            if let Some(kind) = kind {
                self.scope.read_again(kind.range.len() + path.len());
            }
            return ShapeGeometry::Custom(path);
        }
        /* A type the document never defined: Word knows it by its number. */
        s.attr("type")
            .and_then(|t| preset_of_type(&t))
            .map_or_else(ShapeGeometry::default, ShapeGeometry::preset)
    }

    /// `<v:line>`, `<v:polyline>`, `<v:curve>`: points in the units of the
    /// group they stand in (`lengths`: CSS lengths). The box they span and
    /// the outline inside it.
    fn points(&self, s: &Node, lengths: bool) -> Option<(ShapeGeometry, ShapeFrame)> {
        let points = points(s, lengths)?;
        let frame = frame_of(&points)?;
        let (x0, y0) = (frame.x_emu, frame.y_emu);
        let mut path = format!(
            "p w={} h={}{}\n",
            frame.width_emu,
            frame.height_emu,
            if s.is("polyline") { "" } else { " fill=none" }
        );
        let closed = points.len() > 2 && points.first() == points.last() && s.is("polyline");
        let last = points.len() - usize::from(closed);
        for (i, (x, y)) in points[..last].iter().enumerate() {
            let (x, y) = (x - x0, y - y0);
            path.push_str(&match (i, s.is("curve")) {
                (0, _) => format!("M {x} {y}\n"),
                (1, true) => format!("C {x} {y} "),
                (2, true) => format!("{x} {y} "),
                (_, true) => format!("{x} {y}\n"),
                (_, false) => format!("L {x} {y}\n"),
            });
        }
        if closed {
            path.push_str("Z\n");
        }
        Some((ShapeGeometry::Custom(path), frame))
    }
}

/// The points of a line, a polyline or a curve, in order: lengths, or numbers
/// in the units of a group.
pub(crate) fn points(s: &Node, lengths: bool) -> Option<Vec<(i64, i64)>> {
    let number = |v: &str| {
        if lengths {
            css_length_emu(v, 9_525.0, EMU_COORD, || element(s))
        } else {
            v.trim().parse::<f64>().ok().map(units)
        }
    };
    let pair = |k: &str, d: &str| -> Option<(i64, i64)> {
        let v = s.attr(k).unwrap_or_else(|| d.to_string());
        let (x, y) = places(&v);
        let of = |v: &str| if v.is_empty() { Some(0) } else { number(v) };
        Some((of(x)?, of(y)?))
    };
    if s.is("polyline") {
        let list = s.attr("points")?;
        let numbers: Vec<i64> = list
            .split([',', ' ', '\n', '\t'])
            .filter(|v| !v.is_empty())
            .take(20_000)
            .map_while(number)
            .collect();
        return Some(numbers.chunks_exact(2).map(|p| (p[0], p[1])).collect());
    }
    let named = if s.is("line") { LINE } else { CURVE };
    named.iter().map(|(k, d)| pair(k, d)).collect()
}

/// The attributes that hold the points of a line and of a curve, each with
/// what one that is missing says.
pub(crate) const LINE: &[(&str, &str)] = &[("from", "0,0"), ("to", "10,10")];
pub(crate) const CURVE: &[(&str, &str)] = &[
    ("from", "0,0"),
    ("control1", "10,10"),
    ("control2", "20,0"),
    ("to", "30,20"),
];

/// The box around `points`.
pub(crate) fn frame_of(points: &[(i64, i64)]) -> Option<ShapeFrame> {
    let (x0, x1) = span(points.iter().map(|p| p.0))?;
    let (y0, y1) = span(points.iter().map(|p| p.1))?;
    Some(ShapeFrame {
        x_emu: x0,
        y_emu: y0,
        width_emu: x1 - x0,
        height_emu: y1 - y0,
        ..Default::default()
    })
}

fn span(values: impl Iterator<Item = i64> + Clone) -> Option<(i64, i64)> {
    Some((values.clone().min()?, values.max()?))
}

/// The two places of `"x,y"` (or `"x y"`); VML leaves a zero out: `",720"`.
pub(super) fn places(v: &str) -> (&str, &str) {
    let v = v.trim();
    let (x, y) = v
        .split_once(',')
        .or_else(|| v.split_once(' '))
        .unwrap_or((v, ""));
    (x.trim(), y.trim())
}

/// `"x,y"`: two numbers.
fn numbers(v: &str) -> Option<(i64, i64)> {
    let of = |v: &str| {
        if v.is_empty() {
            return Some(0);
        }
        v.parse::<f64>().ok().map(units)
    };
    let (x, y) = places(v);
    Some((of(x)?, of(y).unwrap_or(0)))
}

/// A number in the units of a group.
fn units(v: f64) -> i64 {
    /* Not a number is 0, as every cast of one. */
    v.clamp(-MAX_UNITS, MAX_UNITS) as i64
}

/// What the shape `s` of the type `kind` is filled with.
pub(crate) fn fill(s: &Node, kind: Option<&Node>) -> ShapeFill {
    let both = [Some(s), kind];
    let attr = |k: &str| both.iter().flatten().find_map(|n| n.attr(k));
    let details = both.iter().flatten().find_map(|n| n.child("fill"));
    let on = both
        .iter()
        .flatten()
        .find(|n| n.attr("filled").is_some())
        .is_none_or(|n| n.on_vml("filled", true))
        && details.is_none_or(|d| d.on_vml("on", true));
    if !on {
        return ShapeFill::None;
    }
    let base = attr("fillcolor")
        .or_else(|| details.and_then(|d| d.attr("color")))
        .and_then(|c| color(&c))
        .unwrap_or([255, 255, 255, 255]);
    let share = |k: &str| {
        details
            .and_then(|d| fraction(&d.attr(k)?))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    };
    let faded = |[r, g, b, _]: [u8; 4], by: f64| [r, g, b, (by * 255.0).round() as u8];
    let first = faded(base, share("opacity"));
    let kind = details.and_then(|d| d.attr("type"));
    let (Some(d), Some("gradient" | "gradientRadial")) = (details, kind.as_deref()) else {
        return ShapeFill::Solid(first);
    };
    let second = d
        .attr("color2")
        .and_then(|c| color_beside(&c, base))
        .unwrap_or([255, 255, 255, 255]);
    let second = faded(second, share("o:opacity2"));
    let way = way_between(first, second, &d.attr("colors").unwrap_or_default());
    if kind.as_deref() == Some("gradientRadial") {
        let at = d.attr("focusposition").and_then(|p| {
            let (x, y) = p.split_once(',')?;
            Some((fraction(x).unwrap_or(0.0), fraction(y).unwrap_or(0.0)))
        });
        let (x, y) = at.unwrap_or((0.0, 0.0));
        return ShapeFill::Gradient(Box::new(around(&way, x, y)));
    }
    let angle = d.number("angle").unwrap_or(0);
    let focus = d
        .attr("focus")
        .and_then(|f| f.trim().trim_end_matches('%').parse::<f64>().ok())
        .unwrap_or(0.0);
    ShapeFill::Gradient(Box::new(along(&way, angle, focus as i64)))
}

/// A VML fraction: `0.5`, `50%` or `32768f` (65 536ths).
fn fraction(v: &str) -> Option<f64> {
    let v = v.trim();
    let n = if let Some(f) = v.strip_suffix('f') {
        f.trim().parse::<f64>().ok()? / 65_536.0
    } else if let Some(p) = v.strip_suffix('%') {
        p.trim().parse::<f64>().ok()? / 100.0
    } else {
        v.parse::<f64>().ok()?
    };
    n.is_finite().then_some(n)
}

/// A VML colour: `#4472c4 [3204]` (the theme's slot behind it), `red`,
/// `window`, `#fff`.
pub(super) fn color(v: &str) -> Option<[u8; 4]> {
    let word = v.split(['[', ' ']).find(|w| !w.is_empty())?;
    hex(word).or_else(|| named(word))
}

/// [`color`], or one made from the shape's first colour (`fill darken(118)`,
/// `fill lighten(51)`).
fn color_beside(v: &str, base: [u8; 4]) -> Option<[u8; 4]> {
    let Some(rest) = v.trim().strip_prefix("fill") else {
        return color(v);
    };
    let (what, rest) = rest.trim().split_once('(')?;
    let share = rest.split(')').next()?.trim().parse::<f64>().ok()? / 255.0;
    let share = share.clamp(0.0, 1.0);
    let towards = match what.trim() {
        "darken" => 0.0,
        "lighten" => 255.0,
        _ => return None,
    };
    let c = |v: u8| (towards + (f64::from(v) - towards) * share).round() as u8;
    Some([c(base[0]), c(base[1]), c(base[2]), base[3]])
}

/// `dashstyle`: a name, or lengths in line widths.
fn dash(v: &str) -> Vec<i64> {
    let units: &[i64] = match v.trim().to_ascii_lowercase().as_str() {
        "shortdash" => &[3, 1],
        "shortdot" => &[1, 1],
        "shortdashdot" => &[3, 1, 1, 1],
        "shortdashdotdot" => &[3, 1, 1, 1, 1, 1],
        "dot" => &[1, 3],
        "dash" => &[4, 3],
        "longdash" => &[8, 3],
        "dashdot" => &[4, 3, 1, 3],
        "longdashdot" => &[8, 3, 1, 3],
        "longdashdotdot" => &[8, 3, 1, 3, 1, 3],
        "solid" => &[],
        list => {
            let lengths: Vec<i64> = list
                .split([' ', ','])
                .filter(|p| !p.is_empty())
                .take(32)
                .map_while(|p| p.parse::<f64>().ok())
                .map(|n| (n.clamp(0.0, 1_000.0) * 1_000.0) as i64)
                .collect();
            return if lengths.len() % 2 == 0 && lengths.iter().any(|l| *l > 0) {
                lengths
            } else {
                Vec::new()
            };
        }
    };
    units.iter().map(|u| u * 1_000).collect()
}

fn arrow(detail: &dyn Fn(&str) -> Option<String>, which: &str) -> Option<ArrowHead> {
    let size = |k: &str| match detail(&format!("{which}arrow{k}")).as_deref() {
        Some("narrow" | "short") => ArrowSize::Small,
        Some("wide" | "long") => ArrowSize::Large,
        _ => ArrowSize::Medium,
    };
    Some(ArrowHead {
        kind: match detail(&format!("{which}arrow"))?.as_str() {
            "block" => ArrowKind::Triangle,
            "classic" => ArrowKind::Stealth,
            "diamond" => ArrowKind::Diamond,
            "oval" => ArrowKind::Oval,
            "open" => ArrowKind::Arrow,
            _ => return None,
        },
        width: size("width"),
        length: size("length"),
    })
}

/// Colours a gradient may run through between its two ends.
const MAX_BETWEEN: usize = 30;

/// The colours of a gradient from its first (0) to its second one
/// ([`FULL_SCALE`]): `listed` names those between them, as Office's presets do
/// (`colors="0 #5e9eff;26214f #85c2ff;1 #ffebfa"`).
fn way_between(first: [u8; 4], second: [u8; 4], listed: &str) -> Vec<(i64, [u8; 4])> {
    let mut way = vec![(0, first)];
    let stops = listed.split(';').filter_map(|stop| {
        let (at, c) = stop.trim().split_once(' ')?;
        let (at, [r, g, b, _]) = (fraction(at)?, color(c)?);
        let from = f64::from(first[3]);
        let opacity = from + (f64::from(second[3]) - from) * at;
        let at = (at * FULL_SCALE as f64) as i64;
        Some((at, [r, g, b, opacity.round() as u8]))
    });
    for stop in stops.take(MAX_BETWEEN) {
        if (way[way.len() - 1].0 + 1..FULL_SCALE).contains(&stop.0) {
            way.push(stop);
        }
    }
    way.push((FULL_SCALE, second));
    way
}

/// Office's gradient between two colours (VML and the binary format): it runs
/// from the bottom up, turned counter-clockwise by `angle` degrees; `focus` (a
/// percentage) is where the second colour stands.
pub fn gradient_along(first: [u8; 4], second: [u8; 4], angle: i64, focus: i64) -> ShapeGradient {
    along(&[(0, first), (FULL_SCALE, second)], angle, focus)
}

/// The same through all the colours of a `way` ([`way_between`]).
fn along(way: &[(i64, [u8; 4])], angle: i64, focus: i64) -> ShapeGradient {
    let mut way = way.to_vec();
    let at = match focus.clamp(-100, 100) {
        0 => 0,
        100 | -100 => FULL_SCALE,
        f => {
            if f < 0 {
                way = way
                    .iter()
                    .rev()
                    .map(|(t, c)| (FULL_SCALE - t, *c))
                    .collect();
            }
            f.rem_euclid(100) * FULL_SCALE / 100
        }
    };
    /* There and back again. */
    let mut stops = Vec::with_capacity(2 * way.len());
    if at > 0 {
        stops.extend(way.iter().map(|(t, c)| (t * at / FULL_SCALE, *c)));
    }
    if at < FULL_SCALE {
        let left = FULL_SCALE - at;
        let back = way.iter().rev();
        stops.extend(back.map(|(t, c)| (FULL_SCALE - t * left / FULL_SCALE, *c)));
    }
    stops.dedup();
    ShapeGradient {
        stops,
        run: GradientRun::Linear {
            angle: (90 - angle.rem_euclid(360)).rem_euclid(360) * 60_000,
            scaled: false,
        },
    }
}

/// The same outwards from a point of the box, given as shares of its sides.
pub fn gradient_around(first: [u8; 4], second: [u8; 4], x: f64, y: f64) -> ShapeGradient {
    around(&[(0, first), (FULL_SCALE, second)], x, y)
}

fn around(way: &[(i64, [u8; 4])], x: f64, y: f64) -> ShapeGradient {
    let back = way.iter().rev();
    ShapeGradient {
        stops: back.map(|(t, c)| (FULL_SCALE - t, *c)).collect(),
        run: GradientRun::Radial {
            x: (x * FULL_SCALE as f64) as i64,
            y: (y * FULL_SCALE as f64) as i64,
        },
    }
}

/// The preset a shape type number of Word's own (`#_x0000_t13`) stands for.
fn preset_of_type(id: &str) -> Option<&'static str> {
    preset_by_number(id.rsplit_once("_t")?.1.parse().ok()?)
}

/// The same by the number alone ([MS-ODRAW] 2.4.24, `MSOSPT`).
pub fn preset_by_number(n: usize) -> Option<&'static str> {
    #[rustfmt::skip]
    const NAMES: [(usize, &[&str]); 12] = [
        (1, &["rect", "roundRect", "ellipse", "diamond", "triangle", "rtTriangle", "parallelogram",
            "trapezoid", "hexagon", "octagon", "plus", "star5", "rightArrow"]),
        (15, &["homePlate", "cube"]),
        (19, &["arc", "line", "plaque", "can", "donut"]),
        (32, &["straightConnector1", "bentConnector2", "bentConnector3", "bentConnector4",
            "bentConnector5", "curvedConnector2", "curvedConnector3", "curvedConnector4",
            "curvedConnector5", "callout1", "callout2", "callout3", "accentCallout1",
            "accentCallout2", "accentCallout3", "borderCallout1", "borderCallout2",
            "borderCallout3", "accentBorderCallout1", "accentBorderCallout2",
            "accentBorderCallout3", "ribbon", "ribbon2", "chevron", "pentagon", "noSmoking",
            "star8", "star16", "star32", "wedgeRectCallout", "wedgeRoundRectCallout",
            "wedgeEllipseCallout", "wave", "foldedCorner", "leftArrow", "downArrow", "upArrow",
            "leftRightArrow", "upDownArrow", "irregularSeal1", "irregularSeal2", "lightningBolt",
            "heart"]),
        (76, &["quadArrow", "leftArrowCallout", "rightArrowCallout", "upArrowCallout",
            "downArrowCallout", "leftRightArrowCallout", "upDownArrowCallout", "quadArrowCallout",
            "bevel", "leftBracket", "rightBracket", "leftBrace", "rightBrace", "leftUpArrow",
            "bentUpArrow", "bentArrow", "star24", "stripedRightArrow", "notchedRightArrow",
            "blockArc", "smileyFace", "verticalScroll", "horizontalScroll", "circularArrow"]),
        (101, &["uturnArrow", "curvedRightArrow", "curvedLeftArrow", "curvedUpArrow",
            "curvedDownArrow", "cloudCallout", "ellipseRibbon", "ellipseRibbon2",
            "flowChartProcess", "flowChartDecision", "flowChartInputOutput",
            "flowChartPredefinedProcess", "flowChartInternalStorage", "flowChartDocument",
            "flowChartMultidocument", "flowChartTerminator", "flowChartPreparation",
            "flowChartManualInput", "flowChartManualOperation", "flowChartConnector",
            "flowChartPunchedCard", "flowChartPunchedTape", "flowChartSummingJunction",
            "flowChartOr", "flowChartCollate", "flowChartSort", "flowChartExtract",
            "flowChartMerge", "flowChartOfflineStorage", "flowChartOnlineStorage",
            "flowChartMagneticTape", "flowChartMagneticDisk", "flowChartMagneticDrum",
            "flowChartDisplay", "flowChartDelay"]),
        (176, &["flowChartAlternateProcess", "flowChartOffpageConnector"]),
        (182, &["leftRightUpArrow", "sun", "moon", "bracketPair", "bracePair", "star4",
            "doubleWave"]),
        (202, &["rect"]),
        (75, &["rect"]),
        (201, &["rect"]),
        (18, &["star16"]),
    ];
    NAMES
        .iter()
        .find_map(|(from, names)| names.get(n.checked_sub(*from)?).copied())
}
