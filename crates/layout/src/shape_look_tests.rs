//! Issues #1338 / #869 — compound lines, and pictures cut to a shape.

use super::*;

/// One layout px to 1 000 EMU.
const PX: f64 = 1.0 / 1_000.0;

fn shape(preset: &str, fill: ShapeFill, line: Option<ShapeLine>) -> Shape {
    Shape {
        geometry: ShapeGeometry::preset(preset),
        frame: ShapeFrame {
            width_emu: 100_000,
            height_emu: 50_000,
            ..Default::default()
        },
        fill,
        line,
        ..Default::default()
    }
}

fn picture() -> ShapeFill {
    ShapeFill::Picture {
        key: "word/media/a.png".into(),
        crop: Default::default(),
    }
}

/// To a hundredth of a px: an arc ends where its angle says, not on a whole one.
fn hundredths(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// Where each line runs, in the drawing's space, and how wide it is.
fn lines(shape: &Shape) -> Vec<([f32; 4], f32)> {
    let items = paint_shape(shape, PX).items;
    let of = |item: &DrawingItem| match item {
        DrawingItem::Path(p) => {
            let width = p.visible_stroke()?.width;
            let at = p.transform.map_rect(p.path.bounds()?);
            Some((at.map(hundredths), width))
        }
        _ => None,
    };
    items.iter().filter_map(of).collect()
}

/// The parts of a compound line fill the width a single one has: 6 px, three
/// on each side of the edge.
#[test]
fn a_compound_line_is_its_parts() {
    let line = |stripes| {
        Some(ShapeLine {
            width_emu: 6_000,
            paint: ShapeFill::Solid([0, 0, 0, 255]),
            stripes,
            ..Default::default()
        })
    };
    let around = |by: f32| [-by, -by, 100.0 + by, 50.0 + by];
    let of = |stripes| lines(&shape("rect", ShapeFill::None, line(stripes)));
    assert_eq!(of(LineStripes::One), [(around(0.0), 6.0)]);
    assert_eq!(
        of(LineStripes::Double),
        [(around(2.0), 2.0), (around(-2.0), 2.0)]
    );
    for kind in [
        LineStripes::ThickThin,
        LineStripes::ThinThick,
        LineStripes::Triple,
    ] {
        let parts = of(kind);
        let (first, last) = (parts[0], parts[parts.len() - 1]);
        assert!((-first.0[0] + first.1 / 2.0 - 3.0).abs() < 0.02, "{kind:?}");
        assert!((last.0[0] + last.1 / 2.0 - 3.0).abs() < 0.02, "{kind:?}");
        let gaps = parts.windows(2).map(|p| {
            let [outer, inner] = [p[0], p[1]];
            inner.0[0] - inner.1 / 2.0 - outer.0[0] - outer.1 / 2.0
        });
        assert!(gaps.clone().all(|gap| gap > 0.9), "{kind:?}: {parts:?}");
    }
    /* An open line has no inside for them: it stays one. */
    let open = shape("line", ShapeFill::None, line(LineStripes::Double));
    assert_eq!(lines(&open).len(), 1);
}

#[test]
fn a_picture_is_cut_to_the_shape() {
    let items = |preset| paint_shape(&shape(preset, picture(), None), PX).items;
    let ellipse = items("ellipse");
    let [
        DrawingItem::ClipPath(cut),
        DrawingItem::Image(im),
        DrawingItem::Unclip,
    ] = &ellipse[..]
    else {
        panic!("{ellipse:?}");
    };
    assert_eq!(im.rect, [0.0, 0.0, 100.0, 50.0]);
    let bounds = cut.path.bounds().map(|b| b.map(hundredths));
    assert_eq!(bounds, Some([0.0, 0.0, 100.0, 50.0]));
    assert!(cut.even_odd && cut.bounds().is_none(), "it paints nothing");
    /* A lid over a body: together they are the inside. */
    let can = items("can");
    let DrawingItem::ClipPath(cut) = &can[0] else {
        panic!("{can:?}");
    };
    assert!(!cut.even_odd);
    let starts = |segs: &[PathSeg]| {
        let starts = segs.iter().filter(|s| matches!(s, PathSeg::MoveTo(_)));
        starts.count()
    };
    assert_eq!(starts(cut.path.segs()), 2);
    /* A rectangle cuts nothing, a line has no inside. */
    for whole in ["rect", "line"] {
        assert!(
            matches!(&items(whole)[..], [DrawingItem::Image(_)]),
            "{whole}"
        );
    }
}

/// The cut stands and turns with its shape.
#[test]
fn a_turned_shape_turns_the_cut() {
    let mut s = shape("ellipse", picture(), None);
    s.frame.rotation = 5_400_000;
    let items = paint_shape(&s, PX).items;
    let [DrawingItem::ClipPath(cut), DrawingItem::Image(im), _] = &items[..] else {
        panic!("{items:?}");
    };
    assert_eq!(cut.transform, im.transform);
    let on_page = cut.transform.map_rect(cut.path.bounds().unwrap());
    assert_eq!(on_page.map(f32::round), [25.0, -25.0, 75.0, 75.0]);
}
