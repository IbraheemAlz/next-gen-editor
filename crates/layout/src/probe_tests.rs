//! Issue #997 — the width the filler reckons with is the width the line
//! paints ([`crate::probe`]); issues #852 / #959 — the line is in the order
//! its runs say ([`SpanFx::order`]).

use crate::boxes::{ParagraphBox, SpanFx, StyleSpan};
use crate::paragraph::{ParagraphConfig, build_line, layout_paragraph};
use crate::probe::Probe;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use text_pipeline::{
    Alignment, FontStack, LoadedFont, RunOrder, Script, ShapingDirection, break_opportunities,
};

const WORD: &str = "\u{0643}\u{062A}\u{0627}\u{0628}"; // كتاب

/// The editor's stack: Amiri writes Arabic, Liberation Sans the rest.
fn stack() -> FontStack {
    let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
    for (id, bytes) in [
        (
            "liberation",
            &include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf")[..],
        ),
        (
            "amiri",
            &include_bytes!("../../../ts/fonts/Amiri-Regular.ttf")[..],
        ),
    ] {
        let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("font parses");
        faces.insert(id.to_string(), Arc::new(face));
    }
    FontStack::from_faces(faces, "liberation")
        .with_priority(Script::Latin, &["liberation"])
        .with_priority(Script::Common, &["liberation"])
        .with_priority(Script::Arabic, &["amiri"])
}

fn span(range: Range<usize>, order: Option<RunOrder>) -> StyleSpan {
    StyleSpan {
        start: range.start as u32,
        end: range.end as u32,
        px_size: 16.0,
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
        fx: SpanFx {
            order,
            ..Default::default()
        },
    }
}

fn config<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    base_direction: ShapingDirection,
    max_width: f32,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction,
        max_width,
        line_height: 20.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 16.0,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        font_line: None,
        hyphenation: None,
        breaks: Default::default(),
    }
}

/// The pieces between two break opportunities, added up as the filler adds
/// them, against the line they make — for lines from every opportunity on.
#[test]
fn the_pieces_of_a_line_are_as_wide_as_the_line() {
    let fonts = stack();
    let texts = [
        format!("{WORD} - {WORD} \u{2013} {WORD}"),
        format!("{WORD} \u{2714} {WORD} (12) {WORD}: 50% \u{2026} {WORD}"),
        format!("- {WORD} \u{2022} one - two \u{2013} {WORD} !"),
        "- - 12 \u{2013} 34 -".to_owned(),
        format!("word - {WORD} - word \u{2013} 3M {WORD}"),
    ];
    for text in &texts {
        for base in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            for order in [
                None,
                Some(RunOrder::LeftToRight),
                Some(RunOrder::RightToLeft),
            ] {
                let spans = [span(0..text.len(), order)];
                let cfg = config(&fonts, text, &spans, base, 10_000.0);
                let probe = Probe::new(&cfg);
                let ink = text.trim_end().len();
                let mut stops = vec![0];
                stops.extend(break_opportunities(text).into_iter().filter(|&b| b < ink));
                stops.push(ink);
                for from in 0..stops.len() - 1 {
                    let start = stops[from];
                    let sum: f32 = stops[from..]
                        .windows(2)
                        .map(|piece| probe.advance(start, piece[0]..piece[1]))
                        .sum();
                    let line = build_line(&cfg, &probe.bidi, start, ink).width;
                    assert!(
                        (sum - line).abs() < 0.05,
                        "{sum} for a line of {line} px: {:?} {base:?} {order:?}",
                        &text[start..ink]
                    );
                }
            }
        }
    }
}

/// The dash between two Arabic words is drawn in their face, which is wider
/// than the default one's: a line that holds the words and the dash exactly
/// is not broken.
#[test]
fn a_dash_between_arabic_words_fits_where_it_is_painted() {
    let fonts = stack();
    let text = format!("{WORD} - {WORD} - {WORD}");
    let spans = [span(0..text.len(), Some(RunOrder::RightToLeft))];
    let wide = config(&fonts, &text, &spans, ShapingDirection::Rtl, 10_000.0);
    let width = layout_paragraph(wide).lines[0].width;
    for (room, lines) in [(width + 0.1, 1), (width - 0.1, 2)] {
        let cfg = config(&fonts, &text, &spans, ShapingDirection::Rtl, room);
        let para = layout_paragraph(cfg);
        assert_eq!(para.lines.len(), lines, "{room} px");
        for line in &para.lines {
            assert!(line.runs.iter().all(|r| r.font == "amiri"), "{line:?}");
        }
    }
}

/// The visual order of a line's runs, by what they stand for.
fn page(para: &ParagraphBox, text: &str) -> Vec<String> {
    let runs = para.lines[0].runs.iter();
    runs.map(|r| {
        text[r.source_range.start as usize..r.source_range.end as usize].replace(WORD, "@")
    })
    .collect()
}

/// Issue #959 — the colon between an Arabic and an English word stands where
/// its run says: in the unmarked run of the English word to the right of the
/// Arabic one, in the marked run of the Arabic word to its left.
#[test]
fn a_line_is_ordered_by_its_runs() {
    let fonts = stack();
    let text = format!("one {WORD}: two");
    let word = 4..4 + WORD.len();
    let lay = |marked: Range<usize>, width: f32| {
        let spans = [
            span(0..marked.start, Some(RunOrder::LeftToRight)),
            span(marked.clone(), Some(RunOrder::RightToLeft)),
            span(marked.end..text.len(), Some(RunOrder::LeftToRight)),
        ];
        let cfg = config(&fonts, &text, &spans, ShapingDirection::Ltr, width);
        layout_paragraph(cfg)
    };
    let outside = lay(word.clone(), 10_000.0);
    assert_eq!(page(&outside, &text), ["one ", "@", ": two"]);
    let inside = lay(word.start..word.end + 1, 10_000.0);
    assert_eq!(page(&inside, &text).concat(), "one @: two");
    let colon = |para: &ParagraphBox| {
        let mut pen = 0.0;
        let mut at = Vec::new();
        for run in &para.lines[0].runs {
            for glyph in &run.glyphs {
                at.push(((run.source_range.start + glyph.cluster) as usize, pen));
                pen += glyph.x_advance;
            }
        }
        let x = |byte: usize| at.iter().find(|(b, _)| *b == byte).unwrap().1;
        x(word.end) < x(word.start)
    };
    assert!(!colon(&outside), "behind the word, on its right");
    assert!(colon(&inside), "in the word's run, on its left");
}
