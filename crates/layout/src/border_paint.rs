//! Issue #487 / #644 — THE border-stroke routine.
//!
//! Every border the editor paints — table lines, paragraph `<w:pBdr>`
//! edges and the section's `<w:pgBorders>` box — is lowered here into
//! axis-aligned [`BorderPiece`]s: a centre line along the edge, the width
//! across it and the colour. The display-list builder (`render::scene`,
//! read by both the Canvas2D and the Vello backend) fills each piece as a
//! rectangle; the PDF exporter (`format-pdf`) strokes its centre line with
//! butt caps, which covers the same area. Neither keeps a pattern table of
//! its own. A box (paragraph, page) goes through [`border_pieces`]; a
//! table, whose lines cross, through [`crate::table_border`].
//!
//! # The styles, as Word prints them
//!
//! Read off Word's own print rendering at 4 pixels per point (issue #644;
//! `w` is `w:sz`, eighths of a point). The lines of a compound border
//! stand in ONE fixed order — top to bottom, left to right — on all four
//! sides of a box, in tables and around pages alike: nothing is mirrored.
//!
//! | style | lines and gaps |
//! |---|---|
//! | `single`, `thick`, `outset`, `inset`, artwork | one line `w` |
//! | `double`, `triple` | lines and gaps `w` |
//! | `thinThickSmallGap` | `w`, gap 0.75 pt, 0.75 pt |
//! | `thickThinSmallGap` | 0.75 pt, gap 0.75 pt, `w` |
//! | `thinThickThinSmallGap` | 0.75, gap 0.75, `w`, gap 0.75, 0.75 pt |
//! | `thinThickMediumGap` | `w`, gap `w/2`, `w/2` |
//! | `thickThinMediumGap` | `w/2`, gap `w/2`, `w` |
//! | `thinThickThinMediumGap` | `w/2`, gap `w/2`, `w`, gap `w/2`, `w/2` |
//! | `thinThickLargeGap` | 1.5 pt, gap `w`, 0.75 pt |
//! | `thickThinLargeGap` | 0.75 pt, gap `w`, 1.5 pt |
//! | `thinThickThinLargeGap` | 0.75 pt, gap `w`, 1.5 pt, gap `w`, 0.75 pt |
//! | `threeDEmboss` | light, dark, darker, touching: `w/2` (0.75 pt at least), `w`, `w/2` |
//! | `threeDEngrave` | darker, dark, light, the same widths |
//!
//! The dashed styles are one line `w` cut along the edge, on / off in `w`:
//! `dotted` 1/1, `dashed` 3/1, `dashSmallGap` 4/1, `dotDash` 3/1/1/1,
//! `dotDotDash` 3/1/1/1/1/1. Three styles do not scale with `w` at all:
//! `wave` is a zigzag 3 pt high with a period of 6 pt drawn 0.5 pt thick,
//! `doubleWave` two of them 2.5 pt apart, `dashDotStroked` a 3 pt band of
//! slanted stripes in the colour's half tint. Every line and gap is at
//! least [`BorderUnits::min_line`], so a thin compound line stays visibly
//! compound.
//!
//! # Corners
//!
//! A stroke is centred on its edge. The lines of a box close like
//! concentric rectangles: the k-th line from the OUTSIDE ends on the k-th
//! line from the outside of the edge it meets ([`BorderEdge::meets`]) —
//! with an asymmetric style that is a line of another width on two of the
//! corners — and a dashed or wavy edge begins at the outer corner. An end
//! that meets nothing is cut flush.
//!
//! # Shadow and 3-D
//!
//! Word's settings "Shadow" (`w:shadow`) and "3-D" (`w:frame`) show on two
//! sides of a paragraph's or a page's box: below it and where its reading
//! ends, so on the left of a right-to-left paragraph ([MS-DOC] `Brc`: they
//! have "no visual effect" on top, "logical left" and between borders). The
//! shadow is the border once more, right outside itself (ECMA-376 17.3.4), as
//! one solid band as thick as the whole stroke; it begins as far behind the
//! corner as it is thick and closes around the far one. A 3-D line has its
//! lines in the other order there, like a picture frame. Neither takes room
//! in the layout, and a table has neither (issue #1170).
//!
//! # Whole pixels
//!
//! On a screen every line, gap, dash and corner lies on whole device pixels
//! ([`BorderUnits::screen`], issue #989): a line between two of them would be
//! two grey ones, and dots of one pixel a grey line. A stroke moves as a
//! whole, so its gaps stay equal; what it covers is rounded, not its place in
//! the layout. A background goes to the same pixels
//! ([`BorderUnits::fill`], issue #953). A wave keeps its slopes, and a line
//! across a cell runs along no pixels.
//!
//! # Room
//!
//! [`border_thickness`] is what a stroke covers across its edge. In
//! [`BorderUnits::layout`] (no minimum line) it is also the room the border
//! takes in the layout, so page breaks are the same on screen and in the
//! PDF. Widths follow the layout scale (issue #647): the screen painter's
//! units are the page's own ([`BorderUnits::screen`] of `PageBox::scale`).
//!
//! Issues #422 / #1020 — a dashed or wavy edge tiles at most
//! [`crate::MAX_PATTERN_TILES`] pieces, and those of one page together
//! [`PatternBudget::PAGE`]; one that needs more (a giant table, ten thousand
//! rows) or has a non-finite end paints as one solid line instead: the
//! border degrades, it never disappears.

use engine::{BorderGap, BorderLine, BorderStroke, CellBorders};

use crate::format_marks::MarkSheet;
use crate::pattern::{PatternBudget, border_tile_bound};

/// Which edge of the bordered box a stroke paints: its direction, and
/// which way is outside the box (where the corners close from).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderSide {
    Top,
    Bottom,
    Left,
    Right,
}

impl BorderSide {
    fn horizontal(self) -> bool {
        matches!(self, BorderSide::Top | BorderSide::Bottom)
    }

    /// Is the first line (the topmost, the leftmost) the outermost one?
    fn first_is_outside(self) -> bool {
        matches!(self, BorderSide::Top | BorderSide::Left)
    }

    /// The edges this one meets at its start and its end.
    fn neighbours(self) -> [BorderSide; 2] {
        if self.horizontal() {
            [BorderSide::Left, BorderSide::Right]
        } else {
            [BorderSide::Top, BorderSide::Bottom]
        }
    }
}

/// A painter's units: layout units per point, the thinnest line (and gap)
/// it draws, whether lines (of borders, and of a text: #1213) cover whole
/// units only, and what the page it paints has left for patterns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderUnits<'a> {
    pub per_pt: f64,
    pub min_line: f64,
    pub whole: bool,
    pub budget: Option<&'a PatternBudget>,
    /// Issue #1261 — the page's formatting marks, where it shows any. They
    /// travel with the units because every painter hands those on: into a
    /// cell, a text box, a note.
    pub marks: Option<&'a MarkSheet<'a>>,
}

impl<'a> BorderUnits<'a> {
    /// The same units on a page that shows these formatting marks.
    pub fn with_marks(self, marks: Option<&'a MarkSheet<'a>>) -> Self {
        BorderUnits { marks, ..self }
    }
}

impl BorderUnits<'static> {
    /// The display list (`render::scene`) of a page laid out at `scale`
    /// device pixels per point (`PageBox::scale`: 4/3 × the device pixel
    /// ratio × the zoom in the editor): whole device pixels, at least one
    /// per line (issue #989).
    pub fn screen(scale: f32) -> BorderUnits<'static> {
        BorderUnits {
            per_pt: f64::from(scale),
            min_line: 1.0,
            whole: true,
            budget: None,
            marks: None,
        }
    }
    /// The layout at `scale`: widths exactly proportional to the scale (no
    /// minimum line), so the room a border takes never depends on the
    /// zoom.
    pub fn layout(scale: f32) -> BorderUnits<'static> {
        BorderUnits {
            per_pt: f64::from(scale),
            min_line: 0.0,
            whole: false,
            budget: None,
            marks: None,
        }
    }
    /// PDF user space: 1 unit = 1 pt, at least 1/4 pt per line (still
    /// visible when a viewer renders at low zoom).
    pub const PDF: BorderUnits<'static> = BorderUnits {
        per_pt: 1.0,
        min_line: 0.25,
        whole: false,
        budget: None,
        marks: None,
    };

    /// The same units on a page with this `budget` for its patterns. Every
    /// painter gives one: a page without is as large as its file wants.
    pub fn within(self, budget: &PatternBudget) -> BorderUnits<'_> {
        BorderUnits {
            budget: Some(budget),
            ..self
        }
    }
}

/// How far before the middle between two units a position goes to the next
/// one. The layout puts lines AT the middle all the time (a line of one unit
/// centred on a whole one), give or take the rounding of its sums; a height
/// out of a font is a multiple of 1/128, which this is not.
const TURN: f64 = 0.01;
/// More than those sums are apart: what fills up to a line and what fills on
/// from it leave no gap.
const LAP: f64 = 1.0 / 1024.0;

impl BorderUnits<'_> {
    /// How much a line or a gap of `points` covers.
    pub(crate) fn across(self, points: f64) -> f64 {
        self.thick(points * self.per_pt)
    }

    /// How thick a line of `v` units is drawn.
    pub fn thick(self, v: f64) -> f64 {
        self.length(v).max(self.min_line)
    }

    /// `v`, or the nearest number of whole units, at least one.
    pub fn length(self, v: f64) -> f64 {
        if self.whole { v.round().max(1.0) } else { v }
    }

    /// Issue #1213: where letters on `baseline` stand: there, or on the whole
    /// row the canvas cuts their place to. What belongs to them counts from
    /// here, so it is as far from them in every line.
    pub fn row(self, baseline: f64) -> f64 {
        if self.whole {
            baseline.floor()
        } else {
            baseline
        }
    }

    /// Where something at `v` begins: there, or at the next whole unit.
    pub fn at(self, v: f64) -> f64 {
        if self.whole {
            (v + 0.5 + TURN).floor()
        } else {
            v
        }
    }

    /// Where a stroke that covers `total` around `centre` begins.
    pub(crate) fn start(self, centre: f64, total: f64) -> f64 {
        self.at(centre - total / 2.0)
    }

    /// What a background in `[x0, y0, x1, y1]` fills. Two that touch still do
    /// (issue #953), and one that ends in the middle of a border line ends
    /// under that line.
    pub fn fill(self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        [
            self.at(x0),
            self.at(y0),
            self.at(x1 + LAP),
            self.at(y1 + LAP),
        ]
    }

    /// From where to where a part of a line or of a background from `from` to
    /// `to` goes. Two that touch still do.
    pub fn span(self, from: f64, to: f64) -> (f64, f64) {
        if self.whole {
            (self.at(from), self.at(to + LAP))
        } else {
            (from, to)
        }
    }

    /// What a line on `[x, y, width, height]` covers, as `[x0, y0, x1, y1]`.
    /// Its shorter side is how thick it is: on whole units that does not
    /// depend on the place.
    pub fn line(self, [x, y, w, h]: [f64; 4]) -> [f64; 4] {
        if !self.whole {
            return [x, y, x + w, y + h];
        }
        let along = |from: f64, length: f64| {
            let (from, to) = self.span(from, from + length);
            (from, to.max(from + 1.0))
        };
        let across = |from: f64, width: f64| {
            let thick = self.thick(width);
            let from = self.start(from + width / 2.0, thick);
            (from, from + thick)
        };
        let ((x0, x1), (y0, y1)) = if w < h {
            (across(x, w), along(y, h))
        } else {
            (along(x, w), across(y, h))
        };
        [x0, y0, x1, y1]
    }

    /// The same for lines that do not run along the units.
    pub fn turned(self) -> Self {
        BorderUnits {
            whole: false,
            ..self
        }
    }
}

/// One axis-aligned piece of a painted border: the centre line from
/// `(x0, y0)` to `(x1, y1)` — horizontal (`y0 == y1`) or vertical
/// (`x0 == x1`) —, the `width` across it and its colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderPiece {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub width: f32,
    pub horizontal: bool,
    pub color: [u8; 4],
}

impl BorderPiece {
    /// The area the piece covers, `(left, top, right, bottom)`.
    pub fn rect(&self) -> (f32, f32, f32, f32) {
        let half = self.width * 0.5;
        if self.horizontal {
            (self.x0, self.y0 - half, self.x1, self.y0 + half)
        } else {
            (self.x0 - half, self.y0, self.x0 + half, self.y1)
        }
    }
}

/// The shade of the border's colour a line paints in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tone {
    #[default]
    Full,
    /// The three faces of a 3-D border.
    Light,
    Dark,
    Darker,
    /// Half way to white (`dashDotStroked`).
    Tint,
}

impl Tone {
    /// `color` (black when automatic) in this shade. A black border has no
    /// lighter or darker neighbour, so Word draws its 3-D faces in fixed
    /// greys.
    fn of(self, color: Option<[u8; 4]>) -> [u8; 4] {
        let [r, g, b, a] = color.unwrap_or([0, 0, 0, 255]);
        let black = [r, g, b] == [0; 3];
        let scaled = |k: f32| {
            let c = |v: u8| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8;
            [c(r), c(g), c(b), a]
        };
        match self {
            Tone::Full => [r, g, b, a],
            Tone::Light if black => [0xC0, 0xC0, 0xC0, a],
            Tone::Light => scaled(1.5625),
            Tone::Dark if black => [0x60, 0x60, 0x60, a],
            Tone::Dark => scaled(0.586),
            Tone::Darker => scaled(0.449),
            Tone::Tint => {
                let c = |v: u8| ((u16::from(v) + 256) / 2) as u8;
                [c(r), c(g), c(b), a]
            }
        }
    }
}

/// How the one line of a patterned border is drawn along its edge.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ink {
    /// Solid lines (all of a compound border's).
    Solid,
    /// On, off, on, off, … in multiples of the line's width.
    Dashes(&'static [f64]),
    /// `n` parallel zigzags.
    Waves(u8),
    /// Slanted stripes.
    Stripes,
}

/// One line of a border: where it starts across the edge, from the top /
/// left side of the whole stroke, and how wide it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Line {
    from: f64,
    width: f64,
    tone: Tone,
}

/// What a stroke covers across its edge, in one painter's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Profile {
    /// Its whole extent, gaps included.
    pub(crate) total: f64,
    lines: [Line; 3],
    count: usize,
    ink: Ink,
    color: Option<[u8; 4]>,
}

/// The thin line and the small gap of the thin / thick styles, in points.
const THIN_PT: f64 = 0.75;
/// The thick line of the large-gap styles, in points.
const LARGE_THICK_PT: f64 = 1.5;
/// Height, period and line width of a wave; how far apart two are.
const WAVE_HEIGHT_PT: f64 = 3.0;
const WAVE_PERIOD_PT: f64 = 6.0;
const WAVE_LINE_PT: f64 = 0.5;
const WAVE_APART_PT: f64 = 2.5;
/// Pieces per period of a wave.
const WAVE_STEPS: usize = 12;
/// The band of `dashDotStroked`, and its stripes along the edge (on, off).
const STRIPE_BAND_PT: f64 = 3.0;
const STRIPES_PT: [f64; 4] = [4.0, 0.5, 1.0, 0.5];
/// The rows a slanted stripe is cut into are at most this high.
const STRIPE_ROW_PT: f64 = 0.25;

impl Profile {
    /// `None` for a stroke that draws nothing.
    pub(crate) fn new(stroke: &BorderStroke, units: BorderUnits) -> Option<Profile> {
        use BorderLine as L;
        let pt = |v: f64| units.across(v);
        let w = f64::from(stroke.size_eighth_pt) / 8.0;
        let full = |v: f64| (pt(v), Tone::Full);
        let mut out = Profile {
            total: 0.0,
            lines: [Line::default(); 3],
            count: 0,
            ink: Ink::Solid,
            color: stroke.color,
        };
        /* Line, gap, line, … across the edge. */
        let mut stack = |bands: &[(f64, Tone)], gap: f64| {
            for (i, &(width, tone)) in bands.iter().enumerate() {
                if i > 0 {
                    out.total += gap;
                }
                out.lines[i] = Line {
                    from: out.total,
                    width,
                    tone,
                };
                out.total += width;
                out.count = i + 1;
            }
        };
        let small = THIN_PT;
        match stroke.style.line() {
            L::None => return None,
            L::Single | L::Thick | L::Outset | L::Inset | L::Art => stack(&[full(w)], 0.0),
            L::Double => stack(&[full(w), full(w)], pt(w)),
            L::Triple => stack(&[full(w), full(w), full(w)], pt(w)),
            L::ThinThick(BorderGap::Small) => stack(&[full(w), full(small)], pt(small)),
            L::ThickThin(BorderGap::Small) => stack(&[full(small), full(w)], pt(small)),
            L::ThinThickThin(BorderGap::Small) => {
                stack(&[full(small), full(w), full(small)], pt(small));
            }
            L::ThinThick(BorderGap::Medium) => stack(&[full(w), full(w / 2.0)], pt(w / 2.0)),
            L::ThickThin(BorderGap::Medium) => stack(&[full(w / 2.0), full(w)], pt(w / 2.0)),
            L::ThinThickThin(BorderGap::Medium) => {
                stack(&[full(w / 2.0), full(w), full(w / 2.0)], pt(w / 2.0));
            }
            L::ThinThick(BorderGap::Large) => {
                stack(&[full(LARGE_THICK_PT), full(THIN_PT)], pt(w));
            }
            L::ThickThin(BorderGap::Large) => {
                stack(&[full(THIN_PT), full(LARGE_THICK_PT)], pt(w));
            }
            L::ThinThickThin(BorderGap::Large) => {
                stack(&[full(THIN_PT), full(LARGE_THICK_PT), full(THIN_PT)], pt(w));
            }
            L::ThreeDEmboss | L::ThreeDEngrave => {
                let face = pt((w / 2.0).max(THIN_PT));
                let mut bands = [
                    (face, Tone::Light),
                    (pt(w), Tone::Dark),
                    (face, Tone::Darker),
                ];
                if stroke.style.line() == L::ThreeDEngrave {
                    bands.reverse();
                }
                stack(&bands, 0.0);
            }
            dashed @ (L::Dotted | L::Dashed | L::DashSmallGap | L::DotDash | L::DotDotDash) => {
                stack(&[full(w)], 0.0);
                out.ink = Ink::Dashes(match dashed {
                    L::Dotted => &[1.0, 1.0],
                    L::Dashed => &[3.0, 1.0],
                    L::DashSmallGap => &[4.0, 1.0],
                    L::DotDash => &[3.0, 1.0, 1.0, 1.0],
                    _ => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
                });
            }
            L::Wave => {
                stack(&[full(WAVE_HEIGHT_PT)], 0.0);
                out.ink = Ink::Waves(1);
            }
            L::DoubleWave => {
                stack(&[full(WAVE_HEIGHT_PT + WAVE_APART_PT)], 0.0);
                out.ink = Ink::Waves(2);
            }
            L::DashDotStroked => {
                stack(&[(pt(STRIPE_BAND_PT), Tone::Tint)], 0.0);
                out.ink = Ink::Stripes;
            }
        }
        Some(out)
    }

    /// The same lines in the other order.
    fn turned_over(mut self) -> Profile {
        let lines = &mut self.lines[..self.count];
        lines.reverse();
        for line in lines {
            line.from = self.total - line.from - line.width;
        }
        self
    }

    /// How many lines run side by side.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// Where line `k` starts and ends across the edge, from the stroke's
    /// top / left side.
    pub(crate) fn line(&self, k: usize) -> (f64, f64) {
        let l = &self.lines[k.min(self.count.max(1) - 1)];
        (l.from, l.from + l.width)
    }

    /// The `k`-th line counted from the outside of `side`.
    fn outside_in(&self, side: BorderSide, k: usize) -> (f64, f64) {
        let k = k.min(self.count - 1);
        self.line(if side.first_is_outside() {
            k
        } else {
            self.count - 1 - k
        })
    }

    /// Paint line `k` from `a` to `b` along the edge; `at` is where the
    /// whole stroke starts across it. `per_pt` / `min_line` as in `units`.
    pub(crate) fn emit_line(
        &self,
        k: usize,
        horizontal: bool,
        at: f64,
        (a, b): (f64, f64),
        units: BorderUnits,
        emit: &mut dyn FnMut(BorderPiece),
    ) {
        let line = self.lines[k];
        let color = line.tone.of(self.color);
        let mut piece = |from: f64, to: f64, across: f64, width: f64| {
            let (x0, y0, x1, y1) = if horizontal {
                (from, across, to, across)
            } else {
                (across, from, across, to)
            };
            emit(BorderPiece {
                x0: x0 as f32,
                y0: y0 as f32,
                x1: x1 as f32,
                y1: y1 as f32,
                width: width as f32,
                horizontal,
                color,
            });
        };
        let finite = a.is_finite() && b.is_finite() && at.is_finite();
        let tiles = |pitch: f64, each: usize| {
            finite
                .then(|| border_tile_bound(a, b, pitch, each, units.budget))
                .flatten()
        };
        let centre = at + line.from + line.width / 2.0;
        match self.ink {
            Ink::Solid => {
                if finite && b > a {
                    piece(a, b, centre, line.width);
                }
            }
            Ink::Dashes(dashes) => {
                let pitch = dashes.iter().sum::<f64>() * line.width;
                let Some(bound) = tiles(pitch, dashes.len() / 2) else {
                    return piece(a, b, centre, line.width);
                };
                tile(dashes, line.width, a, a, b, bound, &mut |s, e| {
                    piece(s, e, centre, line.width);
                });
            }
            Ink::Waves(n) => {
                let period = WAVE_PERIOD_PT * units.per_pt;
                let step = period / WAVE_STEPS as f64;
                let weight = (WAVE_LINE_PT * units.per_pt).max(units.min_line);
                let apart = units.across(WAVE_APART_PT);
                let height = line.width - f64::from(n - 1) * apart;
                let Some(bound) = tiles(step, usize::from(n)) else {
                    return piece(a, b, centre, weight);
                };
                /* From the top / left side at the start, over to the other
                side after half a period, and back. */
                let swing = (height - weight).max(0.0);
                let curve = |t: f64| {
                    let u = ((t - a) / period).rem_euclid(1.0);
                    swing * (1.0 - (2.0 * u - 1.0).abs())
                };
                for wave in 0..n {
                    let top = at + f64::from(wave) * apart + weight / 2.0;
                    for i in 0..bound {
                        let s = a + i as f64 * step;
                        if s >= b {
                            break;
                        }
                        let e = (s + step).min(b);
                        /* The piece spans the line across its step, so two
                        in a row overlap. */
                        let (ya, yb) = (curve(s), curve(e));
                        piece(s, e, top + (ya + yb) / 2.0, (ya - yb).abs() + weight);
                    }
                }
            }
            Ink::Stripes => {
                let on_off = STRIPES_PT.map(|v| units.across(v));
                let pitch = on_off.iter().sum::<f64>();
                let row = units.across(STRIPE_ROW_PT);
                let rows = (line.width / row).ceil().clamp(1.0, 64.0);
                let Some(bound) = tiles(pitch, on_off.len() / 2 * rows as usize) else {
                    return piece(a, b, centre, line.width);
                };
                for r in 0..rows as usize {
                    /* 45 degrees: every step across the band moves the
                    stripes as far back along it. */
                    let across = r as f64 * row;
                    let high = row.min(line.width - across);
                    tile(&on_off, 1.0, a - across, a, b, bound + 1, &mut |s, e| {
                        piece(s, e, at + across + high / 2.0, high);
                    });
                }
            }
        }
    }
}

/// Lay `dashes` (on, off, … in multiples of `unit`) from `start`, cut to
/// `lo..hi`, at most `bound` times.
fn tile(
    dashes: &[f64],
    unit: f64,
    start: f64,
    lo: f64,
    hi: f64,
    bound: usize,
    emit: &mut dyn FnMut(f64, f64),
) {
    let mut x = start;
    for _ in 0..bound {
        for (k, m) in dashes.iter().enumerate() {
            if x >= hi {
                return;
            }
            let next = x + m * unit;
            if k % 2 == 0 && next > lo {
                emit(x.max(lo), next.min(hi));
            }
            x = next;
        }
    }
}

/// How thick `stroke` paints across its edge in `units`: every line and gap
/// of a compound style, both waves of a `doubleWave`; `0.0` for a `none`
/// stroke. [`border_pieces`] centres exactly this extent on the edge.
pub fn border_thickness(stroke: &BorderStroke, units: BorderUnits) -> f64 {
    Profile::new(stroke, units).map_or(0.0, |p| p.total)
}

/// One edge of a bordered box: `line` is `[x0, y0, x1, y1]`, the centre of
/// the stroke from corner to corner (a `Top` / `Bottom` edge is horizontal
/// and reads `y0`, a `Left` / `Right` one vertical and reads `x0`);
/// `meets` are the strokes of the edges it runs into at its start and its
/// end, `None` where the box is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderEdge<'a> {
    pub stroke: &'a BorderStroke,
    pub side: BorderSide,
    pub line: [f32; 4],
    pub meets: [Option<&'a BorderStroke>; 2],
}

/// Lower one edge of a box into pieces. A `none` stroke emits nothing.
pub fn border_pieces(edge: BorderEdge<'_>, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
    edge_pieces(edge, &[], units, emit);
}

/// Issue #1170 — [`border_pieces`] for a paragraph's or a page's box whose
/// reading ends on the side `trail`: with its shadow and its 3-D look.
pub(crate) fn box_edge_pieces(
    edge: BorderEdge<'_>,
    trail: BorderSide,
    units: BorderUnits,
    emit: &mut dyn FnMut(BorderPiece),
) {
    edge_pieces(edge, &[BorderSide::Bottom, trail], units, emit);
}

/// `far`: the sides that show a shadow and a 3-D line.
fn edge_pieces(
    edge: BorderEdge<'_>,
    far: &[BorderSide],
    units: BorderUnits,
    emit: &mut dyn FnMut(BorderPiece),
) {
    let profile = |s: &BorderStroke, side: BorderSide| {
        let p = Profile::new(s, units)?;
        let turned = s.frame && far.contains(&side);
        Some(if turned { p.turned_over() } else { p })
    };
    let Some(p) = profile(edge.stroke, edge.side) else {
        return;
    };
    let [x0, y0, x1, y1] = edge.line.map(f64::from);
    let horizontal = edge.side.horizontal();
    let (lo, hi, at) = if horizontal {
        (x0, x1, y0)
    } else {
        (y0, y1, x0)
    };
    let sides = edge.side.neighbours();
    let [before, after] = sides;
    let meets = [0, 1].map(|i| edge.meets[i].and_then(|s| profile(s, sides[i])));
    for i in 0..p.count() {
        /* Which line of the box this is, counted from the outside. */
        let k = if edge.side.first_is_outside() {
            i
        } else {
            p.count() - 1 - i
        };
        let a = match &meets[0] {
            None => units.at(lo),
            Some(m) => units.start(lo, m.total) + m.outside_in(before, k).0,
        };
        let b = match &meets[1] {
            None => units.at(hi),
            Some(m) => units.start(hi, m.total) + m.outside_in(after, k).1,
        };
        let at = units.start(at, p.total);
        p.emit_line(i, horizontal, at, (a, b), units, emit);
    }
    if !(edge.stroke.shadow && far.contains(&edge.side)) {
        return;
    }
    /* Where the shadow ends: behind a corner of the box it does not go
    around, past one it does; with the line where that meets nothing. */
    let ends = [0, 1].map(|i| {
        let corner = [lo, hi][i];
        let Some(m) = &meets[i] else {
            return units.at(corner);
        };
        let past = match edge.meets[i] {
            _ if !far.contains(&sides[i]) => -p.total,
            Some(s) if s.shadow => m.total,
            _ => 0.0,
        };
        let start = units.start(corner, m.total);
        if i == 0 {
            start - past
        } else {
            start + m.total + past
        }
    });
    let out = if edge.side.first_is_outside() {
        -p.total
    } else {
        p.total
    };
    let band = Profile {
        lines: [Line {
            width: p.total,
            ..Line::default()
        }; 3],
        count: 1,
        ink: Ink::Solid,
        ..p
    };
    let at = units.start(at, p.total) + out;
    band.emit_line(0, horizontal, at, (ends[0], ends[1]), units, emit);
}

/// The four `edges` of the box whose lines are centred on
/// `[x0, y0, x1, y1]`, closed at its corners.
pub(crate) fn box_edges(
    [x0, y0, x1, y1]: [f32; 4],
    edges: &CellBorders,
) -> impl Iterator<Item = BorderEdge<'_>> {
    let across = [edges.left.as_ref(), edges.right.as_ref()];
    let down = [edges.top.as_ref(), edges.bottom.as_ref()];
    [
        (&edges.top, BorderSide::Top, [x0, y0, x1, y0], across),
        (&edges.left, BorderSide::Left, [x0, y0, x0, y1], down),
        (&edges.right, BorderSide::Right, [x1, y0, x1, y1], down),
        (&edges.bottom, BorderSide::Bottom, [x0, y1, x1, y1], across),
    ]
    .into_iter()
    .filter_map(|(stroke, side, line, meets)| {
        stroke.as_ref().map(|stroke| BorderEdge {
            stroke,
            side,
            line,
            meets,
        })
    })
}

/// Lower [`box_edges`] into pieces.
pub(crate) fn box_pieces(
    lines: [f32; 4],
    edges: &CellBorders,
    units: BorderUnits,
    emit: &mut dyn FnMut(BorderPiece),
) {
    for edge in box_edges(lines, edges) {
        border_pieces(edge, units, emit);
    }
}

#[cfg(test)]
#[path = "border_paint_tests.rs"]
mod tests;

/// Issue #1170 — the shadow and the 3-D look of a box.
#[cfg(test)]
#[path = "border_shadow_tests.rs"]
mod shadow_tests;
