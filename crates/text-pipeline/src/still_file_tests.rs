//! Issue #1329 — one style of a variable font as a file of its own.

use super::*;

const CAIRO: &[u8] = include_bytes!("../../../ts/public/fonts/Cairo-Regular.ttf");

fn bold_italic() -> LoadedFont {
    let cairo = LoadedFont::parse("cairo".into(), CAIRO.to_vec()).expect("a font");
    let styles = cairo.other_styles();
    styles.into_iter().last().expect("the bold italic")
}

/// The points of each contour, wherever a contour starts.
fn points(face: &LoadedFont, glyph: u16) -> Vec<Vec<([i32; 2], bool)>> {
    let outline = face.outline_at(glyph, 0.0).unwrap_or_default();
    let mut all: Vec<Vec<_>> = contours(&outline)
        .into_iter()
        .map(|contour| {
            let whole = |([x, y], on): Point| ([x.round() as i32, y.round() as i32], on);
            let mut points: Vec<_> = contour.into_iter().map(whole).collect();
            points.sort_unstable();
            points
        })
        .collect();
    all.sort_unstable();
    all
}

#[test]
fn the_file_draws_and_measures_the_style_without_axes() {
    let style = bold_italic();
    assert!(!style.stands_in_its_file());
    let file = style.still_file(None).expect("a file");
    let still = LoadedFont::parse("still".into(), file).expect("a font");
    assert!(still.stands_in_its_file());
    assert!(still.other_styles().is_empty(), "it has no axes");
    assert_eq!(
        (still.weight(), still.is_italic(), still.family_name()),
        (700, true, style.family_name())
    );
    assert_eq!(still.widths_em1000(), style.widths_em1000());
    assert_eq!(still.line_metrics(), style.line_metrics());
    let count = style.face_rustybuzz().number_of_glyphs();
    let mut drawn = 0;
    for glyph in 0..count {
        let points = points(&style, glyph);
        assert_eq!(points, self::points(&still, glyph), "glyph {glyph}");
        drawn += usize::from(!points.is_empty());
    }
    assert!(drawn > 1500, "{drawn} of {count}");
    for letter in ['H', 'ة', 'é', '؟'] {
        assert_eq!(still.glyph_id(letter), style.glyph_id(letter));
    }
    let ttf = still.face_rustybuzz();
    assert_eq!(ttf.italic_angle(), -11.0);
    let bounds = ttf.global_bounding_box();
    let h = ttf.glyph_bounding_box(GlyphId(still.glyph_id('H').expect("H")));
    let h = h.expect("a box");
    assert!(bounds.x_min <= h.x_min && bounds.y_max >= h.y_max);
    /* A table's sum is that of its words. */
    assert_eq!(style.still_file(None), style.still_file(None));
}

#[test]
fn only_the_glyphs_asked_for_are_drawn() {
    let style = bold_italic();
    let glyph = |c| style.glyph_id(c).expect("a glyph");
    let some = BTreeSet::from([glyph('H'), glyph('ب')]);
    let file = style.still_file(Some(&some)).expect("a file");
    let whole = style.still_file(None).expect("a file");
    assert!(
        file.len() * 3 < whole.len(),
        "{} {}",
        file.len(),
        whole.len()
    );
    let still = LoadedFont::parse("still".into(), file).expect("a font");
    assert_eq!(points(&still, glyph('H')), points(&style, glyph('H')));
    assert_eq!(points(&still, glyph('ب')), points(&style, glyph('ب')));
    assert!(points(&still, glyph('x')).is_empty());
    assert_eq!(still.widths_em1000(), style.widths_em1000());
}

/// `CFF2` has cubic curves.
#[test]
fn a_cubic_curve_is_followed_within_half_a_unit() {
    for curve in [
        [[0.0, 0.0], [0.0, 552.0], [448.0, 1000.0], [1000.0, 1000.0]],
        [[0.0, 0.0], [900.0, 700.0], [100.0, 700.0], [1000.0, 0.0]],
        [[10.0, 10.0], [10.0, 10.0], [500.0, 20.0], [500.0, 20.0]],
    ] {
        let [a, b, c, d] = curve;
        let on_cubic = |t: f32| {
            let u = 1.0 - t;
            [0, 1].map(|i| {
                u * u * u * a[i]
                    + 3.0 * u * u * t * b[i]
                    + 3.0 * u * t * t * c[i]
                    + t * t * t * d[i]
            })
        };
        let found = contours(&[
            OutlineCmd::MoveTo(a),
            OutlineCmd::CurveTo(b, c, d),
            OutlineCmd::Close,
        ]);
        let mut path = vec![a];
        /* The points left out stand in the middle again. */
        let points = &found[0];
        let mut from = a;
        let mut at = 1;
        while at < points.len() && !points[at].1 {
            let by = points[at].0;
            let to = match points.get(at + 1) {
                Some(&(next, false)) => [0, 1].map(|i| (by[i] + next[i]) / 2.0),
                Some(&(next, true)) => next,
                None => d,
            };
            for step in 1..=32 {
                let t = step as f32 / 32.0;
                let u = 1.0 - t;
                path.push([0, 1].map(|i| u * u * from[i] + 2.0 * u * t * by[i] + t * t * to[i]));
            }
            from = to;
            at += if points.get(at + 1).is_some_and(|p| p.1) {
                2
            } else {
                1
            };
        }
        for step in 0..=64 {
            let p = on_cubic(step as f32 / 64.0);
            /* From the point to the pieces of the path. */
            let near = path.windows(2).map(|w| {
                let (v, l) = (
                    [w[1][0] - w[0][0], w[1][1] - w[0][1]],
                    [p[0] - w[0][0], p[1] - w[0][1]],
                );
                let long = v[0] * v[0] + v[1] * v[1];
                let t = if long > 0.0 {
                    ((l[0] * v[0] + l[1] * v[1]) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (l[0] - t * v[0]).hypot(l[1] - t * v[1])
            });
            let near = near.fold(f32::MAX, f32::min);
            assert!(
                near < 0.6,
                "{near} from the curve at {step}/64 of {curve:?}"
            );
        }
    }
}

/// A hostile outline may reach further than a font file can say.
#[test]
fn a_giant_outline_is_cut_and_stops_nothing() {
    let far = 90_000.0;
    let mut all = Outlines::default();
    all.places.push(0);
    let square = [[-far, -far], [far, -far], [far, far], [-far, far]];
    let left = all.push(&[square.map(|p| (p, true)).to_vec()]);
    assert_eq!(left, i16::MIN);
    assert_eq!(all.push(&[]), 0);
    assert_eq!(all.places.len(), 3);
    assert_eq!(all.places[1], all.places[2]);
    /* More points than a glyph can have. */
    let many = vec![([0.0, 0.0], true); 40_000];
    all.push(&[many.clone(), many]);
    assert_eq!(all.places[2], all.places[3]);
}

/// Fonts of Adobe's kind keep cubic outlines, in `CFF2`.
#[test]
fn the_axes_of_cubic_outlines_move_them_too() {
    let file = crate::test_fonts::cubic(CAIRO);
    let plain = LoadedFont::parse("serif".into(), file).expect("a font");
    let styles = plain.other_styles();
    let bold = styles.iter().find(|style| style.id() == "serif:bold");
    let bold = bold.expect("the bold");
    let h = plain.glyph_id('H').expect("H");
    let wide = |font: &LoadedFont| {
        let points = points(font, h);
        let across = points.iter().flatten().map(|&([x, _], _)| x);
        (across.clone().min(), across.max())
    };
    assert_eq!(wide(&plain), (Some(100), Some(300)));
    let more = 100.0 * f32::from(bold.coords()[0]) / 16384.0;
    assert!(more > 30.0, "{more}");
    let edges = (Some(100), Some(300 + more.round() as i32));
    assert_eq!(wide(bold), edges);
    /* What measures the ink says the same. */
    let ink = bold.glyph_extents(h).right * f32::from(bold.units_per_em());
    assert!((ink - (300.0 + more)).abs() < 1.5, "{ink}");
    assert!(bold.rasterize_glyph(h, 40.0).is_ok());
    for (style, edges) in [(&plain, wide(&plain)), (bold, edges)] {
        assert!(!style.stands_in_its_file() && style.draws_letters());
        let still = style.still_file(None).expect("a file");
        let still = LoadedFont::parse("still".into(), still).expect("a font");
        assert!(still.stands_in_its_file());
        assert_eq!(wide(&still), edges);
    }
}
