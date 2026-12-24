//! Issue #1077 — the numbers measured in Word for the web on 24 December
//! 2026: lines of 20 pt, an object of 80 x 70 pt at the left edge and one of
//! 80 x 110 pt at the right edge, both beside the line that holds the break.

use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph, layout_paragraph_wrapped};
use crate::tabs::DEFAULT_TAB_GRID_PT;
use crate::{BreakRules, WrapCutout};
use engine::BreakClear::{self, All, Leading, Trailing};
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const WIDTH: f32 = 300.0;
const LINE: f32 = 20.0;
const LEFT: WrapCutout = cut(0.0, 80.0, 0.0, 70.0);
const RIGHT: WrapCutout = cut(220.0, WIDTH, 0.0, 110.0);
const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

const fn cut(x0: f32, x1: f32, y0: f32, y1: f32) -> WrapCutout {
    WrapCutout { x0, x1, y0, y1 }
}

fn fonts() -> FontStack {
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let naskh = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(font))
    };
    FontStack::from_faces([face("latin", latin), face("naskh", naskh)].into(), "latin")
}

/// `text` around `cuts`, each of its line breaks clearing what `clear` says.
fn lay(
    text: &str,
    clear: Option<BreakClear>,
    dir: ShapingDirection,
    cuts: &[WrapCutout],
) -> ParagraphBox {
    lay_hiding(text, clear, dir, cuts, 0..0)
}

/// The same with the bytes `hidden` of it hidden.
fn lay_hiding(
    text: &str,
    clear: Option<BreakClear>,
    dir: ShapingDirection,
    cuts: &[WrapCutout],
    hidden: std::ops::Range<usize>,
) -> ParagraphBox {
    let span = |range: std::ops::Range<usize>, hides: bool| StyleSpan {
        start: range.start as u32,
        end: range.end as u32,
        px_size: 10.0,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: crate::boxes::SpanFx {
            hidden: hides,
            ..Default::default()
        },
    };
    let spans = [
        span(0..hidden.start, false),
        span(hidden.clone(), true),
        span(hidden.end..text.len(), false),
    ];
    let breaks = text.match_indices('\u{2028}');
    let clearing: Vec<_> = breaks
        .filter_map(|(at, _)| Some((at as u32, clear?)))
        .collect();
    let cfg = ParagraphConfig {
        text,
        fonts: &fonts(),
        inline_objects: &[],
        spans: &spans,
        base_direction: dir,
        max_width: WIDTH,
        line_height: LINE,
        line_height_exact: true,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 10.0,
        tab_stops_px: &[],
        default_tab_px: DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: BreakRules {
            clearing: &clearing,
            ..Default::default()
        },
        font_line: None,
    };
    if cuts.is_empty() {
        return layout_paragraph(cfg);
    }
    let wrapped = layout_paragraph_wrapped(cfg, cuts);
    assert!(wrapped.degraded.is_none(), "every line found its place");
    wrapped.paragraph
}

fn tops(p: &ParagraphBox) -> Vec<f32> {
    p.lines.iter().map(|l| l.origin.y).collect()
}

/// The room a line was filled in.
fn room(line: &LineBox) -> (f32, f32) {
    let part = line.segment_range();
    part.map_or((0.0, WIDTH), |s| (s.x0, s.x1))
}

const TEXTS: [(&str, ShapingDirection); 2] = [
    ("one\u{2028}two two", LTR),
    ("واحد\u{2028}اثنان اثنان", RTL),
];

#[test]
fn the_text_goes_on_below_the_object_the_break_names() {
    for (text, dir) in TEXTS {
        let below = |clear, cuts: &[WrapCutout]| {
            let p = lay(text, clear, dir, cuts);
            assert_eq!(p.lines.len(), 2, "{clear:?} {dir:?}");
            assert_eq!(p.lines[0].origin.y, 0.0);
            assert_eq!(
                p.size.height,
                p.lines[1].origin.y + LINE,
                "the next paragraph follows"
            );
            p.lines[1].origin.y
        };
        /* `left` and `right` are the sides of the reading. */
        let (leading, trailing) = if dir == LTR {
            (LEFT, RIGHT)
        } else {
            (RIGHT, LEFT)
        };
        let both = [LEFT, RIGHT];
        assert_eq!(below(None, &both), 20.0, "between the two");
        assert_eq!(below(Some(All), &both), 110.0);
        assert_eq!(below(Some(Leading), &both), leading.y1);
        assert_eq!(below(Some(Trailing), &both), trailing.y1);
        /* Nothing stands on that side, nothing stands anywhere. */
        assert_eq!(below(Some(Leading), &[trailing]), 20.0);
        assert_eq!(below(Some(Trailing), &[leading]), 20.0);
        for clear in [All, Leading, Trailing] {
            assert_eq!(below(Some(clear), &[]), 20.0);
        }
    }
}

/// Below the shorter object the text stands beside the deeper one.
#[test]
fn the_line_stands_beside_what_is_left_on_the_other_side() {
    let line = |text, clear, dir| {
        let p = lay(text, Some(clear), dir, &[LEFT, RIGHT]);
        room(&p.lines[1])
    };
    let [(latin, _), (arabic, _)] = TEXTS;
    assert_eq!(line(latin, Leading, LTR), (0.0, 220.0));
    assert_eq!(line(latin, Trailing, LTR), (0.0, WIDTH));
    assert_eq!(line(arabic, Leading, RTL), (0.0, WIDTH));
    assert_eq!(line(arabic, Trailing, RTL), (0.0, 220.0));
}

/// The words before the break wrap beside the objects as they always do.
#[test]
fn a_break_in_the_middle_of_a_long_line_moves_only_what_follows() {
    let words = "word ".repeat(12);
    let text = format!("{words}end\u{2028}{words}");
    let plain = lay(&text, None, LTR, &[LEFT, RIGHT]);
    let clears = lay(&text, Some(All), LTR, &[LEFT, RIGHT]);
    let at = text.find('\u{2028}').expect("the break") as u32;
    let ends = |l: &LineBox| l.runs.iter().any(|r| r.source_range.contains(&(at - 1)));
    let last = clears.lines.iter().position(ends).expect("its line");
    assert!(last > 0, "the text before it wraps");
    assert_eq!(tops(&clears)[..=last], tops(&plain)[..=last]);
    assert_eq!(clears.lines[last + 1].origin.y, 110.0);
    assert_eq!(room(&clears.lines[last + 1]), (0.0, WIDTH));
}

/// ECMA-376 §17.18.3, not measured: an object in the middle cuts the line in
/// two, and `left` leads from the first part to the second.
#[test]
fn a_leading_break_goes_on_beyond_an_object_in_the_middle() {
    let middle = [cut(110.0, 190.0, 0.0, 70.0)];
    for (text, dir) in TEXTS {
        let p = lay(text, Some(Leading), dir, &middle);
        assert_eq!(tops(&p), [0.0, 0.0]);
        assert_eq!((p.lines[0].origin.x < 110.0), dir == LTR);
        assert_eq!((p.lines[1].origin.x >= 190.0), dir == LTR);
        for clear in [All, Trailing] {
            assert_eq!(tops(&lay(text, Some(clear), dir, &middle)), [0.0, 70.0]);
        }
        /* From the second part there is no third one. */
        let twice = format!("{text}\u{2028}{text}");
        let p = lay(&twice, Some(Leading), dir, &middle);
        assert_eq!(tops(&p), [0.0, 0.0, 70.0, 90.0]);
    }
}

/// ECMA-376 §17.18.3, not measured: `all` leads to a line nothing cuts, also
/// past an object that begins below the line of the break.
#[test]
fn the_next_whole_line_is_below_every_object_on_the_way() {
    let (text, dir) = TEXTS[0];
    let steps = [
        LEFT,
        cut(150.0, 200.0, 60.0, 95.0),
        cut(0.0, 9.0, 96.0, 130.0),
    ];
    assert_eq!(tops(&lay(text, Some(All), dir, &steps)), [0.0, 130.0]);
    /* A line further down that the text would not have reached stays free. */
    let far = [LEFT, cut(0.0, 80.0, 200.0, 240.0)];
    assert_eq!(tops(&lay(text, Some(All), dir, &far)), [0.0, 70.0]);
}

/// The caret's line behind a break that ends the text is the free one too,
/// and one break after another gives an empty line, as Shift+Enter does.
#[test]
fn breaks_without_text_behind_them() {
    let both = [LEFT, RIGHT];
    let end = lay("one\u{2028}", Some(All), LTR, &both);
    assert_eq!(tops(&end), [0.0, 110.0]);
    let twice = lay("one\u{2028}\u{2028}two", Some(All), LTR, &both);
    assert_eq!(tops(&twice), [0.0, 110.0, 130.0]);
}

/// Hidden text moves the break in what is laid out, and one that is hidden
/// itself breaks nothing.
#[test]
fn hidden_text_before_the_break_and_a_hidden_break() {
    let both = [LEFT, RIGHT];
    let text = "secret one\u{2028}two two";
    let shown = lay_hiding(text, Some(All), LTR, &both, 0..7);
    assert_eq!(tops(&shown), [0.0, 110.0]);
    let at = text.find('\u{2028}').expect("the break");
    let gone = lay_hiding(text, Some(All), LTR, &both, at..at + 3);
    assert_eq!(tops(&gone), [0.0], "one line: nothing broke it");
}
