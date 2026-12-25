//! The device context of a metafile: what the calls set, and what they paint.
//! Both formats draw into it; coordinates come in the units of the calls and
//! leave in the picture's.

use super::dib::{Dib, Look};
use super::{
    Across, Down, MAX_BITMAP_PIXELS, MAX_BITMAPS, MAX_LETTERS, MAX_MARKS, MAX_PIXELS, MAX_SAVED,
    MAX_SEGMENTS, MAX_WORDS, Mark, Metafile, Placed, What, Words,
};
use crate::boxes::{Point, Size};
use crate::vector::{
    GradientStop, LineCap, LineJoin, PathItem, PathSeg, Transform, VectorPaint, VectorPath,
    VectorStroke,
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub(super) type Color = [u8; 4];
pub(super) const BLACK: Color = [0, 0, 0, 255];
pub(super) const WHITE: Color = [255, 255, 255, 255];

/// `[a, b, c, d, e, f]` in the order of [`Transform`], in double precision:
/// the numbers of a file may lie far from its picture.
pub(super) type Map = [f64; 6];
pub(super) const UNMOVED: Map = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// First `first`, then `last`.
pub(super) fn then(first: Map, last: Map) -> Map {
    let [a, b, c, d, e, f] = first;
    let [oa, ob, oc, od, oe, of] = last;
    [
        oa * a + oc * b,
        ob * a + od * b,
        oa * c + oc * d,
        ob * c + od * d,
        oa * e + oc * f + oe,
        ob * e + od * f + of,
    ]
}

fn mapped([a, b, c, d, e, f]: Map, (x, y): (f64, f64)) -> (f64, f64) {
    (a * x + c * y + e, b * x + d * y + f)
}

/// A colour as the records write it: red in the lowest byte.
pub(super) fn color(v: u32) -> Color {
    let [r, g, b, _] = v.to_le_bytes();
    [r, g, b, 255]
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pen {
    color: Color,
    /// In the units of the calls; 0 is as thin as a line can be.
    width: f64,
    dash: &'static [f32],
    cap: LineCap,
    join: LineJoin,
}

impl Pen {
    /// `style`: [MS-WMF] 2.1.1.23, [MS-EMF] 2.1.25. `None` draws nothing.
    pub fn new(style: u32, width: f64, color: Color) -> Option<Pen> {
        let geometric = style & 0x1_0000 != 0;
        let thin = !geometric && width.abs() <= 1.0;
        let dash: &[f32] = match (style & 0xF, thin) {
            (1, true) => &[18.0, 6.0],
            (1, false) => &[3.0, 1.0],
            (2, true) => &[3.0, 3.0],
            (2, false) | (7, _) => &[1.0, 1.0],
            (3, true) => &[9.0, 6.0, 3.0, 6.0],
            (3, false) => &[3.0, 1.0, 1.0, 1.0],
            (4, true) => &[9.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            (4, false) => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            (5, _) => return None,
            _ => &[],
        };
        Some(Pen {
            color,
            width: width.abs(),
            dash,
            cap: match style & 0xF00 {
                _ if thin => LineCap::Butt,
                0x100 => LineCap::Square,
                0x200 => LineCap::Butt,
                _ => LineCap::Round,
            },
            join: match style & 0xF000 {
                0x1000 => LineJoin::Bevel,
                0x2000 => LineJoin::Miter,
                _ => LineJoin::Round,
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Brush {
    Hollow,
    Solid(Color),
    /// Lines in this colour, too fine for a page: they show as the mixture.
    Hatched(Color),
}

impl Brush {
    /// `style`: [MS-WMF] 2.1.1.4. A brush made of a picture has its own
    /// records.
    pub fn new(style: u32, color: Color) -> Brush {
        match style {
            1 => Brush::Hollow,
            2 => Brush::Hatched(color),
            _ => Brush::Solid(color),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Font {
    /// Negative: of the letters; positive: of their line; 0: any.
    pub height: f64,
    /// Tenths of a degree, against the clock.
    pub turn: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub charset: u8,
    pub family: String,
}

/// What a file makes and selects by number.
#[derive(Debug, Clone)]
pub(super) enum Object {
    Pen(Option<Pen>),
    Brush(Brush),
    Font(Font),
    /// A palette, a region: it only takes its number.
    Other,
}

/// What a raster operation does with the bitmap, or without one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Raster {
    Paint(Look),
    Fill(Color),
    /// With the brush.
    Pattern,
    /// It needs what is already painted.
    Nothing,
}

impl Raster {
    /// `code`: [MS-WMF] 2.1.1.31. A picture with a hole is painted in two
    /// steps, first its outline "and" the page, then the picture "or" it: the
    /// white of the one and the black of the other let the page through.
    pub fn of(code: u32, bitmap: bool) -> Raster {
        match (code, bitmap) {
            (0x0088_00C6 | 0x00B8_074A, true) => Raster::Paint(Look::Without([255; 3])),
            (0x00EE_0086 | 0x0066_0046 | 0x00E2_0746, true) => Raster::Paint(Look::Without([0; 3])),
            (0x0000_0042, _) => Raster::Fill(BLACK),
            (0x00FF_0062, _) => Raster::Fill(WHITE),
            (0x00F0_0021, _) => Raster::Pattern,
            (_, true) => Raster::Paint(Look::Plain),
            _ => Raster::Nothing,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Curve {
    Arc,
    Chord,
    Pie,
}

/// Everything SAVEDC puts aside.
#[derive(Debug, Clone)]
pub(super) struct State {
    /// The world transform.
    pub world: Map,
    /// Origin and size of the window and of the viewport it is mapped to.
    pub window: [f64; 4],
    pub viewport: [f64; 4],
    /// [MS-WMF] 2.1.1.16.
    pub mode: u32,
    pen: Option<Pen>,
    brush: Brush,
    pub font: Font,
    pub text_color: Color,
    pub back_color: Color,
    /// Text and hatches cover the ground behind them.
    pub covers: bool,
    /// [MS-WMF] 2.1.2.3.
    pub align: u32,
    pub even_odd: bool,
    pub clockwise: bool,
    /// Whether the pen's raster operation paints at all.
    pub paints: bool,
    at: (f64, f64),
    clip: Option<[f32; 4]>,
}

impl State {
    fn new() -> State {
        State {
            world: UNMOVED,
            window: [0.0, 0.0, 1.0, 1.0],
            viewport: [0.0, 0.0, 1.0, 1.0],
            mode: 1,
            pen: Pen::new(0, 0.0, BLACK),
            brush: Brush::Solid(WHITE),
            font: Font::default(),
            text_color: BLACK,
            back_color: WHITE,
            covers: true,
            align: 0,
            even_odd: true,
            clockwise: false,
            paints: true,
            at: (0.0, 0.0),
            clip: None,
        }
    }

    fn fill(&self) -> Option<Color> {
        match self.brush {
            Brush::Hollow => None,
            Brush::Solid(c) => Some(c),
            Brush::Hatched(c) if !self.covers => Some([c[0], c[1], c[2], 64]),
            Brush::Hatched(c) => {
                let mix =
                    |i: usize| ((u16::from(c[i]) + 3 * u16::from(self.back_color[i])) / 4) as u8;
                Some([mix(0), mix(1), mix(2), 255])
            }
        }
    }
}

/// A text to paint: its reference point, how far it is said to run, the options
/// of the call ([MS-WMF] 2.1.2.2) and the rectangle some of them are about.
pub(super) struct Line {
    pub text: String,
    pub at: (f64, f64),
    pub advance: Option<f64>,
    pub options: u32,
    pub rect: Option<[f64; 4]>,
}

/// The longest text of one record, in characters.
const MAX_LINE: usize = 4_096;
/// A line grows by the strokes that go on from it up to this many.
const MAX_JOINED: usize = 10_000;

pub(super) struct Canvas {
    size: Size,
    /// Where the picture begins, in device units.
    origin: (f64, f64),
    /// Device units per millimetre, for the map modes that count in them.
    per_mm: (f64, f64),
    pub state: State,
    saved: Vec<State>,
    /// The path being described (BEGINPATH) and the one that is ready.
    open: Option<VectorPath>,
    ready: Option<VectorPath>,
    marks: Vec<Mark>,
    bitmaps: Vec<Dib>,
    segments: usize,
    words: usize,
    letters: usize,
    pixels: u64,
    /// [`Metafile::cut_short`].
    pub cut_short: bool,
}

impl Canvas {
    pub fn new(size: Size, origin: (f64, f64), per_mm: (f64, f64)) -> Canvas {
        Canvas {
            size,
            origin,
            per_mm,
            state: State::new(),
            saved: Vec::new(),
            open: None,
            ready: None,
            marks: Vec::new(),
            bitmaps: Vec::new(),
            segments: 0,
            words: 0,
            letters: 0,
            pixels: 0,
            cut_short: false,
        }
    }

    pub fn finish(self) -> Metafile {
        Metafile {
            size: self.size,
            marks: self.marks,
            key: 0,
            cut_short: self.cut_short,
            bitmaps: self.bitmaps,
        }
    }

    /// From the units of the calls to the picture's.
    fn map(&self) -> Map {
        let [wx, wy, ww, wh] = self.state.window;
        let [vx, vy, vw, vh] = self.state.viewport;
        /* Millimetres in a unit of the map modes that go up the page. */
        let up = |mm: f64| (self.per_mm.0 * mm, -self.per_mm.1 * mm);
        let (sx, sy) = match self.state.mode {
            2 => up(0.1),
            3 => up(0.01),
            4 => up(0.254),
            5 => up(0.0254),
            6 => up(25.4 / 1440.0),
            7 | 8 => {
                let of = |v: f64, w: f64| if w == 0.0 { 1.0 } else { v / w };
                let (sx, sy) = (of(vw, ww), of(vh, wh));
                if self.state.mode == 7 {
                    let one = sx.abs().min(sy.abs());
                    (one.copysign(sx), one.copysign(sy))
                } else {
                    (sx, sy)
                }
            }
            _ => (1.0, 1.0),
        };
        let page = [
            sx,
            0.0,
            0.0,
            sy,
            vx - wx * sx - self.origin.0,
            vy - wy * sy - self.origin.1,
        ];
        then(self.state.world, page)
    }

    fn place(&self, p: (f64, f64)) -> Point {
        let (x, y) = mapped(self.map(), p);
        Point {
            x: x as f32,
            y: y as f32,
        }
    }

    /// The box of a rectangle of the calls, `[x0, y0, x1, y1]`.
    fn box_of(&self, [l, t, r, b]: [f64; 4]) -> [f32; 4] {
        let corners = [(l, t), (r, t), (r, b), (l, b)].map(|p| self.place(p));
        let xs = corners.map(|p| p.x);
        let ys = corners.map(|p| p.y);
        let least = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min);
        let most = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
        [least(xs), least(ys), most(xs), most(ys)]
    }

    pub fn save(&mut self) {
        if self.saved.len() < MAX_SAVED {
            self.saved.push(self.state.clone());
        }
    }

    /// Back to the `n`-th state put aside (from 1), or the `-n`-th from the
    /// end.
    pub fn restore(&mut self, n: i32) {
        let there = self.saved.len();
        let steps = n.unsigned_abs() as usize;
        let keep = if n < 0 {
            there.checked_sub(steps)
        } else {
            steps.checked_sub(1)
        };
        if let Some(keep) = keep.filter(|k| *k < there) {
            self.saved.truncate(keep + 1);
            if let Some(state) = self.saved.pop() {
                self.state = state;
            }
        }
    }

    pub fn select(&mut self, object: &Object) {
        match object {
            Object::Pen(p) => self.state.pen = p.clone(),
            Object::Brush(b) => self.state.brush = *b,
            Object::Font(f) => self.state.font = f.clone(),
            Object::Other => {}
        }
    }

    pub fn brush(&self) -> Brush {
        self.state.brush
    }

    // --- clipping ---------------------------------------------------------

    /// Keep to `rect` as well, given in the units of the calls.
    pub fn clip_to(&mut self, rect: [f64; 4]) {
        let rect = self.box_of(rect);
        self.clip_within(rect);
    }

    /// A side without an end (a map of a broken file) is one further away than a
    /// number of a file reaches: the painters write the sides and their distance.
    fn clip_within(&mut self, rect: [f32; 4]) {
        const FAR: f32 = 4e9;
        let [x0, y0, x1, y1] = rect.map(|v| v.clamp(-FAR, FAR));
        self.state.clip = Some(match self.state.clip {
            Some(c) => [c[0].max(x0), c[1].max(y0), c[2].min(x1), c[3].min(y1)],
            None => [x0, y0, x1, y1],
        });
    }

    /// The clip is `region`, of the device, and nothing else; `None`: there is
    /// none any more.
    pub fn clip_region(&mut self, region: Option<[f64; 4]>, within: bool) {
        let region = region.map(|[l, t, r, b]| {
            let (x, y) = self.origin;
            [l - x, t - y, r - x, b - y].map(|v| v as f32)
        });
        if !within {
            self.state.clip = None;
        }
        if let Some(region) = region {
            self.clip_within(region);
        }
    }

    // --- painting ---------------------------------------------------------

    fn mark(&mut self, what: What) {
        let hidden = self
            .state
            .clip
            .is_some_and(|[x0, y0, x1, y1]| !(x0 < x1 && y0 < y1));
        if hidden || !self.state.paints {
            return;
        }
        if self.marks.len() == MAX_MARKS {
            self.cut_short = true;
            return;
        }
        let clip = self.state.clip;
        self.marks.push(Mark { clip, what });
    }

    /// Count the segments of `path`; whether there is room for them.
    fn has_room(&mut self, path: &VectorPath) -> bool {
        self.segments = self.segments.saturating_add(path.segs().len());
        let fits = self.segments <= MAX_SEGMENTS;
        self.cut_short |= !fits;
        fits
    }

    fn stroke(&self) -> Option<VectorStroke> {
        let pen = self.state.pen.as_ref()?;
        let [a, b, c, d, ..] = self.map();
        let width = (pen.width * (a * d - b * c).abs().sqrt()) as f32;
        Some(VectorStroke {
            paint: VectorPaint::Solid(pen.color),
            width,
            dash: pen.dash.to_vec(),
            cap: pen.cap,
            join: pen.join,
            miter_limit: 10.0,
        })
    }

    fn paint(&mut self, path: VectorPath, fill: Option<VectorPaint>, stroke: Option<VectorStroke>) {
        let fits = self.has_room(&path);
        let item = PathItem {
            path,
            fill,
            even_odd: self.state.even_odd,
            stroke,
            transform: Transform::IDENTITY,
        };
        if fits && !(item.fill.is_none() && item.stroke.is_none()) && item.is_finite() {
            self.mark(What::Path(item));
        }
    }

    /// A figure is described: part of the open path, else painted. `on` says
    /// that it goes on from the current position.
    fn figure(&mut self, path: VectorPath, filled: bool, on: bool) {
        if self.open.is_none() {
            let fill = self.state.fill().filter(|_| filled);
            let stroke = self.stroke();
            if on && fill.is_none() && self.goes_on(&path, stroke.as_ref()) {
                return;
            }
            self.paint(path, fill.map(VectorPaint::Solid), stroke);
            return;
        }
        if self.has_room(&path)
            && let Some(open) = &mut self.open
        {
            append(open, &path, on);
        }
    }

    /// A line that begins where the last one ended, drawn with the same pen, is
    /// more of it: `LINETO` says every corner of a figure by itself.
    fn goes_on(&mut self, path: &VectorPath, stroke: Option<&VectorStroke>) -> bool {
        let clip = self.state.clip;
        let Some(Mark {
            clip: before,
            what: What::Path(last),
        }) = self.marks.last()
        else {
            return false;
        };
        let start = path.segs().first();
        let more = *before == clip
            && self.state.paints
            && last.fill.is_none()
            && last.stroke.as_ref() == stroke
            && start == Some(&PathSeg::MoveTo(last.path.pen()))
            && last.path.segs().len() < MAX_JOINED
            && last.path.segs().last() != Some(&PathSeg::Close)
            && path.is_finite();
        if more
            && self.has_room(path)
            && let Some(What::Path(last)) = self.marks.last_mut().map(|m| &mut m.what)
        {
            append(&mut last.path, path, true);
        }
        more
    }

    pub fn move_to(&mut self, p: (f64, f64)) {
        self.state.at = p;
        let Point { x, y } = self.place(p);
        if let Some(open) = &mut self.open {
            open.move_to(x, y);
        }
    }

    /// Straight lines from the current position, which goes along.
    pub fn lines_to(&mut self, points: &[(f64, f64)]) {
        let Some(&end) = points.last() else { return };
        let mut path = self.path_from(self.state.at);
        for &p in points {
            let Point { x, y } = self.place(p);
            path.line_to(x, y);
        }
        self.state.at = end;
        self.figure(path, false, true);
    }

    fn path_from(&self, p: (f64, f64)) -> VectorPath {
        let Point { x, y } = self.place(p);
        let mut path = VectorPath::new();
        path.move_to(x, y);
        path
    }

    /// Figures of straight lines, painted as one.
    pub fn polygons(&mut self, figures: &[Vec<(f64, f64)>], closed: bool) {
        let map = self.map();
        let mut path = VectorPath::new();
        for points in figures.iter().filter(|f| f.len() > 1) {
            for (i, &p) in points.iter().enumerate() {
                let (x, y) = mapped(map, p);
                if i == 0 {
                    path.move_to(x as f32, y as f32);
                } else {
                    path.line_to(x as f32, y as f32);
                }
            }
            if closed {
                path.close();
            }
        }
        if !path.is_empty() {
            self.figure(path, closed, false);
        }
    }

    /// Bezier curves, three points each: from the first of `points`, or `on`
    /// from the current position, which goes along.
    pub fn beziers(&mut self, points: &[(f64, f64)], on: bool) {
        let (start, points) = match points {
            [start, rest @ ..] if !on => (*start, rest),
            _ => (self.state.at, points),
        };
        let mut path = self.path_from(start);
        for c in points.chunks_exact(3) {
            let [a, b, p] = [c[0], c[1], c[2]].map(|p| self.place(p));
            path.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
            if on {
                self.state.at = c[2];
            }
        }
        if path.segs().len() > 1 {
            self.figure(path, false, on);
        }
    }

    /// Lines and curves mixed ([MS-EMF] 2.3.5.27): a type for every point.
    pub fn mixed(&mut self, points: &[(f64, f64)], types: &[u8]) {
        let mut steps = points.iter().copied().zip(types.iter().copied());
        while let Some((p, kind)) = steps.next() {
            match kind & 6 {
                6 => self.move_to(p),
                4 => {
                    let (Some((b, _)), Some((end, last))) = (steps.next(), steps.next()) else {
                        return;
                    };
                    self.beziers(&[p, b, end], true);
                    if last & 1 != 0 {
                        self.close_figure();
                    }
                    continue;
                }
                _ => self.lines_to(&[p]),
            }
            if kind & 1 != 0 {
                self.close_figure();
            }
        }
    }

    pub fn rectangle(&mut self, [l, t, r, b]: [f64; 4]) {
        self.polygons(&[vec![(l, t), (r, t), (r, b), (l, b)]], true);
    }

    pub fn round_rectangle(&mut self, rect: [f64; 4], (w, h): (f64, f64)) {
        let [l, t, r, b] = upright(rect);
        let (rx, ry) = (
            (w.abs() / 2.0).min((r - l) / 2.0),
            (h.abs() / 2.0).min((b - t) / 2.0),
        );
        if !(rx > 0.0 && ry > 0.0) {
            self.rectangle(rect);
            return;
        }
        let map = self.map();
        let mut path = VectorPath::new();
        for (i, (cx, cy)) in [
            (l + rx, t + ry),
            (r - rx, t + ry),
            (r - rx, b - ry),
            (l + rx, b - ry),
        ]
        .into_iter()
        .enumerate()
        {
            let ellipse = Ellipse { cx, cy, rx, ry };
            let start = PI + FRAC_PI_2 * i as f64;
            let (x, y) = mapped(map, ellipse.at(start));
            if i == 0 {
                path.move_to(x as f32, y as f32);
            } else {
                path.line_to(x as f32, y as f32);
            }
            ellipse.curve(&mut path, map, start, FRAC_PI_2);
        }
        path.close();
        self.figure(path, true, false);
    }

    pub fn ellipse(&mut self, rect: [f64; 4]) {
        let Some(ellipse) = Ellipse::within(rect) else {
            return;
        };
        let mut path = self.path_from(ellipse.at(0.0));
        ellipse.curve(&mut path, self.map(), 0.0, TAU);
        path.close();
        self.figure(path, true, false);
    }

    /// The angle of the ray to `p`, and how far it is from `from` to `to` the
    /// way arcs are drawn: against the clock on the page unless the file says
    /// otherwise.
    fn sweep(&self, ellipse: &Ellipse, from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
        let (start, end) = (ellipse.angle(from), ellipse.angle(to));
        let [a, b, c, d, ..] = self.map();
        /* Where the map turns the page over, angles grow the other way. */
        let grows = self.state.clockwise == (a * d - b * c >= 0.0);
        let turn = if grows {
            (end - start).rem_euclid(TAU)
        } else {
            -(start - end).rem_euclid(TAU)
        };
        let whole = if grows { TAU } else { -TAU };
        (start, if turn == 0.0 { whole } else { turn })
    }

    pub fn arc(&mut self, rect: [f64; 4], from: (f64, f64), to: (f64, f64), kind: Curve) {
        let Some(ellipse) = Ellipse::within(rect) else {
            return;
        };
        let (start, turn) = self.sweep(&ellipse, from, to);
        let begin = ellipse.at(start);
        let mut path = if kind == Curve::Pie {
            let mut path = self.path_from((ellipse.cx, ellipse.cy));
            let Point { x, y } = self.place(begin);
            path.line_to(x, y);
            path
        } else {
            self.path_from(begin)
        };
        ellipse.curve(&mut path, self.map(), start, turn);
        if kind != Curve::Arc {
            path.close();
        }
        self.figure(path, kind != Curve::Arc, false);
    }

    /// An arc with a line to it from the current position, which goes along.
    pub fn arc_to(&mut self, rect: [f64; 4], from: (f64, f64), to: (f64, f64)) {
        if let Some(ellipse) = Ellipse::within(rect) {
            let (start, turn) = self.sweep(&ellipse, from, to);
            self.along(&ellipse, start, turn);
        }
    }

    /// The same on a circle, in degrees against the clock.
    pub fn angle_arc(&mut self, (cx, cy): (f64, f64), radius: f64, start: f64, sweep: f64) {
        let [a, b, c, d, ..] = self.map();
        let way = if a * d - b * c >= 0.0 { -1.0 } else { 1.0 };
        let circle = Ellipse {
            cx,
            cy,
            rx: radius,
            ry: radius,
        };
        let turn = sweep.to_radians().clamp(-TAU, TAU);
        self.along(&circle, way * start.to_radians(), way * turn);
    }

    fn along(&mut self, ellipse: &Ellipse, start: f64, turn: f64) {
        let mut path = self.path_from(self.state.at);
        let Point { x, y } = self.place(ellipse.at(start));
        path.line_to(x, y);
        ellipse.curve(&mut path, self.map(), start, turn);
        self.state.at = ellipse.at(start + turn);
        self.figure(path, false, true);
    }

    // --- paths ------------------------------------------------------------

    pub fn begin_path(&mut self) {
        self.open = Some(VectorPath::new());
        self.ready = None;
    }

    pub fn end_path(&mut self) {
        self.ready = self.open.take();
    }

    pub fn close_figure(&mut self) {
        if let Some(open) = &mut self.open {
            open.close();
        }
    }

    pub fn drop_path(&mut self) {
        self.open = None;
        self.ready = None;
    }

    pub fn paint_path(&mut self, fill: bool, stroke: bool) {
        if let Some(path) = self.ready.take().filter(|p| !p.is_empty()) {
            let fill = self.state.fill().filter(|_| fill);
            let stroke = self.stroke().filter(|_| stroke);
            self.paint(path, fill.map(VectorPaint::Solid), stroke);
        }
    }

    pub fn clip_to_path(&mut self, within: bool) {
        if let Some(bounds) = self.ready.take().and_then(|p| p.bounds()) {
            if !within {
                self.state.clip = None;
            }
            self.clip_within(bounds);
        }
    }

    // --- areas ------------------------------------------------------------

    /// Fill rectangles of the calls, without a line.
    pub fn fill_with(&mut self, rects: &[[f64; 4]], fill: Color) {
        let mut path = VectorPath::new();
        for &rect in rects {
            let [x0, y0, x1, y1] = self.box_of(rect);
            path.move_to(x0, y0)
                .line_to(x1, y0)
                .line_to(x1, y1)
                .line_to(x0, y1)
                .close();
        }
        if !path.is_empty() {
            self.paint(path, Some(VectorPaint::Solid(fill)), None);
        }
    }

    pub fn fill_with_brush(&mut self, rects: &[[f64; 4]], brush: Brush) {
        let own = std::mem::replace(&mut self.state.brush, brush);
        if let Some(fill) = self.state.fill() {
            self.fill_with(rects, fill);
        }
        self.state.brush = own;
    }

    /// A rectangle whose colour goes from `a` to `b`, across or down.
    pub fn gradient(&mut self, rect: [f64; 4], a: Color, b: Color, down: bool) {
        let [x0, y0, x1, y1] = self.box_of(rect);
        let to = if down { (x0, y1) } else { (x1, y0) };
        let stop = |offset, color| GradientStop { offset, color };
        let fill = VectorPaint::Linear {
            from: Point { x: x0, y: y0 },
            to: Point { x: to.0, y: to.1 },
            stops: vec![stop(0.0, a), stop(1.0, b)],
        };
        self.paint(VectorPath::rect(x0, y0, x1 - x0, y1 - y0), Some(fill), None);
    }

    pub fn triangle(&mut self, corners: [(f64, f64); 3], fill: Color) {
        let points = corners.map(|p| self.place(p));
        let path = VectorPath::polyline(&points, true);
        self.paint(path, Some(VectorPaint::Solid(fill)), None);
    }

    /// Paint `dib` into the rectangle at `x`, `y` of the size `w`, `h`.
    pub fn bitmap(&mut self, dib: Dib, [x, y, w, h]: [f64; 4]) {
        let (a, b) = (self.place((x, y)), self.place((x + w, y + h)));
        let rect = self.box_of([x, y, x + w, y + h]);
        let there = rect.iter().all(|v| v.is_finite()) && rect[0] < rect[2] && rect[1] < rect[3];
        if !there {
            return;
        }
        let pixels = self.pixels.saturating_add(dib.pixels());
        if dib.pixels() > MAX_BITMAP_PIXELS
            || pixels > MAX_PIXELS
            || self.bitmaps.len() == MAX_BITMAPS
        {
            self.cut_short = true;
            return;
        }
        self.pixels = pixels;
        self.mark(What::Bitmap(Placed {
            number: self.bitmaps.len(),
            rect,
            flip_h: b.x < a.x,
            flip_v: b.y < a.y,
        }));
        self.bitmaps.push(dib);
    }

    // --- text -------------------------------------------------------------

    pub fn text(&mut self, line: Line) {
        const OPAQUE: u32 = 0x2;
        const CLIPPED: u32 = 0x4;
        const GLYPHS: u32 = 0x10;
        const RIGHT_TO_LEFT: u32 = 0x80;
        const FROM_POSITION: u32 = 1;
        let State { align, covers, .. } = self.state;
        if let Some(rect) = line.rect.filter(|_| line.options & OPAQUE != 0) {
            self.fill_with(&[rect], self.state.back_color);
        }
        let [a, b, c, d, ..] = self.map();
        let (across, down) = (a.hypot(b), c.hypot(d));
        let font = &self.state.font;
        /* A line of the common faces is 1.15 times as high as its letters. */
        let em = match font.height {
            h if h < 0.0 => -h * down,
            h if h > 0.0 => h / 1.15 * down,
            _ => 16.0,
        };
        let kept = line.advance.filter(|w| *w > 0.0);
        let on = kept.unwrap_or_else(|| {
            line.text.chars().count() as f64 * em / down.max(f64::MIN_POSITIVE) / 2.0
        });
        let from_position = align & FROM_POSITION != 0;
        let at = if from_position {
            self.state.at
        } else {
            line.at
        };
        /* Letters by number, or drawn as a path: there is no text to show. */
        let shown =
            line.options & GLYPHS == 0 && self.open.is_none() && !line.text.trim().is_empty();
        let room = match self.words < MAX_WORDS {
            true => MAX_LINE.min(MAX_LETTERS.saturating_sub(self.letters)),
            false => 0,
        };
        self.cut_short |= shown && line.text.chars().nth(room).is_some();
        if shown && room > 0 {
            let turned = self.state.world[1].atan2(self.state.world[0]);
            let words = Words {
                text: line.text.chars().take(room).collect(),
                at: self.place(at),
                across: match align & 6 {
                    6 => Across::Centre,
                    2 => Across::Right,
                    _ => Across::Left,
                },
                down: match align & 24 {
                    24 => Down::Baseline,
                    8 => Down::Bottom,
                    _ => Down::Top,
                },
                turn: (turned - (font.turn / 10.0).to_radians()) as f32,
                em: em as f32,
                stretch: if down > 0.0 {
                    (across / down) as f32
                } else {
                    1.0
                },
                width: kept.map(|w| (w * across) as f32).filter(|w| w.is_finite()),
                family: font.family.clone(),
                bold: font.bold,
                italic: font.italic,
                underline: font.underline,
                strike: font.strike,
                right_to_left: align & 0x100 != 0 || line.options & RIGHT_TO_LEFT != 0,
                color: self.state.text_color,
                ground: covers.then_some(self.state.back_color),
            };
            let finite = [words.at.x, words.at.y, words.turn, words.em, words.stretch]
                .iter()
                .all(|v| v.is_finite());
            if finite && words.em > 0.0 {
                let clip = self.state.clip;
                if let Some(rect) = line.rect.filter(|_| line.options & CLIPPED != 0) {
                    self.clip_to(rect);
                }
                self.words += 1;
                self.letters += words.text.chars().count();
                self.mark(What::Words(Box::new(words)));
                self.state.clip = clip;
            }
        }
        if from_position {
            self.state.at.0 += match align & 6 {
                6 => 0.0,
                2 => -on,
                _ => on,
            };
        }
    }
}

/// Add the segments of `path` to `to`; `on`: its first point is where `to`
/// ends.
fn append(to: &mut VectorPath, path: &VectorPath, on: bool) {
    for (i, seg) in path.segs().iter().enumerate() {
        match *seg {
            PathSeg::MoveTo(p) if i == 0 && on && !to.is_empty() && to.pen() == p => {}
            PathSeg::MoveTo(p) => {
                to.move_to(p.x, p.y);
            }
            PathSeg::LineTo(p) => {
                to.line_to(p.x, p.y);
            }
            PathSeg::QuadTo(a, p) => {
                to.quad_to(a.x, a.y, p.x, p.y);
            }
            PathSeg::CubicTo(a, b, p) => {
                to.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
            }
            PathSeg::Close => {
                to.close();
            }
        }
    }
}

fn upright([l, t, r, b]: [f64; 4]) -> [f64; 4] {
    [l.min(r), t.min(b), l.max(r), t.max(b)]
}

struct Ellipse {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
}

impl Ellipse {
    /// `None` where the rectangle has no width or no height.
    fn within(rect: [f64; 4]) -> Option<Ellipse> {
        let [l, t, r, b] = upright(rect);
        (l < r && t < b).then_some(Ellipse {
            cx: (l + r) / 2.0,
            cy: (t + b) / 2.0,
            rx: (r - l) / 2.0,
            ry: (b - t) / 2.0,
        })
    }

    /// The parameter of the point on the ray to `p`.
    fn angle(&self, (x, y): (f64, f64)) -> f64 {
        ((y - self.cy) / self.ry).atan2((x - self.cx) / self.rx)
    }

    fn at(&self, t: f64) -> (f64, f64) {
        (self.cx + self.rx * t.cos(), self.cy + self.ry * t.sin())
    }

    /// The ellipse from the parameter `t` on by `turn`, in pieces of at most a
    /// quarter, each with the usual approximation: k = 4/3 tan(step / 4).
    fn curve(&self, path: &mut VectorPath, map: Map, mut t: f64, turn: f64) {
        let pieces = (turn.abs() / FRAC_PI_2 - 1e-6).ceil().clamp(1.0, 4.0);
        let step = turn / pieces;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for _ in 0..pieces as usize {
            let ((s0, c0), (s1, c1)) = (t.sin_cos(), (t + step).sin_cos());
            let at = |x: f64, y: f64| mapped(map, (self.cx + self.rx * x, self.cy + self.ry * y));
            let (a, b, p) = (
                at(c0 - k * s0, s0 + k * c0),
                at(c1 + k * s1, s1 - k * c1),
                at(c1, s1),
            );
            path.cubic_to(
                a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32, p.0 as f32, p.1 as f32,
            );
            t += step;
        }
    }
}
