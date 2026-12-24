//! Issue #856 — the shapes of a drawing ([`engine::drawing`]) lowered to the
//! items both painters walk ([`crate::drawing`]): outline, fill, line, arrow
//! heads, and the box its text stands in. Laying that text out is the
//! caller's (it knows styles and fonts).

use crate::boxes::{Point, Size};
use crate::drawing::{DrawingImage, DrawingItem};
use crate::shape_geometry::{OutlinePath, PathFill, outline};
use crate::shape_shadow::shadow;
use crate::vector::{
    GradientStop, LineCap, LineJoin, PathItem, PathSeg, Transform, VectorPaint, VectorPath,
    VectorStroke, normalized_stops,
};
use engine::drawing::{
    ArrowHead, ArrowKind, ArrowSize, Drawing, FULL_SCALE, GradientRun, LineStripes, OnResize,
    Shape, ShapeFill, ShapeFrame, ShapeGeometry, ShapeLine, ShapeLineCap, ShapeLineJoin, Turns,
};
use std::borrow::Cow;
use std::sync::Arc;

/// The line a width of zero asks for: as thin as can be drawn (¼ pt).
pub(crate) const HAIRLINE_EMU: i64 = 3_175;

/// The narrowest line an arrow head still grows with (2 pt): thinner lines
/// all carry the head of this one.
const MIN_HEAD_LINE_EMU: f64 = 25_400.0;

/// Where a line may reach at a sharp corner, in line widths (Office's own
/// `<a:miter lim="800000"/>`).
const MITER_LIMIT: f32 = 8.0;

/// One shape, ready to paint.
#[derive(Debug, Clone)]
pub struct ShapePaint {
    /// In paint order, in the drawing's space (px).
    pub items: Vec<DrawingItem>,
    /// `[x0, y0, x1, y1]`: the rectangle the outline leaves for text,
    /// mirrored with the shape but not turned, in the drawing's space.
    pub text_rect: [f32; 4],
    pub text: TextPlace,
}

/// Where the text of a shape is laid out and how it is put into the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPlace {
    /// The box the lines are set in, insets included.
    pub size: Size,
    /// Maps that box, its top-left corner at 0, 0, into the drawing's space.
    pub transform: Transform,
}

/// The shapes of `drawing` for an extent of `width_emu` x `height_emu`. A
/// drawing that is one shape filling its box becomes a shape of the new
/// size; the members of a group are stretched with the space they stand in,
/// those of a canvas and of SmartArt are not ([`OnResize`]).
pub fn fitted(drawing: &Drawing, width_emu: i64, height_emu: i64) -> Cow<'_, [Shape]> {
    let (from_w, from_h) = (drawing.width_emu, drawing.height_emu);
    if (from_w, from_h) == (width_emu, height_emu) || drawing.on_resize == OnResize::Keep {
        return Cow::Borrowed(&drawing.shapes);
    }
    let mut shapes = drawing.shapes.clone();
    if drawing.on_resize == OnResize::Canvas {
        if let Some(canvas) = shapes.first_mut() {
            (canvas.frame.width_emu, canvas.frame.height_emu) = (width_emu, height_emu);
        }
        return Cow::Owned(shapes);
    }
    if drawing.lone_shape().is_some() {
        for s in &mut shapes {
            (s.frame.width_emu, s.frame.height_emu) = (width_emu, height_emu);
        }
        return Cow::Owned(shapes);
    }
    /* The members of a group stand in its own space, which is turned with it
    (issue #1099): stretched is that space, not the one around it. */
    let turn = match drawing.turns {
        Turns::Group(turn) if !turn.is_upright() => Some(turn),
        _ => None,
    };
    /* A drawing as flat as a line has no height to stretch. */
    let by = |to: i64, from: i64| {
        if from > 0 {
            to as f64 / from as f64
        } else {
            1.0
        }
    };
    let (x, y) = (by(width_emu, from_w), by(height_emu, from_h));
    let stretched = |f: ShapeFrame| match &turn {
        None => f.stretched(x, y),
        Some(turn) => {
            let own = f.uncarried(turn, (from_w, from_h)).stretched(x, y);
            own.carried(turn, (width_emu, height_emu))
        }
    };
    for s in &mut shapes {
        s.frame = stretched(s.frame);
        if let Some(t) = s.text.as_mut() {
            t.frame = t.frame.map(stretched);
        }
    }
    Cow::Owned(shapes)
}

/// `shape` at `px` layout px to the EMU.
pub fn paint_shape(shape: &Shape, px: f64) -> ShapePaint {
    let frame = &shape.frame;
    let size = Size {
        width: (frame.width_emu as f64 * px) as f32,
        height: (frame.height_emu as f64 * px) as f32,
    };
    let transform = frame_transform(frame, px);
    let out = outline(
        &shape.geometry,
        frame.width_emu as f64,
        frame.height_emu as f64,
        px,
    );
    let mut items: Vec<DrawingItem> = shadow(shape, px).into_iter().collect();
    if let ShapeFill::Picture { key, crop } = &shape.fill {
        let image = DrawingItem::Image(DrawingImage {
            media_key: key.clone(),
            rect: [0.0, 0.0, size.width, size.height],
            crop: *crop,
            transform,
            washout: false,
        });
        match inside(&shape.geometry, &out.paths, transform) {
            Some(cut) => items.extend([DrawingItem::ClipPath(cut), image, DrawingItem::Unclip]),
            None => items.push(image),
        }
    }
    let fill = paint(&shape.fill, size);
    let stroke = shape.line.as_ref().and_then(|l| stroke(l, size, px));
    let mut push_at = |path: VectorPath,
                       fill: Option<VectorPaint>,
                       stroke: Option<VectorStroke>,
                       transform: Transform| {
        let item = PathItem {
            path,
            fill,
            /* Two outlines in one path leave a hole where they overlap. */
            even_odd: true,
            stroke,
            transform,
        };
        if item.visible_fill().is_some() || item.visible_stroke().is_some() {
            items.push(DrawingItem::Path(Arc::new(item)));
        }
    };
    let stripes = shape.line.as_ref().map(|l| stripes(shape, l, px));
    for (i, p) in out.paths.into_iter().enumerate() {
        let fill = fill.as_ref().and_then(|f| lit(f, p.fill));
        let stroke = stroke.as_ref().filter(|_| p.stroke);
        if let (Some(s), Some(stripes)) = (stroke, &stripes)
            && !stripes.is_empty()
            && is_closed(p.path.segs())
        {
            push_at(p.path, fill, None, transform);
            for stripe in stripes {
                let own = VectorStroke {
                    width: s.width * stripe.share,
                    ..s.clone()
                };
                if let Some(path) = stripe.paths.get(i) {
                    push_at(path.clone(), None, Some(own), stripe.place.then(transform));
                }
            }
            continue;
        }
        let mut push = |path, fill, stroke| push_at(path, fill, stroke, transform);
        let heads = match (stroke, shape.line.as_ref()) {
            (Some(s), Some(line)) => arrow_heads(&p.path, line, s.width, px),
            _ => None,
        };
        let Some((line_path, heads)) = heads else {
            push(p.path, fill, stroke.cloned());
            continue;
        };
        /* The fill keeps the whole outline; the line stops inside its
        heads. */
        push(p.path, fill, None);
        push(line_path, None, stroke.cloned());
        for (head, filled) in heads {
            let Some(s) = stroke else { continue };
            if filled {
                push(head, Some(s.paint.clone()), None);
            } else {
                push(
                    head,
                    None,
                    Some(VectorStroke {
                        dash: Vec::new(),
                        ..s.clone()
                    }),
                );
            }
        }
    }
    let text_rect = mirrored(out.text, frame, size);
    ShapePaint {
        text: text_place(shape, text_rect, transform_centre(frame, px), px),
        text_rect: [
            text_rect[0] + (frame.x_emu as f64 * px) as f32,
            text_rect[1] + (frame.y_emu as f64 * px) as f32,
            text_rect[2] + (frame.x_emu as f64 * px) as f32,
            text_rect[3] + (frame.y_emu as f64 * px) as f32,
        ],
        items,
    }
}

/// Issue #869 — what the picture that fills a shape is cut to: the faces of its
/// outline. `None` for a rectangle, and for an outline without a face (a
/// line): the picture shows whole.
fn inside(
    geometry: &ShapeGeometry,
    paths: &[OutlinePath],
    transform: Transform,
) -> Option<Arc<PathItem>> {
    if matches!(geometry, ShapeGeometry::Preset { name, .. } if name == "rect") {
        return None;
    }
    let (path, count) = faces(paths);
    (!path.is_empty()).then(|| {
        Arc::new(PathItem {
            path,
            fill: None,
            /* Faces that lie over each other are one inside. */
            even_odd: count == 1,
            stroke: None,
            transform,
        })
    })
}

/// The faces of an outline in one path, and how many there are.
pub(crate) fn faces(paths: &[OutlinePath]) -> (VectorPath, usize) {
    let mut path = VectorPath::new();
    let mut count = 0;
    for face in paths.iter().filter(|p| p.fill != PathFill::None) {
        path.append(&face.path);
        count += 1;
    }
    (path, count)
}

/// One of the lines that share the width of a compound one.
struct Stripe {
    /// The paths of the outline it follows, one for each of the shape's.
    paths: Vec<VectorPath>,
    /// From that outline's box into the shape's.
    place: Transform,
    /// Its own part of the width.
    share: f32,
}

/// Issue #1338 — the lines of a compound one (`<a:ln cmpd>`), each along the
/// outline of a box as much larger or smaller as it lies outside or inside the
/// middle. None for a single line. The standard names the kinds, not how wide
/// their parts are: these are shares of the whole, not measured in Word.
fn stripes(shape: &Shape, line: &ShapeLine, px: f64) -> Vec<Stripe> {
    /* How far outside the middle, how wide. */
    let lines: &[(f64, f32)] = match line.stripes {
        LineStripes::One => &[],
        LineStripes::Double => &[(1.0 / 3.0, 1.0 / 3.0), (-1.0 / 3.0, 1.0 / 3.0)],
        LineStripes::ThickThin => &[(0.2, 0.6), (-0.4, 0.2)],
        LineStripes::ThinThick => &[(0.4, 0.2), (-0.2, 0.6)],
        LineStripes::Triple => &[
            (5.0 / 12.0, 1.0 / 6.0),
            (0.0, 1.0 / 3.0),
            (-5.0 / 12.0, 1.0 / 6.0),
        ],
    };
    let (w, h) = (shape.frame.width_emu as f64, shape.frame.height_emu as f64);
    lines
        .iter()
        .map(|&(outside, share)| {
            let by = outside * line.width_emu.max(HAIRLINE_EMU) as f64;
            let side = |v: f64| (v + 2.0 * by).max(0.0);
            let around = outline(&shape.geometry, side(w), side(h), px);
            Stripe {
                paths: around.paths.into_iter().map(|p| p.path).collect(),
                place: Transform::translate((-by * px) as f32, (-by * px) as f32),
                share,
            }
        })
        .collect()
}

/// `true` when every line of the path comes back to where it began.
fn is_closed(segs: &[PathSeg]) -> bool {
    subpaths(segs).all(|sub| matches!(sub.last(), Some(PathSeg::Close)))
}

/// The centre of a frame in the drawing's space, px.
fn transform_centre(f: &ShapeFrame, px: f64) -> Point {
    Point {
        x: ((f.x_emu as f64 + f.width_emu as f64 / 2.0) * px) as f32,
        y: ((f.y_emu as f64 + f.height_emu as f64 / 2.0) * px) as f32,
    }
}

/// From the frame's own box (top-left corner at 0, 0) into the drawing:
/// mirrored, then turned about its centre.
pub(crate) fn frame_transform(f: &ShapeFrame, px: f64) -> Transform {
    let framing = f.framing();
    if framing.is_upright() {
        return Transform::translate((f.x_emu as f64 * px) as f32, (f.y_emu as f64 * px) as f32);
    }
    let centre = transform_centre(f, px);
    let [a, b, c, d] = framing.matrix_y_down().map(|v| v as f32);
    Transform::translate(
        (-(f.width_emu as f64) / 2.0 * px) as f32,
        (-(f.height_emu as f64) / 2.0 * px) as f32,
    )
    .then(Transform([a, b, c, d, 0.0, 0.0]))
    .then(Transform::translate(centre.x, centre.y))
}

/// A text rectangle after the shape around it was mirrored.
fn mirrored([l, t, r, b]: [f32; 4], f: &ShapeFrame, size: Size) -> [f32; 4] {
    let (l, r) = if f.flip_h {
        (size.width - r, size.width - l)
    } else {
        (l, r)
    };
    let (t, b) = if f.flip_v {
        (size.height - b, size.height - t)
    } else {
        (t, b)
    };
    [l, t, r, b]
}

/// Text turns with its shape and is never mirrored; in a shape that stands
/// on its head it stands on its head too.
fn text_place(shape: &Shape, rect: [f32; 4], centre: Point, px: f64) -> TextPlace {
    /* 60 000ths of a degree. */
    const HALF_TURN: i64 = 10_800_000;
    const QUARTER: i64 = HALF_TURN / 2;
    let frame = &shape.frame;
    let text = shape.text.as_deref();
    let turn = i64::from(text.map_or(0, |t| t.turn));
    let head = if frame.flip_v { HALF_TURN } else { 0 };
    let (mut size, middle, angle) = match text.and_then(|t| t.frame.as_ref()) {
        Some(own) => (
            Size {
                width: (own.width_emu as f64 * px) as f32,
                height: (own.height_emu as f64 * px) as f32,
            },
            transform_centre(own, px),
            i64::from(frame.rotation) + i64::from(own.rotation),
        ),
        None => {
            let [l, t, r, b] = rect;
            let size = Size {
                width: (r - l).max(0.0),
                height: (b - t).max(0.0),
            };
            let from_centre = Point {
                x: (l + r) / 2.0 - (frame.width_emu as f64 * px) as f32 / 2.0,
                y: (t + b) / 2.0 - (frame.height_emu as f64 * px) as f32 / 2.0,
            };
            let turned = turn_by(i64::from(frame.rotation)).apply(from_centre);
            (
                size,
                Point {
                    x: centre.x + turned.x,
                    y: centre.y + turned.y,
                },
                i64::from(frame.rotation) + head,
            )
        }
    };
    if turn.rem_euclid(HALF_TURN) == QUARTER {
        size = Size {
            width: size.height,
            height: size.width,
        };
    }
    TextPlace {
        size,
        transform: Transform::translate(-size.width / 2.0, -size.height / 2.0)
            .then(turn_by(angle + turn))
            .then(Transform::translate(middle.x, middle.y)),
    }
}

/// A clockwise turn of `angle` 60 000ths of a degree, exact at right angles.
fn turn_by(angle: i64) -> Transform {
    let framing = engine::ImageFraming {
        rotation: engine::ImageFraming::normalize_rotation(angle),
        ..Default::default()
    };
    let [a, b, c, d] = framing.matrix_y_down().map(|v| v as f32);
    Transform([a, b, c, d, 0.0, 0.0])
}

/// A fill as the paint of a box of `size`; `None` for no fill and for a
/// picture (which is no paint but an item of its own).
fn paint(fill: &ShapeFill, size: Size) -> Option<VectorPaint> {
    let gradient = match fill {
        ShapeFill::None | ShapeFill::Picture { .. } => return None,
        ShapeFill::Solid(c) => return Some(VectorPaint::Solid(*c)),
        ShapeFill::Gradient(g) => g,
    };
    let stops = normalized_stops(gradient.stops.iter().map(|(at, color)| GradientStop {
        offset: (*at as f64 / FULL_SCALE as f64) as f32,
        color: *color,
    }));
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let point = |x: f64, y: f64| Point {
        x: x as f32,
        y: y as f32,
    };
    Some(match gradient.run {
        GradientRun::Linear { angle, scaled } => {
            let (sin, cos) = (angle as f64 / 60_000.0).to_radians().sin_cos();
            let (mut dx, mut dy) = (cos, sin);
            if scaled {
                (dx, dy) = (w * cos, h * sin);
                let length = dx.hypot(dy);
                if length > 0.0 {
                    (dx, dy) = (dx / length, dy / length);
                }
            }
            /* The first and last colour stand at the corners the direction
            runs from and to. */
            let reach = ((w * dx).abs() + (h * dy).abs()) / 2.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            VectorPaint::Linear {
                from: point(cx - dx * reach, cy - dy * reach),
                to: point(cx + dx * reach, cy + dy * reach),
                stops,
            }
        }
        GradientRun::Radial { x, y } => {
            let share = |v: i64| (v as f64 / FULL_SCALE as f64).clamp(0.0, 1.0);
            let (x, y) = (share(x), share(y));
            let radius = |at: f64, side: f64| at.max(1.0 - at) * side * std::f64::consts::SQRT_2;
            VectorPaint::Radial {
                center: point(x * w, y * h),
                radii: Size {
                    width: radius(x, w) as f32,
                    height: radius(y, h) as f32,
                },
                stops,
            }
        }
    })
}

/// The paint of a face that is lit or shaded.
fn lit(paint: &VectorPaint, mode: PathFill) -> Option<VectorPaint> {
    let (towards, share) = match mode {
        PathFill::None => return None,
        PathFill::Normal => return Some(paint.clone()),
        PathFill::Lighten => (255.0, 0.4),
        PathFill::LightenLess => (255.0, 0.2),
        PathFill::Darken => (0.0, 0.4),
        PathFill::DarkenLess => (0.0, 0.2),
    };
    let blend = |[r, g, b, a]: [u8; 4]| {
        let c = |v: u8| (f32::from(v) + (towards - f32::from(v)) * share).round() as u8;
        [c(r), c(g), c(b), a]
    };
    let mut out = paint.clone();
    match &mut out {
        VectorPaint::Solid(c) => *c = blend(*c),
        VectorPaint::Linear { stops, .. } | VectorPaint::Radial { stops, .. } => {
            for s in stops {
                s.color = blend(s.color);
            }
        }
    }
    Some(out)
}

fn stroke(line: &ShapeLine, size: Size, px: f64) -> Option<VectorStroke> {
    let width = (line.width_emu.max(HAIRLINE_EMU) as f64 * px) as f32;
    Some(VectorStroke {
        paint: paint(&line.paint, size)?,
        width,
        dash: line
            .dash
            .iter()
            .map(|d| *d as f32 / 1_000.0 * width)
            .collect(),
        cap: match line.cap {
            ShapeLineCap::Flat => LineCap::Butt,
            ShapeLineCap::Round => LineCap::Round,
            ShapeLineCap::Square => LineCap::Square,
        },
        join: match line.join {
            ShapeLineJoin::Round => LineJoin::Round,
            ShapeLineJoin::Bevel => LineJoin::Bevel,
            ShapeLineJoin::Miter => LineJoin::Miter,
        },
        miter_limit: MITER_LIMIT,
    })
}

/// What stands at the ends of the open lines of `path`: the path cut back so
/// that it ends inside its heads, and the heads (`true` = filled, `false` =
/// drawn as a line). `None` when nothing changes.
fn arrow_heads(
    path: &VectorPath,
    line: &ShapeLine,
    width: f32,
    px: f64,
) -> Option<(VectorPath, Vec<(VectorPath, bool)>)> {
    if line.head.is_none() && line.tail.is_none() {
        return None;
    }
    let unit = width.max((MIN_HEAD_LINE_EMU * px) as f32);
    let mut out = VectorPath::new();
    let mut heads = Vec::new();
    for sub in subpaths(path.segs()) {
        let mut sub = sub.to_vec();
        if !matches!(sub.last(), Some(PathSeg::Close)) && sub.len() > 1 {
            for (end, at_start) in [(line.head, true), (line.tail, false)] {
                let Some(end) = end else { continue };
                let Some((tip, dir, room)) = line_end(&sub, at_start) else {
                    continue;
                };
                let head = head_path(end, tip, dir, unit, width);
                let back = head.cut_back.min(room * 0.9);
                pull_back(&mut sub, at_start, dir, back);
                heads.push((head.path, head.filled));
            }
        }
        for seg in sub {
            match seg {
                PathSeg::MoveTo(p) => out.move_to(p.x, p.y),
                PathSeg::LineTo(p) => out.line_to(p.x, p.y),
                PathSeg::QuadTo(c, p) => out.quad_to(c.x, c.y, p.x, p.y),
                PathSeg::CubicTo(a, b, p) => out.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
                PathSeg::Close => out.close(),
            };
        }
    }
    (!heads.is_empty()).then_some((out, heads))
}

/// The segments of a path, one slice to a subpath.
fn subpaths(segs: &[PathSeg]) -> impl Iterator<Item = &[PathSeg]> {
    let mut rest = segs;
    std::iter::from_fn(move || {
        let (_, after) = rest.split_first()?;
        let len = after
            .iter()
            .position(|s| matches!(s, PathSeg::MoveTo(_)))
            .map_or(rest.len(), |i| i + 1);
        let (sub, next) = rest.split_at(len);
        rest = next;
        Some(sub)
    })
}

/// The points of a subpath in the order the pen meets them, controls
/// included.
fn points(sub: &[PathSeg]) -> Vec<Point> {
    let mut out = Vec::with_capacity(sub.len());
    for seg in sub {
        match *seg {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => out.push(p),
            PathSeg::QuadTo(c, p) => out.extend([c, p]),
            PathSeg::CubicTo(a, b, p) => out.extend([a, b, p]),
            PathSeg::Close => {}
        }
    }
    out
}

/// One end of a subpath: the point, the unit direction the line leaves it
/// in OUTWARDS, and how far it runs straight behind it.
fn line_end(sub: &[PathSeg], at_start: bool) -> Option<(Point, Point, f32)> {
    let mut points = points(sub);
    if !at_start {
        points.reverse();
    }
    let tip = *points.first()?;
    points.iter().skip(1).find_map(|p| {
        let (dx, dy) = (tip.x - p.x, tip.y - p.y);
        let length = dx.hypot(dy);
        (length > 1e-3).then(|| {
            (
                tip,
                Point {
                    x: dx / length,
                    y: dy / length,
                },
                length,
            )
        })
    })
}

/// Move one end of a subpath `by` px back along its direction (a curve's
/// nearest control with it, which keeps the direction).
fn pull_back(sub: &mut [PathSeg], at_start: bool, dir: Point, by: f32) {
    let shift = |p: &mut Point| {
        p.x -= dir.x * by;
        p.y -= dir.y * by;
    };
    if at_start {
        if let Some(PathSeg::MoveTo(p)) = sub.first_mut() {
            shift(p);
        }
        if let Some(PathSeg::CubicTo(a, _, _)) = sub.get_mut(1) {
            shift(a);
        }
    } else {
        match sub.last_mut() {
            Some(PathSeg::LineTo(p) | PathSeg::QuadTo(_, p)) => shift(p),
            Some(PathSeg::CubicTo(_, b, p)) => {
                shift(b);
                shift(p);
            }
            _ => {}
        }
    }
}

struct Head {
    path: VectorPath,
    filled: bool,
    /// How much shorter the line gets, so that it does not show beside the
    /// tip.
    cut_back: f32,
}

/// The head `end` with its tip at `tip`, pointing in `dir`. `unit` is the
/// line width it is sized by, `width` the line's own.
fn head_path(end: ArrowHead, tip: Point, dir: Point, unit: f32, width: f32) -> Head {
    let factor = |s: ArrowSize| match s {
        ArrowSize::Small => 2.0,
        ArrowSize::Medium => 3.0,
        ArrowSize::Large => 5.0,
    };
    let (length, half) = (factor(end.length) * unit, factor(end.width) * unit / 2.0);
    /* `along` back from the tip, `across` to the right of the direction. */
    let at = |along: f32, across: f32| Point {
        x: tip.x - dir.x * along - dir.y * across,
        y: tip.y - dir.y * along + dir.x * across,
    };
    match end.kind {
        ArrowKind::Triangle => Head {
            path: VectorPath::polyline(&[tip, at(length, half), at(length, -half)], true),
            filled: true,
            cut_back: length * 0.75,
        },
        ArrowKind::Stealth => Head {
            path: VectorPath::polyline(
                &[
                    tip,
                    at(length, half),
                    at(length * 2.0 / 3.0, 0.0),
                    at(length, -half),
                ],
                true,
            ),
            filled: true,
            cut_back: length * 0.6,
        },
        ArrowKind::Diamond => Head {
            path: VectorPath::polyline(
                &[
                    at(-length / 2.0, 0.0),
                    at(0.0, half),
                    at(length / 2.0, 0.0),
                    at(0.0, -half),
                ],
                true,
            ),
            filled: true,
            cut_back: 0.0,
        },
        ArrowKind::Oval => Head {
            path: VectorPath::ellipse(0.0, 0.0, length / 2.0, half)
                .transformed(Transform([dir.x, dir.y, -dir.y, dir.x, tip.x, tip.y])),
            filled: true,
            cut_back: 0.0,
        },
        ArrowKind::Arrow => Head {
            path: VectorPath::polyline(&[at(length, half), tip, at(length, -half)], false),
            filled: false,
            cut_back: width / 2.0,
        },
    }
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "shape_look_tests.rs"]
mod look_tests;
