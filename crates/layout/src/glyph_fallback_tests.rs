//! Issue #861 — text no loaded face draws is visible, one glyph per
//! grapheme cluster, and nothing else about the paragraph moves.

use super::*;
use crate::boxes::{ParagraphBox, StyleSpan, VisualRun};
use crate::paragraph::{FontLinePitch, ParagraphConfig, layout_paragraph, measure_text};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, Script};

const PX: f32 = 20.0;
const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
const AMIRI: &[u8] = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
const NASKH: &[u8] = include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf");

/// An emoji family: one grapheme cluster of three people and two joiners.
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

fn stack(faces: &[(&str, &[u8])]) -> FontStack {
    let map: HashMap<String, Arc<LoadedFont>> = faces
        .iter()
        .map(|(id, bytes)| {
            let face = LoadedFont::parse((*id).to_string(), bytes.to_vec()).expect("font");
            ((*id).to_string(), Arc::new(face))
        })
        .collect();
    FontStack::from_faces(map, faces[0].0)
        .with_priority(Script::Latin, &["liberation"])
        .with_priority(Script::Arabic, &["amiri", "noto-naskh"])
        .with_priority(Script::Common, &["liberation"])
}

fn editor_stack() -> FontStack {
    stack(&[("liberation", LIBERATION), ("amiri", AMIRI)])
}

fn span(len: usize, caps: bool) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: len as u32,
        px_size: PX,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: None,
        caps_transform: caps,
        baseline_shift_px: 0.0,
        cs: None,
    }
}

struct Lay<'a> {
    fonts: &'a FontStack,
    direction: ShapingDirection,
    max_width: f32,
    caps: bool,
}

impl<'a> Lay<'a> {
    fn new(fonts: &'a FontStack) -> Self {
        Self {
            fonts,
            direction: ShapingDirection::Ltr,
            max_width: 10_000.0,
            caps: false,
        }
    }

    fn rtl(mut self) -> Self {
        self.direction = ShapingDirection::Rtl;
        self
    }

    fn lay(&self, text: &str) -> ParagraphBox {
        let spans = [span(text.len(), self.caps)];
        let para = layout_paragraph(ParagraphConfig {
            text,
            fonts: self.fonts,
            inline_objects: &[],
            spans: &spans,
            base_direction: self.direction,
            max_width: self.max_width,
            line_height: 14.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: PX,
            tab_stops_px: &[],
            hyphenation: None,
            font_line: Some(FontLinePitch {
                multiple: 1.0,
                at_least: 0.0,
                empty: (0.0, 0.0),
            }),
        });
        /* The width probe agrees with the line on every fixture here. */
        if para.lines.len() == 1 {
            let measured = measure_text(self.fonts, text, 0, &spans, self.direction, &[]);
            assert!(
                (measured - para.lines[0].width).abs() < 0.01,
                "probe {measured} vs line {} for {text:?}",
                para.lines[0].width
            );
        }
        para
    }
}

/// `(face, source bytes, glyph ids)` of a line's runs, visual order.
fn runs(para: &ParagraphBox) -> Vec<(&str, Range<u32>, Vec<u16>)> {
    para.lines[0]
        .runs
        .iter()
        .map(|r| {
            (
                r.font.as_str(),
                r.source_range.clone(),
                r.glyphs.iter().map(|g| g.id).collect(),
            )
        })
        .collect()
}

fn glyph(fonts: &FontStack, id: &str, c: char) -> u16 {
    fonts.face(id).unwrap().glyph_id(c).expect("glyph")
}

fn stand_in(fonts: &FontStack) -> u16 {
    glyph(fonts, "liberation", UNKNOWN_SYMBOL)
}

fn run_at(para: &ParagraphBox, start: u32) -> &VisualRun {
    para.lines[0]
        .runs
        .iter()
        .find(|r| r.source_range.start == start)
        .expect("run")
}

/// Acceptance (#861 item 1): a check mark between letters paints a box of
/// its own, as wide as the box glyph; the letters keep their glyphs and
/// their positions around it.
#[test]
fn a_character_no_face_draws_paints_the_stand_in() {
    let fonts = editor_stack();
    let para = Lay::new(&fonts).lay("a\u{2714}b");
    assert_eq!(
        runs(&para),
        vec![
            ("liberation", 0..1, vec![glyph(&fonts, "liberation", 'a')]),
            ("liberation", 1..4, vec![stand_in(&fonts)]),
            ("liberation", 4..5, vec![glyph(&fonts, "liberation", 'b')]),
        ]
    );
    let plain = Lay::new(&fonts).lay("a\u{25A1}b");
    assert!((para.lines[0].width - plain.lines[0].width).abs() < 0.01);
    assert_eq!(para.lines[0].height, plain.lines[0].height);
}

/// Han, Thai, a private-use code and an emoji: every one of them is seen,
/// one box each, each its own caret stop.
#[test]
fn every_script_without_a_face_is_visible() {
    let fonts = editor_stack();
    for (text, clusters) in [
        ("\u{4E2D}\u{6587}", vec![0, 3]),
        /* Two consonants, the first with a vowel sign above. */
        ("\u{0E01}\u{0E34}\u{0E02}", vec![0, 6]),
        ("\u{F0B7}", vec![0]),
        ("\u{1F600}\u{1F680}", vec![0, 4]),
    ] {
        let para = Lay::new(&fonts).lay(text);
        let line = &para.lines[0];
        assert_eq!(line.runs.len(), 1, "{text:?}");
        let run = &line.runs[0];
        assert_eq!(run.source_range, 0..text.len() as u32);
        assert_eq!(
            run.glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
            clusters,
            "{text:?}"
        );
        assert!(
            run.glyphs
                .iter()
                .all(|g| g.id == stand_in(&fonts) && g.x_advance > 0.0 && !g.synthetic)
        );
        assert_eq!(run.reads_as, None, "the text stays the source's");
    }
}

/// An emoji sequence is ONE box: a family, a skin tone, a flag, an emoji
/// with a presentation selector.
#[test]
fn a_sequence_is_one_stand_in() {
    let fonts = editor_stack();
    for sequence in [
        FAMILY,
        "\u{1F44D}\u{1F3FD}",
        "\u{1F1F8}\u{1F1E6}",
        "\u{2764}\u{FE0F}",
        "\u{2764}\u{FE0F}\u{200D}\u{1F525}",
    ] {
        let text = format!("x{sequence}y");
        let para = Lay::new(&fonts).lay(&text);
        let run = run_at(&para, 1);
        assert_eq!(run.source_range, 1..1 + sequence.len() as u32);
        assert_eq!(
            run.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
            vec![stand_in(&fonts)],
            "{sequence:?}"
        );
        assert_eq!(para.lines[0].runs.len(), 3);
    }
}

/// Characters that are never meant to be seen get no box, whatever the
/// face thinks of them.
#[test]
fn invisible_characters_get_no_stand_in() {
    let fonts = editor_stack();
    let boxes = |text: &str| {
        Lay::new(&fonts)
            .lay(text)
            .lines
            .iter()
            .flat_map(|l| &l.runs)
            .flat_map(|r| &r.glyphs)
            .filter(|g| g.id == stand_in(&fonts))
            .count()
    };
    for c in [
        '\u{00AD}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{202A}',
        '\u{202C}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{FE0E}', '\u{FE0F}', '\u{FEFF}',
        '\u{FFFC}', '\u{000C}', '\u{2003}', '\u{3000}',
    ] {
        assert_eq!(boxes(&format!("a{c}b")), 0, "U+{:04X}", c as u32);
        assert_eq!(boxes(&c.to_string()), 0, "alone U+{:04X}", c as u32);
        /* Beside a real gap they add no second box. */
        assert_eq!(boxes(&format!("\u{4E2D}{c}b")), 1, "U+{:04X}", c as u32);
    }
}

/// The face draws the letter but not its mark: the letter stays, the mark
/// is a box after it — never the other way round.
#[test]
fn a_letter_keeps_its_glyph_when_only_its_mark_is_missing() {
    let fonts = editor_stack();
    let mark = '\u{20E3}';
    assert!(!fonts.face("liberation").unwrap().covers(mark));
    let para = Lay::new(&fonts).lay("1\u{20E3}2");
    assert_eq!(
        runs(&para),
        vec![
            ("liberation", 0..1, vec![glyph(&fonts, "liberation", '1')]),
            ("liberation", 1..4, vec![stand_in(&fonts)]),
            ("liberation", 4..5, vec![glyph(&fonts, "liberation", '2')]),
        ]
    );
}

/// In an Arabic run the box comes from the Latin default (Amiri has none),
/// sits between its neighbours in right-to-left order, and the letters
/// around it keep the glyphs they had; the line stays as tall as Amiri
/// makes it.
#[test]
fn an_arabic_run_borrows_the_stand_in_and_keeps_its_line_height() {
    let fonts = editor_stack();
    assert!(!fonts.face("amiri").unwrap().covers(UNKNOWN_SYMBOL));
    /* beh, check mark, teh: a symbol ends the word, so both are isolated. */
    let text = "\u{0628}\u{2714}\u{062A}";
    let para = Lay::new(&fonts).rtl().lay(text);
    let got = runs(&para);
    assert_eq!(
        got.iter()
            .map(|(f, r, _)| (*f, r.clone()))
            .collect::<Vec<_>>(),
        vec![("amiri", 5..7), ("liberation", 2..5), ("amiri", 0..2)],
        "visual order"
    );
    assert_eq!(got[1].2, vec![stand_in(&fonts)]);
    let boxed = run_at(&para, 2);
    assert_eq!(boxed.metrics_font.as_deref(), Some("amiri"));
    assert_eq!(run_at(&para, 0).metrics_font, None);
    let plain = Lay::new(&fonts).rtl().lay("\u{0628} \u{062A}");
    assert_eq!(got[2].2, runs(&plain)[0].2[runs(&plain)[0].2.len() - 1..]);
    assert_eq!(para.lines[0].height, plain.lines[0].height);
    assert_eq!(para.lines[0].baseline, plain.lines[0].baseline);
}

/// Two boxes in a right-to-left run: visual order, so the second character
/// is on the left.
#[test]
fn stand_ins_of_a_right_to_left_run_are_in_visual_order() {
    let fonts = editor_stack();
    /* N'Ko letters: right-to-left, no shipped face. */
    let para = Lay::new(&fonts).rtl().lay("\u{07CA}\u{07CB}");
    let run = &para.lines[0].runs[0];
    assert_eq!(
        run.glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
        vec![2, 0]
    );
}

/// `<w:caps/>`: coverage is asked of the capital that is drawn.
#[test]
fn caps_ask_for_the_capital() {
    let fonts = editor_stack();
    let lay = Lay {
        caps: true,
        ..Lay::new(&fonts)
    };
    let para = lay.lay("a\u{2714}\u{00DF}");
    assert_eq!(
        runs(&para),
        vec![
            ("liberation", 0..1, vec![glyph(&fonts, "liberation", 'A')]),
            ("liberation", 1..4, vec![stand_in(&fonts)]),
            (
                "liberation",
                4..6,
                vec![glyph(&fonts, "liberation", 'S'); 2]
            ),
        ]
    );
}

/// Unbroken text of boxes still wraps inside its column: the breaker
/// measures them.
#[test]
fn stand_ins_wrap_like_text() {
    let fonts = editor_stack();
    let text = "\u{4E2D}".repeat(40);
    let lay = Lay {
        max_width: 100.0,
        ..Lay::new(&fonts)
    };
    let para = lay.lay(&text);
    assert!(para.lines.len() > 4, "{} lines", para.lines.len());
    for line in &para.lines {
        assert!(line.width <= 100.0, "{}", line.width);
    }
    let glyphs: usize = para
        .lines
        .iter()
        .flat_map(|l| &l.runs)
        .map(|r| r.glyphs.len())
        .sum();
    assert_eq!(glyphs, 40);
}

/// A stack that holds the box in no face keeps the `.notdef` (nothing
/// better exists); the text is untouched.
#[test]
fn a_stack_without_the_stand_in_is_left_alone() {
    let fonts = stack(&[("noto-naskh", NASKH)]);
    let para = Lay::new(&fonts).rtl().lay("\u{0628}\u{2714}");
    let ids: Vec<u16> = para.lines[0]
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.id))
        .collect();
    assert!(ids.contains(&0));
}

/// A paragraph every character of which the face draws is laid out exactly
/// as before: one run, no cut.
#[test]
fn covered_text_is_one_run() {
    let fonts = editor_stack();
    for text in [
        "Hello, world 123 \u{2192} \u{2022}",
        "e\u{0301}le\u{0300}ve",
    ] {
        let para = Lay::new(&fonts).lay(text);
        assert_eq!(para.lines[0].runs.len(), 1, "{text:?}");
        assert_eq!(para.lines[0].runs[0].metrics_font, None);
    }
}
