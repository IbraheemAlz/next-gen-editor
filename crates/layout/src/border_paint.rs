//! Issue #487 — THE border-stroke routine.
//!
//! Every border the editor paints — table cell and table-outer edges,
//! paragraph `<w:pBdr>` edges and the section's `<w:pgBorders>` box — is
//! lowered here into axis-aligned [`BorderPiece`]s: a centre line along
//! the edge plus the width across it. The display-list builder
//! (`render::scene`, read by both the Canvas2D and the Vello backend)
//! fills each piece as a rectangle; the PDF exporter (`format-pdf`)
//! strokes its centre line with butt caps, which covers the same area.
//! Neither keeps a pattern table of its own.
//!
//! What a `w:val` draws comes from `engine::BorderLine` (the one
//! `ST_Border` table); how wide is `w:sz` (eighths of a point) times
//! [`BorderUnits::per_pt`]. ECMA-376 §17.18.2 names the line count and
//! gap class of each style but gives no ratios, so the multiples below
//! are this module's model, chosen to read like Word's screen rendering:
//!
//! | style | across the edge, outside → inside (× the width `w`) |
//! |---|---|
//! | `single`, `thick` | one line `w` |
//! | `double` | line `w`, gap `w`, line `w` |
//! | `triple` | three lines `w` with gaps `w` |
//! | `thinThick*Gap` | thin `w/4`, gap, thick `w` |
//! | `thickThin*Gap` | thick `w`, gap, thin `w/4` |
//! | `thinThickThin*Gap` | thin, gap, thick, gap, thin |
//!
//! with the gap `w/4` (small), `w/2` (medium) or `w` (large); every line
//! and gap is at least [`BorderUnits::min_line`] so a thin compound line
//! stays visibly compound. The dashed family is one line of width `w`
//! (`u` = `max(w, min_line)`) dashed along the edge, on / off lengths in
//! `u`: `dotted` 1/1, `dashed` 4/3, `dashSmallGap` 4/1, `dotDash`
//! 4/2/1/2, `dotDotDash` 4/2/1/2/1/2, `dashDotStroked` 4/1/1/1 (drawn
//! straight, not stroked). `wave` is a sine of amplitude `u` and
//! wavelength `6u`, sampled every `0.75u` (each sample a piece spanning
//! the curve across its step, so the wave has no holes); `doubleWave`
//! two of them a gap `u` apart. The 3-D styles (`threeDEmboss`,
//! `threeDEngrave`, `outset`, `inset`) and the artwork borders paint as
//! one solid line (issue #644, which also tracks verifying these ratios
//! against Word).
//!
//! The stroke is centred on the edge: a compound line spreads half its
//! total width to each side. A line of a compound border, `t` wide, sits
//! `d` off the edge and runs `d + t/2` past each end (`d` negative when
//! the line is inside), so the lines of a box close at its corners like
//! concentric rectangles. A `single` line is the one-band case of the same
//! rule (issue #647: `d = 0`, so it runs `t/2` past each end and closes the
//! corner square it used to leave notched).
//!
//! Widths follow the layout scale (issue #647): the screen painter's units
//! are the page's own ([`BorderUnits::screen`] of `PageBox::scale`), so a
//! border keeps its proportion to the text at every zoom and device pixel
//! ratio. The room a border takes in the LAYOUT is [`border_thickness`] in
//! [`BorderUnits::layout`], which has no minimum line, so page breaks are
//! the same on screen and in the PDF.
//!
//! A table paints all four edges of every cell, so an interior line is
//! stroked by both of its cells: [`table_cell_sides`] gives such a line
//! ONE orientation, so an asymmetric style (`thinThick`) paints the same
//! pieces from either side instead of mirrored copies.
//!
//! Issue #422 — a dashed or wavy edge tiles at most
//! [`crate::MAX_PATTERN_TILES`] pieces; one that needs more (a giant
//! table) or has a non-finite end paints as one solid line instead: the
//! border degrades, it never disappears.

use engine::{BorderGap, BorderLine, BorderStroke};

use crate::pattern::pattern_tile_bound;

/// Which edge of the bordered box a stroke paints. It fixes the
/// direction that is OUTSIDE the box — where a compound line's
/// first-named line sits (`thinThick`: the thin line outside).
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

    /// `+1` when outside is the positive axis direction (down / right).
    fn outward_sign(self) -> f64 {
        match self {
            BorderSide::Top | BorderSide::Left => -1.0,
            BorderSide::Bottom | BorderSide::Right => 1.0,
        }
    }
}

/// The sides a table cell's `[top, left, right, bottom]` edges paint as.
/// `cell` and `table` are `(x0, y0, x1, y1)` rects in one coordinate
/// space. An edge on the table's perimeter faces out of the table; an
/// interior line — painted by the cells on both sides of it — always
/// paints as `Bottom` (horizontal) or `Right` (vertical), so both cells
/// lay out identical pieces.
pub fn table_cell_sides(cell: [f32; 4], table: [f32; 4]) -> [BorderSide; 4] {
    /* A right / bottom edge is `Right` / `Bottom` on the perimeter and
    inside alike; only a top / left edge depends on where it lies. */
    let on = |a: f32, b: f32| (a - b).abs() < 0.5;
    let top = if on(cell[1], table[1]) {
        BorderSide::Top
    } else {
        BorderSide::Bottom
    };
    let left = if on(cell[0], table[0]) {
        BorderSide::Left
    } else {
        BorderSide::Right
    };
    [top, left, BorderSide::Right, BorderSide::Bottom]
}

/// A painter's units: layout units per point and the thinnest line (and
/// gap) it draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderUnits {
    pub per_pt: f64,
    pub min_line: f64,
}

impl BorderUnits {
    /// The display list (`render::scene`) of a page laid out at `scale`
    /// device pixels per point (`PageBox::scale`: 4/3 × the device pixel
    /// ratio × the zoom in the editor), at least one device pixel per
    /// line.
    pub fn screen(scale: f32) -> BorderUnits {
        BorderUnits {
            per_pt: f64::from(scale),
            min_line: 1.0,
        }
    }
    /// The layout at `scale`: widths exactly proportional to the scale (no
    /// minimum line), so the room a border takes never depends on the
    /// zoom.
    pub fn layout(scale: f32) -> BorderUnits {
        BorderUnits {
            per_pt: f64::from(scale),
            min_line: 0.0,
        }
    }
    /// PDF user space: 1 unit = 1 pt, at least 1/4 pt per line (still
    /// visible when a viewer renders at low zoom).
    pub const PDF: BorderUnits = BorderUnits {
        per_pt: 1.0,
        min_line: 0.25,
    };
}

/// One axis-aligned piece of a painted border: the centre line from
/// `(x0, y0)` to `(x1, y1)` — horizontal (`y0 == y1`) or vertical
/// (`x0 == x1`) — and the `width` across it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderPiece {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub width: f32,
    pub horizontal: bool,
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

/// How a line style paints across / along the edge, in multiples of the
/// stroke width.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pattern {
    /// Parallel lines, outside → inside: line, gap, line, … multiples.
    Bands(&'static [f64]),
    /// One line, dashed: on, off, on, off, … multiples.
    Dashes(&'static [f64]),
    /// `lines` parallel sine waves.
    Wave { lines: u8 },
}

/// A thin line of a thin / thick compound border, in multiples of `w`.
const THIN: f64 = 0.25;

fn pattern(line: BorderLine) -> Option<Pattern> {
    use BorderLine as L;
    use Pattern::{Bands, Dashes, Wave};
    Some(match line {
        L::None => return None,
        L::Single
        | L::Thick
        | L::ThreeDEmboss
        | L::ThreeDEngrave
        | L::Outset
        | L::Inset
        | L::Art => Bands(&[1.0]),
        L::Double => Bands(&[1.0, 1.0, 1.0]),
        L::Triple => Bands(&[1.0, 1.0, 1.0, 1.0, 1.0]),
        L::ThinThick(g) => Bands(match g {
            BorderGap::Small => &[THIN, 0.25, 1.0],
            BorderGap::Medium => &[THIN, 0.5, 1.0],
            BorderGap::Large => &[THIN, 1.0, 1.0],
        }),
        L::ThickThin(g) => Bands(match g {
            BorderGap::Small => &[1.0, 0.25, THIN],
            BorderGap::Medium => &[1.0, 0.5, THIN],
            BorderGap::Large => &[1.0, 1.0, THIN],
        }),
        L::ThinThickThin(g) => Bands(match g {
            BorderGap::Small => &[THIN, 0.25, 1.0, 0.25, THIN],
            BorderGap::Medium => &[THIN, 0.5, 1.0, 0.5, THIN],
            BorderGap::Large => &[THIN, 1.0, 1.0, 1.0, THIN],
        }),
        L::Dotted => Dashes(&[1.0, 1.0]),
        L::Dashed => Dashes(&[4.0, 3.0]),
        L::DashSmallGap => Dashes(&[4.0, 1.0]),
        L::DotDash => Dashes(&[4.0, 2.0, 1.0, 2.0]),
        L::DotDotDash => Dashes(&[4.0, 2.0, 1.0, 2.0, 1.0, 2.0]),
        L::DashDotStroked => Dashes(&[4.0, 1.0, 1.0, 1.0]),
        L::Wave => Wave { lines: 1 },
        L::DoubleWave => Wave { lines: 2 },
    })
}

/// The edge a piece is laid along: its orientation, which way is
/// outside, and its cross-axis position.
struct EdgeFrame {
    horizontal: bool,
    outward: f64,
    at: f64,
}

impl EdgeFrame {
    /// A piece `off` outside the edge (negative: inside) spanning
    /// `a..b` along it, `width` across.
    fn piece(&self, a: f64, b: f64, off: f64, width: f64) -> BorderPiece {
        let c = self.at + off * self.outward;
        let (x0, y0, x1, y1) = if self.horizontal {
            (a, c, b, c)
        } else {
            (c, a, c, b)
        };
        BorderPiece {
            x0: x0 as f32,
            y0: y0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
            width: width as f32,
            horizontal: self.horizontal,
        }
    }
}

/// How thick `stroke` paints across its edge in `units`: every line and gap
/// of a compound style, both waves of a `doubleWave`; `0.0` for a `none`
/// stroke. [`border_pieces`] centres exactly this extent on the edge.
pub fn border_thickness(stroke: &BorderStroke, units: BorderUnits) -> f64 {
    let base = f64::from(stroke.size_eighth_pt) / 8.0 * units.per_pt;
    let weight = base.max(units.min_line);
    match pattern(stroke.style.line()) {
        None => 0.0,
        Some(Pattern::Bands(bands)) => bands.iter().map(|m| (m * base).max(units.min_line)).sum(),
        Some(Pattern::Dashes(_)) => weight,
        /* `2 · amplitude + weight` per wave, a gap of `weight` between. */
        Some(Pattern::Wave { lines }) => {
            (3.0 * f64::from(lines) + f64::from(lines.saturating_sub(1))) * weight
        }
    }
}

/// Lower one border edge into pieces. The edge runs from `(x0, y0)` to
/// `(x1, y1)` along `side` (a `Top` / `Bottom` edge is horizontal and
/// reads `y0`; a `Left` / `Right` edge is vertical and reads `x0`). A
/// `none` stroke emits nothing.
#[allow(clippy::too_many_arguments)]
pub fn border_pieces(
    stroke: &BorderStroke,
    side: BorderSide,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    units: BorderUnits,
    emit: &mut impl FnMut(BorderPiece),
) {
    let Some(pattern) = pattern(stroke.style.line()) else {
        return;
    };
    let horizontal = side.horizontal();
    let base = f64::from(stroke.size_eighth_pt) / 8.0 * units.per_pt;
    let weight = base.max(units.min_line);
    /* What an untileable dashed / wavy edge degrades to: one centred
    piece from the edge's start to its end. */
    let solid = BorderPiece {
        x0,
        y0,
        x1: if horizontal { x1 } else { x0 },
        y1: if horizontal { y0 } else { y1 },
        width: weight as f32,
        horizontal,
    };
    let (lo, hi) = if horizontal {
        (f64::from(x0.min(x1)), f64::from(x0.max(x1)))
    } else {
        (f64::from(y0.min(y1)), f64::from(y0.max(y1)))
    };
    let frame = EdgeFrame {
        horizontal,
        outward: side.outward_sign(),
        at: f64::from(if horizontal { y0 } else { x0 }),
    };
    /* `f32::min` / `max` drop a NaN, so test the edge's own ends. */
    let finite = if horizontal {
        x0.is_finite() && x1.is_finite() && y0.is_finite()
    } else {
        y0.is_finite() && y1.is_finite() && x0.is_finite()
    };
    match pattern {
        Pattern::Bands(bands) => {
            if !finite {
                return;
            }
            let widths = bands.iter().map(|m| (m * base).max(units.min_line));
            let total: f64 = widths.clone().sum();
            let mut from_outside = 0.0;
            for (i, w) in widths.enumerate() {
                if i % 2 == 0 {
                    /* Distance of this line's centre outside the edge;
                    the line runs that far plus half its width past
                    each corner (an inside line: short of it), closing
                    the corner square of its concentric rectangle. */
                    let off = total * 0.5 - (from_outside + w * 0.5);
                    let ext = off + w * 0.5;
                    emit(frame.piece(lo - ext, hi + ext, off, w));
                }
                from_outside += w;
            }
        }
        Pattern::Dashes(dashes) => {
            let pitch: f64 = dashes.iter().sum::<f64>() * weight;
            let Some(bound) = pattern_tile_bound(lo, hi, pitch).filter(|_| finite) else {
                return emit(solid);
            };
            let mut x = lo;
            'tiles: for _ in 0..bound {
                if x >= hi {
                    break;
                }
                let mut s = x;
                for (k, m) in dashes.iter().enumerate() {
                    let len = m * weight;
                    if k % 2 == 0 {
                        if s >= hi {
                            break 'tiles;
                        }
                        emit(frame.piece(s, (s + len).min(hi), 0.0, weight));
                    }
                    s += len;
                }
                x += pitch;
            }
        }
        Pattern::Wave { lines } => {
            let amp = weight;
            let wavelength = 6.0 * weight;
            let step = wavelength / 8.0;
            let Some(bound) = pattern_tile_bound(lo, hi, step).filter(|_| finite) else {
                return emit(solid);
            };
            /* One wave is `2·amp + weight` across; a double wave puts a
            gap of `weight` between two. */
            let centres: &[f64] = if lines == 2 { &[1.0, -1.0] } else { &[0.0] };
            let spread = amp + weight;
            let curve = |t: f64| amp * (std::f64::consts::TAU * (t - lo) / wavelength).sin();
            for &c in centres {
                let mut s = lo;
                for _ in 0..bound {
                    if s >= hi {
                        break;
                    }
                    let e = (s + step).min(hi);
                    let (ya, yb) = (curve(s), curve(e));
                    let (low, high) = (ya.min(yb), ya.max(yb));
                    /* The piece spans the curve across its step plus the
                    line width, so consecutive samples overlap. */
                    emit(frame.piece(s, e, c * spread + (low + high) * 0.5, (high - low) + weight));
                    s += step;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::BorderStyle;

    fn stroke(token: &str, sz: u16) -> BorderStroke {
        BorderStroke {
            style: BorderStyle::from_token(token),
            size_eighth_pt: sz,
            ..Default::default()
        }
    }

    /// The pieces of a top edge `0..len` at y = 100 in PDF units.
    fn top(token: &str, sz: u16, len: f32) -> Vec<BorderPiece> {
        let mut out = Vec::new();
        border_pieces(
            &stroke(token, sz),
            BorderSide::Top,
            0.0,
            100.0,
            len,
            100.0,
            BorderUnits::PDF,
            &mut |p| out.push(p),
        );
        out
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Issue #647 — the width follows the layout scale (twice the zoom,
    /// twice the device pixels), never thinner than one device pixel; the
    /// line runs half its width past each corner.
    #[test]
    fn a_single_line_scales_with_the_layout_and_closes_its_corners() {
        for sz in [2_u16, 4, 6, 8, 12, 24, 48] {
            for scale in [1.0_f32, 4.0 / 3.0, 8.0 / 3.0] {
                let mut out = Vec::new();
                border_pieces(
                    &stroke("single", sz),
                    BorderSide::Left,
                    10.5,
                    20.25,
                    10.5,
                    300.75,
                    BorderUnits::screen(scale),
                    &mut |p| out.push(p),
                );
                assert_eq!(out.len(), 1, "sz {sz}");
                let w = (f32::from(sz) / 8.0 * scale).max(1.0);
                let half = w * 0.5;
                assert!(close(out[0].width, w), "sz {sz} at {scale}: {out:?}");
                let (l, t, r, b) = out[0].rect();
                assert!(close(l, 10.5 - half) && close(r, 10.5 + half));
                assert!(close(t, 20.25 - half) && close(b, 300.75 + half));
            }
        }
    }

    /// Issue #647 — the four edges of a solid box cover its corner squares:
    /// the outer corner of the top line is the outer corner of the left one.
    #[test]
    fn a_solid_box_has_square_corners() {
        let s = stroke("single", 24);
        let mut rects = Vec::new();
        for (side, x0, y0, x1, y1) in [
            (BorderSide::Top, 10.0, 10.0, 90.0, 10.0),
            (BorderSide::Left, 10.0, 10.0, 10.0, 60.0),
            (BorderSide::Right, 90.0, 10.0, 90.0, 60.0),
            (BorderSide::Bottom, 10.0, 60.0, 90.0, 60.0),
        ] {
            border_pieces(&s, side, x0, y0, x1, y1, BorderUnits::PDF, &mut |p| {
                rects.push(p.rect());
            });
        }
        /* 3 pt lines: every corner's outer point (1.5 pt out) is covered
        by both edges that meet there. */
        for (cx, cy) in [(8.5, 8.5), (91.5, 8.5), (8.5, 61.5), (91.5, 61.5)] {
            let n = rects
                .iter()
                .filter(|(l, t, r, b)| {
                    *l <= cx + 1e-4 && *r >= cx - 1e-4 && *t <= cy + 1e-4 && *b >= cy - 1e-4
                })
                .count();
            assert_eq!(n, 2, "corner ({cx}, {cy}): {rects:?}");
        }
    }

    /// Issue #648 — [`border_thickness`] is exactly what the pieces cover
    /// across the edge.
    #[test]
    fn the_thickness_is_the_extent_the_pieces_cover() {
        for token in [
            "single",
            "double",
            "triple",
            "thinThickSmallGap",
            "thickThinLargeGap",
            "thinThickThinMediumGap",
            "dotted",
            "dashDotStroked",
            "wave",
            "doubleWave",
        ] {
            for units in [BorderUnits::PDF, BorderUnits::screen(1.0)] {
                for sz in [2_u16, 8, 24] {
                    let s = stroke(token, sz);
                    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                    border_pieces(
                        &s,
                        BorderSide::Top,
                        0.0,
                        50.0,
                        90.0,
                        50.0,
                        units,
                        &mut |p| {
                            lo = lo.min(p.rect().1);
                            hi = hi.max(p.rect().3);
                        },
                    );
                    let want = border_thickness(&s, units) as f32;
                    assert!(
                        (hi - lo - want).abs() < 1e-3,
                        "{token} sz {sz} {units:?}: {} vs {want}",
                        hi - lo
                    );
                }
            }
        }
        assert_eq!(border_thickness(&stroke("nil", 8), BorderUnits::PDF), 0.0);
        /* The layout room has no minimum line. */
        let hair = border_thickness(&stroke("single", 2), BorderUnits::layout(1.0));
        assert_eq!(hair, 0.25);
    }

    #[test]
    fn none_paints_nothing_and_fallback_styles_paint_one_solid_line() {
        assert!(top("none", 8, 100.0).is_empty());
        assert!(top("nil", 8, 100.0).is_empty());
        for token in [
            "thick",
            "threeDEmboss",
            "threeDEngrave",
            "outset",
            "inset",
            "apples",
        ] {
            let p = top(token, 8, 100.0);
            assert_eq!(p.len(), 1, "{token}");
            assert_eq!(
                (p[0].x0, p[0].x1, p[0].width),
                (-0.5, 100.5, 1.0),
                "{token}"
            );
        }
    }

    #[test]
    fn double_and_triple_are_equal_lines_with_equal_gaps() {
        /* sz 16 = 2 pt: lines and gaps 2 pt, centred on y = 100. */
        let d = top("double", 16, 100.0);
        assert_eq!(d.len(), 2);
        assert!(d.iter().all(|p| close(p.width, 2.0)));
        /* Outside (up, smaller y) first: centres 2 pt above / below. */
        assert!(close(d[0].y0, 98.0) && close(d[1].y0, 102.0), "{d:?}");
        /* The outer line runs its offset plus half its width (2 + 1 pt)
        past each corner, the inner one 2 - 1 pt short: the outer edges
        of two concentric rectangles. */
        assert!(close(d[0].x0, -3.0) && close(d[0].x1, 103.0));
        assert!(close(d[1].x0, 1.0) && close(d[1].x1, 99.0));
        /* Its rect starts where its outer boundary (y = 97) would meet
        the left edge's outer line (x = -3). */
        let (l, t, ..) = d[0].rect();
        assert!(close(l, -3.0) && close(t, 97.0), "corner square closed");
        let t = top("triple", 16, 100.0);
        assert_eq!(t.len(), 3);
        let ys: Vec<f32> = t.iter().map(|p| p.y0).collect();
        assert!(close(ys[0], 96.0) && close(ys[1], 100.0) && close(ys[2], 104.0));
    }

    #[test]
    fn thin_thick_families_put_the_first_named_line_outside_with_their_gap() {
        /* sz 32 = 4 pt: thick 4, thin 1, gaps 1 / 2 / 4. */
        for (token, gap) in [
            ("thinThickSmallGap", 1.0),
            ("thinThickMediumGap", 2.0),
            ("thinThickLargeGap", 4.0),
        ] {
            let p = top(token, 32, 100.0);
            assert_eq!(p.len(), 2, "{token}");
            assert!(close(p[0].width, 1.0) && close(p[1].width, 4.0), "{token}");
            /* Edges of the gap: thin bottom → thick top. */
            let thin_bottom = p[0].y0 + p[0].width / 2.0;
            let thick_top = p[1].y0 - p[1].width / 2.0;
            assert!(close(thick_top - thin_bottom, gap), "{token}: {p:?}");
            /* Thin is outside (above a top edge). */
            assert!(p[0].y0 < p[1].y0, "{token}");
            /* Centred: total = 1 + gap + 4. */
            let outer = p[0].y0 - p[0].width / 2.0;
            assert!(close(outer, 100.0 - (5.0 + gap) / 2.0), "{token}");
        }
        let p = top("thickThinSmallGap", 32, 100.0);
        assert!(close(p[0].width, 4.0) && close(p[1].width, 1.0));
        let p = top("thinThickThinLargeGap", 32, 100.0);
        assert_eq!(p.len(), 3);
        let w: Vec<f32> = p.iter().map(|p| p.width).collect();
        assert!(close(w[0], 1.0) && close(w[1], 4.0) && close(w[2], 1.0));
        assert!(close(p[1].y0, 100.0), "the thick line is the centre");
    }

    #[test]
    fn a_bottom_or_right_edge_mirrors_the_outside() {
        let mut out = Vec::new();
        border_pieces(
            &stroke("thinThickSmallGap", 32),
            BorderSide::Right,
            50.0,
            0.0,
            50.0,
            100.0,
            BorderUnits::PDF,
            &mut |p| out.push(p),
        );
        assert!(!out[0].horizontal);
        /* Thin (outside) is to the right of the thick line. */
        assert!(close(out[0].width, 1.0) && out[0].x0 > out[1].x0, "{out:?}");
        assert!(
            out[0].y0 < 0.0 && out[0].y1 > 100.0,
            "outer line passes the corners"
        );
    }

    #[test]
    fn interior_table_lines_take_one_orientation() {
        let table = [0.0, 0.0, 300.0, 200.0];
        use BorderSide::*;
        /* Top-left cell: perimeter top / left. */
        assert_eq!(
            table_cell_sides([0.0, 0.0, 100.0, 100.0], table),
            [Top, Left, Right, Bottom]
        );
        /* Bottom-right cell: its top / left are interior lines, painted
        as the neighbours' bottom / right. */
        assert_eq!(
            table_cell_sides([100.0, 100.0, 300.0, 200.0], table),
            [Bottom, Right, Right, Bottom]
        );
        /* So both cells beside an interior thin / thick line lay out the
        same pieces. */
        let stroke = stroke("thinThickSmallGap", 16);
        let pieces = |side| {
            let mut out = Vec::new();
            border_pieces(
                &stroke,
                side,
                100.0,
                0.0,
                100.0,
                100.0,
                BorderUnits::PDF,
                &mut |p| out.push(p),
            );
            out
        };
        let left_cell_right = table_cell_sides([0.0, 0.0, 100.0, 100.0], table)[2];
        let right_cell_left = table_cell_sides([100.0, 0.0, 300.0, 100.0], table)[1];
        assert_eq!(pieces(left_cell_right), pieces(right_cell_left));
    }

    #[test]
    fn a_thin_compound_line_keeps_minimum_lines_and_gaps() {
        /* sz 2 = 1/4 pt at 4/3 px per pt (0.333 px): every line and gap
        1 px. */
        let mut out = Vec::new();
        border_pieces(
            &stroke("double", 2),
            BorderSide::Top,
            0.0,
            10.0,
            50.0,
            10.0,
            BorderUnits::screen(4.0 / 3.0),
            &mut |p| out.push(p),
        );
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|p| p.width == 1.0));
        assert!(close(out[1].y0 - out[0].y0, 2.0));
    }

    /// `(start, end)` of every dash along a top edge.
    fn dashes(token: &str, sz: u16, len: f32) -> Vec<(f32, f32)> {
        top(token, sz, len)
            .iter()
            .map(|p| {
                assert!(close(p.y0, 100.0), "dashes are centred");
                (p.x0, p.x1)
            })
            .collect()
    }

    #[test]
    fn the_dash_family_tiles_its_on_off_pattern() {
        /* sz 8 = 1 pt: the unit is 1. */
        assert_eq!(
            dashes("dotted", 8, 7.0),
            vec![(0.0, 1.0), (2.0, 3.0), (4.0, 5.0), (6.0, 7.0)]
        );
        assert_eq!(dashes("dashed", 8, 14.0), vec![(0.0, 4.0), (7.0, 11.0)]);
        assert_eq!(
            dashes("dashSmallGap", 8, 12.0),
            vec![(0.0, 4.0), (5.0, 9.0), (10.0, 12.0)]
        );
        assert_eq!(
            dashes("dotDash", 8, 18.0),
            vec![(0.0, 4.0), (6.0, 7.0), (9.0, 13.0), (15.0, 16.0)]
        );
        assert_eq!(
            dashes("dotDotDash", 8, 12.0),
            vec![(0.0, 4.0), (6.0, 7.0), (9.0, 10.0)]
        );
        assert_eq!(
            dashes("dashDotStroked", 8, 7.0),
            vec![(0.0, 4.0), (5.0, 6.0)]
        );
        /* The unit follows the width: sz 16 = 2 pt dots. */
        assert_eq!(dashes("dotted", 16, 8.0), vec![(0.0, 2.0), (4.0, 6.0)]);
        assert!(top("dotted", 16, 8.0).iter().all(|p| p.width == 2.0));
    }

    #[test]
    fn waves_follow_a_sine_without_holes() {
        let p = top("wave", 8, 60.0);
        /* Wavelength 6, sampled every 0.75: 80 samples. */
        assert_eq!(p.len(), 80);
        for pair in p.windows(2) {
            let (a, b) = (pair[0].rect(), pair[1].rect());
            assert!(close(a.2, b.0), "samples abut along the edge");
            assert!(
                a.1 < b.3 && b.1 < a.3,
                "consecutive samples overlap across it"
            );
        }
        let top_y = p.iter().map(|p| p.rect().1).fold(f32::MAX, f32::min);
        let bottom_y = p.iter().map(|p| p.rect().3).fold(f32::MIN, f32::max);
        /* Amplitude 1 plus half the 1 pt line each side. */
        assert!(
            close(top_y, 98.5) && close(bottom_y, 101.5),
            "{top_y} {bottom_y}"
        );
        let d = top("doubleWave", 8, 60.0);
        assert_eq!(d.len(), 160);
        let top_y = d.iter().map(|p| p.rect().1).fold(f32::MAX, f32::min);
        let bottom_y = d.iter().map(|p| p.rect().3).fold(f32::MIN, f32::max);
        /* Two 3 pt waves with a 1 pt gap: 7 pt across, centred. */
        assert!(
            close(top_y, 96.5) && close(bottom_y, 103.5),
            "{top_y} {bottom_y}"
        );
    }

    #[test]
    fn hostile_spans_degrade_to_one_solid_line() {
        let huge = top("dotted", 8, 1.0e9);
        assert_eq!(huge.len(), 1, "an untileable edge is one solid line");
        assert_eq!((huge[0].x0, huge[0].x1), (0.0, 1.0e9));
        assert_eq!(top("wave", 8, 1.0e9).len(), 1);
        assert_eq!(top("dashed", 8, f32::INFINITY).len(), 1);
        /* A non-finite compound edge paints nothing rather than NaNs. */
        assert!(top("double", 8, f32::NAN).is_empty());
    }

    #[test]
    fn every_line_style_paints_inside_its_bound() {
        use engine::BorderGap::*;
        use engine::BorderLine as L;
        for line in [
            L::Single,
            L::Thick,
            L::Double,
            L::Triple,
            L::Dotted,
            L::Dashed,
            L::DashSmallGap,
            L::DotDash,
            L::DotDotDash,
            L::DashDotStroked,
            L::ThinThick(Small),
            L::ThickThin(Medium),
            L::ThinThickThin(Large),
            L::Wave,
            L::DoubleWave,
        ] {
            let Some(p) = pattern(line) else {
                panic!("{line:?} paints");
            };
            /* No style spreads past 10 × w across its edge (a triple is
            5 w, a double wave 7 w), so a 6 pt border stays inside the
            page's margin band. */
            let across = match p {
                Pattern::Bands(b) => b.iter().sum::<f64>(),
                Pattern::Dashes(_) => 1.0,
                Pattern::Wave { lines } => 3.0 * f64::from(lines) + f64::from(lines - 1),
            };
            assert!(across <= 10.0, "{line:?}");
        }
    }
}
