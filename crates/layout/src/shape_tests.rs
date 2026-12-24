use super::*;
use engine::drawing::{ShapeGeometry, ShapeGradient, ShapeText};

/// One layout px to 1 000 EMU keeps the expected numbers short.
const PX: f64 = 1.0 / 1_000.0;

fn shape(preset: &str, w: i64, h: i64) -> Shape {
    Shape {
        geometry: ShapeGeometry::Preset {
            name: preset.into(),
            adjust: Vec::new(),
        },
        frame: ShapeFrame {
            width_emu: w,
            height_emu: h,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn black_line(width_emu: i64) -> ShapeLine {
    ShapeLine {
        width_emu,
        paint: ShapeFill::Solid([0, 0, 0, 255]),
        ..Default::default()
    }
}

/// The paths of a painted shape, in the drawing's space, rounded to a
/// thousandth of a px.
fn paths(p: &ShapePaint) -> Vec<Vec<(f32, f32)>> {
    let near = |v: f32| (v * 1_000.0).round() / 1_000.0 + 0.0;
    p.items
        .iter()
        .filter_map(|i| match i {
            DrawingItem::Path(p) => Some(p),
            _ => None,
        })
        .map(|p| {
            points(p.path.segs())
                .into_iter()
                .map(|q| p.transform.apply(q))
                .map(|q| (near(q.x), near(q.y)))
                .collect()
        })
        .collect()
}

fn path_items(p: &ShapePaint) -> Vec<Arc<PathItem>> {
    p.items
        .iter()
        .filter_map(|i| match i {
            DrawingItem::Path(p) => Some(Arc::clone(p)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_rectangle_stands_in_its_frame() {
    let mut s = shape("rect", 100_000, 50_000);
    (s.frame.x_emu, s.frame.y_emu) = (10_000, 20_000);
    s.fill = ShapeFill::Solid([1, 2, 3, 255]);
    let p = paint_shape(&s, PX);
    assert_eq!(
        paths(&p),
        [vec![
            (10.0, 20.0),
            (110.0, 20.0),
            (110.0, 70.0),
            (10.0, 70.0)
        ]]
    );
    assert_eq!(p.text_rect, [10.0, 20.0, 110.0, 70.0]);
    /* No fill and no line: nothing. */
    s.fill = ShapeFill::None;
    assert!(paint_shape(&s, PX).items.is_empty());
}

/// Turned clockwise about its centre, mirrored first.
#[test]
fn a_turn_and_a_mirror_keep_the_centre() {
    let mut s = shape("rtTriangle", 100_000, 50_000);
    s.fill = ShapeFill::Solid([0, 0, 0, 255]);
    assert_eq!(
        paths(&paint_shape(&s, PX)),
        [vec![(0.0, 50.0), (0.0, 0.0), (100.0, 50.0)]]
    );
    s.frame.rotation = 5_400_000;
    assert_eq!(
        paths(&paint_shape(&s, PX)),
        [vec![(25.0, -25.0), (75.0, -25.0), (25.0, 75.0)]]
    );
    s.frame.flip_h = true;
    assert_eq!(
        paths(&paint_shape(&s, PX)),
        [vec![(25.0, 75.0), (75.0, 75.0), (25.0, -25.0)]]
    );
}

/// One shape takes the size of the object; a group stretches as a whole.
#[test]
fn a_resized_drawing_fits_its_new_box() {
    let one = Drawing {
        width_emu: 100,
        height_emu: 50,
        shapes: vec![shape("rect", 100, 50)],
        ..Default::default()
    };
    let f = fitted(&one, 300, 40)[0].frame;
    assert_eq!((f.width_emu, f.height_emu), (300, 40));
    assert!(matches!(fitted(&one, 100, 50), Cow::Borrowed(_)));
    let mut right = shape("rect", 50, 50);
    right.frame.x_emu = 50;
    let two = Drawing {
        shapes: vec![shape("rect", 50, 50), right],
        ..one.clone()
    };
    let f = fitted(&two, 300, 40)[1].frame;
    assert_eq!(
        (f.x_emu, f.y_emu, f.width_emu, f.height_emu),
        (150, 0, 150, 40)
    );
    /* A horizontal connector is 0 high: no division by it. */
    let flat = Drawing {
        height_emu: 0,
        shapes: vec![shape("line", 50, 0), shape("line", 50, 0)],
        ..one
    };
    assert_eq!(fitted(&flat, 200, 0)[0].frame.width_emu, 100);
}

/// A drawing canvas grows around its shapes, as in Word; those of SmartArt
/// keep the size their own part gives them. That is what the saved file says.
#[test]
fn a_resized_canvas_leaves_its_shapes_alone() {
    let mut right = shape("rect", 50, 50);
    right.frame.x_emu = 50;
    let drawing = |on_resize| Drawing {
        width_emu: 100,
        height_emu: 50,
        shapes: vec![shape("rect", 100, 50), right.clone()],
        on_resize,
        ..Default::default()
    };
    let frames = |on_resize| -> Vec<(i64, i64, i64)> {
        fitted(&drawing(on_resize), 300, 40)
            .iter()
            .map(|s| (s.frame.x_emu, s.frame.width_emu, s.frame.height_emu))
            .collect()
    };
    assert_eq!(frames(OnResize::Stretch), [(0, 300, 40), (150, 150, 40)]);
    assert_eq!(frames(OnResize::Canvas), [(0, 300, 40), (50, 50, 50)]);
    assert_eq!(frames(OnResize::Keep), [(0, 100, 50), (50, 50, 50)]);
}

/// The line stops inside the head; the head's tip is the line's old end.
#[test]
fn an_arrow_head_stands_at_the_end_of_its_line() {
    let mut s = shape("line", 1_000_000, 0);
    s.line = Some(ShapeLine {
        tail: Some(ArrowHead {
            kind: ArrowKind::Triangle,
            width: ArrowSize::Medium,
            length: ArrowSize::Large,
        }),
        ..black_line(38_100)
    });
    let p = paint_shape(&s, PX);
    let all = paths(&p);
    assert_eq!(all.len(), 2, "the line and its head");
    /* 5 line widths long, 3 wide. */
    assert_eq!(all[0], [(0.0, 0.0), (1_000.0 - 190.5 * 0.75, 0.0)]);
    assert_eq!(all[1], [(1_000.0, 0.0), (809.5, 57.15), (809.5, -57.15)]);
    let items = path_items(&p);
    assert!(items[0].visible_stroke().is_some() && items[0].visible_fill().is_none());
    assert!(items[1].visible_fill().is_some() && items[1].visible_stroke().is_none());
    /* A thin line has the head of a line of two points. */
    s.line.as_mut().expect("a line").width_emu = 3_175;
    let head = &paths(&paint_shape(&s, PX))[1];
    assert_eq!(head[1], (1_000.0 - 127.0, 38.1));
    /* A closed outline has no end. */
    s.geometry = shape("rect", 0, 0).geometry;
    s.frame.height_emu = 100_000;
    assert_eq!(paths(&paint_shape(&s, PX)).len(), 1);
}

#[test]
fn dashes_are_counted_in_line_widths() {
    let mut s = shape("rect", 100_000, 50_000);
    s.line = Some(ShapeLine {
        dash: vec![4_000, 3_000],
        ..black_line(10_000)
    });
    let items = path_items(&paint_shape(&s, PX));
    let stroke = items[0].visible_stroke().expect("a line");
    assert_eq!(
        (stroke.width, stroke.dash.as_slice()),
        (10.0, [40.0, 30.0].as_slice())
    );
    /* No width is the thinnest line, not none. */
    s.line = Some(black_line(0));
    let items = path_items(&paint_shape(&s, PX));
    assert_eq!(items[0].visible_stroke().map(|s| s.width), Some(3.175));
}

#[test]
fn a_gradient_runs_from_edge_to_edge() {
    let mut s = shape("rect", 100_000, 50_000);
    let gradient = |run| {
        ShapeFill::Gradient(Box::new(ShapeGradient {
            stops: vec![(0, [255; 4]), (FULL_SCALE, [0, 0, 0, 255])],
            run,
        }))
    };
    let ends = |s: &Shape| match path_items(&paint_shape(s, PX))[0].fill {
        Some(VectorPaint::Linear { from, to, .. }) => [from.x, from.y, to.x, to.y],
        ref other => panic!("{other:?}"),
    };
    let close = |got: [f32; 4], want: [f32; 4]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3),
            "{got:?} {want:?}"
        );
    };
    s.fill = gradient(GradientRun::Linear {
        angle: 0,
        scaled: false,
    });
    close(ends(&s), [0.0, 25.0, 100.0, 25.0]);
    s.fill = gradient(GradientRun::Linear {
        angle: 5_400_000,
        scaled: false,
    });
    close(ends(&s), [50.0, 0.0, 50.0, 50.0]);
    s.fill = gradient(GradientRun::Linear {
        angle: 2_700_000,
        scaled: false,
    });
    close(ends(&s), [12.5, -12.5, 87.5, 62.5]);
    s.fill = gradient(GradientRun::Radial {
        x: FULL_SCALE / 2,
        y: FULL_SCALE / 2,
    });
    assert!(matches!(
        path_items(&paint_shape(&s, PX))[0].fill,
        Some(VectorPaint::Radial {
            center: Point { x: 50.0, y: 25.0 },
            ..
        })
    ));
}

/// The faces of a cube: the front as filled, the side shaded, the top lit.
#[test]
fn the_faces_of_a_solid_are_lit() {
    let mut s = shape("cube", 100_000, 100_000);
    s.fill = ShapeFill::Solid([100, 100, 100, 255]);
    s.line = Some(black_line(1_000));
    let fills: Vec<[u8; 4]> = path_items(&paint_shape(&s, PX))
        .iter()
        .filter_map(|i| match i.fill {
            Some(VectorPaint::Solid(c)) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills,
        [
            [100, 100, 100, 255],
            [80, 80, 80, 255],
            [131, 131, 131, 255]
        ]
    );
}

/// Text keeps upright in a mirrored shape, turns with a turned one and
/// stands on its head in one mirrored top to bottom.
#[test]
fn text_takes_its_place_from_the_outline() {
    let mut s = shape("rightArrow", 100_000, 50_000);
    s.text = Some(Box::default());
    let place = paint_shape(&s, PX).text;
    let corner = |p: &TextPlace, x: f32, y: f32| {
        let q = p.transform.apply(Point {
            x: x * p.size.width,
            y: y * p.size.height,
        });
        (q.x.round() + 0.0, q.y.round() + 0.0)
    };
    /* Between the shaft's edges, up to where they meet the head. */
    assert_eq!(corner(&place, 0.0, 0.0), (0.0, 13.0));
    assert_eq!(corner(&place, 1.0, 1.0), (88.0, 38.0));
    s.frame.flip_h = true;
    let place = paint_shape(&s, PX).text;
    assert_eq!(corner(&place, 0.0, 0.0), (13.0, 13.0), "not mirrored");
    assert_eq!(corner(&place, 1.0, 1.0), (100.0, 38.0));
    s.frame.flip_v = true;
    let place = paint_shape(&s, PX).text;
    assert_eq!(corner(&place, 0.0, 0.0), (100.0, 38.0), "on its head");
    (s.frame.flip_h, s.frame.flip_v) = (false, false);
    s.frame.rotation = 5_400_000;
    let place = paint_shape(&s, PX).text;
    assert_eq!(corner(&place, 0.0, 0.0), (63.0, -25.0));
    /* A quarter turn of the text itself: its box stands on its side. */
    s.frame.rotation = 0;
    s.text = Some(Box::new(ShapeText {
        turn: 5_400_000,
        ..Default::default()
    }));
    let place = paint_shape(&s, PX).text;
    assert_eq!(
        place.size,
        Size {
            width: 25.0,
            height: 87.5
        }
    );
    assert_eq!(corner(&place, 0.0, 0.0), (88.0, 13.0));
}

#[test]
fn a_picture_fill_is_an_item_of_its_own() {
    let mut s = shape("rect", 100_000, 50_000);
    s.fill = ShapeFill::Picture {
        key: "word/media/a.png".into(),
        crop: Default::default(),
    };
    s.line = Some(black_line(1_000));
    let p = paint_shape(&s, PX);
    let [DrawingItem::Image(i), DrawingItem::Path(line)] = p.items.as_slice() else {
        panic!("{:?}", p.items)
    };
    assert_eq!(i.rect, [0.0, 0.0, 100.0, 50.0]);
    assert!(line.visible_fill().is_none());
}

/// Sizes at the model's bounds, no numbers: finite paths, no panic.
#[test]
fn every_preset_survives_hostile_sizes() {
    let bound = engine::MAX_DRAWING_EMU;
    let head = Some(ArrowHead {
        kind: ArrowKind::Oval,
        width: ArrowSize::Large,
        length: ArrowSize::Large,
    });
    for (w, h) in [(0, 0), (1, bound), (bound, 1), (bound, bound)] {
        for name in [
            "rect",
            "gear9",
            "leftBrace",
            "cube",
            "no such",
            "cloudCallout",
        ] {
            let mut s = shape(name, w, h);
            s.line = Some(ShapeLine {
                head,
                tail: head,
                ..black_line(bound)
            });
            s.fill = ShapeFill::Solid([9, 9, 9, 255]);
            for path in paths(&paint_shape(&s, PX)) {
                assert!(path.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
            }
        }
    }
}
