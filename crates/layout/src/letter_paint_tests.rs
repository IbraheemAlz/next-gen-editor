//! Issues #1342 / #1208 / #912: a wave is one line without a gap, one line
//! goes on over the runs that share it, and marks stand over letters only.

use super::*;
use crate::boxes::{SpanFx, StyleSpan};
use crate::paragraph::{FontLinePitch, ParagraphConfig, layout_paragraph};
use engine::EmphasisMark as Mark;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, Script, ShapingDirection};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// Device pixels per point: 100 to 200 % on an ordinary screen and on a fine
/// one, and 90 and 140 % on one between them.
const SCALES: [f32; 9] = [
    4.0 / 3.0,
    5.0 / 3.0,
    2.0,
    8.0 / 3.0,
    10.0 / 3.0,
    4.0,
    16.0 / 3.0,
    1.5,
    7.0 / 3.0,
];

fn fonts() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(font))
    };
    let faces = HashMap::from([
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
        face(
            "arabic",
            include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
        ),
    ]);
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["arabic"])
        .with_priority(Script::Latin, &["latin"])
}

type Look<'a> = &'a dyn Fn(&mut StyleSpan);

/// The first line of the pieces of text one behind the other, 12 pt.
fn line_of(pieces: &[(&str, Look<'_>)], scale: f32) -> LineBox {
    let mut lines = lines_of(pieces, scale, 1000.0 * scale);
    lines.swap_remove(0)
}

fn lines_of(pieces: &[(&str, Look<'_>)], scale: f32, max_width: f32) -> Vec<LineBox> {
    lines_in(&fonts(), pieces, scale, max_width)
}

fn lines_in(
    fonts: &FontStack,
    pieces: &[(&str, Look<'_>)],
    scale: f32,
    max_width: f32,
) -> Vec<LineBox> {
    let mut text = String::new();
    let mut spans = Vec::new();
    for (piece, look) in pieces {
        let start = text.len() as u32;
        text.push_str(piece);
        let mut span = StyleSpan {
            start,
            end: text.len() as u32,
            px_size: 12.0 * scale,
            color: BLACK,
            bold: false,
            italic: false,
            underline: UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: SpanFx::default(),
        };
        look(&mut span);
        spans.push(span);
    }
    let metrics = fonts.face("latin").expect("face").line_metrics();
    let rtl = text.chars().any(|c| ('\u{600}'..='\u{6ff}').contains(&c));
    let para = layout_paragraph(ParagraphConfig {
        text: &text,
        fonts,
        spans: &spans,
        base_direction: match rtl {
            true => ShapingDirection::Rtl,
            false => ShapingDirection::Ltr,
        },
        max_width,
        line_height: 0.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 12.0 * scale,
        inline_objects: &[],
        tab_stops_px: &[],
        default_tab_px: 48.0,
        breaks: Default::default(),
        font_line: Some(FontLinePitch {
            multiple: 1.0,
            at_least: 0.0,
            empty: metrics.scaled(12.0 * scale),
        }),
        hyphenation: None,
    });
    para.lines
}

fn plain(_: &mut StyleSpan) {}

fn ink(line: &LineBox, units: BorderUnits) -> Vec<LetterInk> {
    let mut out = Vec::new();
    at_letters(line, (40.3, 60.7), units, &mut |ink| out.push(ink));
    out
}

fn rects(ink: &[LetterInk]) -> Vec<([f64; 4], [u8; 4])> {
    let rect = |i: &LetterInk| match i {
        LetterInk::Rect(r, color) => Some((*r, *color)),
        _ => None,
    };
    ink.iter().filter_map(rect).collect()
}

fn paths(ink: &[LetterInk]) -> Vec<&PathItem> {
    ink.iter()
        .filter_map(|i| match i {
            LetterInk::Path(p) => Some(p),
            _ => None,
        })
        .collect()
}

/// From the first run's left edge to the last one's right edge.
fn width(line: &LineBox) -> f64 {
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    f64::from(glyphs.map(|g| g.x_advance).sum::<f32>())
}

/// The pixels `rects` cover: what a screen shows of them.
fn pixels(rects: &[([f64; 4], [u8; 4])]) -> BTreeSet<(i64, i64)> {
    let mut out = BTreeSet::new();
    for ([x0, y0, x1, y1], _) in rects {
        for x in *x0 as i64..*x1 as i64 {
            out.extend((*y0 as i64..*y1 as i64).map(|y| (x, y)));
        }
    }
    out
}

fn wavy(kind: UnderlineStyle, color: [u8; 4]) -> impl Fn(&mut StyleSpan) {
    move |s| {
        s.underline = kind;
        s.color = color;
    }
}

const WAVES: [UnderlineStyle; 3] = [
    UnderlineStyle::Wavy,
    UnderlineStyle::WavyHeavy,
    UnderlineStyle::WavyDouble,
];

/// The y of a path at its turning points and wherever a piece of it ends.
fn stops(path: &VectorPath) -> Vec<(f64, f64)> {
    let stop = |s: &crate::PathSeg| match *s {
        crate::PathSeg::MoveTo(p) | crate::PathSeg::CubicTo(_, _, p) => {
            Some((f64::from(p.x), f64::from(p.y)))
        }
        _ => None,
    };
    path.segs().iter().filter_map(stop).collect()
}

/// How long a wave is on a screen, half of it, and how deep.
fn small(scale: f32, less_pt: f64) -> (f64, f64) {
    let (scale, em) = (f64::from(scale), f64::from(12.0 * scale));
    let half = (2.0 * scale).round().max(4.0) / 2.0;
    (half, (em * SWING_EM - less_pt * scale).round().max(2.0))
}

/// The rows of a column, those that touch together.
fn strokes(rows: &[i64]) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    for &y in rows {
        match out.last_mut() {
            Some(last) if last.1 == y => last.1 += 1,
            _ => out.push((y, y + 1)),
        }
    }
    out
}

/// #1342: two rows of dashes that do not touch were a wave. Every column of
/// one has a pixel, and it touches the next one's, at every zoom.
#[test]
fn a_wave_is_one_line_without_a_gap() {
    for text in ["Hamburg xx wave", "كتاب المدرسة الجديدة"] {
        for scale in SCALES {
            for kind in WAVES {
                let what = format!("{text}, {kind:?} at {scale}");
                let line = line_of(&[(text, &wavy(kind, BLACK))], scale);
                let ink = ink(&line, BorderUnits::screen(scale));
                /* On a whole pixel, the one next to where the text ends. */
                let ends = |x: f64| x.fract() == 0.0 && (x - 40.3 - width(&line)).abs() < 1.0;
                let double = kind == UnderlineStyle::WavyDouble;
                let lines = 1 + usize::from(double);
                let (half, swing) = small(scale, if double { WAVES_APART_PT } else { 0.0 });
                let pen = match kind {
                    UnderlineStyle::WavyHeavy => f64::from(scale).round().max(2.0),
                    _ => (f64::from(scale) / 4.0).round().max(1.0),
                };
                if half < 4.0 {
                    let rects = rects(&ink);
                    assert_eq!(rects.len(), ink.len(), "{what}");
                    let mut rows: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
                    for (x, y) in pixels(&rects) {
                        rows.entry(x).or_default().push(y);
                    }
                    let end = *rows.keys().last().expect("a wave") + 1;
                    assert!(ends(end as f64), "{what}: {end}");
                    assert_eq!(rows.len() as i64, end - 40, "{what}: a column is bare");
                    let columns: Vec<_> = rows.values().map(|ys| strokes(ys)).collect();
                    assert!(
                        columns.iter().all(|c| c.len() == lines),
                        "{what}: {columns:?}"
                    );
                    for pair in columns.windows(2) {
                        for (a, b) in pair[0].iter().zip(&pair[1]) {
                            assert!(a.0 <= b.1 && b.0 <= a.1, "{what}: {pair:?}");
                        }
                    }
                    for n in 0..lines {
                        let crest = columns.iter().map(|c| c[n].0).min();
                        let foot = columns.iter().map(|c| c[n].1).max();
                        let deep = foot.zip(crest).map(|(foot, crest)| (foot - crest) as f64);
                        assert_eq!(deep, Some(swing + pen), "{what}");
                    }
                } else {
                    let waves = paths(&ink);
                    assert_eq!((waves.len(), ink.len()), (lines, lines), "{what}");
                    for item in waves {
                        assert_eq!(item.visible_stroke().map(|s| f64::from(s.width)), Some(pen));
                        let stops = stops(&item.path);
                        assert_eq!(stops[0].0, 40.0, "{what}");
                        assert!(ends(stops[stops.len() - 1].0), "{what}: {stops:?}");
                        assert_eq!(stops[1].1 - stops[0].1, swing, "{what}");
                        /* The crests lie on whole pixels, one as high as the
                        next. */
                        let highest = stops.iter().map(|p| p.1).fold(f64::MAX, f64::min);
                        assert_eq!((highest - pen / 2.0).fract(), 0.0, "{what}");
                        let crests = stops.iter().step_by(2);
                        let inner = stops.len() - 1;
                        for (x, y) in crests.take(inner / 2) {
                            assert_eq!((*y, x.fract()), (highest, 0.0), "{what}");
                        }
                    }
                }
            }
        }
    }
}

/// One line of `kind` under 100 pt of text of the size `px`, in the file.
fn in_file(kind: UnderlineStyle, px: f64) -> Vec<LetterInk> {
    let line = TextLine {
        x: (10.0, 110.0),
        origin: 10.0,
        foot: 100.0,
        down: px * UNDER_EM,
        px,
        color: BLACK,
    };
    let mut out = Vec::new();
    line.under(kind, BorderUnits::PDF, &mut |ink| out.push(ink));
    out
}

/// What the PDF of Word has under 24 pt letters and under letters of 8 to 48
/// pt, 32 pt on average: a wave is 2 pt long under both.
#[test]
fn a_wave_in_the_file_is_as_large_as_words() {
    use UnderlineStyle::{Wavy, WavyDouble, WavyHeavy};
    for (px, kind, pen, crests, swing) in [
        (24.0, Wavy, 0.25, &[1.25][..], 1.0),
        (31.9, Wavy, 0.25, &[1.75], 1.25),
        (24.0, WavyHeavy, 1.0, &[1.25], 1.0),
        (31.9, WavyHeavy, 1.0, &[1.75], 1.25),
        (24.0, WavyDouble, 0.25, &[1.25, 2.0], 0.25),
        (31.9, WavyDouble, 0.25, &[1.75, 2.5], 0.5),
    ] {
        let ink = in_file(kind, px);
        let waves = paths(&ink);
        assert_eq!((waves.len(), ink.len()), (crests.len(), crests.len()));
        for (item, crest) in waves.iter().zip(crests) {
            let stroke = item.visible_stroke().expect("a pen");
            assert_eq!(f64::from(stroke.width), pen, "{kind:?} at {px}");
            let stops = stops(&item.path);
            let near = |a: f64, b: f64| assert!((a - b).abs() < 0.13, "{kind:?} at {px}: {a}, {b}");
            near(stops[0].1 - 100.0, *crest);
            near(stops[1].1 - stops[0].1, swing);
            assert_eq!((stops[0].0, stops[2].0), (10.0, 12.0));
            assert_eq!(stops.len(), 101);
        }
    }
}

/// The other kinds beside those of Word, at 24 pt and at 32 pt on average:
/// where they begin under the letters, how thick they are, how long a dash.
#[test]
fn lines_in_the_file_are_as_large_as_words() {
    use UnderlineStyle as U;
    for (px, kind, lines) in [
        (24.0, U::Double, &[(1.25, 0.75), (3.0, 0.75)][..]),
        (31.9, U::Double, &[(1.75, 0.75), (4.0, 0.75)]),
        (24.0, U::Thick, &[(1.25, 1.75)]),
        (31.9, U::Thick, &[(1.75, 2.5)]),
        (24.0, U::DottedHeavy, &[(1.25, 1.775)]),
    ] {
        let mut found: Vec<(f64, f64)> = Vec::new();
        for ([_, y0, _, y1], _) in rects(&in_file(kind, px)) {
            if !found.contains(&(y0 - 100.0, y1 - y0)) {
                found.push((y0 - 100.0, y1 - y0));
            }
        }
        assert_eq!(found.len(), lines.len(), "{kind:?}: {found:?}");
        for (a, b) in found.iter().zip(lines) {
            let near = (a.0 - b.0).abs() < 0.3 && (a.1 - b.1).abs() < 0.3;
            assert!(near, "{kind:?} at {px}: {a:?}, in Word {b:?}");
        }
    }
    for (kind, lengths) in [
        (U::Dotted, &[1.5, 1.5][..]),
        (U::Dashed, &[4.0, 2.0]),
        (U::DashLongHeavy, &[8.0, 4.0]),
        (U::DotDash, &[3.0, 1.0, 1.0, 1.0]),
        (U::DotDotDash, &[2.25, 0.75, 0.75, 0.75, 0.75, 0.75]),
    ] {
        for px in [12.0, 48.0] {
            let pieces = rects(&in_file(kind, px));
            let mut x = 10.0;
            for (i, long) in lengths.iter().enumerate() {
                if i % 2 == 0 {
                    let [x0, _, x1, _] = pieces[i / 2].0;
                    let off = (x0 - x).abs() + (x1 - x0 - long).abs();
                    assert!(off < 1e-9, "{kind:?} at {px}: {x0} to {x1}");
                }
                x += long;
            }
        }
    }
}

/// On a screen a heavy line is thicker than the plain one and two lines are two,
/// however small the letters.
#[test]
fn heavy_and_double_lines_are_seen_on_a_screen() {
    for scale in SCALES {
        let of = |kind| {
            let line = line_of(&[("Hamburg", &wavy(kind, BLACK))], scale * 0.6);
            let mut rows: Vec<i64> = pixels(&rects(&ink(&line, BorderUnits::screen(scale))))
                .into_iter()
                .map(|(_, y)| y)
                .collect();
            rows.sort_unstable();
            rows.dedup();
            strokes(&rows)
        };
        let [one, heavy, two] = [
            UnderlineStyle::Single,
            UnderlineStyle::Thick,
            UnderlineStyle::Double,
        ]
        .map(of);
        let high = |s: &[(i64, i64)]| s[0].1 - s[0].0;
        assert!(high(&heavy) > high(&one), "at {scale}: {heavy:?}, {one:?}");
        assert_eq!(
            (one.len(), heavy.len(), two.len()),
            (1, 1, 2),
            "at {scale}: {two:?}"
        );
    }
}

/// Words of three sizes beside each other have one line at one height, as Word
/// draws it, as thick as they ask for on average.
#[test]
fn one_line_goes_on_under_letters_of_every_size() {
    for texts in [["small ", "LARGE ", "small"], ["صغير ", "كبير ", "صغير"]] {
        let of = |factor: f32| {
            move |s: &mut StyleSpan| {
                s.px_size *= factor;
                s.underline = UnderlineStyle::Single;
            }
        };
        let (small, large) = (of(1.0), of(3.0));
        let line = line_of(
            &[(texts[0], &small), (texts[1], &large), (texts[2], &small)],
            2.0,
        );
        let one = rects(&ink(&line, BorderUnits::PDF));
        let [([x0, y0, x1, y1], _)] = one[..] else {
            panic!("{one:?}");
        };
        assert!((x1 - x0 - width(&line)).abs() < 1e-3);
        let thick = y1 - y0;
        assert!(thick > 24.0 * LINE_EM && thick < 72.0 * LINE_EM, "{thick}");
        assert!(((y0 - 60.7) / UNDER_EM - thick / LINE_EM).abs() < 1e-6);
    }
}

/// A word in three colours, one of them bold, has the one wave a word in one
/// colour has: no gap, no jump and no new beginning, in both directions.
#[test]
fn one_wave_goes_on_from_run_to_run() {
    let bold = |s: &mut StyleSpan| {
        s.underline = UnderlineStyle::Wavy;
        s.bold = true;
    };
    for (whole, parts) in [
        ("Hamburger", ["Ham", "burg", "er"]),
        ("المدرسة", ["الم", "در", "سة"]),
    ] {
        for scale in SCALES {
            let units = BorderUnits::screen(scale);
            let [black, red] = [BLACK, RED].map(|c| wavy(UnderlineStyle::Wavy, c));
            let one = ink(&line_of(&[(whole, &black)], scale), units);
            let looks: [(&str, Look<'_>); 3] =
                [(parts[0], &black), (parts[1], &red), (parts[2], &bold)];
            let three = ink(&line_of(&looks, scale), units);
            let what = format!("{whole} at {scale}");
            if let [LetterInk::Path(item)] = &one[..] {
                let curve = stops(&item.path);
                let (origin, crest) = curve[0];
                let half = curve[1].0 - origin;
                let swing = curve[1].1 - crest;
                let pieces = paths(&three);
                assert_eq!(pieces.len(), 3, "{what}");
                let mut last = origin;
                for piece in pieces {
                    let stops = stops(&piece.path);
                    assert!(stops[0].0 <= last, "{what}: a gap");
                    last = stops[stops.len() - 1].0;
                    for (x, y) in stops {
                        let want = crest + swing * fall((x - origin) / half);
                        assert!((y - want).abs() < 1e-2, "{what}: {y}, {want} at {x}");
                    }
                }
                assert_eq!(last, curve[curve.len() - 1].0, "{what}");
            } else {
                let three = rects(&three);
                assert_eq!(pixels(&rects(&one)), pixels(&three), "{what}");
                assert!(three.iter().any(|(_, c)| *c == RED), "{what}");
            }
        }
    }
}

/// The same for a pattern of dashes and dots.
#[test]
fn a_pattern_does_not_begin_anew_where_the_colour_changes() {
    for kind in [
        UnderlineStyle::DotDash,
        UnderlineStyle::DotDotDashHeavy,
        UnderlineStyle::DashLong,
    ] {
        for scale in SCALES {
            let units = BorderUnits::screen(scale);
            let [black, red] = [BLACK, RED].map(|c| wavy(kind, c));
            let one = line_of(&[("كتاب المدرسة", &black)], scale);
            let two = line_of(&[("كتاب ال", &black), ("مدرسة", &red)], scale);
            let (one, two) = (rects(&ink(&one, units)), rects(&ink(&two, units)));
            assert_eq!(pixels(&one), pixels(&two), "{kind:?} at {scale}");
            assert!(one.len() > 3);
        }
    }
}

/// "Words only": nothing under the blanks, tabs too, and no glyph moves.
#[test]
fn a_line_under_words_leaves_the_blanks_bare() {
    for text in ["one two  three", "كتاب المدرسة الجديدة"] {
        let words = |s: &mut StyleSpan| s.underline = UnderlineStyle::Words;
        let line = line_of(&[(text, &words)], 1.0);
        let lines = rects(&ink(&line, BorderUnits::PDF));
        assert_eq!(lines.len(), 3, "{text}: {lines:?}");
        let bare = line_of(&[(text, &plain)], 1.0);
        assert_eq!(width(&line), width(&bare));
        let covered: f64 = lines.iter().map(|([x0, _, x1, _], _)| x1 - x0).sum();
        let alone = |word: &str| width(&line_of(&[(word, &plain)], 1.0));
        let of_words: f64 = text.split_whitespace().map(alone).sum();
        assert!((covered - of_words).abs() < 0.5, "{covered}, {of_words}");
        /* Every byte is in one run still, in order. */
        let mut ranges: Vec<_> = line.runs.iter().map(|r| r.source_range.clone()).collect();
        ranges.sort_unstable_by_key(|r| r.start);
        assert_eq!(
            (ranges[0].start, ranges[ranges.len() - 1].end),
            (0, text.len() as u32)
        );
        assert!(
            ranges.windows(2).all(|p| p[0].end == p[1].start),
            "{ranges:?}"
        );
    }
}

/// Two lines through the text, and one of them only where it has both.
#[test]
fn two_lines_go_through_doubly_struck_text() {
    for scale in SCALES {
        let struck = |s: &mut StyleSpan| {
            s.strike = true;
            s.fx.letters.double_strike = true;
        };
        let line = line_of(&[("struck", &struck)], scale);
        let lines = rects(&ink(&line, BorderUnits::screen(scale)));
        let [(a, _), (b, _)] = lines[..] else {
            panic!("at {scale}: {lines:?}");
        };
        let thick = a[3] - a[1];
        assert_eq!((b[3] - b[1], b[1] - a[3]), (thick, thick), "at {scale}");
        assert!(a.iter().chain(&b).all(|v| v.fract() == 0.0), "at {scale}");
        assert!(b[3] < 61.0, "over the foot of the letters");
    }
}

fn boxed(color: [u8; 4], space_pt: u16) -> impl Fn(&mut StyleSpan) {
    move |s| {
        let line = BorderStroke {
            style: BorderStyle::from_token("single"),
            size_eighth_pt: 4,
            space_pt: Some(space_pt),
            color: Some(color),
            ..BorderStroke::default()
        };
        s.fx.letters.border = TextBorder::of(&line, s.px_size / 12.0);
    }
}

/// What the lines of the boxes in `ink` cover, per colour.
fn boxes(ink: &[LetterInk]) -> BTreeMap<[u8; 4], (usize, [f32; 4])> {
    let mut out = BTreeMap::new();
    for i in ink {
        if let LetterInk::Border(p) = i {
            let (x0, y0, x1, y1) = p.rect();
            let (n, all) = out.entry(p.color).or_insert((0, [x0, y0, x1, y1]));
            *n += 1;
            *all = [
                all[0].min(x0),
                all[1].min(y0),
                all[2].max(x1),
                all[3].max(y1),
            ];
        }
    }
    out
}

/// ECMA-376 17.3.2.4: neighbours with the same border have one box, as high as
/// the highest of them; another border is another box.
#[test]
fn neighbours_with_the_same_border_share_one_box() {
    let units = BorderUnits::screen(4.0 / 3.0);
    let black = boxed(BLACK, 1);
    let large = |s: &mut StyleSpan| {
        boxed(BLACK, 1)(s);
        s.px_size *= 2.0;
        s.bold = true;
    };
    for (a, b, c) in [("before ", "one ", "two"), ("قبل ", "كتاب ", "مدرسة")] {
        let line = line_of(
            &[(a, &plain), (b, &black), (c, &large), (a, &plain)],
            4.0 / 3.0,
        );
        let all = boxes(&ink(&line, units));
        assert_eq!(all.len(), 1);
        let (pieces, [x0, y0, x1, y1]) = all[&BLACK];
        assert_eq!(pieces, 4, "four sides, none between the two");
        let runs = line
            .runs
            .iter()
            .filter(|r| r.attrs.fx.letters.border.is_some());
        let inner: f32 = runs.flat_map(|r| &r.glyphs).map(|g| g.x_advance).sum();
        assert!((x1 - x0 - inner).abs() < 2.0, "{x0} {x1} {inner}");
        assert!(y1 - y0 > 32.0, "as high as the larger letters: {y0} {y1}");
    }
    let red = boxed(RED, 1);
    let line = line_of(&[("one", &black), ("two", &red)], 4.0 / 3.0);
    let all = boxes(&ink(&line, units));
    assert_eq!((all.len(), all[&BLACK].0, all[&RED].0), (2, 4, 4));
}

/// #912: a line is filled by the width it is painted with. A face kerns a space
/// with the T or the A behind it, the filler added up words without that, and a
/// line that had room for one more word ended in front of it.
#[test]
fn a_line_takes_every_word_it_has_room_for() {
    let text = "To A Yacht A Tour A Year A Tale A Test To A Way To A Valley";
    let apart = |s: &mut StyleSpan| s.fx.unkerned = true;
    let looks: [Look<'_>; 2] = [&plain, &apart];
    let [kerned, unkerned] = looks.map(|look| {
        let one = lines_of(&[(text, look)], 1.0, 4000.0);
        assert_eq!(one.len(), 1);
        let wide = width(&one[0]) as f32;
        let lines = |room: f32| lines_of(&[(text, look)], 1.0, room).len();
        assert_eq!((lines(wide + 0.1), lines(wide - 1.0)), (1, 2));
        wide
    });
    assert!(unkerned - kerned > 5.0, "{kerned}, {unkerned}");
}

/// The blank a line was broken at hangs past the line: nothing is drawn there,
/// in either direction, and a box closes behind the last word, as Word prints
/// it. The blanks the paragraph ends with have their lines.
#[test]
fn no_line_goes_on_over_the_blank_a_line_was_broken_at() {
    let lined = |s: &mut StyleSpan| {
        s.underline = UnderlineStyle::Single;
        s.strike = true;
        s.fx.letters.double_strike = true;
    };
    let black = boxed(BLACK, 0);
    let latin = "one two three four five six ";
    let arabic = "كتاب المدرسة الجديدة في البيت القديم ";
    let looks: [(Look<'_>, bool); 2] = [(&lined, false), (&black, true)];
    for (text, (look, is_box)) in [latin, arabic].iter().flat_map(|t| looks.map(|l| (*t, l))) {
        let lines = lines_of(&[(text, look)], 1.0, 70.0);
        assert!(lines.len() > 2, "{text}");
        for (i, line) in lines.iter().enumerate() {
            let next = lines.get(i + 1).map(|l| l.source_start as usize);
            let (from, to) = (line.source_start as usize, next.unwrap_or(text.len()));
            let ink_end = from + text[from..to].trim_end().len();
            assert!(ink_end < to, "every line ends with a blank");
            let glyphs = line.runs.iter().flat_map(|r| {
                let at = move |g: &PositionedGlyph| (r.source_range.start + g.cluster) as usize;
                r.glyphs.iter().map(move |g| (at(g), g.x_advance))
            });
            let blank: f32 = glyphs.filter(|g| g.0 >= ink_end).map(|g| g.1).sum();
            assert!(blank > 1.0, "the blank is still there for the caret");
            let blank = if next.is_some() {
                f64::from(blank)
            } else {
                0.0
            };
            let all = ink(line, BorderUnits::PDF);
            let (mut left, mut right) = (f64::MAX, f64::MIN);
            for (r, _) in rects(&all) {
                (left, right) = (left.min(r[0]), right.max(r[2]));
            }
            if is_box {
                let [x0, _, x1, _] = boxes(&all)[&BLACK].1;
                (left, right) = (x0.into(), x1.into());
            }
            let want = match text == latin {
                true => (40.3, 40.3 + width(line) - blank),
                false => (40.3 + blank, 40.3 + width(line)),
            };
            let near = |a: f64, b: f64| (a - b).abs() < if is_box { 1.1 } else { 0.01 };
            let is = (left, right);
            assert!(
                near(is.0, want.0) && near(is.1, want.1),
                "{text}, line {i}: {is:?}, {want:?}"
            );
        }
    }
}

/// Issue #1483 — a document can ask for the line under that blank; the one
/// through the text ends with the words all the same.
#[test]
fn only_the_line_under_the_text_goes_on_where_the_document_asks() {
    let lined = |s: &mut StyleSpan| {
        s.underline = UnderlineStyle::Single;
        s.strike = true;
        s.fx.letters.blank_lined = true;
    };
    for text in ["one two three four five", "كتاب المدرسة الجديدة في البيت"]
    {
        let lines = lines_of(&[(text, &lined)], 1.0, 70.0);
        assert!(lines.len() > 1, "{text}");
        for line in &lines[..lines.len() - 1] {
            let mut rects = rects(&ink(line, BorderUnits::PDF));
            rects.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
            let wide: Vec<f64> = rects.iter().map(|(r, _)| r[2] - r[0]).collect();
            let [through, under] = wide[..] else {
                panic!("two lines: {rects:?}");
            };
            assert!((under - width(line)).abs() < 0.01, "{text}: {under}");
            assert!(through < under - 1.0, "{text}: {through}, {under}");
        }
    }
}

/// The number of closed shapes of a path.
fn shapes(item: &PathItem) -> usize {
    let starts = |s: &&crate::PathSeg| matches!(s, crate::PathSeg::MoveTo(_));
    item.path.segs().iter().filter(starts).count()
}

/// Issue #1208: the box takes room, its line and the space inside it, once at
/// each end, above and below; where it goes on over the end of a line there is
/// no end.
#[test]
fn a_box_makes_room_for_itself() {
    let scale = 4.0 / 3.0;
    let room = 1.5 * scale;
    for (a, b, c) in [("before ", "a ", "box"), ("قبل ", "كتاب ", "مدرسة")] {
        let bare = line_of(&[(a, &plain), (b, &plain), (c, &plain), (a, &plain)], scale);
        let black = boxed(BLACK, 1);
        let bold = |s: &mut StyleSpan| {
            boxed(BLACK, 1)(s);
            s.underline = UnderlineStyle::Single;
        };
        let line = line_of(&[(a, &plain), (b, &black), (c, &bold), (a, &plain)], scale);
        let wider = width(&line) - width(&bare);
        assert!((wider - f64::from(room) * 2.0).abs() < 1e-3, "{wider}");
        assert!((line.baseline - bare.baseline - room).abs() < 1e-3);
        assert!((line.height - bare.height - room * 2.0).abs() < 1e-3);
        /* Its lines lie in that room, not over the neighbours' letters. */
        let all = boxes(&ink(&line, BorderUnits::screen(scale)));
        let (_, [x0, _, x1, _]) = all[&BLACK];
        let mut pen = 40.3;
        let mut edges = (f32::MAX, f32::MIN);
        for run in &line.runs {
            let wide: f32 = run.glyphs.iter().map(|g| g.x_advance).sum();
            if run.attrs.fx.letters.border.is_some() {
                edges = (edges.0.min(pen), edges.1.max(pen + wide));
            }
            pen += wide;
        }
        assert!((x0 - edges.0).abs() < 1.0 && (x1 - edges.1).abs() < 1.0);
    }
}

/// #912: every letter has a mark, a blank has none, and a vowel sign belongs
/// to its letter. The line grows as Word's does (7 pt with 24 pt letters, in
/// Times New Roman, Arial and Calibri).
#[test]
fn every_letter_has_its_mark_and_the_line_makes_room() {
    let scale = 4.0 / 3.0;
    let px = f64::from(12.0 * scale);
    for (text, letters) in [("ab, c 12", 6), ("كِتَابٌ جديد", 8)] {
        let bare = line_of(&[(text, &plain)], scale);
        for mark in [Mark::Dot, Mark::Comma, Mark::Circle, Mark::UnderDot] {
            let marked = |s: &mut StyleSpan| s.fx.letters.mark = mark;
            let line = line_of(&[(text, &marked)], scale);
            assert_eq!(width(&line), width(&bare), "{mark:?} moves no letter");
            let ink = ink(&line, BorderUnits::screen(scale));
            let marks: usize = paths(&ink).iter().map(|p| shapes(p)).sum();
            assert_eq!(marks, letters, "{mark:?} over {text}");
            let above = f64::from(line.baseline - bare.baseline) / px;
            let below = f64::from(line.height - bare.height) / px - above;
            let want = match mark {
                Mark::UnderDot => (0.0, 0.285),
                _ => (0.292, 0.0),
            };
            assert!((above - want.0).abs() < 0.03, "{mark:?}: {above} above");
            assert!((below - want.1).abs() < 0.03, "{mark:?}: {below} below");
            /* They stand where the line made room, not in the letters. */
            let (mut top, mut bottom) = (f32::MAX, f32::MIN);
            for (_, y) in paths(&ink).iter().flat_map(|p| stops(&p.path)) {
                (top, bottom) = (top.min(y as f32), bottom.max(y as f32));
            }
            let line_top = 60.7 - f64::from(line.baseline);
            assert!(
                f64::from(top) >= line_top - 1.0,
                "{mark:?}: {top}, {line_top}"
            );
            let line_bottom = line_top + f64::from(line.height);
            assert!(f64::from(bottom) <= line_bottom + 1.0, "{mark:?}");
        }
    }
}

/// A line is as high as before where nothing is drawn at its letters, and
/// where only a line or an effect is.
#[test]
fn only_marks_and_boxes_make_a_line_higher() {
    let bare = line_of(&[("Hamburg", &plain)], 1.0);
    let looks: [Look<'_>; 3] = [
        &|s| s.underline = UnderlineStyle::WavyDouble,
        &|s| s.fx.letters.double_strike = true,
        &|s| s.fx.letters.effect = LetterEffect::Emboss,
    ];
    for look in looks {
        let line = line_of(&[("Hamburg", look)], 1.0);
        assert_eq!((line.height, line.baseline), (bare.height, bare.baseline));
        assert_eq!(width(&line), width(&bare));
    }
}

/// What an effect makes of the letters: copies behind them, as Word's PDF has
/// them, and a contour. The letters keep their colour.
#[test]
fn effects_are_copies_and_contours() {
    let of = |effect| {
        let look = |s: &mut StyleSpan| {
            s.fx.letters.effect = effect;
            s.color = RED;
        };
        let line = line_of(&[("x", &look)], 2.0);
        letters(&line.runs[0].attrs, BorderUnits::PDF)
    };
    let plain = of(LetterEffect::Plain);
    assert_eq!((plain.copies.len(), plain.contour), (0, None));
    let outline = of(LetterEffect::Outline);
    assert_eq!((outline.copies.len(), outline.contour), (0, Some(0.25)));
    /* 24 pt letters: 1 pt away, grey. */
    assert_eq!(of(LetterEffect::Shadow).copies, [([1.0, 1.0], PALE)]);
    let [emboss, imprint] = [LetterEffect::Emboss, LetterEffect::Imprint].map(of);
    assert_eq!(emboss.copies, [([1.0, 1.0], GREY), ([-1.0, -1.0], BLACK)]);
    assert_eq!(imprint.copies, [([1.0, 1.0], BLACK), ([-1.0, -1.0], GREY)]);
    for effect in [plain, outline, emboss, imprint] {
        assert_eq!(effect.color, RED);
    }
}

/// Issue #861: an emoji is a picture in the colours of its face. A copy of it
/// behind the letters would be a second one beside it.
#[test]
fn an_emoji_throws_no_shadow() {
    let (id, bytes) = text_pipeline::test_fonts::emoji_faces().swap_remove(0);
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let faces = [("latin".to_string(), latin), (id.clone(), bytes)];
    let faces = faces.map(|(id, bytes)| {
        let font = LoadedFont::parse(id.clone(), bytes).expect("font");
        (id, Arc::new(font))
    });
    let fonts = FontStack::from_faces(HashMap::from(faces), "latin");
    for effect in [LetterEffect::Shadow, LetterEffect::Emboss] {
        let look = |s: &mut StyleSpan| s.fx.letters.effect = effect;
        let line = lines_in(&fonts, &[("a\u{1F600}b", &look)], 1.0, 500.0).remove(0);
        let copies = |r: &VisualRun| letters(&r.attrs, BorderUnits::PDF).copies.len();
        let shown: Vec<_> = line
            .runs
            .iter()
            .map(|r| (r.font == id, copies(r) > 0))
            .collect();
        assert_eq!(shown, [(false, true), (true, false), (false, true)]);
    }
}
