//! Issue #1060 — what a painter puts into a shaded area: one even colour, or
//! the lines of a pattern (`horzStripe`, `thinDiagCross` …) on their paper.
//!
//! What a `<w:shd>` means is `engine::Shade`; here its lines become shapes,
//! the same for the display list and the PDF. They stand still on the page,
//! not on their area: two cells beside each other show one pattern, and so
//! do the parts of a table that a page break cuts.

use crate::border_paint::BorderUnits;
use crate::pattern::border_tile_bound;
use crate::vector::{PathItem, VectorPath};
use engine::{LineSet, Shade, ShadeLines};

/// Lines closer than this many device pixels are their average colour.
const FINEST: f64 = 3.0;

/// What fills an area.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadeFill {
    /// The colour of the whole area.
    pub rgba: [u8; 4],
    /// The lines on it, cut at the area's edges.
    pub lines: Option<PathItem>,
}

/// What fills `[x0, y0, x1, y1]`, the area as it is painted
/// (`BorderUnits::fill`), measured from the corner of the page. Lines too
/// close to be told apart, or more than the page has room for, are the even
/// colour they add up to.
pub fn shade_fill(area: [f64; 4], shade: Shade, units: BorderUnits) -> ShadeFill {
    let lines = shade
        .lines
        .and_then(|l| Some((l.paper, line_shapes(area, &l, units)?)));
    match lines {
        Some((paper, lines)) => ShadeFill {
            rgba: paper,
            lines: Some(lines),
        },
        None => ShadeFill {
            rgba: shade.rgba,
            lines: None,
        },
    }
}

/// The directions a set of lines runs in: `n` of the lines
/// `n · p = constant`, the page's y running down.
fn normals(set: LineSet) -> &'static [[f64; 2]] {
    const ACROSS: [f64; 2] = [0.0, 1.0];
    const DOWN: [f64; 2] = [1.0, 0.0];
    const RISING: [f64; 2] = [1.0, 1.0];
    const FALLING: [f64; 2] = [1.0, -1.0];
    match set {
        LineSet::Horizontal => &[ACROSS],
        LineSet::Vertical => &[DOWN],
        LineSet::Rising => &[RISING],
        LineSet::Falling => &[FALLING],
        LineSet::Cross => &[ACROSS, DOWN],
        LineSet::DiagonalCross => &[RISING, FALLING],
    }
}

fn line_shapes(area: [f64; 4], lines: &ShadeLines, units: BorderUnits) -> Option<PathItem> {
    let [x0, y0, x1, y1] = area;
    if !area.iter().all(|v| v.is_finite()) || x1 <= x0 || y1 <= y0 {
        return None;
    }
    let period = units.across(f64::from(ShadeLines::PERIOD_PT));
    let width = units.across(f64::from(lines.width_pt()));
    if period <= width || units.whole && period < FINEST {
        return None;
    }
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let mut path = VectorPath::new();
    for n in normals(lines.set) {
        let along = corners.map(|c| n[0] * c[0] + n[1] * c[1]);
        let lo = along.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let bound = border_tile_bound(lo, hi, period, 1, units.budget)?;
        let first = (lo / period).floor() * period;
        for k in 0..bound {
            let at = first + k as f64 * period;
            if at >= hi {
                break;
            }
            let shape = cut(&corners, *n, at, 1.0);
            let shape = cut(&shape, *n, at + width, -1.0);
            trace(&shape, &mut path);
        }
    }
    path.is_whole()
        .then(|| PathItem::filled(path, lines.ink))
        .filter(|p| !p.path.is_empty())
}

/// The part of the convex `shape` where `side * (n · p - at)` is not below
/// zero.
fn cut(shape: &[[f64; 2]], n: [f64; 2], at: f64, side: f64) -> Vec<[f64; 2]> {
    let over = |p: [f64; 2]| side * (n[0] * p[0] + n[1] * p[1] - at);
    let mut out = Vec::with_capacity(shape.len() + 1);
    for (i, &p) in shape.iter().enumerate() {
        let q = shape[(i + 1) % shape.len()];
        let (a, b) = (over(p), over(q));
        if a >= 0.0 {
            out.push(p);
        }
        if (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0) {
            let t = a / (a - b);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

fn trace(shape: &[[f64; 2]], path: &mut VectorPath) {
    let Some((&[x, y], rest)) = shape.split_first().filter(|(_, rest)| rest.len() > 1) else {
        return;
    };
    path.move_to(x as f32, y as f32);
    for &[x, y] in rest {
        path.line_to(x as f32, y as f32);
    }
    path.close();
}

#[cfg(test)]
#[path = "shade_tests.rs"]
mod tests;
