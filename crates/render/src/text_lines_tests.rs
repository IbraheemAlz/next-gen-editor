//! Issue #1213: what belongs to a text stands on whole pixels, and looks the
//! same under every line of it.

use crate::scene::{DisplayCmd, build_single_page_scene};
use crate::text_lines::TextLines;
use engine::UnderlineStyle;
use kurbo::Rect;
use layout::{
    BorderUnits, DrawingBox, DrawingItem, DrawingText, FloatAnchorRef, FloatBox, FloatWrap,
    LayoutBlock, Margins, PageBox, ParagraphBox, ParagraphConfig, Size, StyleSpan, TabFill,
    TabLeaderKind, Transform, layout_paragraph,
};
use peniko::Color;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

/// Device pixels per point: 100, 125, 150 and 200 % on an ordinary screen and
/// on a fine one, then 90 and 140 % on one between them.
pub(crate) const SCALES: [f32; 9] = [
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
const STYLES: [UnderlineStyle; 5] = [
    UnderlineStyle::Single,
    UnderlineStyle::Double,
    UnderlineStyle::Dotted,
    UnderlineStyle::Dashed,
    UnderlineStyle::Wavy,
];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const TEXT: &str = "Ten lines of Arial in twelve points, every one of them under a line of \
    its own, and none of these lines may be thick and grey where the next is thin and black. \
    They are as far from the letters here as there, on every screen and at every zoom, which \
    is what a page of links looks like in Word. So the text goes on until there are ten, and a \
    few words more, because a letter is a little wider at one size than it is at another one.";

fn stack() -> FontStack {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let face = LoadedFont::parse("lib".to_string(), bytes).expect("font");
    let faces = [("lib".to_string(), Arc::new(face))];
    FontStack::from_faces(faces.into_iter().collect(), "lib")
}

/// The look of the text from `start` to `end`: 12 pt at `scale`.
pub(crate) fn span(start: usize, end: usize, scale: f32) -> StyleSpan {
    StyleSpan {
        start: start as u32,
        end: end as u32,
        px_size: 12.0 * scale,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

/// [`TEXT`] in lines of 13.8 pt: no two baselines have the same fraction.
fn paragraph(spans: &[StyleSpan], scale: f32) -> ParagraphBox {
    layout_paragraph(ParagraphConfig {
        text: TEXT,
        fonts: &stack(),
        spans,
        base_direction: ShapingDirection::Ltr,
        max_width: 200.0 * scale,
        line_height: 13.8 * scale,
        line_height_exact: true,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 12.0 * scale,
        inline_objects: &[],
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    })
}

pub(crate) fn page(blocks: Vec<LayoutBlock>, floats: Vec<FloatBox>, scale: f32) -> PageBox {
    PageBox {
        size: Size {
            width: 300.0 * scale,
            height: 400.0 * scale,
        },
        margins: Margins::uniform(35.45 * scale),
        scale,
        blocks,
        header: None,
        footer: None,
        header_offset: 20.0,
        footer_offset: 20.0,
        footnotes: layout::NoteBand::default(),
        endnotes: layout::NoteBand::default(),
        hf_role: layout::HeaderRole::Default,
        page_number: 1,
        floats,
        decor: Default::default(),
    }
}

fn cmds(spans: &[StyleSpan], scale: f32) -> Vec<DisplayCmd> {
    let blocks = vec![LayoutBlock::Paragraph(paragraph(spans, scale))];
    build_single_page_scene(&page(blocks, Vec::new(), scale)).cmds
}

fn fills(cmds: &[DisplayCmd], color: [u8; 4]) -> Vec<Rect> {
    let of = |c: &DisplayCmd| match c {
        DisplayCmd::FillRect { rect, paint } if paint.solid_rgba8() == Some(color) => Some(*rect),
        _ => None,
    };
    cmds.iter().filter_map(of).collect()
}

fn whole(r: &Rect) -> bool {
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.fract() == 0.0)
}

/// Per run of letters the pixel row they stand on, and the lines painted
/// behind them (in the order of the display list: letters, then lines), a wave
/// drawn as one stroke by what it covers.
fn lined(cmds: &[DisplayCmd]) -> Vec<(f64, Vec<Rect>)> {
    let mut out: Vec<(f64, Vec<Rect>)> = Vec::new();
    for c in cmds {
        match (c, out.last_mut()) {
            (DisplayCmd::DrawGlyphRun(run), _) => out.push((run.glyphs[0].y, Vec::new())),
            (DisplayCmd::FillRect { rect, .. }, Some((_, lines))) => lines.push(*rect),
            (DisplayCmd::DrawPath { item, .. }, Some((_, lines))) => {
                let [x0, y0, x1, y1] = item.path.bounds().expect("bounds").map(f64::from);
                let half = f64::from(item.stroke.as_ref().expect("a pen").width) / 2.0;
                lines.push(Rect::new(x0, y0 - half, x1, y1 + half));
            }
            _ => {}
        }
    }
    out
}

/// The issue's own case and its neighbours: ten underlined lines of 12 pt.
/// Each covers whole pixels, all are as thick and as far from the letters as
/// the first.
#[test]
fn ten_underlined_lines_are_ten_equal_lines() {
    for scale in SCALES {
        for (style, strike) in STYLES
            .map(|s| (s, false))
            .into_iter()
            .chain([(UnderlineStyle::None, true)])
        {
            let what = format!("{style:?}, struck {strike}, at {scale}");
            let look = StyleSpan {
                underline: style,
                strike,
                ..span(0, TEXT.len(), scale)
            };
            let lines = lined(&cmds(&[look], scale));
            assert!(lines.len() >= 10, "{what}: {} lines", lines.len());
            /* How high over or under the letters, and how thick. */
            let mut places: Vec<Vec<(i64, i64)>> = Vec::new();
            for (foot, rects) in &lines {
                assert_eq!(foot.fract(), 0.0, "{what}: the letters' row");
                assert!(rects.iter().all(whole), "{what}: {rects:?}");
                let mut at: Vec<_> = rects
                    .iter()
                    .map(|r| ((r.y0 - foot) as i64, r.height() as i64))
                    .collect();
                at.sort_unstable();
                at.dedup();
                places.push(at);
            }
            assert!(places.iter().all(|p| p == &places[0]), "{what}: {places:?}");
            let px = f64::from(12.0 * scale);
            let (down, high) = places[0][0];
            let thick = (px * 0.06).round().max(1.0);
            /* A wave of 8 pixels or more is one stroke, as deep as it swings. */
            let stroke = (2.0 * scale).round() >= 8.0;
            let wants = match style {
                UnderlineStyle::Wavy if stroke => 1.0 + (px * 0.04).round().max(2.0),
                UnderlineStyle::Wavy => 1.0,
                UnderlineStyle::Double => (px * 0.028).round().max(1.0),
                _ => thick,
            };
            assert_eq!(high as f64, wants, "{what}");
            let want = match style {
                UnderlineStyle::None => px * -0.25 - thick / 2.0,
                UnderlineStyle::Wavy | UnderlineStyle::Double => px * 0.055,
                _ => px * 0.1,
            };
            assert!((down as f64 - want).abs() <= 0.52, "{what}: {down}, {want}");
        }
    }
}

/// Dots and dashes are all alike, and go on where a word in bold begins.
#[test]
fn a_pattern_goes_on_from_run_to_run() {
    for scale in SCALES {
        for style in [UnderlineStyle::Dotted, UnderlineStyle::Dashed] {
            let look = |start: usize, end: usize| StyleSpan {
                underline: style,
                bold: start == 7,
                ..span(start, end, scale)
            };
            let spans = [look(0, 7), look(7, 19), look(19, TEXT.len())];
            let cmds = cmds(&spans, scale);
            let first = fills(&cmds, [0, 0, 0, 255]);
            let row = first[0].y0;
            let line: Vec<Rect> = first.into_iter().filter(|r| r.y0 == row).collect();
            let (piece, pitch) = (line[0].width(), line[1].x0 - line[0].x0);
            for (i, pair) in line.windows(2).enumerate() {
                /* A piece cut by a seam is two fills that touch. */
                if pair[0].x1 == pair[1].x0 {
                    assert!(
                        pair[0].width() + pair[1].width() <= piece,
                        "{scale}: {pair:?}"
                    );
                    continue;
                }
                let from = (pair[1].x0 - line[0].x0) / pitch;
                assert_eq!(
                    from.fract(),
                    0.0,
                    "{style:?} at {scale}, piece {i}: {pair:?}"
                );
            }
        }
    }
}

/// Two highlights that meet, side by side or one above the other, leave
/// nothing between them.
#[test]
fn highlights_meet_without_a_seam() {
    for scale in SCALES {
        let look = |start: usize, end: usize| StyleSpan {
            bg_color: Some(YELLOW),
            bold: start > 0,
            ..span(start, end, scale)
        };
        let shown = fills(&cmds(&[look(0, 8), look(8, TEXT.len())], scale), YELLOW);
        assert!(shown.len() >= 11, "{} fills", shown.len());
        assert!(shown.iter().all(whole), "at {scale}: {shown:?}");
        let (left, right) = (shown[0], shown[1]);
        assert_eq!((left.x1, left.y0, left.y1), (right.x0, right.y0, right.y1));
        for pair in shown[1..].windows(2) {
            assert_eq!(pair[0].y1, pair[1].y0, "at {scale}: {pair:?}");
        }
    }
}

fn lines_of(units: BorderUnits<'_>, foot: f64) -> TextLines<'_> {
    TextLines {
        units,
        foot,
        color: Color::BLACK,
    }
}

/// The dots of a table of contents: all of one size, evenly spaced, and those
/// of one entry under those of the entry before.
#[test]
fn leader_dots_are_all_alike() {
    for scale in SCALES {
        let units = BorderUnits::screen(scale);
        let px = f64::from(11.0 * scale);
        for kind in [
            TabLeaderKind::Dot,
            TabLeaderKind::MiddleDot,
            TabLeaderKind::Hyphen,
        ] {
            let of = |x0: f64, foot: f64| {
                let mut cmds = Vec::new();
                let tab = (x0 * f64::from(scale), 400.3 * f64::from(scale));
                lines_of(units, foot).leader(&mut cmds, plain(kind), tab, px);
                fills(&cmds, [0, 0, 0, 255])
            };
            let (one, two) = (of(100.4, 200.0), of(151.7, 221.0));
            assert!(two.len() > 20, "{kind:?} at {scale}: {}", two.len());
            assert!(one.iter().chain(&two).all(whole), "{kind:?} at {scale}");
            let pitch = one[1].x0 - one[0].x0;
            for r in &one {
                assert_eq!((r.size(), r.y0), (one[0].size(), one[0].y0));
            }
            assert!(one.windows(2).all(|p| p[1].x0 - p[0].x0 == pitch));
            assert!(pitch > one[0].width(), "{kind:?} at {scale}: a gap");
            let down = two[0].y0 - one[0].y0;
            assert_eq!(down, 21.0, "{kind:?} at {scale}: as far from the letters");
            for r in &two {
                assert!(one.iter().any(|o| o.x0 == r.x0), "{kind:?} at {scale}");
            }
        }
        for kind in [TabLeaderKind::Underscore, TabLeaderKind::Heavy] {
            let mut cmds = Vec::new();
            lines_of(units, 200.0).leader(&mut cmds, plain(kind), (100.4, 400.3), px);
            let line = fills(&cmds, [0, 0, 0, 255]);
            assert!(line.len() == 1 && whole(&line[0]), "{kind:?}: {line:?}");
        }
    }
}

/// Issue #1488: as far apart as the font sets its full stops and hyphens (0.278
/// and 0.333 of the letters' size here), on a screen to the next whole pixel.
#[test]
fn leader_dots_stand_as_the_font_sets_them() {
    let stack = stack();
    let font = stack.face("lib");
    for (kind, apart, pixels) in [
        (TabLeaderKind::Dot, 4.45, 4.0),
        (TabLeaderKind::Hyphen, 5.33, 5.0),
    ] {
        let of = |units: BorderUnits<'_>, fill| {
            let mut cmds = Vec::new();
            lines_of(units, 50.0).leader(&mut cmds, fill, (10.0, 410.0), 16.0);
            let signs = fills(&cmds, [0, 0, 0, 255]);
            (signs[1].x0 - signs[0].x0, signs.len())
        };
        let own = TabFill::new(kind, font);
        let (pitch, count) = of(exact(), own);
        assert!((pitch - apart).abs() < 0.05, "{kind:?}: {pitch}");
        assert!(count > of(exact(), plain(kind)).1, "{kind:?}: denser");
        assert_eq!(of(BorderUnits::screen(1.0), own).0, pixels, "{kind:?}");
    }
}

/// Turned text has no pixel rows to stand on: its lines are where the numbers
/// put them, like in the PDF.
#[test]
fn turned_text_keeps_its_exact_lines() {
    let scale = 4.0 / 3.0;
    let look = StyleSpan {
        underline: UnderlineStyle::Single,
        strike: true,
        bg_color: Some(YELLOW),
        ..span(0, TEXT.len(), scale)
    };
    let of = |turn: f32| {
        let text = DrawingItem::Text(DrawingText {
            blocks: vec![LayoutBlock::Paragraph(paragraph(
                std::slice::from_ref(&look),
                scale,
            ))],
            texts: vec![TEXT.into()],
            transform: Transform::rotate(turn),
        });
        let size = Size {
            width: 200.0 * scale,
            height: 200.0 * scale,
        };
        let drawing = DrawingBox {
            size,
            items: vec![text],
            key: 7,
            live: None,
        };
        let float = FloatBox {
            framing: Default::default(),
            origin: layout::Point { x: 40.3, y: 30.6 },
            size,
            rel_id: String::new(),
            at: 0,
            anchor: FloatAnchorRef::Body {
                block: 0,
                cell: None,
            },
            z_order: 1,
            behind_doc: false,
            hidden: false,
            frame_origin: layout::Point { x: 0.0, y: 0.0 },
            wrap: FloatWrap::default(),
            text_box: None,
            drawing: Some(Arc::new(drawing)),
        };
        build_single_page_scene(&page(Vec::new(), vec![float], scale)).cmds
    };
    /* It only moves: on the pixels, like all text. */
    let upright = of(0.0);
    let all = |cmds: &[DisplayCmd]| {
        let black = fills(cmds, [0, 0, 0, 255]);
        black
            .into_iter()
            .chain(fills(cmds, YELLOW))
            .collect::<Vec<_>>()
    };
    assert!(all(&upright).iter().all(whole));
    let turned = of(0.5);
    let p = paragraph(std::slice::from_ref(&look), scale);
    let px = f64::from(look.px_size);
    let lines = lined(&turned);
    assert_eq!(lines.len(), p.lines.len());
    for ((foot, rects), line) in lines.iter().zip(&p.lines) {
        let baseline = f64::from(line.origin.y + line.baseline);
        assert_eq!(*foot, baseline);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        assert!(near(rects[0].y0, baseline + px * 0.1) && near(rects[0].height(), 1.0));
        assert!(near(rects[1].center().y, baseline - px * 0.25));
    }
    let yellow = fills(&turned, YELLOW);
    for (r, line) in yellow.iter().zip(&p.lines) {
        assert_eq!(r.y0, f64::from(line.origin.y));
        assert_eq!(r.height(), f64::from(line.height));
    }
}

/// What the numbers themselves say, for the functions below.
fn exact() -> BorderUnits<'static> {
    BorderUnits::screen(1.0).turned()
}

fn underlined(units: BorderUnits<'_>, style: UnderlineStyle, x: (f64, f64), px: f64) -> Vec<Rect> {
    let line = layout::TextLine {
        x,
        origin: x.0,
        foot: 40.0,
        down: 0.0,
        px,
        color: [0, 0, 0, 255],
    };
    let mut out = Vec::new();
    line.under(style, units, &mut |ink| {
        if let layout::LetterInk::Rect([x0, y0, x1, y1], _) = ink {
            out.push(Rect::new(x0, y0, x1, y1));
        }
    });
    out
}

/// Issue #422: the document that ran out of memory had a wavy line under a run
/// stretched to 640 730 085 px by an in-line picture, some 320 million pieces.
/// It is ONE solid line now; a span without an end paints nothing.
#[test]
fn patterned_underline_over_a_giant_span_is_one_stroke() {
    for units in [exact(), BorderUnits::screen(1.0)] {
        for style in [
            UnderlineStyle::Wavy,
            UnderlineStyle::Dotted,
            UnderlineStyle::Dashed,
        ] {
            let rects = underlined(units, style, (10.0, 640_730_085.0), 16.0);
            assert_eq!(rects.len(), 1, "{style:?}");
            assert_eq!((rects[0].x0, rects[0].x1), (10.0, 640_730_085.0));
            for (x0, x1) in [
                (0.0, f64::INFINITY),
                (f64::NEG_INFINITY, 5.0),
                (f64::NAN, 5.0),
                (1e17, 1e17 + 64.0),
            ] {
                let n = underlined(units, style, (x0, x1), 16.0).len();
                assert!(n <= 64, "{style:?} {x0}..{x1}: {n}");
            }
        }
    }
}

/// Issue #422: under that bound every piece is there.
#[test]
fn patterned_underline_under_the_cap_matches_the_unbounded_loop() {
    let (x0, x1, t) = (12.3, 912.7, 22.0 * 0.06);
    let got = underlined(exact(), UnderlineStyle::Dashed, (x0, x1), 22.0);
    let mut expect = Vec::new();
    let mut x = x0;
    while x < x1 {
        expect.push(Rect::new(x, 40.0, (x + 4.0).min(x1), 40.0 + t));
        x += 4.0;
        x += 2.0;
    }
    assert_eq!(got, expect);
}

/// The leader of a tab whose font has no sign for it.
fn plain(kind: TabLeaderKind) -> TabFill {
    TabFill::new(kind, None)
}

fn leader(kind: TabLeaderKind, x: (f64, f64)) -> Vec<Rect> {
    let mut cmds = Vec::new();
    lines_of(exact(), 50.0).leader(&mut cmds, plain(kind), x, 12.0);
    fills(&cmds, [0, 0, 0, 255])
}

/// Issue #422: the same bound on the dots and hyphens of a tab.
#[test]
fn tab_leader_over_a_giant_advance_is_one_rule() {
    for kind in [TabLeaderKind::Dot, TabLeaderKind::Hyphen] {
        assert_eq!(leader(kind, (0.0, 1e12)).len(), 1, "{kind:?}");
        assert!(leader(kind, (0.0, f64::INFINITY)).is_empty(), "{kind:?}");
    }
}

#[test]
fn dot_leader_tiles_small_squares_inside_the_tab_advance() {
    /* From one to the next 3.96 px, over some 96 px. */
    let dots = leader(TabLeaderKind::Dot, (10.0, 110.0));
    assert!(dots.len() >= 20, "got {} dots", dots.len());
    for r in &dots {
        assert!(r.x0 >= 10.0 && r.x1 <= 110.0);
        assert!(r.y1 <= 50.0 + 0.001, "dots sit on the baseline");
    }
    /* A tab narrower than the room beside the letters paints nothing. */
    assert!(leader(TabLeaderKind::Dot, (0.0, 2.0)).is_empty());
    assert_eq!(leader(TabLeaderKind::Underscore, (0.0, 100.0)).len(), 1);
}
