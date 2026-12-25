//! Issue #603 — what justification stretches, measured in Word's page
//! rendering: only U+0020, and a line that Shift+Enter ends is filled like
//! a line that wrapped unless `<w:doNotExpandShiftReturn/>` says otherwise.

use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph, layout_paragraph_fragment};
use crate::tabs::{DEFAULT_TAB_GRID_PT, TabKind};
use crate::{BreakRules, WrapCutout, layout_paragraph_wrapped};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const PX: f32 = 10.0;
const WIDTH: f32 = 300.0;

fn face(id: &str, bytes: &[u8]) -> Arc<LoadedFont> {
    Arc::new(LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
}

fn stack() -> FontStack {
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let naskh = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let faces = HashMap::from([
        ("latin".to_string(), face("latin", latin)),
        ("naskh".to_string(), face("naskh", naskh)),
    ]);
    FontStack::from_faces(faces, "latin")
}

fn cfg<'a>(
    text: &'a str,
    fonts: &'a FontStack,
    spans: &'a [StyleSpan],
    dir: ShapingDirection,
    breaks: BreakRules<'a>,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: dir,
        max_width: WIDTH,
        line_height: 14.0,
        line_height_exact: false,
        alignment: Alignment::Justify,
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
    }
}

fn spans(text: &str) -> [StyleSpan; 1] {
    [StyleSpan {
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
    }]
}

fn lay(text: &str, dir: ShapingDirection, breaks: BreakRules) -> ParagraphBox {
    layout_paragraph(cfg(text, &stack(), &spans(text), dir, breaks))
}

const KEEP: BreakRules = BreakRules {
    expand_soft_break: false,
    squeeze_spaces: true,
    clearing: &[],
    guides: &[],
};

/// The advances of every glyph of `line` that stands for `ch`.
fn advances(line: &LineBox, text: &str, ch: char) -> Vec<f32> {
    line.runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(move |g| (r, g)))
        .filter(|(r, g)| text[(r.source_range.start + g.cluster) as usize..].starts_with(ch))
        .map(|(_, g)| g.x_advance)
        .collect()
}

/// A line's glyphs and widths, comparable.
fn shape(line: &LineBox) -> String {
    format!("{line:?}")
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.05, "{what}: {a} vs {b}");
}

/// Every white space but U+0020 keeps the width it was typed for; the
/// U+0020s of the same line take all the room.
#[test]
fn only_the_ordinary_space_is_stretched() {
    let ltr = ShapingDirection::Ltr;
    for fixed in ['\u{A0}', '\u{2003}', '\u{3000}', '\u{202F}', '\u{2009}'] {
        let text = format!("one{fixed}two three\u{2028}end");
        let ragged = lay(&text, ltr, KEEP);
        let full = lay(&text, ltr, BreakRules::default());
        let (before, after) = (&ragged.lines[0], &full.lines[0]);
        close(after.width, WIDTH, "the line fills its width");
        assert_eq!(
            advances(before, &text, fixed),
            advances(after, &text, fixed),
            "U+{:04X} keeps its width",
            fixed as u32
        );
        close(
            advances(after, &text, ' ')[0] - advances(before, &text, ' ')[0],
            WIDTH - before.width,
            "the U+0020 takes the room",
        );
    }
}

/// A line that holds only no-break spaces is not stretched at all.
#[test]
fn a_line_of_no_break_spaces_keeps_its_width() {
    let text = "one\u{A0}two\u{A0}three\u{2028}end";
    let ltr = ShapingDirection::Ltr;
    let ragged = lay(text, ltr, KEEP);
    let full = lay(text, ltr, BreakRules::default());
    assert_eq!(shape(&ragged.lines[0]), shape(&full.lines[0]));
}

/// A wrapped line: its trailing space hangs and takes no share, an em space
/// inside it none either.
#[test]
fn a_wrapped_line_stretches_its_inner_ordinary_spaces() {
    let word = "abcdefgh";
    let text = format!("{word}\u{2003}{word} {word} {word} {word} {word} {word} {word}");
    let para = lay(&text, ShapingDirection::Ltr, KEEP);
    let line = &para.lines[0];
    let spaces = advances(line, &text, ' ');
    let natural = *spaces.last().expect("a trailing space");
    let (inner, _) = spaces.split_at(spaces.len() - 1);
    assert!(inner.len() > 1 && inner.iter().all(|w| *w > natural + 0.5));
    close(line.width - natural, WIDTH, "the ink fills the line");
    close(
        advances(line, &text, '\u{2003}')[0],
        PX,
        "an em space is an em",
    );
}

/// The break character decides, not the line's length: U+2028 and `<w:cr/>`
/// stretch their line, the paragraph's last line and a line in front of a
/// page break stay ragged, and so does every one of them under the switch.
#[test]
fn a_soft_break_fills_its_line_unless_the_document_forbids_it() {
    let ltr = ShapingDirection::Ltr;
    for (brk, filled) in [('\u{2028}', true), ('\r', true), ('\u{C}', false)] {
        let text = format!("one two three{brk}four five");
        let full = lay(&text, ltr, BreakRules::default());
        let ragged = lay(&text, ltr, KEEP);
        assert_eq!(full.lines.len(), 2);
        assert_eq!(shape(&full.lines[1]), shape(&ragged.lines[1]), "the end");
        let changed = shape(&full.lines[0]) != shape(&ragged.lines[0]);
        assert_eq!(changed, filled, "{brk:?}");
        if filled {
            close(full.lines[0].width, WIDTH, "filled");
        }
    }
    /* Blanks typed in front of the break hang behind the filled ink. */
    let text = "one two  \u{2028}end";
    let line = &lay(text, ltr, BreakRules::default()).lines[0];
    let blanks: f32 = advances(line, text, ' ').iter().skip(1).sum();
    close(line.width - blanks, WIDTH, "the ink fills the line");
    /* A doubled break leaves its blank line alone. */
    let blank = lay("one two\u{2028}\u{2028}end", ltr, BreakRules::default());
    assert_eq!(blank.lines[1].width, 0.0);
}

/// An Arabic line in front of a soft break is filled at its spaces: no
/// Kashida grows over the empty part of the line, and one word stays as it
/// is.
#[test]
fn an_arabic_line_before_a_soft_break_grows_no_kashida() {
    let rtl = ShapingDirection::Rtl;
    let text = "\u{643}\u{62A}\u{627}\u{628} \u{62C}\u{62F}\u{64A}\u{62F}\u{2028}\u{646}\u{635}";
    let line = &lay(text, rtl, BreakRules::default()).lines[0];
    close(line.width, WIDTH, "filled");
    close(line.origin.x, 0.0, "from margin to margin");
    let glyphs = |l: &LineBox| l.runs.iter().map(|r| r.glyphs.len()).sum::<usize>();
    let ragged = &lay(text, rtl, KEEP).lines[0];
    assert_eq!(glyphs(line), glyphs(ragged), "no stroke is added");
    let word = "\u{643}\u{62A}\u{627}\u{628}\u{2028}\u{646}\u{635}";
    assert_eq!(
        shape(&lay(word, rtl, BreakRules::default()).lines[0]),
        shape(&lay(word, rtl, KEEP).lines[0])
    );
}

/// The float-wrap composer and a re-laid fragment follow the same rule.
#[test]
fn the_wrap_composer_and_a_fragment_fill_a_soft_broken_line_too() {
    let text = "one two three\u{2028}four five six\u{2028}end";
    let (fonts, spans) = (stack(), spans(text));
    let cut = WrapCutout {
        x0: 200.0,
        x1: WIDTH,
        y0: 0.0,
        y1: 10.0,
    };
    let with = |breaks| {
        let c = cfg(text, &fonts, &spans, ShapingDirection::Ltr, breaks);
        layout_paragraph_wrapped(c, &[cut]).paragraph
    };
    let full = with(BreakRules::default());
    close(full.lines[0].width, 200.0, "beside the float");
    close(full.lines[1].width, WIDTH, "below it");
    assert!(with(KEEP).lines[1].width < 100.0);

    let from = text.find("four").expect("second line");
    let c = cfg(
        text,
        &fonts,
        &spans,
        ShapingDirection::Ltr,
        BreakRules::default(),
    );
    let part = layout_paragraph_fragment(c, from..text.len());
    close(part.lines[0].width, WIDTH, "the fragment's first line");
}

/// Shift+Enter behind a tab: the spaces behind a plain tab take the room,
/// text at a right tab stays at its stop, and a line whose tab is the last
/// thing on it keeps its words where they are (issue #808).
#[test]
fn a_soft_break_behind_a_tab_stretches_only_the_text_behind_it() {
    let ltr = ShapingDirection::Ltr;
    let lay = |text: &str, stops: &[(f32, TabKind)], breaks: BreakRules| {
        let stops: Vec<_> = stops.iter().map(|&(at, kind)| (at, kind, None)).collect();
        let (fonts, spans) = (stack(), spans(text));
        let mut cfg = cfg(text, &fonts, &spans, ltr, breaks);
        cfg.tab_stops_px = &stops;
        layout_paragraph(cfg).lines[0].clone()
    };
    let on = BreakRules::default();

    let text = "a b\tc d\u{2028}end";
    let plain = [(100.0, TabKind::Left)];
    let (before, after) = (lay(text, &plain, KEEP), lay(text, &plain, on));
    close(after.width, WIDTH, "the line fills its width");
    let (before, after) = (advances(&before, text, ' '), advances(&after, text, ' '));
    assert_eq!(before[0], after[0], "in front of the tab");
    assert!(after[1] > before[1] + 100.0, "{before:?} {after:?}");

    let right = [(200.0, TabKind::Right)];
    let same = |text: &str, stops: &[(f32, TabKind)]| {
        assert_eq!(
            shape(&lay(text, stops, KEEP)),
            shape(&lay(text, stops, on)),
            "{text:?}"
        );
    };
    same(text, &right);
    same("a b c\t\u{2028}end", &plain);
}

/// Issue #1241 — a space gives up a quarter of its width at most. A box around
/// text that begins with a blank has its room in front of that blank: it is no
/// width of a space, and none of the others in that text.
#[test]
fn a_line_squeezes_its_spaces_and_not_the_room_of_a_box() {
    let latin = "one two six ten one two six ten one two six ten one two six ten";
    let arabic = "من عام في كل من عام في كل من عام في كل من عام في كل من عام في كل";
    let fonts = stack();
    let line = engine::BorderStroke {
        size_eighth_pt: 4,
        space_pt: Some(8),
        ..Default::default()
    };
    for (text, dir) in [
        (latin, ShapingDirection::Ltr),
        (arabic, ShapingDirection::Rtl),
    ] {
        let [plain] = spans(text);
        let begin = text.find(' ').expect("a blank") as u32;
        let mut boxed = plain.clone();
        boxed.start = begin;
        boxed.fx.letters.border = crate::letter_paint::TextBorder::of(&line, 1.0);
        let runs = [
            StyleSpan {
                end: begin,
                ..plain
            },
            boxed,
        ];
        let (mut least, mut lines) = (f32::MAX, 0);
        for width in 60..300 {
            let para = layout_paragraph(ParagraphConfig {
                max_width: width as f32,
                ..cfg(text, &fonts, &runs, dir, BreakRules::default())
            });
            lines += para.lines.len();
            for line in &para.lines {
                least = advances(line, text, ' ').into_iter().fold(least, f32::min);
            }
        }
        let face = fonts.face(if text == latin { "latin" } else { "naskh" });
        let blank = face.expect("font").glyph_metrics(' ', PX).expect("a blank");
        let share = least / blank.advance_width;
        assert!(lines > 500 && share < 0.8, "some are squeezed: {share}");
        assert!(share > 0.749, "by a quarter at most: {share}");
    }
}
