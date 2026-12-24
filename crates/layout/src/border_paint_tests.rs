use super::*;
use engine::BorderStyle;

fn stroke(token: &str, sz: u16) -> BorderStroke {
    BorderStroke {
        style: BorderStyle::from_token(token),
        size_eighth_pt: sz,
        ..Default::default()
    }
}

/// The pieces of one edge of a box whose four sides are all `s`.
fn boxed(
    s: &BorderStroke,
    side: BorderSide,
    line: [f32; 4],
    units: BorderUnits,
) -> Vec<BorderPiece> {
    let mut out = Vec::new();
    let edge = BorderEdge {
        stroke: s,
        side,
        line,
        meets: [Some(s); 2],
    };
    border_pieces(edge, units, &mut |p| out.push(p));
    out
}

/// An edge `0..len` along `y` = 100 (`x` = 100 for a vertical one) that
/// meets nothing, in PDF units.
fn open(token: &str, sz: u16, side: BorderSide, len: f32) -> Vec<BorderPiece> {
    let s = stroke(token, sz);
    let line = if side.horizontal() {
        [0.0, 100.0, len, 100.0]
    } else {
        [100.0, 0.0, 100.0, len]
    };
    let mut out = Vec::new();
    let edge = BorderEdge {
        stroke: &s,
        side,
        line,
        meets: [None, None],
    };
    border_pieces(edge, BorderUnits::PDF, &mut |p| out.push(p));
    out
}

fn top(token: &str, sz: u16, len: f32) -> Vec<BorderPiece> {
    open(token, sz, BorderSide::Top, len)
}

/// Lines and gaps across an edge, first to last.
fn bands(pieces: &[BorderPiece]) -> Vec<f32> {
    let mut spans: Vec<(f32, f32)> = pieces
        .iter()
        .map(|p| {
            let (l, t, r, b) = p.rect();
            if p.horizontal { (t, b) } else { (l, r) }
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        if i > 0 {
            out.push(s.0 - spans[i - 1].1);
        }
        out.push(s.1 - s.0);
    }
    out
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// Issue #644 — every compound style at 3 pt and at 6 pt, as measured in
/// Word's print rendering, first line at the top / left.
#[test]
fn compound_lines_have_words_widths_in_one_fixed_order() {
    let table: [(&str, [f32; 5], [f32; 5], usize); 11] = [
        (
            "double",
            [3.0, 3.0, 3.0, 0.0, 0.0],
            [6.0, 6.0, 6.0, 0.0, 0.0],
            3,
        ),
        ("triple", [3.0; 5], [6.0; 5], 5),
        (
            "thinThickSmallGap",
            [3.0, 0.75, 0.75, 0.0, 0.0],
            [6.0, 0.75, 0.75, 0.0, 0.0],
            3,
        ),
        (
            "thickThinSmallGap",
            [0.75, 0.75, 3.0, 0.0, 0.0],
            [0.75, 0.75, 6.0, 0.0, 0.0],
            3,
        ),
        (
            "thinThickThinSmallGap",
            [0.75, 0.75, 3.0, 0.75, 0.75],
            [0.75, 0.75, 6.0, 0.75, 0.75],
            5,
        ),
        (
            "thinThickMediumGap",
            [3.0, 1.5, 1.5, 0.0, 0.0],
            [6.0, 3.0, 3.0, 0.0, 0.0],
            3,
        ),
        (
            "thickThinMediumGap",
            [1.5, 1.5, 3.0, 0.0, 0.0],
            [3.0, 3.0, 6.0, 0.0, 0.0],
            3,
        ),
        (
            "thinThickThinMediumGap",
            [1.5, 1.5, 3.0, 1.5, 1.5],
            [3.0, 3.0, 6.0, 3.0, 3.0],
            5,
        ),
        (
            "thinThickLargeGap",
            [1.5, 3.0, 0.75, 0.0, 0.0],
            [1.5, 6.0, 0.75, 0.0, 0.0],
            3,
        ),
        (
            "thickThinLargeGap",
            [0.75, 3.0, 1.5, 0.0, 0.0],
            [0.75, 6.0, 1.5, 0.0, 0.0],
            3,
        ),
        (
            "thinThickThinLargeGap",
            [0.75, 3.0, 1.5, 3.0, 0.75],
            [0.75, 6.0, 1.5, 6.0, 0.75],
            5,
        ),
    ];
    for (token, at3, at6, n) in table {
        for (sz, want) in [(24, &at3[..n]), (48, &at6[..n])] {
            for side in [
                BorderSide::Top,
                BorderSide::Bottom,
                BorderSide::Left,
                BorderSide::Right,
            ] {
                let got = bands(&open(token, sz, side, 90.0));
                assert!(same(&got, want), "{token} sz {sz} {side:?}: {got:?}");
            }
        }
    }
}

/// Issue #644 — the 3-D styles are three touching bands in shades of the
/// colour; `outset` and `inset` are one plain line.
#[test]
fn three_d_borders_are_shaded_bands() {
    let navy = Some([0x1F, 0x4E, 0x79, 255]);
    let (light, dark, darker) = (
        [0x30, 0x7A, 0xBD, 255],
        [0x12, 0x2E, 0x47, 255],
        [0x0E, 0x23, 0x36, 255],
    );
    let (g1, g2, g3) = (
        [0xC0, 0xC0, 0xC0, 255],
        [0x60, 0x60, 0x60, 255],
        [0, 0, 0, 255],
    );
    for (token, color, want) in [
        ("threeDEmboss", navy, [light, dark, darker]),
        ("threeDEngrave", navy, [darker, dark, light]),
        ("threeDEmboss", None, [g1, g2, g3]),
        ("threeDEngrave", Some([0, 0, 0, 255]), [g3, g2, g1]),
    ] {
        let s = BorderStroke {
            color,
            ..stroke(token, 24)
        };
        let p = boxed(
            &s,
            BorderSide::Left,
            [0.0, 0.0, 0.0, 50.0],
            BorderUnits::PDF,
        );
        assert_eq!(
            p.iter().map(|p| p.color).collect::<Vec<_>>(),
            want,
            "{token}"
        );
        assert!(same(&bands(&p), &[1.5, 0.0, 3.0, 0.0, 1.5]), "{token}");
    }
    /* The faces are never thinner than 0.75 pt. */
    let thin = bands(&top("threeDEmboss", 6, 50.0));
    assert!(same(&thin, &[0.75, 0.0, 0.75, 0.0, 0.75]), "{thin:?}");
    for token in ["outset", "inset", "single", "thick", "apples"] {
        let p = top(token, 24, 100.0);
        assert_eq!(p.len(), 1, "{token}");
        assert_eq!((p[0].width, p[0].color), (3.0, [0, 0, 0, 255]), "{token}");
    }
    assert!(top("none", 8, 100.0).is_empty());
    assert!(top("nil", 8, 100.0).is_empty());
}

/// Issues #647 / #989 — the width follows the layout scale (twice the zoom,
/// twice the device pixels) in whole device pixels, never less than one; the
/// line runs half its width past each corner. It stands on whole pixels, the
/// nearest ones to its place.
#[test]
fn a_single_line_scales_with_the_layout_and_closes_its_corners() {
    for sz in [2_u16, 4, 6, 8, 12, 24, 48] {
        for scale in [1.0_f32, 4.0 / 3.0, 8.0 / 3.0] {
            let out = boxed(
                &stroke("single", sz),
                BorderSide::Left,
                [10.5, 20.25, 10.5, 300.75],
                BorderUnits::screen(scale),
            );
            assert_eq!(out.len(), 1, "sz {sz}");
            let w = (f32::from(sz) / 8.0 * scale).round().max(1.0);
            let half = w * 0.5;
            assert_eq!(out[0].width, w, "sz {sz} at {scale}: {out:?}");
            let (l, t, r, b) = out[0].rect();
            assert_eq!(r - l, w);
            for (got, want) in [(l, 10.5 - half), (t, 20.25 - half), (b, 300.75 + half)] {
                assert!(got.fract() == 0.0 && (got - want).abs() <= 0.5, "{got}");
            }
        }
    }
}

/// Issue #647 / #644 — the lines of a box are closed rectangles, whatever
/// the style: the k-th line from the outside runs from the outer edge of
/// the k-th line of the edge it meets to the outer edge of the other one.
#[test]
fn the_lines_of_a_box_close_like_concentric_rectangles() {
    for token in [
        "single",
        "double",
        "thinThickSmallGap",
        "thickThinLargeGap",
        "threeDEmboss",
    ] {
        let s = stroke(token, 24);
        let side = |side, line| {
            let mut p = boxed(&s, side, line, BorderUnits::PDF);
            if !side.first_is_outside() {
                p.reverse();
            }
            p.iter().map(BorderPiece::rect).collect::<Vec<_>>()
        };
        let t = side(BorderSide::Top, [100.0, 100.0, 300.0, 100.0]);
        let b = side(BorderSide::Bottom, [100.0, 200.0, 300.0, 200.0]);
        let l = side(BorderSide::Left, [100.0, 100.0, 100.0, 200.0]);
        let r = side(BorderSide::Right, [300.0, 100.0, 300.0, 200.0]);
        for k in 0..t.len() {
            for h in [&t[k], &b[k]] {
                assert!(
                    close(h.0, l[k].0) && close(h.2, r[k].2),
                    "{token} line {k}: {h:?}"
                );
            }
            for v in [&l[k], &r[k]] {
                assert!(
                    close(v.1, t[k].1) && close(v.3, b[k].3),
                    "{token} line {k}: {v:?}"
                );
            }
        }
    }
}

#[test]
fn an_end_that_meets_nothing_is_cut_flush() {
    let s = stroke("single", 24);
    let edge = BorderEdge {
        stroke: &s,
        side: BorderSide::Top,
        line: [10.0, 5.0, 90.0, 5.0],
        meets: [None, Some(&s)],
    };
    let mut out = Vec::new();
    border_pieces(edge, BorderUnits::PDF, &mut |p| out.push(p));
    assert_eq!((out[0].x0, out[0].x1), (10.0, 91.5));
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
        "threeDEngrave",
        "dotted",
        "dashDotStroked",
        "wave",
        "doubleWave",
    ] {
        for units in [BorderUnits::PDF, BorderUnits::screen(4.0 / 3.0)] {
            for sz in [2_u16, 8, 24] {
                let s = stroke(token, sz);
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for p in boxed(&s, BorderSide::Top, [0.0, 50.0, 90.0, 50.0], units) {
                    lo = lo.min(p.rect().1);
                    hi = hi.max(p.rect().3);
                }
                let want = border_thickness(&s, units) as f32;
                assert!(
                    (hi - lo - want).abs() < 1e-3,
                    "{token} sz {sz} {units:?}: {} vs {want}",
                    hi - lo
                );
                let off = if units.whole { 0.5 } else { 0.01 };
                assert!(((hi + lo) / 2.0 - 50.0).abs() <= off, "{token}: centred");
            }
        }
    }
    assert_eq!(border_thickness(&stroke("nil", 8), BorderUnits::PDF), 0.0);
    /* The layout room has no minimum line. */
    let hair = border_thickness(&stroke("single", 2), BorderUnits::layout(1.0));
    assert_eq!(hair, 0.25);
}

#[test]
fn a_thin_compound_line_keeps_minimum_lines_and_gaps() {
    /* sz 2 = 1/4 pt at 4/3 px per pt (0.333 px): every line and gap
    1 px. */
    let out = boxed(
        &stroke("double", 2),
        BorderSide::Top,
        [0.0, 10.0, 50.0, 10.0],
        BorderUnits::screen(4.0 / 3.0),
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
    assert_eq!(dashes("dashed", 8, 7.0), vec![(0.0, 3.0), (4.0, 7.0)]);
    assert_eq!(
        dashes("dashSmallGap", 8, 12.0),
        vec![(0.0, 4.0), (5.0, 9.0), (10.0, 12.0)]
    );
    assert_eq!(
        dashes("dotDash", 8, 11.0),
        vec![(0.0, 3.0), (4.0, 5.0), (6.0, 9.0), (10.0, 11.0)]
    );
    assert_eq!(
        dashes("dotDotDash", 8, 8.0),
        vec![(0.0, 3.0), (4.0, 5.0), (6.0, 7.0)]
    );
    /* The unit follows the width: sz 16 = 2 pt dots. */
    assert_eq!(dashes("dotted", 16, 8.0), vec![(0.0, 2.0), (4.0, 6.0)]);
    assert!(top("dotted", 16, 8.0).iter().all(|p| p.width == 2.0));
}

/// In a box a dashed line begins at the outer corner with a full dash.
#[test]
fn dashes_begin_at_the_outer_corner() {
    let s = stroke("dashed", 16);
    let p = boxed(
        &s,
        BorderSide::Top,
        [10.0, 10.0, 200.0, 10.0],
        BorderUnits::PDF,
    );
    assert_eq!((p[0].x0, p[0].x1), (9.0, 15.0));
    let p = boxed(
        &s,
        BorderSide::Left,
        [10.0, 10.0, 10.0, 200.0],
        BorderUnits::PDF,
    );
    assert_eq!((p[0].y0, p[0].y1), (9.0, 15.0));
}

/// Issue #644 — waves are zigzags of a fixed size, whatever `w:sz` says.
#[test]
fn waves_do_not_scale_with_the_width() {
    for sz in [6_u16, 24] {
        let p = top("wave", sz, 60.0);
        assert_eq!(p.len(), 10 * WAVE_STEPS, "10 periods of 6 pt");
        for pair in p.windows(2) {
            let (a, b) = (pair[0].rect(), pair[1].rect());
            assert!(close(a.2, b.0), "samples abut along the edge");
            assert!(a.1 < b.3 && b.1 < a.3, "and overlap across it");
        }
        let extent = |p: &[BorderPiece]| {
            let t = p.iter().map(|p| p.rect().1).fold(f32::MAX, f32::min);
            let b = p.iter().map(|p| p.rect().3).fold(f32::MIN, f32::max);
            (t, b)
        };
        let (t, b) = extent(&p);
        assert!(close(t, 98.5) && close(b, 101.5), "{t} {b}");
        /* It starts at the top and is at the bottom half a period on. */
        assert!(close(p[0].rect().1, 98.5));
        assert!(close(p[WAVE_STEPS / 2].rect().3, 101.5));
        let d = top("doubleWave", sz, 60.0);
        let (t, b) = extent(&d);
        assert_eq!(d.len(), 2 * p.len());
        assert!(close(b - t, 5.5) && close((t + b) / 2.0, 100.0), "{t} {b}");
    }
}

/// Issue #644 — `dashDotStroked` is a 3 pt band of stripes slanted the
/// same way in both directions, in the half tint of the colour.
#[test]
fn the_stroked_border_is_a_band_of_slanted_stripes() {
    for sz in [6_u16, 24] {
        for side in [BorderSide::Top, BorderSide::Left] {
            let s = BorderStroke {
                color: Some([0x1F, 0x4E, 0x79, 255]),
                ..stroke("dashDotStroked", sz)
            };
            let edge = BorderEdge {
                stroke: &s,
                side,
                line: if side.horizontal() {
                    [0.0, 1.5, 60.0, 1.5]
                } else {
                    [1.5, 0.0, 1.5, 60.0]
                },
                meets: [None, None],
            };
            let mut p = Vec::new();
            border_pieces(edge, BorderUnits::PDF, &mut |x| p.push(x));
            assert!(p.iter().all(|p| p.color == [0x8F, 0xA7, 0xBC, 255]));
            /* The stripes are lines x + y = const: ink at (7, 0.1) means
            ink at (5, 2.1). */
            let ink = |x: f32, y: f32| {
                p.iter().any(|p| {
                    let (l, t, r, b) = p.rect();
                    x > l && x < r && y > t && y < b
                })
            };
            let at = |along: f32, across: f32| {
                if side.horizontal() {
                    ink(along, across)
                } else {
                    ink(across, along)
                }
            };
            for i in 0..100 {
                let u = 6.1 + i as f32 * 0.37;
                assert_eq!(at(u, 0.05), at(u - 2.0, 2.05), "{side:?} {u}");
            }
            let area: f32 = p
                .iter()
                .map(|p| (p.x1 - p.x0 + p.y1 - p.y0) * p.width)
                .sum();
            assert!((area / 180.0 - 5.0 / 6.0).abs() < 0.03, "{area}");
        }
    }
}

#[test]
fn hostile_spans_degrade_to_one_solid_line() {
    for token in ["dotted", "wave", "dashDotStroked"] {
        let huge = top(token, 8, 1.0e9);
        assert_eq!(huge.len(), 1, "{token}: one solid line");
        assert_eq!((huge[0].x0, huge[0].x1), (0.0, 1.0e9));
    }
    assert_eq!(top("dashed", 8, f32::INFINITY).len(), 1);
    /* A non-finite compound edge paints nothing rather than NaNs. */
    assert!(top("double", 8, f32::NAN).is_empty());
}

#[test]
fn every_line_style_paints_inside_its_bound() {
    use engine::BorderGap::*;
    use engine::BorderLine as L;
    for (token, line) in [
        ("single", L::Single),
        ("triple", L::Triple),
        ("dotDotDash", L::DotDotDash),
        ("dashDotStroked", L::DashDotStroked),
        ("thinThickThinLargeGap", L::ThinThickThin(Large)),
        ("thinThickThinMediumGap", L::ThinThickThin(Medium)),
        ("doubleWave", L::DoubleWave),
        ("threeDEmboss", L::ThreeDEmboss),
    ] {
        assert_eq!(stroke(token, 8).style.line(), line);
        /* No style spreads past 5 × w + 6 pt across its edge. */
        for sz in [2_u16, 8, 48, 96] {
            let w = f64::from(sz) / 8.0;
            let total = border_thickness(&stroke(token, sz), BorderUnits::PDF);
            assert!(
                total > 0.0 && total <= 5.0 * w + 6.0,
                "{token} {sz}: {total}"
            );
        }
    }
}
