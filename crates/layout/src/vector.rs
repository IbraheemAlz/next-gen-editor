//! Issue #856 — the vector vocabulary of the box tree: a [`PathItem`] is one
//! path with a fill, a stroke and an affine transform.
//!
//! It lives in `layout`, as plain data, because both painters read it from
//! here: `render` lowers it to a `DisplayCmd::DrawPath` (Canvas2D and Vello
//! share the display list), `format-pdf` — which walks the box tree itself —
//! writes PDF path operators. Neither re-derives geometry.
//!
//! **Coordinates.** Layout px, y down, relative to the owning
//! [`crate::DrawingBox`]'s top-left corner once [`PathItem::transform`] is
//! applied. The path, the gradient geometry and the stroke's width and dashes
//! are all in the item's OWN space: the transform maps the finished drawing,
//! as an SVG `transform` does — so a scaling transform scales the pen too. A
//! drawing whose lines must keep their width (a resized shape) lays its path
//! out at the final size instead of scaling it.
//!
//! **Bounded.** Whoever builds a path from a document bounds it
//! ([`MAX_PATH_SEGMENTS`]); the painters drop an item with a non-finite
//! number ([`PathItem::is_finite`]) instead of handing it to a back end.

use crate::boxes::{Point, Size};
use std::f32::consts::{FRAC_PI_2, TAU};

/// The most segments one path may hold. A document can describe a path of
/// any length; past this the builder of the path stops (what is there still
/// paints).
pub const MAX_PATH_SEGMENTS: usize = 100_000;

/// The most stops one gradient may hold (Office's own editor stops at 10).
pub const MAX_GRADIENT_STOPS: usize = 64;

/// The most pieces one dashed path is cut into: past it the stroke is solid.
/// A hostile dash length (a millionth of a pixel over a page-wide line) is
/// work without end for every back end.
pub const MAX_DASHES: f32 = 20_000.0;

/// An affine map `[a, b, c, d, e, f]` in canvas / PDF order:
/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform(pub [f32; 6]);

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(x: f32, y: f32) -> Self {
        Transform([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn scale(sx: f32, sy: f32) -> Self {
        Transform([sx, 0.0, 0.0, sy, 0.0, 0.0])
    }

    /// A rotation by `radians` about the origin; positive turns clockwise on
    /// the page (y grows down), as `<a:xfrm rot>` does.
    pub fn rotate(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Transform([c, s, -s, c, 0.0, 0.0])
    }

    /// First `self`, then `outer`.
    pub fn then(self, outer: Transform) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [oa, ob, oc, od, oe, of] = outer.0;
        Transform([
            oa * a + oc * b,
            ob * a + od * b,
            oa * c + oc * d,
            ob * c + od * d,
            oa * e + oc * f + oe,
            ob * e + od * f + of,
        ])
    }

    pub fn apply(self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * p.x + c * p.y + e,
            y: b * p.x + d * p.y + f,
        }
    }

    /// `Some((dx, dy))` when the map only moves: text can then be placed at
    /// its final origin instead of through a transform.
    pub fn as_translation(self) -> Option<(f32, f32)> {
        let [a, b, c, d, e, f] = self.0;
        (a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0).then_some((e, f))
    }

    /// The way back, for a map that turns, moves and mirrors.
    pub fn inverse(self) -> Transform {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        let [a, b, c, d] = [d / det, -b / det, -c / det, a / det];
        Transform([a, b, c, d, -(a * e + c * f), -(b * e + d * f)])
    }

    pub fn is_finite(self) -> bool {
        self.0.iter().all(|v| v.is_finite())
    }

    /// The largest factor by which the map stretches a length — what a pen
    /// width grows by at most.
    pub fn max_stretch(self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        (a * a + b * b).sqrt().max((c * c + d * d).sqrt())
    }

    /// The axis-aligned box `[x0, y0, x1, y1]` around the mapped box.
    pub fn map_rect(self, [x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
        let mut out = EMPTY_BOUNDS;
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            grow(&mut out, self.apply(Point { x, y }));
        }
        out
    }
}

/// An inverted box: growing it by one point makes it that point.
const EMPTY_BOUNDS: [f32; 4] = [
    f32::INFINITY,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
];

fn grow(b: &mut [f32; 4], p: Point) {
    b[0] = b[0].min(p.x);
    b[1] = b[1].min(p.y);
    b[2] = b[2].max(p.x);
    b[3] = b[3].max(p.y);
}

/// One segment of a [`VectorPath`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSeg {
    MoveTo(Point),
    LineTo(Point),
    /// Control point, end point.
    QuadTo(Point, Point),
    /// Two control points, end point.
    CubicTo(Point, Point, Point),
    Close,
}

/// A path: any number of open or closed subpaths.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorPath {
    segs: Vec<PathSeg>,
    /// Where the pen is and where the open subpath started.
    pen: Point,
    start: Point,
}

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

impl VectorPath {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn segs(&self) -> &[PathSeg] {
        &self.segs
    }

    /// The outlines of `other` behind the own ones.
    pub fn append(&mut self, other: &VectorPath) {
        self.segs.extend_from_slice(&other.segs);
        (self.pen, self.start) = (other.pen, other.start);
    }

    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    /// Whether nothing was left out for being past [`MAX_PATH_SEGMENTS`].
    pub fn is_whole(&self) -> bool {
        self.segs.len() < MAX_PATH_SEGMENTS
    }

    /// The pen position: the end of the last segment.
    pub fn pen(&self) -> Point {
        self.pen
    }

    /// Append one segment. A drawing segment with no subpath open starts one
    /// at the pen; past [`MAX_PATH_SEGMENTS`] nothing is added any more.
    fn push(&mut self, seg: PathSeg) {
        if self.segs.len() >= MAX_PATH_SEGMENTS {
            return;
        }
        let open = !matches!(self.segs.last(), None | Some(PathSeg::Close));
        match seg {
            PathSeg::MoveTo(p) => {
                self.pen = p;
                self.start = p;
            }
            PathSeg::Close => {
                if !open {
                    return;
                }
                self.pen = self.start;
            }
            PathSeg::LineTo(p) | PathSeg::QuadTo(_, p) | PathSeg::CubicTo(_, _, p) => {
                if !open {
                    self.segs.push(PathSeg::MoveTo(self.pen));
                    self.start = self.pen;
                }
                self.pen = p;
            }
        }
        self.segs.push(seg);
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.push(PathSeg::MoveTo(pt(x, y)));
        self
    }

    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.push(PathSeg::LineTo(pt(x, y)));
        self
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        self.push(PathSeg::QuadTo(pt(cx, cy), pt(x, y)));
        self
    }

    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        self.push(PathSeg::CubicTo(pt(c1x, c1y), pt(c2x, c2y), pt(x, y)));
        self
    }

    /// Close the open subpath (nothing when none is open).
    pub fn close(&mut self) -> &mut Self {
        self.push(PathSeg::Close);
        self
    }

    /// An elliptical arc from the pen, `<a:arcTo>`'s way: the pen stands on
    /// an axis-aligned ellipse of radii `rx` / `ry` at the angle `start`, and
    /// moves along it by `sweep` (radians, clockwise on the page). The angles
    /// are those of the RAY from the ellipse's centre (what the preset
    /// formulas compute with `at2`), not the ellipse's parameter — the two
    /// differ where `rx != ry`.
    pub fn arc_to(&mut self, rx: f32, ry: f32, start: f32, sweep: f32) -> &mut Self {
        if !(rx.is_finite() && ry.is_finite() && start.is_finite() && sweep.is_finite()) {
            return self;
        }
        /* More than one turn paints nothing new. */
        let sweep = sweep.clamp(-TAU, TAU);
        let (rx, ry) = (rx.abs(), ry.abs());
        let t0 = ray_to_parameter(start, rx, ry);
        let mut t1 = ray_to_parameter(start + sweep, rx, ry);
        /* `ray_to_parameter` keeps the angle's own turn, so the difference
        has the sweep's sign; a full turn is exactly one turn. */
        if sweep.abs() >= TAU {
            t1 = t0 + TAU.copysign(sweep);
        }
        let centre = pt(self.pen.x - rx * t0.cos(), self.pen.y - ry * t0.sin());
        self.ellipse_arc(centre, rx, ry, t0, t1 - t0);
        self
    }

    /// The Bézier pieces (at most a quarter turn each) of the ellipse from
    /// parameter `t0` by `dt`, appended to the open subpath.
    fn ellipse_arc(&mut self, c: Point, rx: f32, ry: f32, t0: f32, dt: f32) {
        if dt == 0.0 {
            return;
        }
        let n = ((dt.abs() / FRAC_PI_2) - 1e-4).ceil().clamp(1.0, 4.0);
        let step = dt / n;
        /* The standard circular-arc approximation: k = 4/3·tan(step/4). */
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let mut a = t0;
        for _ in 0..n as usize {
            let b = a + step;
            let (sa, ca) = a.sin_cos();
            let (sb, cb) = b.sin_cos();
            self.cubic_to(
                c.x + rx * (ca - k * sa),
                c.y + ry * (sa + k * ca),
                c.x + rx * (cb + k * sb),
                c.y + ry * (sb - k * cb),
                c.x + rx * cb,
                c.y + ry * sb,
            );
            a = b;
        }
    }

    /// A closed axis-aligned rectangle.
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut p = Self::new();
        p.move_to(x, y)
            .line_to(x + w, y)
            .line_to(x + w, y + h)
            .line_to(x, y + h)
            .close();
        p
    }

    /// A closed axis-aligned ellipse, from its leftmost point clockwise.
    pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Self {
        let mut p = Self::new();
        p.move_to(cx - rx, cy);
        p.ellipse_arc(pt(cx, cy), rx, ry, TAU / 2.0, TAU);
        p.close();
        p
    }

    /// The straight line from `a` to `b`.
    pub fn line(a: Point, b: Point) -> Self {
        let mut p = Self::new();
        p.move_to(a.x, a.y).line_to(b.x, b.y);
        p
    }

    /// Straight lines through `points`, closed or open.
    pub fn polyline(points: &[Point], closed: bool) -> Self {
        let mut p = Self::new();
        for (i, q) in points.iter().enumerate() {
            if i == 0 {
                p.move_to(q.x, q.y);
            } else {
                p.line_to(q.x, q.y);
            }
        }
        if closed {
            p.close();
        }
        p
    }

    /// The box `[x0, y0, x1, y1]` around every point, control points
    /// included (a curve lies inside its control hull). `None` for an empty
    /// path.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let mut out = EMPTY_BOUNDS;
        for seg in &self.segs {
            match *seg {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => grow(&mut out, p),
                PathSeg::QuadTo(a, p) => {
                    grow(&mut out, a);
                    grow(&mut out, p);
                }
                PathSeg::CubicTo(a, b, p) => {
                    grow(&mut out, a);
                    grow(&mut out, b);
                    grow(&mut out, p);
                }
                PathSeg::Close => {}
            }
        }
        (out[0] <= out[2]).then_some(out)
    }

    /// Every point mapped through `t`.
    pub fn transformed(&self, t: Transform) -> Self {
        let m = |p: Point| t.apply(p);
        VectorPath {
            segs: self
                .segs
                .iter()
                .map(|s| match *s {
                    PathSeg::MoveTo(p) => PathSeg::MoveTo(m(p)),
                    PathSeg::LineTo(p) => PathSeg::LineTo(m(p)),
                    PathSeg::QuadTo(a, p) => PathSeg::QuadTo(m(a), m(p)),
                    PathSeg::CubicTo(a, b, p) => PathSeg::CubicTo(m(a), m(b), m(p)),
                    PathSeg::Close => PathSeg::Close,
                })
                .collect(),
            pen: m(self.pen),
            start: m(self.start),
        }
    }

    pub fn is_finite(&self) -> bool {
        self.bounds()
            .is_none_or(|b| b.iter().all(|v| v.is_finite()))
            && self.segs.iter().all(|s| match *s {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => finite(p),
                PathSeg::QuadTo(a, p) => finite(a) && finite(p),
                PathSeg::CubicTo(a, b, p) => finite(a) && finite(b) && finite(p),
                PathSeg::Close => true,
            })
    }

    /// An upper bound of the path's length (the control polygon's).
    fn hull_length(&self) -> f32 {
        let mut len = 0.0;
        let mut pen = Point::default();
        let mut start = Point::default();
        let dist = |a: Point, b: Point| ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
        for seg in &self.segs {
            match *seg {
                PathSeg::MoveTo(p) => {
                    pen = p;
                    start = p;
                }
                PathSeg::LineTo(p) => {
                    len += dist(pen, p);
                    pen = p;
                }
                PathSeg::QuadTo(a, p) => {
                    len += dist(pen, a) + dist(a, p);
                    pen = p;
                }
                PathSeg::CubicTo(a, b, p) => {
                    len += dist(pen, a) + dist(a, b) + dist(b, p);
                    pen = p;
                }
                PathSeg::Close => {
                    len += dist(pen, start);
                    pen = start;
                }
            }
        }
        len
    }

    /// Heap bytes behind the path (the caches' byte budget).
    fn heap_bytes(&self) -> usize {
        std::mem::size_of_val(self.segs.as_slice())
    }
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

/// The ellipse parameter whose point lies on the ray at angle `a` from the
/// centre: `atan2(rx·sin a, ry·cos a)`, in the same turn as `a` — so a
/// difference of two parameters has the sign and the number of turns of the
/// difference of the angles.
fn ray_to_parameter(a: f32, rx: f32, ry: f32) -> f32 {
    if rx == ry || rx == 0.0 || ry == 0.0 {
        return a;
    }
    let turns = (a / TAU).floor();
    let rest = a - turns * TAU;
    let (s, c) = rest.sin_cos();
    let mut t = (rx * s).atan2(ry * c);
    if t < 0.0 {
        t += TAU;
    }
    /* A ray just short of a full turn must not wrap back to zero. */
    if rest > TAU * 0.75 && t < FRAC_PI_2 {
        t += TAU;
    }
    t + turns * TAU
}

/// One stop of a gradient: `offset` in `0.0..=1.0`, straight RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: [u8; 4],
}

/// What a path is filled or stroked with. The gradient geometry is in the
/// path's own space (it turns with the item's transform).
#[derive(Debug, Clone, PartialEq)]
pub enum VectorPaint {
    /// Straight (not premultiplied) RGBA.
    Solid([u8; 4]),
    /// From `from` (offset 0) to `to` (offset 1); the end colours continue
    /// past both ends.
    Linear {
        from: Point,
        to: Point,
        stops: Vec<GradientStop>,
    },
    /// From `center` (offset 0) outwards to the ellipse of `radii`
    /// (offset 1); the last colour continues outside.
    Radial {
        center: Point,
        radii: Size,
        stops: Vec<GradientStop>,
    },
}

impl VectorPaint {
    /// The gradient's stops (`None` for a solid paint).
    pub fn stops(&self) -> Option<&[GradientStop]> {
        match self {
            VectorPaint::Solid(_) => None,
            VectorPaint::Linear { stops, .. } | VectorPaint::Radial { stops, .. } => Some(stops),
        }
    }

    /// `true` when nothing of the paint is visible: a fully transparent
    /// colour, or a gradient made only of them (or without stops).
    pub fn is_invisible(&self) -> bool {
        match self {
            VectorPaint::Solid([_, _, _, a]) => *a == 0,
            VectorPaint::Linear { stops, .. } | VectorPaint::Radial { stops, .. } => {
                stops.iter().all(|s| s.color[3] == 0)
            }
        }
    }

    /// The one colour this paint amounts to: its own, or that of a gradient
    /// with a single stop or no extent (nothing to interpolate over).
    pub fn as_solid(&self) -> Option<[u8; 4]> {
        match self {
            VectorPaint::Solid(c) => Some(*c),
            VectorPaint::Linear { from, to, stops } => {
                (stops.len() == 1 || from == to).then(|| stops.last().map(|s| s.color))?
            }
            VectorPaint::Radial { radii, stops, .. } => {
                (stops.len() == 1 || radii.width <= 0.0 || radii.height <= 0.0)
                    .then(|| stops.last().map(|s| s.color))?
            }
        }
    }

    fn is_finite(&self) -> bool {
        match self {
            VectorPaint::Solid(_) => true,
            VectorPaint::Linear { from, to, stops } => {
                finite(*from) && finite(*to) && stops.iter().all(|s| s.offset.is_finite())
            }
            VectorPaint::Radial {
                center,
                radii,
                stops,
            } => {
                finite(*center)
                    && radii.width.is_finite()
                    && radii.height.is_finite()
                    && stops.iter().all(|s| s.offset.is_finite())
            }
        }
    }

    fn heap_bytes(&self) -> usize {
        self.stops().map_or(0, std::mem::size_of_val)
    }
}

/// Put gradient stops into the form every back end takes: offsets clamped
/// into `0.0..=1.0` and never falling, at most [`MAX_GRADIENT_STOPS`].
pub fn normalized_stops(stops: impl IntoIterator<Item = GradientStop>) -> Vec<GradientStop> {
    let mut out: Vec<GradientStop> = stops
        .into_iter()
        .filter(|s| s.offset.is_finite())
        .take(MAX_GRADIENT_STOPS)
        .map(|s| GradientStop {
            offset: s.offset.clamp(0.0, 1.0),
            color: s.color,
        })
        .collect();
    /* Stable: two stops at one offset are a hard colour change, in order. */
    engine::sort::by(&mut out, |a, b| a.offset.total_cmp(&b.offset));
    out
}

/// How an open line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// How two segments of a line meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// A path's line.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorStroke {
    pub paint: VectorPaint,
    /// Pen width; a stroke of width 0 paints nothing.
    pub width: f32,
    /// Alternating dash and gap lengths; empty = a solid line.
    pub dash: Vec<f32>,
    pub cap: LineCap,
    pub join: LineJoin,
    /// How far a mitred corner may reach, in pen widths (`stroke-miterlimit`).
    pub miter_limit: f32,
}

impl VectorStroke {
    /// A solid line of `width` in one colour, with mitred corners.
    pub fn solid(color: [u8; 4], width: f32) -> Self {
        VectorStroke {
            paint: VectorPaint::Solid(color),
            width,
            dash: Vec::new(),
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 8.0,
        }
    }
}

/// One painted path: fill first, then the line centred on the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct PathItem {
    pub path: VectorPath,
    pub fill: Option<VectorPaint>,
    /// Fill by the even-odd rule instead of the non-zero winding rule.
    pub even_odd: bool,
    pub stroke: Option<VectorStroke>,
    /// Maps the path's space to the drawing's.
    pub transform: Transform,
}

impl PathItem {
    /// `path` filled with one colour.
    pub fn filled(path: VectorPath, color: [u8; 4]) -> Self {
        PathItem {
            path,
            fill: Some(VectorPaint::Solid(color)),
            even_odd: false,
            stroke: None,
            transform: Transform::IDENTITY,
        }
    }

    /// `path` drawn as a line.
    pub fn stroked(path: VectorPath, stroke: VectorStroke) -> Self {
        PathItem {
            path,
            fill: None,
            even_odd: false,
            stroke: Some(stroke),
            transform: Transform::IDENTITY,
        }
    }

    pub fn with_stroke(mut self, stroke: VectorStroke) -> Self {
        self.stroke = Some(stroke);
        self
    }

    pub fn with_transform(mut self, transform: Transform) -> Self {
        self.transform = transform;
        self
    }

    /// The fill, when it paints something.
    pub fn visible_fill(&self) -> Option<&VectorPaint> {
        self.fill.as_ref().filter(|p| !p.is_invisible())
    }

    /// The line, when it paints something.
    pub fn visible_stroke(&self) -> Option<&VectorStroke> {
        self.stroke
            .as_ref()
            .filter(|s| s.width > 0.0 && !s.paint.is_invisible())
    }

    /// The dash pattern to paint the line with: empty for a solid line — and
    /// for a pattern no back end should be asked to cut ([`MAX_DASHES`]) or
    /// that is no pattern (a negative length, nothing but zeros).
    pub fn dash_pattern(&self) -> &[f32] {
        let Some(s) = &self.stroke else { return &[] };
        let period: f32 = s.dash.iter().sum();
        let usable = !s.dash.is_empty()
            && s.dash.iter().all(|d| d.is_finite() && *d >= 0.0)
            && period > 0.0
            && self.path.hull_length() / period * (s.dash.len() as f32) <= MAX_DASHES;
        if usable { &s.dash } else { &[] }
    }

    /// `false` when any number of the item is `NaN` or infinite: no back end
    /// is handed such an item (one bad operand makes a whole PDF page
    /// unreadable).
    pub fn is_finite(&self) -> bool {
        self.transform.is_finite()
            && self.path.is_finite()
            && self.fill.as_ref().is_none_or(VectorPaint::is_finite)
            && self.stroke.as_ref().is_none_or(|s| {
                s.width.is_finite() && s.miter_limit.is_finite() && s.paint.is_finite()
            })
    }

    /// The box `[x0, y0, x1, y1]` the painted item stays inside, in the
    /// drawing's space. `None` when the item paints nothing.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        Some(self.transform.map_rect(self.own_bounds()?))
    }

    /// [`Self::bounds`] in the item's own space: the path's box, grown by
    /// what the line adds (half its width, and as far as a mitred corner or
    /// a square cap can reach).
    pub fn own_bounds(&self) -> Option<[f32; 4]> {
        let stroke = self.visible_stroke();
        if self.visible_fill().is_none() && stroke.is_none() {
            return None;
        }
        let [x0, y0, x1, y1] = self.path.bounds()?;
        let reach = stroke.map_or(0.0, |s| {
            let corner = match s.join {
                LineJoin::Miter => s.miter_limit.max(1.0),
                LineJoin::Round | LineJoin::Bevel => 1.0,
            };
            let cap = match s.cap {
                LineCap::Square => std::f32::consts::SQRT_2,
                LineCap::Butt | LineCap::Round => 1.0,
            };
            s.width / 2.0 * corner.max(cap)
        });
        Some([x0 - reach, y0 - reach, x1 + reach, y1 + reach])
    }

    /// Heap bytes behind the item (its inline bytes are its owner's).
    pub fn heap_bytes(&self) -> usize {
        self.path.heap_bytes()
            + self.fill.as_ref().map_or(0, VectorPaint::heap_bytes)
            + self.stroke.as_ref().map_or(0, |s| {
                s.paint.heap_bytes() + std::mem::size_of_val(s.dash.as_slice())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn close(a: Point, x: f32, y: f32) {
        assert!(
            (a.x - x).abs() < 0.01 && (a.y - y).abs() < 0.01,
            "{a:?} != ({x}, {y})"
        );
    }

    #[test]
    fn a_transform_composes_inner_first() {
        let t = Transform::scale(2.0, 3.0).then(Transform::translate(10.0, 20.0));
        close(t.apply(pt(1.0, 1.0)), 12.0, 23.0);
        /* A quarter turn is clockwise on a y-down page. */
        let r = Transform::rotate(FRAC_PI_2);
        close(r.apply(pt(1.0, 0.0)), 0.0, 1.0);
        assert_eq!(
            Transform::translate(3.0, 4.0).as_translation(),
            Some((3.0, 4.0))
        );
        assert_eq!(r.as_translation(), None);
        assert!((Transform::scale(2.0, 3.0).max_stretch() - 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_segment_without_an_open_subpath_starts_one_at_the_pen() {
        let mut p = VectorPath::new();
        p.close();
        assert!(p.is_empty(), "nothing to close");
        p.move_to(1.0, 2.0).line_to(5.0, 2.0).close();
        assert_eq!(p.pen(), pt(1.0, 2.0));
        p.line_to(9.0, 9.0);
        assert_eq!(
            p.segs(),
            &[
                PathSeg::MoveTo(pt(1.0, 2.0)),
                PathSeg::LineTo(pt(5.0, 2.0)),
                PathSeg::Close,
                PathSeg::MoveTo(pt(1.0, 2.0)),
                PathSeg::LineTo(pt(9.0, 9.0)),
            ]
        );
    }

    #[test]
    fn a_path_stops_growing_at_its_bound() {
        let mut p = VectorPath::new();
        p.move_to(0.0, 0.0);
        for i in 0..(MAX_PATH_SEGMENTS + 10) {
            p.line_to(i as f32, 1.0);
        }
        assert_eq!(p.segs().len(), MAX_PATH_SEGMENTS);
    }

    /// `<a:arcTo>` from the leftmost point of an ellipse over its top.
    #[test]
    fn an_arc_starts_at_the_pen_and_ends_on_the_ellipse() {
        let mut p = VectorPath::new();
        p.move_to(0.0, 10.0).arc_to(20.0, 10.0, PI, FRAC_PI_2);
        close(p.pen(), 20.0, 0.0);
        assert_eq!(p.segs().len(), 2, "one Bézier per quarter turn");
        p.arc_to(20.0, 10.0, -FRAC_PI_2, PI);
        close(p.pen(), 20.0, 20.0);
        assert_eq!(p.segs().len(), 4);
        /* Counter-clockwise back to the start. */
        p.arc_to(20.0, 10.0, FRAC_PI_2, -3.0 * FRAC_PI_2);
        close(p.pen(), 0.0, 10.0);
    }

    /// The angles of an arc are those of the ray from the centre: at 45
    /// degrees a 2:1 ellipse is where the ray y = x meets it.
    #[test]
    fn arc_angles_are_ray_angles() {
        let mut p = VectorPath::new();
        p.move_to(20.0, 0.0).arc_to(20.0, 10.0, 0.0, PI / 4.0);
        let r = 1.0 / (1.0_f32 / 400.0 + 1.0 / 100.0).sqrt();
        close(p.pen(), r, r);
        /* The sweep keeps its sign across the start of a turn. */
        let mut q = VectorPath::new();
        q.move_to(20.0, 0.0).arc_to(20.0, 10.0, 0.0, -PI / 4.0);
        close(q.pen(), r, -r);
        let mut w = VectorPath::new();
        w.move_to(-r, r)
            .arc_to(20.0, 10.0, 3.0 * PI / 4.0, PI / 2.0);
        close(w.pen(), -r, -r);
    }

    #[test]
    fn a_full_turn_is_four_pieces_back_to_the_start() {
        let mut p = VectorPath::new();
        p.move_to(0.0, 10.0).arc_to(20.0, 10.0, PI, 3.0 * TAU);
        close(p.pen(), 0.0, 10.0);
        assert_eq!(p.segs().len(), 5);
        let e = VectorPath::ellipse(20.0, 10.0, 20.0, 10.0);
        assert_eq!(e.segs().len(), 6);
        let [x0, y0, x1, y1] = e.bounds().unwrap();
        assert!(x0.abs() < 0.01 && y0.abs() < 0.01);
        assert!((x1 - 40.0).abs() < 0.01 && (y1 - 20.0).abs() < 0.01);
    }

    #[test]
    fn bounds_hold_the_line_and_the_transform() {
        let item = PathItem::filled(VectorPath::rect(0.0, 0.0, 10.0, 10.0), [0, 0, 0, 255])
            .with_transform(Transform::translate(5.0, 5.0));
        assert_eq!(item.bounds(), Some([5.0, 5.0, 15.0, 15.0]));
        let mut round = VectorStroke::solid([0, 0, 0, 255], 4.0);
        round.join = LineJoin::Round;
        let item = item.with_stroke(round);
        assert_eq!(item.bounds(), Some([3.0, 3.0, 17.0, 17.0]));
        let turned = PathItem::filled(VectorPath::rect(-5.0, -1.0, 10.0, 2.0), [0, 0, 0, 255])
            .with_transform(Transform::rotate(FRAC_PI_2));
        let [x0, y0, x1, y1] = turned.bounds().unwrap();
        assert!((x0 + 1.0).abs() < 0.001 && (x1 - 1.0).abs() < 0.001);
        assert!((y0 + 5.0).abs() < 0.001 && (y1 - 5.0).abs() < 0.001);
    }

    #[test]
    fn an_item_that_paints_nothing_has_no_bounds() {
        let mut item = PathItem::filled(VectorPath::rect(0.0, 0.0, 9.0, 9.0), [1, 2, 3, 0]);
        assert_eq!(item.bounds(), None);
        item.stroke = Some(VectorStroke::solid([0, 0, 0, 255], 0.0));
        assert_eq!(item.bounds(), None);
        assert!(item.visible_fill().is_none() && item.visible_stroke().is_none());
    }

    #[test]
    fn a_non_finite_number_anywhere_is_seen() {
        let ok = PathItem::filled(VectorPath::rect(0.0, 0.0, 9.0, 9.0), [0, 0, 0, 255]);
        assert!(ok.is_finite());
        let mut bad = ok.clone();
        bad.path.line_to(f32::NAN, 1.0);
        assert!(!bad.is_finite());
        let mut bad = ok.clone();
        bad.transform = Transform::scale(f32::INFINITY, 1.0);
        assert!(!bad.is_finite());
        let mut bad = ok.clone();
        bad.fill = Some(VectorPaint::Linear {
            from: pt(0.0, f32::NAN),
            to: pt(1.0, 1.0),
            stops: Vec::new(),
        });
        assert!(!bad.is_finite());
        let bad = ok.with_stroke(VectorStroke::solid([0, 0, 0, 255], f32::NAN));
        assert!(!bad.is_finite());
    }

    /// A dash pattern a painter would never finish cutting is a solid line.
    #[test]
    fn hostile_dashes_are_a_solid_line() {
        let line = VectorPath::line(pt(0.0, 0.0), pt(1000.0, 0.0));
        let dashed = |dash: Vec<f32>| {
            let mut s = VectorStroke::solid([0, 0, 0, 255], 1.0);
            s.dash = dash;
            PathItem::stroked(line.clone(), s)
        };
        assert_eq!(dashed(vec![4.0, 3.0]).dash_pattern(), &[4.0, 3.0]);
        for bad in [
            vec![1e-6, 1e-6],
            vec![0.0, 0.0],
            vec![-1.0, 3.0],
            vec![f32::NAN, 1.0],
        ] {
            assert!(dashed(bad).dash_pattern().is_empty());
        }
    }

    #[test]
    fn stops_are_ordered_and_clamped() {
        let s = |offset: f32, v: u8| GradientStop {
            offset,
            color: [v, v, v, 255],
        };
        let out = normalized_stops([s(1.5, 3), s(-1.0, 1), s(0.5, 2), s(f32::NAN, 9)]);
        assert_eq!(out, vec![s(0.0, 1), s(0.5, 2), s(1.0, 3)]);
        let many = normalized_stops((0..500).map(|i| s(i as f32 / 500.0, 0)));
        assert_eq!(many.len(), MAX_GRADIENT_STOPS);
    }

    #[test]
    fn a_gradient_without_extent_is_its_last_colour() {
        let stops = vec![
            GradientStop {
                offset: 0.0,
                color: [1, 1, 1, 255],
            },
            GradientStop {
                offset: 1.0,
                color: [9, 9, 9, 255],
            },
        ];
        let flat = VectorPaint::Linear {
            from: pt(2.0, 2.0),
            to: pt(2.0, 2.0),
            stops: stops.clone(),
        };
        assert_eq!(flat.as_solid(), Some([9, 9, 9, 255]));
        let real = VectorPaint::Linear {
            from: pt(0.0, 0.0),
            to: pt(2.0, 2.0),
            stops,
        };
        assert_eq!(real.as_solid(), None);
    }
}
