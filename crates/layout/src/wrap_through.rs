//! Issue #139 - the openings of a wrap polygon. Around `<wp:wrapThrough>` text
//! goes into them, around `<wp:wrapTight>` it stays outside the left and right
//! extents of the object (ECMA-376 §20.4.2.18, §20.4.2.19).

use crate::Point;

/// A polygon with more corners, or with more of them at the height of one
/// line, is wrapped by its extents: the work stays small whatever a file says.
const MAX_CORNERS: usize = 4096;
const MAX_LEVELS: usize = 64;

/// The openings of `poly` in the band from `lo` to `hi`, left to right: where
/// the polygon has nothing at any height of the band, by the even-odd rule,
/// between its leftmost and its rightmost part there. `scale` is px per unit
/// of the polygon, the band is in px.
pub(crate) fn openings(poly: &[Point], (sx, sy): (f32, f32), lo: f32, hi: f32) -> Vec<(f32, f32)> {
    let n = poly.len();
    if n > MAX_CORNERS || hi <= lo {
        return Vec::new();
    }
    let corner = |i: usize| (poly[i % n].x * sx, poly[i % n].y * sy);
    /* Between two neighbouring heights every side of the polygon runs straight
    from the one to the other. */
    let mut levels: Vec<f32> = (0..n).map(|i| corner(i).1).collect();
    levels.retain(|y| lo < *y && *y < hi);
    levels.extend([lo, hi]);
    engine::sort::by(&mut levels, |a, b| a.total_cmp(b));
    levels.dedup();
    if levels.len() > MAX_LEVELS {
        return Vec::new();
    }
    let mut covered: Vec<(f32, f32)> = Vec::new();
    for level in levels.windows(2) {
        let (top, bottom) = (level[0], level[1]);
        let middle = (top + bottom) / 2.0;
        /* Of every side its place in the middle and what it reaches over. */
        let mut sides: Vec<[f32; 3]> = Vec::new();
        for i in 0..n {
            let ((ax, ay), (bx, by)) = (corner(i), corner(i + 1));
            if (ay <= middle) != (by <= middle) {
                let x = |y: f32| ax + (bx - ax) * ((y - ay) / (by - ay));
                let (a, b) = (x(top), x(bottom));
                sides.push([x(middle), a.min(b), a.max(b)]);
            }
        }
        engine::sort::by(&mut sides, |a, b| a[0].total_cmp(&b[0]));
        let parts = sides.chunks_exact(2);
        covered.extend(parts.map(|s| (s[0][1].min(s[1][1]), s[0][2].max(s[1][2]))));
    }
    engine::sort::by(&mut covered, |a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut covered = covered.into_iter();
    let Some((_, mut end)) = covered.next() else {
        return out;
    };
    for (x0, x1) in covered {
        if x0 > end {
            out.push((end, x0));
        }
        end = end.max(x1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wrap::{WrapCutout, cutouts_for_float, segments_for_band};
    use crate::{FloatAnchorRef, FloatBox, FloatWrap, LineSegment, Size};
    use engine::WrapKind;

    fn polygon(corners: &[(f32, f32)]) -> Vec<Point> {
        let at = |&(x, y): &(f32, f32)| Point {
            x: x * 21_600.0,
            y: y * 21_600.0,
        };
        corners.iter().map(at).collect()
    }

    /// A `U`: two arms of a third of the width, open down to two thirds.
    fn cup() -> Vec<Point> {
        let (a, b, d) = (1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        polygon(&[
            (0.0, 0.0),
            (a, 0.0),
            (a, d),
            (b, d),
            (b, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
        ])
    }

    /// 300 x 300, its polygon `poly`, 100 from the left of a column of 500;
    /// the text keeps 10 from it on both sides.
    fn free(kind: WrapKind, poly: Vec<Point>, (y0, y1): (f32, f32)) -> Vec<(i32, i32)> {
        let float = FloatBox {
            origin: Point { x: 100.0, y: 0.0 },
            size: Size {
                width: 300.0,
                height: 300.0,
            },
            framing: engine::ImageFraming::default(),
            rel_id: "r".into(),
            at: 0,
            anchor: FloatAnchorRef::Body {
                block: 0,
                cell: None,
            },
            z_order: 0,
            behind_doc: false,
            hidden: false,
            frame_origin: Point::default(),
            wrap: FloatWrap {
                kind,
                dist_left: 10.0,
                dist_right: 10.0,
                polygon: Some(poly),
                ..Default::default()
            },
            text_box: None,
            drawing: None,
        };
        let mut fallback = false;
        let cuts: Vec<WrapCutout> =
            cutouts_for_float(&float, 0.0, 500.0, 0.0, 15.0, 72.0, &mut fallback);
        assert!(!fallback);
        let whole = |s: &LineSegment| (s.x0.round() as i32, s.x1.round() as i32);
        let free = segments_for_band(0.0, 500.0, &cuts, y0, y1);
        free.iter().map(whole).collect()
    }

    #[test]
    fn text_goes_into_the_opening_of_a_cup_and_not_with_tight() {
        let (through, tight) = (WrapKind::Through, WrapKind::Tight);
        let beside = [(0, 90), (410, 500)];
        assert_eq!(free(tight, cup(), (30.0, 45.0)), beside);
        assert_eq!(
            free(through, cup(), (30.0, 45.0)),
            [(0, 90), (210, 290), (410, 500)]
        );
        /* The cup's bottom, and the line that would touch it. */
        assert_eq!(free(through, cup(), (225.0, 240.0)), beside);
        assert_eq!(free(through, cup(), (195.0, 210.0)), beside);
        /* A shape without openings is the same for both. */
        let wedge = polygon(&[(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)]);
        for y in [0.0, 60.0, 150.0, 240.0] {
            let band = (y, y + 15.0);
            assert_eq!(
                free(through, wedge.clone(), band),
                free(tight, wedge.clone(), band)
            );
        }
    }

    #[test]
    fn an_opening_is_free_at_every_height_of_the_line() {
        let scale = (0.01, 0.01);
        /* Two teeth that part from (100, 0) downwards: the opening is as wide
        as at the top of the band. */
        let teeth = polygon(&[(0.0, 0.0), (0.5, 0.0), (0.25, 1.0), (0.75, 1.0), (0.5, 0.0)]);
        assert!(openings(&teeth, scale, 0.0, 10.0).is_empty());
        /* A ring drawn in one line, there and back through its cut. */
        let ring = polygon(&[
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (0.0, 0.0),
            (0.25, 0.25),
            (0.25, 0.75),
            (0.75, 0.75),
            (0.75, 0.25),
            (0.25, 0.25),
        ]);
        let inside = openings(&ring, scale, 100.0, 110.0);
        assert_eq!(inside.len(), 1, "{inside:?}");
        assert!((inside[0].0 - 54.0).abs() < 0.1 && (inside[0].1 - 162.0).abs() < 0.1);
        assert!(
            openings(&ring, scale, 50.0, 60.0).is_empty(),
            "its upper rim"
        );
        /* Nothing, one point, no height, more corners than are looked at. */
        assert!(openings(&[], scale, 0.0, 10.0).is_empty());
        assert!(openings(&polygon(&[(0.5, 0.5)]), scale, 0.0, 200.0).is_empty());
        assert!(openings(&ring, scale, 10.0, 10.0).is_empty());
        let saw = |n: usize| -> Vec<Point> {
            let at = |i: usize| (i as f32 / n as f32, (i % 2) as f32);
            polygon(&(0..n).map(at).collect::<Vec<_>>())
        };
        assert!(openings(&saw(MAX_CORNERS + 1), scale, 0.0, 10.0).is_empty());
        let stairs: Vec<(f32, f32)> = (0..200).map(|i| (0.5, i as f32 / 200.0)).collect();
        assert!(openings(&polygon(&stairs), scale, 0.0, 216.0).is_empty());
    }
}
