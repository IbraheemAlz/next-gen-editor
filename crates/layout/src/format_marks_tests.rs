//! Issue #1261 — where the formatting marks stand, read off the paths.

use super::*;
use crate::boxes::{LiveText, ReviewMarks, StyleSpan};
use crate::paginate::split_paragraph_owned;
use crate::paragraph::layout_paragraph;
use crate::tabs::DEFAULT_TAB_GRID_PT;
use crate::vector::PathSeg;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont};

const PX: f32 = 20.0;
const WIDTH: f32 = 300.0;
const AT: (f32, f32) = (40.0, 70.0);
const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

fn stack() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(font))
    };
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let naskh = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let faces = HashMap::from([face("latin", latin), face("naskh", naskh)]);
    FontStack::from_faces(faces, "latin")
}

fn lay(text: &str, base_direction: ShapingDirection, alignment: Alignment) -> ParagraphBox {
    lay_with(text, base_direction, alignment, Default::default())
}

fn lay_with(
    text: &str,
    base_direction: ShapingDirection,
    alignment: Alignment,
    breaks: crate::BreakRules,
) -> ParagraphBox {
    let span = StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: PX,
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
        fx: Default::default(),
    };
    layout_paragraph(ParagraphConfig {
        text,
        fonts: &stack(),
        inline_objects: &[],
        spans: &[span],
        base_direction,
        max_width: WIDTH,
        line_height: 26.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks,
        font_line: None,
    })
}

fn left(text: &str) -> ParagraphBox {
    lay(text, LTR, Alignment::Start)
}

fn right(text: &str) -> ParagraphBox {
    lay(text, RTL, Alignment::Start)
}

/// A name `width` wide.
fn name(width: f32) -> LineBox {
    let mut line = left("Name").lines.remove(0);
    line.width = width;
    line
}

fn names() -> BreakNames {
    BreakNames(std::array::from_fn(|i| Some(name(50.0 + i as f32))))
}

fn paint_as(para: &ParagraphBox, section: Option<BreakKind>) -> Vec<Mark<'static>> {
    let names = Box::leak(Box::new(names()));
    let para: &'static ParagraphBox = Box::leak(Box::new(para.clone()));
    let sheet = MarkSheet {
        names,
        sections: section.map(|kind| (para, kind)).into_iter().collect(),
    };
    let mut out = Vec::new();
    sheet.paint(para, AT, &mut |mark| out.push(mark));
    out
}

fn paint(para: &ParagraphBox) -> Vec<Mark<'static>> {
    paint_as(para, None)
}

type Area = [f32; 4];

fn around(points: impl Iterator<Item = crate::Point>) -> Area {
    points.fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
    )
}

/// The box around every part of the signs, in the order they were drawn.
fn parts(marks: &[Mark]) -> Vec<Area> {
    let mut out: Vec<Area> = Vec::new();
    for mark in marks {
        let Mark::Path(item) = mark else { continue };
        if item.fill.is_none() {
            continue;
        }
        let mut open = Vec::new();
        for seg in item.path.segs() {
            match *seg {
                PathSeg::MoveTo(p) => open = vec![p],
                PathSeg::LineTo(p) | PathSeg::QuadTo(_, p) => open.push(p),
                PathSeg::CubicTo(a, b, p) => {
                    let from = *open.last().expect("a point");
                    let mid = |from, a, b, p| (from + 3.0 * (a + b) + p) / 8.0;
                    open.push(crate::Point {
                        x: mid(from.x, a.x, b.x, p.x),
                        y: mid(from.y, a.y, b.y, p.y),
                    });
                    open.push(p);
                }
                PathSeg::Close => out.push(around(open.drain(..))),
            }
        }
    }
    out
}

fn whole(parts: &[Area]) -> Area {
    let corners = parts.iter().flat_map(|&[x0, y0, x1, y1]| {
        [crate::Point { x: x0, y: y0 }, crate::Point { x: x1, y: y1 }]
    });
    around(corners)
}

/// The parts of a paragraph sign.
const PILCROW: usize = 4;
/// Of the sign of a cell: a ring and four rays.
const CELL_END: usize = 6;

/// The dotted lines, each from its left to its right end.
fn dotted(marks: &[Mark]) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::new();
    for mark in marks {
        let Mark::Path(item) = mark else { continue };
        if item.stroke.is_none() {
            continue;
        }
        for pair in item.path.segs().chunks(2) {
            let [PathSeg::MoveTo(a), PathSeg::LineTo(b)] = pair else {
                panic!("a line: {pair:?}");
            };
            assert_eq!(a.y, b.y);
            out.push((a.x, b.x, a.y));
        }
    }
    out
}

/// The name that was painted: its width says which, and where it starts.
fn named(marks: &[Mark]) -> Option<(BreakKind, f32)> {
    let mut lines = marks.iter().filter_map(|m| match m {
        Mark::Name(line, at) => Some((line.width, at.0 + line.origin.x)),
        Mark::Path(_) => None,
    });
    let (width, x) = lines.next()?;
    assert!(lines.next().is_none());
    Some((BreakKind::ALL[(width - 50.0) as usize], x))
}

/// Where every glyph of `line` that shows `ch` stands on the page.
fn places(para: &ParagraphBox, line: &LineBox, ch: char) -> Vec<Range<f32>> {
    let text = &para.source.as_ref().expect("a source").text;
    let mut pen = AT.0 + para.origin.x + line.origin.x;
    let mut out = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            if text[at..].starts_with(ch) {
                out.push(pen..pen + g.x_advance);
            }
            pen += g.x_advance;
        }
    }
    out
}

/// From the first to the last letter of `line`, the break behind them left
/// out: a face may give its character a width.
fn letters(para: &ParagraphBox, line: &LineBox) -> Range<f32> {
    let left = AT.0 + para.origin.x + line.origin.x;
    let mut ink = left..left + line.width;
    if let Some(at) = places(para, line, '\u{c}').pop() {
        match para.direction == LTR {
            true => ink.end = at.start,
            false => ink.start = at.end,
        }
    }
    ink
}

const LATIN: &str = "The quick brown fox jumps over the lazy dog and runs away from it all";
const ARABIC: &str = "الحمد لله رب العالمين الرحمن الرحيم مالك يوم الدين إياك نعبد وإياك نستعين";

#[test]
fn a_space_has_its_dot_in_the_middle_however_wide_it_is() {
    for (text, dir) in [(LATIN, LTR), (ARABIC, RTL)] {
        for align in [Alignment::Start, Alignment::Justify, Alignment::End] {
            let para = lay(text, dir, align);
            assert!(para.lines.len() > 1, "wraps");
            let marks = paint(&para);
            let dots = parts(&marks);
            let dots = &dots[..dots.len() - PILCROW];
            let spaces: Vec<_> = para
                .lines
                .iter()
                .flat_map(|l| places(&para, l, ' '))
                .collect();
            assert_eq!(dots.len(), text.matches(' ').count(), "{dir:?} {align:?}");
            assert_eq!(dots.len(), spaces.len());
            for (dot, space) in dots.iter().zip(&spaces) {
                let middle = (space.start + space.end) / 2.0;
                let of_dot = (dot[0] + dot[2]) / 2.0;
                assert!((middle - of_dot).abs() <= 0.51, "{dot:?} in {space:?}");
                assert!(dot[0] >= space.start - 0.5 && dot[2] <= space.end + 0.5);
            }
        }
    }
}

/// Joined letters have no dot between them, and neither has a stretched
/// letter (Kashida).
#[test]
fn letters_get_nothing() {
    for (text, dir) in [("supercalifragilistic", LTR), ("مستشفى", RTL)] {
        let para = lay(text, dir, Alignment::Justify);
        assert_eq!(parts(&paint(&para)).len(), PILCROW, "{text}");
    }
    let drawn = lay(&"مستشفى ".repeat(9), RTL, Alignment::LowKashida);
    let mut glyphs = drawn.lines[0].runs.iter().flat_map(|r| &r.glyphs);
    assert!(glyphs.any(|g| g.synthetic), "drawn out");
    assert_eq!(parts(&paint(&drawn)).len(), 9 + PILCROW, "a dot a space");
}

#[test]
fn every_white_space_that_holds_words_together_is_a_ring() {
    for ch in ['\u{a0}', '\u{2007}', '\u{202f}'] {
        let para = left(&format!("a{ch}b"));
        let signs = parts(&paint(&para));
        assert_eq!(signs.len(), 2 + PILCROW, "{ch:?}: a ring is two circles");
        let [outer, inner] = [signs[0], signs[1]];
        assert!(outer[0] < inner[0] && inner[2] < outer[2]);
        let dot = parts(&paint(&left("a b")))[0];
        assert!(outer[3] < dot[1], "and stands above the dot of a space");
    }
}

/// An optional hyphen has no room of its own: its sign stands over the seam of
/// the letters, above the small ones. Where the word is divided it is a hyphen.
#[test]
fn an_optional_hyphen_is_seen_above_its_seam() {
    let para = left("hy\u{ad}phen");
    let line = &para.lines[0];
    let signs = parts(&paint(&para));
    assert_eq!(signs.len(), 2 + PILCROW);
    let sign = whole(&signs[..2]);
    let seam = places(&para, line, 'p')[0].start;
    assert!(sign[0] < seam && seam < sign[2], "{sign:?} over {seam}");
    let baseline = AT.1 + line.origin.y + line.baseline;
    assert!(sign[3] < baseline - 0.5 * PX, "{sign:?} above {baseline}");

    let half = "o".repeat(20);
    let para = left(&format!("{half}\u{ad}{half}"));
    assert_eq!(para.lines.len(), 2);
    assert_eq!(parts(&paint(&para)).len(), PILCROW);
}

#[test]
fn a_tab_is_an_arrow_along_the_reading_direction() {
    for (text, dir) in [("ab\tcd", LTR), ("اب\tجد", RTL)] {
        let para = lay(text, dir, Alignment::Start);
        let room = places(&para, &para.lines[0], '\t').remove(0);
        let signs = parts(&paint(&para));
        assert_eq!(signs.len(), 2 + PILCROW);
        let (shaft, head) = (signs[0], signs[1]);
        let arrow = whole(&signs[..2]);
        assert!(
            arrow[0] >= room.start && arrow[2] <= room.end,
            "{arrow:?} in {room:?}"
        );
        let ahead = if dir == LTR {
            head[2] > shaft[2]
        } else {
            head[0] < shaft[0]
        };
        assert!(ahead, "{dir:?}: {shaft:?} {head:?}");
    }
}

#[test]
fn a_paragraph_sign_stands_behind_the_text_on_the_reading_side() {
    let (l, r) = (AT.0, AT.0 + WIDTH);
    for text in ["", "abc"] {
        let para = left(text);
        let end = l + para.lines[0].width;
        let sign = whole(&parts(&paint(&para)));
        assert!(sign[0] >= end && sign[0] < end + 4.0, "{text:?}: {sign:?}");
        /* An Arabic word in it changes nothing about its side. */
        let para = right(if text.is_empty() { "" } else { "سلام abc" });
        let start = AT.0 + para.lines[0].origin.x;
        let sign = whole(&parts(&paint(&para))[usize::from(!text.is_empty())..]);
        assert!(
            sign[2] <= start && sign[2] > start - 4.0,
            "{text:?}: {sign:?}"
        );
        assert!(sign[2] <= r);
    }
    let centred = whole(&parts(&paint(&lay("", LTR, Alignment::Center))));
    assert!((centred[0] - (l + r) / 2.0).abs() < 4.0);
}

/// White space at the end of a full line hangs over the margin; the signs do
/// not wander off with it.
#[test]
fn white_space_past_the_margin_keeps_the_signs_at_it() {
    let spaces = " ".repeat(200);
    let para = left(&format!("abc{spaces}"));
    let signs = parts(&paint(&para));
    let right = AT.0 + WIDTH;
    let sign = whole(&signs[signs.len() - PILCROW..]);
    assert!(sign[0] >= right && sign[0] < right + 4.0, "{sign:?}");
    let last = signs[signs.len() - PILCROW - 1];
    assert!(last[2] <= right + PX, "{last:?}");
    let para = self::right(&format!("سلام{spaces}"));
    let signs = parts(&paint(&para));
    let sign = whole(&signs[signs.len() - PILCROW..]);
    assert!(sign[2] <= AT.0 && sign[2] > AT.0 - 4.0, "{sign:?}");
}

#[test]
fn a_line_break_is_an_arrow_back_to_the_lines_start() {
    for ch in ['\u{2028}', '\r'] {
        for (text, dir) in [("ab", LTR), ("سلام", RTL)] {
            let para = lay(&format!("{text}{ch}{ch}{text}"), dir, Alignment::Start);
            assert_eq!(para.lines.len(), 3);
            let signs = parts(&paint(&para));
            /* A stem, a shaft and a head on two lines. */
            assert_eq!(signs.len(), 2 * 3 + PILCROW, "{ch:?} {dir:?}");
            let (stem, head) = (signs[0], signs[2]);
            assert_eq!(head[0] < stem[0], dir == LTR, "it points at the text");
            let line = &para.lines[0];
            let ink = AT.0 + line.origin.x..AT.0 + line.origin.x + line.width;
            let sign = whole(&signs[..3]);
            assert!(
                sign[0] >= ink.end || sign[2] <= ink.start,
                "{sign:?} {ink:?}"
            );
        }
    }
}

/// Issue #1077 — the one that leads below the pictures stands between two
/// upright lines, on the side of the text the ordinary one stands on.
#[test]
fn a_text_wrapping_break_stands_between_two_upright_lines() {
    for (text, dir) in [("ab", LTR), ("سلام", RTL)] {
        let clearing = [(text.len() as u32, engine::BreakClear::All)];
        let breaks = crate::BreakRules {
            clearing: &clearing,
            ..Default::default()
        };
        let text = format!("{text}\u{2028}{text}");
        let para = lay_with(&text, dir, Alignment::Start, breaks);
        let signs = parts(&paint(&para));
        assert_eq!(signs.len(), 2 + 3 + PILCROW, "{dir:?}");
        let (bars, arrow) = (&signs[..2], whole(&signs[2..5]));
        assert!(bars[0][2] < arrow[0] && arrow[2] < bars[1][0], "{signs:?}");
        for bar in bars {
            assert!(bar[3] - bar[1] > 3.0 * (bar[2] - bar[0]), "upright");
        }
        let line = &para.lines[0];
        let ink = AT.0 + line.origin.x..AT.0 + line.origin.x + line.width;
        assert!(bars[0][0] >= ink.end || bars[1][2] <= ink.start, "{dir:?}");
        /* The arrow is the ordinary one's. */
        let plain = whole(&parts(&paint(&lay(&text, dir, Alignment::Start)))[..3]);
        assert_eq!((arrow[2] - arrow[0]).round(), (plain[2] - plain[0]).round());
    }
}

#[test]
fn a_cells_last_paragraph_ends_in_the_sign_of_the_cell() {
    let mut para = left("ab");
    para.flow.ends_cell = true;
    assert_eq!(parts(&paint(&para)).len(), CELL_END);
}

/// A paragraph cut by a page ends on the second one.
#[test]
fn the_first_part_of_a_cut_paragraph_has_no_end() {
    let para = left(LATIN);
    let (head, tail) = split_paragraph_owned(para.clone(), 1);
    let (head, tail) = (head.expect("a head"), tail.expect("a tail"));
    let on_line = |l: &LineBox| places(&para, l, ' ').len();
    let below: usize = para.lines[1..].iter().map(on_line).sum();
    assert_eq!(parts(&paint(&head)).len(), on_line(&para.lines[0]));
    assert_eq!(parts(&paint(&tail)).len(), below + PILCROW);
}

/// A tracked mark has its own sign there, in the colour of the change.
#[test]
fn a_tracked_paragraph_mark_is_not_drawn_twice() {
    let mut para = left("ab");
    para.review_mark = ReviewMarks::new(Some([200, 0, 0, 255]), Vec::new());
    assert!(paint(&para).is_empty());
}

#[test]
fn a_break_is_a_dotted_line_with_its_name_in_the_middle() {
    let (l, r) = (AT.0, AT.0 + WIDTH);
    for (dir, text) in [(LTR, "ab"), (RTL, "سلام"), (LTR, ""), (RTL, "")] {
        for (ch, kind) in [('\u{c}', BreakKind::Page), ('\u{e}', BreakKind::Column)] {
            let para = lay(&format!("{text}{ch}"), dir, Alignment::Start);
            let marks = paint(&para);
            let (which, x) = named(&marks).expect("a name");
            assert_eq!(which, kind);
            let lines = dotted(&marks);
            let [before, after] = lines.as_slice() else {
                panic!("{lines:?}");
            };
            let width = 50.0 + kind as usize as f32;
            assert!(before.0 < before.1 && before.1 <= x);
            assert!(x + width <= after.0 && after.0 < after.1);
            assert_eq!(before.2, after.2);
            assert!(((before.1 - before.0) - (after.1 - after.0)).abs() < 3.0);
            /* From the text to the far side of the column. */
            let ink = letters(&para, &para.lines[0]);
            if dir == LTR {
                assert!(before.0 >= ink.end && before.0 < ink.end + PX, "{before:?}");
                assert!(after.1 > r - 2.0 * PX && after.1 <= r + 0.5);
            } else {
                assert!(
                    after.1 <= ink.start && after.1 > ink.start - PX,
                    "{after:?}"
                );
                assert!(before.0 < l + 2.0 * PX && before.0 >= l - 0.5);
            }
        }
    }
}

/// The paragraph that goes on behind its page break ends where it ends; one
/// that is over with the break has its sign at the far end of the dots.
#[test]
fn the_paragraph_sign_of_a_break_alone_stands_behind_its_dots() {
    for (dir, text) in [(LTR, "\u{c}"), (RTL, "\u{c}")] {
        let marks = paint(&lay(text, dir, Alignment::Start));
        let sign = whole(&parts(&marks));
        let lines = dotted(&marks);
        if dir == LTR {
            assert!(sign[0] > lines[1].1 && sign[2] <= AT.0 + WIDTH + 0.5);
        } else {
            assert!(sign[2] < lines[0].0 && sign[0] >= AT.0 - 0.5);
        }
    }
    let para = left("ab\u{c}cd");
    let signs = parts(&paint(&para));
    assert_eq!(signs.len(), PILCROW, "one end");
    let baseline = |i: usize| AT.1 + para.lines[i].origin.y + para.lines[i].baseline;
    assert!(whole(&signs)[1] > baseline(0), "on the second line");
}

#[test]
fn a_section_break_takes_the_place_of_the_paragraph_sign() {
    for kind in &BreakKind::ALL[2..] {
        for text in ["", "ab"] {
            let marks = paint_as(&left(text), Some(*kind));
            assert_eq!(named(&marks).map(|n| n.0), Some(*kind));
            assert!(parts(&marks).is_empty(), "no sign beside it");
            let rows: Vec<f32> = dotted(&marks).iter().map(|d| d.2).collect();
            assert_eq!(rows.len(), 4, "two rows on both sides of the name");
            assert!(rows[0] != rows[1], "{rows:?}");
        }
    }
}

/// A break behind a full line still shows, and next to nothing else.
#[test]
fn a_break_without_room_is_a_short_line_into_the_margin() {
    let mut text = String::from("W");
    while left(&format!("{text}W")).lines.len() == 1 {
        text.push('W');
    }
    let para = left(&format!("{text}\u{c}"));
    assert_eq!(para.lines.len(), 1);
    let marks = paint(&para);
    assert_eq!(named(&marks), None);
    let lines = dotted(&marks);
    assert_eq!(lines.len(), 1);
    let ink = letters(&para, &para.lines[0]).end;
    assert!(lines[0].0 > ink - 0.5 && lines[0].1 - lines[0].0 > PX);
    assert!(whole(&parts(&marks))[0] > lines[0].1);
}

/// What a field shows is not what the text holds there.
#[test]
fn a_live_value_is_read_as_it_shows() {
    let mut para = left("ab cd");
    let run = &mut para.lines[0].runs[0];
    run.reads_as = Some(ReadsAs::Live(Arc::new(LiveText {
        text: "a bcd".into(),
        clusters: vec![0, 1, 2, 3, 4],
    })));
    let signs = parts(&paint(&para));
    let second = &para.lines[0].runs[0].glyphs[..2];
    let from = AT.0 + second[0].x_advance;
    assert_eq!(signs.len(), 1 + PILCROW);
    assert!(signs[0][0] >= from && signs[0][2] <= from + second[1].x_advance + 0.5);
    para.lines[0].runs[0].reads_as = Some(ReadsAs::Symbol('•'));
    assert_eq!(parts(&paint(&para)).len(), PILCROW, "a symbol is no space");
}

#[test]
fn marks_on_a_dark_ground_are_pale() {
    let mut para = left("a b");
    para.lines[0].runs[0].attrs.color = [255, 255, 255, 255];
    let marks = paint(&para);
    let colours: Vec<_> = marks
        .iter()
        .map(|m| match m {
            Mark::Path(item) => item.fill.as_ref().and_then(|f| f.as_solid()),
            Mark::Name(..) => None,
        })
        .collect();
    assert_eq!(colours, [Some(PALE), Some(PALE_ON_DARK)]);
}

/// Small text keeps its marks sharp, tiny text has none, and no number breaks
/// the painter.
#[test]
fn small_and_broken_sizes_are_harmless() {
    let mut para = left("a b\tc\u{a0}d\u{2028}e");
    for px in [7.0, 3.0, 0.0, f32::NAN] {
        for line in &mut para.lines {
            for run in &mut line.runs {
                run.attrs.px_size = px;
            }
        }
        let source = Arc::make_mut(para.source.as_mut().expect("a source"));
        source.mark_px = px;
        let marks = paint(&para);
        assert_eq!(parts(&marks).is_empty(), px != 7.0, "{px}");
        if px == 7.0 {
            let dot = parts(&marks)[0];
            assert_eq!(dot.map(f32::fract), [0.0; 4], "on whole pixels");
        }
    }
}
