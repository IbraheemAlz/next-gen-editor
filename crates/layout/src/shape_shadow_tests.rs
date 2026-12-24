//! Issue #942 — the pile of fills a shadow is.

use super::*;
use engine::drawing::{ShapeFrame, ShapeLine};

/// One layout px to 1 000 EMU.
const PX: f64 = 1.0 / 1_000.0;

/// Word's "Offset: Bottom Right", with a longer way: 10 px of blur, 20 px away.
fn offset() -> ShapeShadow {
    ShapeShadow {
        color: [0, 0, 0, 102],
        blur_emu: 10_000,
        distance_emu: 20_000,
        direction: 2_700_000,
        scale: [FULL_SCALE; 2],
        skew: [0; 2],
        align: [0; 2],
        turns: false,
    }
}

fn shape(preset: &str, shadow: ShapeShadow) -> Shape {
    Shape {
        geometry: ShapeGeometry::preset(preset),
        frame: ShapeFrame {
            width_emu: 100_000,
            height_emu: 50_000,
            ..Default::default()
        },
        fill: ShapeFill::Solid([255, 0, 0, 255]),
        shadow: Some(Box::new(shadow)),
        ..Default::default()
    }
}

fn fills(shape: &Shape) -> Vec<Arc<PathItem>> {
    match shadow(shape, PX) {
        Some(DrawingItem::Shadow(fills)) => fills,
        None => Vec::new(),
        other => panic!("{other:?}"),
    }
}

/// Where a fill lies on the page, and how dark it is.
fn lies(fill: &PathItem) -> ([f32; 4], u8) {
    let paint = match (&fill.fill, &fill.stroke) {
        (Some(paint), None) => paint,
        (None, Some(stroke)) => &stroke.paint,
        _ => panic!("one paint"),
    };
    let at = fill.transform.map_rect(fill.path.bounds().unwrap());
    (at, paint.as_solid().unwrap()[3])
}

/// How dark the page is under the point where all of `fills` lie over each other.
fn dark(fills: &[Arc<PathItem>]) -> f64 {
    1.0 - fills
        .iter()
        .map(|f| 1.0 - f64::from(lies(f).1) / 255.0)
        .product::<f64>()
}

fn close(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

#[test]
fn a_shadow_is_the_shape_moved_with_a_soft_edge() {
    let fills = fills(&shape("rect", offset()));
    assert!((10..=24).contains(&fills.len()), "{}", fills.len());
    /* 14.14 px to the right and down, 10 px of blur around that. */
    let (first, _) = lies(&fills[0]);
    let (last, _) = lies(&fills[fills.len() - 1]);
    let at = |by: f32| [14.14 - by, 14.14 - by, 114.14 + by, 64.14 + by];
    assert!(close(first, at(8.5), 1.5), "{first:?}");
    assert!(close(last, at(-8.5), 1.5), "{last:?}");
    /* Each inside the one before; together as dark as the file says. */
    for pair in fills.windows(2) {
        let [(a, _), (b, _)] = [lies(&pair[0]), lies(&pair[1])];
        assert!(a[0] < b[0] && a[1] < b[1] && a[2] > b[2] && a[3] > b[3]);
    }
    assert!((dark(&fills) - 0.4).abs() < 0.01, "{}", dark(&fills));
    /* Half as dark where the edge of the shape is. */
    let outside = fills.iter().filter(|f| lies(f).0[0] < 14.14).cloned();
    let edge = dark(&outside.collect::<Vec<_>>());
    assert!((edge - 0.2).abs() < 0.03, "{edge}");
}

#[test]
fn a_shadow_without_blur_is_one_fill() {
    let hard = ShapeShadow {
        blur_emu: 0,
        ..offset()
    };
    let one = fills(&shape("ellipse", hard));
    assert_eq!(one.len(), 1);
    assert_eq!(lies(&one[0]).1, 102);
    assert!(close(lies(&one[0]).0, [14.14, 14.14, 114.14, 64.14], 0.01));
    let clear = ShapeShadow {
        color: [0; 4],
        ..offset()
    };
    assert!(fills(&shape("rect", clear)).is_empty());
}

/// `rotWithShape`: the way of the shadow is the page's or the shape's.
#[test]
fn a_turned_shape_throws_its_shadow_where_the_file_says() {
    let hard = |turns| ShapeShadow {
        blur_emu: 0,
        direction: 0,
        turns,
        ..offset()
    };
    let at = |turns| {
        let mut s = shape("rect", hard(turns));
        s.frame.rotation = 5_400_000;
        lies(&fills(&s)[0]).0
    };
    assert!(close(at(false), [45.0, -25.0, 95.0, 75.0], 0.01));
    assert!(close(at(true), [25.0, -5.0, 75.0, 95.0], 0.01));
}

/// Word's "Perspective: Below" and "Offset: Center": smaller or larger about
/// a point of the shape.
#[test]
fn a_shadow_has_a_size_of_its_own() {
    let sized = |scale, align| ShapeShadow {
        blur_emu: 0,
        distance_emu: 0,
        scale,
        align,
        ..offset()
    };
    let of = |cast| lies(&fills(&shape("rect", cast))[0]).0;
    let larger = of(sized([102_000; 2], [50_000; 2]));
    assert!(close(larger, [-1.0, -0.5, 101.0, 50.5], 0.01), "{larger:?}");
    let below = of(sized([90_000, -20_000], [50_000, 100_000]));
    assert!(close(below, [5.0, 50.0, 95.0, 60.0], 0.01), "{below:?}");
    let mut leaning = sized([FULL_SCALE; 2], [0, 100_000]);
    leaning.skew = [2_700_000, 0];
    let leaning = of(leaning);
    assert!(
        close(leaning, [-50.0, 0.0, 100.0, 50.0], 0.01),
        "{leaning:?}"
    );
    assert!(fills(&shape("rect", sized([0, 100_000], [0, 0]))).is_empty());
}

#[test]
fn a_shape_without_a_fill_throws_the_shadow_of_its_line() {
    let mut s = shape("rect", offset());
    s.fill = ShapeFill::None;
    assert!(fills(&s).is_empty(), "nothing is there");
    s.line = Some(ShapeLine {
        width_emu: 4_000,
        paint: ShapeFill::Solid([0, 0, 255, 255]),
        ..Default::default()
    });
    let of_line = fills(&s);
    assert!(of_line.iter().all(|f| f.fill.is_none()));
    let widths: Vec<f32> = of_line
        .iter()
        .map(|f| f.stroke.as_ref().unwrap().width)
        .collect();
    assert!(widths.windows(2).all(|w| w[0] > w[1]), "{widths:?}");
    assert!(widths[0] < 24.0 && widths[widths.len() - 1] > 0.0);
    /* A thin line under a wide blur is pale. */
    assert!(dark(&of_line) < 0.25, "{}", dark(&of_line));
    /* A filled one throws it of fill and line. */
    s.fill = ShapeFill::Solid([255; 4]);
    s.shadow = Some(Box::new(ShapeShadow {
        blur_emu: 0,
        distance_emu: 0,
        ..offset()
    }));
    let at = lies(&fills(&s)[0]).0;
    assert!(close(at, [-2.0, -2.0, 102.0, 52.0], 0.01), "{at:?}");
}

/// A line has no inside, whatever its style fills shapes with; an outline of
/// very many pieces has fewer fills.
#[test]
fn a_line_and_a_long_outline_throw_one_too() {
    let mut s = shape("line", offset());
    assert!(fills(&s).is_empty(), "nothing is there");
    s.line = Some(ShapeLine {
        width_emu: 4_000,
        paint: ShapeFill::Solid([0, 0, 255, 255]),
        ..Default::default()
    });
    assert!(fills(&s).iter().all(|f| f.stroke.is_some()));
    assert!(!fills(&s).is_empty());

    s = shape("rect", offset());
    let points = (1..5_000).map(|i| format!("L {} {}\n", i % 100, i / 100));
    let points: String = points.collect();
    s.geometry = ShapeGeometry::Custom(format!("p w=100 h=50\nM 0 0\n{points}Z\n"));
    let count = fills(&s).len();
    assert!((1..=4).contains(&count), "{count}");
}

/// Sizes at the model's bounds, no numbers: finite paths, no panic.
#[test]
fn hostile_shadows_end() {
    let bound = engine::MAX_DRAWING_EMU;
    for (w, h) in [(0, 0), (1, bound), (bound, bound)] {
        for (scale, skew) in [(1_000_000, 5_100_000), (-1_000_000, -5_100_000), (1, 0)] {
            let mut s = shape(
                "roundRect",
                ShapeShadow {
                    blur_emu: bound,
                    distance_emu: bound,
                    scale: [scale; 2],
                    skew: [skew; 2],
                    ..offset()
                },
            );
            (s.frame.width_emu, s.frame.height_emu) = (w, h);
            let fills = fills(&s);
            assert!(fills.len() <= 24);
            assert!(fills.iter().all(|f| f.is_finite()));
        }
    }
}
