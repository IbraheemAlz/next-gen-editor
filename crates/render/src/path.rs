//! Issue #856 — a vector path of the display list in the terms the back
//! ends draw with: `kurbo` geometry, `peniko` brushes.
//!
//! The item itself stays the layout crate's ([`layout::PathItem`]): this is
//! the ONE place that says what its numbers mean to a painter, so Canvas2D
//! and Vello cannot disagree about a gradient's end or a dash.

use kurbo::{Affine, BezPath, Cap, Join, Point, Rect, Shape, Stroke};
use layout::{LineCap, LineJoin, PathItem, PathSeg, VectorPaint, VectorPath, VectorStroke};
use peniko::{Brush, Color, ColorStop, Fill, Gradient};

fn point(p: layout::Point) -> Point {
    Point::new(f64::from(p.x), f64::from(p.y))
}

/// The map from the item's own space to the page: its transform, with the
/// drawing's top-left corner at `at`.
pub fn placed(item: &PathItem, at: Point) -> Affine {
    let [a, b, c, d, e, f] = item.transform.0.map(f64::from);
    Affine::translate(at.to_vec2()) * Affine::new([a, b, c, d, e, f])
}

/// Where the item paints on the page, its line included. `None` when it
/// paints nothing, or holds a number no back end takes.
pub fn painted_rect(item: &PathItem, at: Point) -> Option<Rect> {
    if !item.is_finite() {
        return None;
    }
    let [x0, y0, x1, y1] = item.bounds()?.map(f64::from);
    Some(Rect::new(x0, y0, x1, y1) + at.to_vec2())
}

/// Issue #869 — the outline a clip follows, on the page, and its box. A path
/// without one, or with a number no back end takes, cuts nothing off.
pub fn clip_outline(item: &PathItem, at: Point) -> (BezPath, Rect) {
    let bounds = item.path.bounds().filter(|_| item.is_finite());
    let Some([x0, y0, x1, y1]) = bounds.map(|b| item.transform.map_rect(b)) else {
        let everywhere = Rect::new(-1.0e6, -1.0e6, 1.0e6, 1.0e6);
        return (everywhere.to_path(0.1), everywhere);
    };
    let rect = Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
    (placed(item, at) * bez_path(&item.path), rect + at.to_vec2())
}

pub fn bez_path(path: &VectorPath) -> BezPath {
    let mut out = BezPath::new();
    for seg in path.segs() {
        match *seg {
            PathSeg::MoveTo(p) => out.move_to(point(p)),
            PathSeg::LineTo(p) => out.line_to(point(p)),
            PathSeg::QuadTo(c, p) => out.quad_to(point(c), point(p)),
            PathSeg::CubicTo(c1, c2, p) => out.curve_to(point(c1), point(c2), point(p)),
            PathSeg::Close => out.close_path(),
        }
    }
    out
}

pub fn fill_rule(item: &PathItem) -> Fill {
    if item.even_odd {
        Fill::EvenOdd
    } else {
        Fill::NonZero
    }
}

fn color([r, g, b, a]: [u8; 4]) -> Color {
    Color::from_rgba8(r, g, b, a)
}

/// The brush, and the map it needs on top of the path's own: `peniko` (like
/// a canvas) only knows circles, so a radial gradient over an ellipse is a
/// circle's, stretched.
pub fn brush(paint: &VectorPaint) -> (Brush, Option<Affine>) {
    if let Some(c) = paint.as_solid() {
        return (Brush::Solid(color(c)), None);
    }
    let stops = |s: &[layout::GradientStop]| -> Vec<ColorStop> {
        s.iter()
            .map(|s| ColorStop::from((s.offset, color(s.color))))
            .collect()
    };
    match paint {
        VectorPaint::Solid(c) => (Brush::Solid(color(*c)), None),
        VectorPaint::Linear { from, to, stops: s } => {
            let g = Gradient::new_linear(point(*from), point(*to)).with_stops(&stops(s)[..]);
            (Brush::Gradient(g), None)
        }
        VectorPaint::Radial {
            center,
            radii,
            stops: s,
        } => {
            let c = point(*center);
            let g = Gradient::new_radial(c, radii.width).with_stops(&stops(s)[..]);
            let stretch = f64::from(radii.height / radii.width);
            let map = (stretch != 1.0).then(|| {
                Affine::translate(c.to_vec2())
                    * Affine::scale_non_uniform(1.0, stretch)
                    * Affine::translate(-c.to_vec2())
            });
            (Brush::Gradient(g), map)
        }
    }
}

pub fn stroke_style(item: &PathItem, s: &VectorStroke) -> Stroke {
    let join = match s.join {
        LineJoin::Miter => Join::Miter,
        LineJoin::Round => Join::Round,
        LineJoin::Bevel => Join::Bevel,
    };
    let cap = match s.cap {
        LineCap::Butt => Cap::Butt,
        LineCap::Round => Cap::Round,
        LineCap::Square => Cap::Square,
    };
    let style = Stroke::new(f64::from(s.width))
        .with_join(join)
        .with_caps(cap)
        .with_miter_limit(f64::from(s.miter_limit));
    match item.dash_pattern() {
        [] => style,
        dash => style.with_dashes(0.0, dash.iter().map(|d| f64::from(*d))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::PathEl;
    use layout::{GradientStop, Size, Transform};
    use peniko::GradientKind;

    fn stops() -> Vec<GradientStop> {
        vec![
            GradientStop {
                offset: 0.0,
                color: [255, 255, 255, 255],
            },
            GradientStop {
                offset: 1.0,
                color: [0x70, 0xAD, 0x47, 128],
            },
        ]
    }

    #[test]
    fn a_path_keeps_every_segment() {
        let mut p = VectorPath::new();
        p.move_to(1.0, 2.0)
            .line_to(3.0, 4.0)
            .quad_to(5.0, 6.0, 7.0, 8.0)
            .cubic_to(1.0, 1.0, 2.0, 2.0, 3.0, 3.0)
            .close();
        assert_eq!(
            bez_path(&p).elements(),
            &[
                PathEl::MoveTo(Point::new(1.0, 2.0)),
                PathEl::LineTo(Point::new(3.0, 4.0)),
                PathEl::QuadTo(Point::new(5.0, 6.0), Point::new(7.0, 8.0)),
                PathEl::CurveTo(
                    Point::new(1.0, 1.0),
                    Point::new(2.0, 2.0),
                    Point::new(3.0, 3.0)
                ),
                PathEl::ClosePath,
            ]
        );
    }

    #[test]
    fn an_item_is_placed_by_its_transform_then_the_drawings_corner() {
        let item = PathItem::filled(VectorPath::rect(0.0, 0.0, 10.0, 10.0), [1, 2, 3, 255])
            .with_transform(Transform::scale(2.0, 1.0));
        let at = Point::new(100.0, 50.0);
        assert_eq!(
            placed(&item, at) * Point::new(10.0, 10.0),
            Point::new(120.0, 60.0)
        );
        assert_eq!(
            painted_rect(&item, at),
            Some(Rect::new(100.0, 50.0, 120.0, 60.0))
        );
        let nothing = PathItem::filled(VectorPath::rect(0.0, 0.0, 10.0, 10.0), [1, 2, 3, 0]);
        assert_eq!(painted_rect(&nothing, at), None);
        let bad = PathItem::filled(VectorPath::rect(0.0, 0.0, f32::NAN, 10.0), [1, 2, 3, 255]);
        assert_eq!(painted_rect(&bad, at), None);
    }

    #[test]
    fn a_gradient_over_an_ellipse_is_a_stretched_circle() {
        let center = layout::Point { x: 40.0, y: 20.0 };
        let (b, map) = brush(&VectorPaint::Radial {
            center,
            radii: Size {
                width: 40.0,
                height: 20.0,
            },
            stops: stops(),
        });
        let Brush::Gradient(g) = b else {
            panic!("a gradient")
        };
        assert!(matches!(g.kind, GradientKind::Radial(_)));
        assert_eq!(g.stops.len(), 2);
        /* The circle's lowest point (40, 60) lands on the ellipse's. */
        let low = map.expect("stretched") * Point::new(40.0, 60.0);
        assert!((low - Point::new(40.0, 40.0)).hypot() < 1e-6);
        let (_, map) = brush(&VectorPaint::Radial {
            center,
            radii: Size {
                width: 20.0,
                height: 20.0,
            },
            stops: stops(),
        });
        assert_eq!(map, None);
    }

    #[test]
    fn a_line_keeps_its_pen() {
        let mut s = VectorStroke::solid([0, 0, 0, 255], 3.0);
        s.dash = vec![12.0, 9.0];
        s.cap = LineCap::Round;
        s.join = LineJoin::Bevel;
        s.miter_limit = 4.0;
        let item = PathItem::stroked(VectorPath::rect(0.0, 0.0, 50.0, 50.0), s.clone());
        let k = stroke_style(&item, &s);
        assert_eq!(k.width, 3.0);
        assert_eq!(&k.dash_pattern[..], &[12.0, 9.0]);
        assert_eq!((k.start_cap, k.end_cap), (Cap::Round, Cap::Round));
        assert_eq!((k.join, k.miter_limit), (Join::Bevel, 4.0));
    }
}
