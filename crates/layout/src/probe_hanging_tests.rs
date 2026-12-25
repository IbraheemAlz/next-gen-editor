//! Issue #704 — a line may end behind a hyphen or a U+200B, and where it does
//! not the text goes on in one piece: a kerned pair, two Arabic letters that
//! join. The filler gives a line as much as fits, by the width it is painted
//! with; behind a space too (issue #108).

use crate::layout_paragraph;
use crate::paragraph::arabic_shaping_tests::{config, span};
use crate::paragraph::{ParagraphConfig, trailing_white_space};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

fn face(id: &str, bytes: &[u8]) -> FontStack {
    let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
    FontStack::from_faces(HashMap::from([(id.to_string(), Arc::new(font))]), id)
}

/// The end of each line of `text` in a column of `width`, and how wide the
/// line is painted, without the space it ends with.
fn lines(fonts: &FontStack, text: &str, dir: ShapingDirection, width: f32) -> Vec<(usize, f32)> {
    let spans = [span(0, text.len())];
    let para = layout_paragraph(ParagraphConfig {
        base_direction: dir,
        ..config(fonts, text, &spans, Alignment::Start, width)
    });
    let of = |line: &crate::LineBox| {
        let end = line.runs.iter().map(|r| r.source_range.end).max();
        let ink = line.width - trailing_white_space(line, text).1;
        (end.expect("a line of text") as usize, ink)
    };
    para.lines.iter().map(of).collect()
}

/// `words`, twelve times over, with a place to break behind each `mark`: at
/// every width each line holds what fits, and no more would.
fn lines_are_full(fonts: &FontStack, words: &str, mark: char, dir: ShapingDirection) {
    let text = words.repeat(12);
    let ends: Vec<usize> = text
        .match_indices(mark)
        .map(|(at, m)| at + m.len())
        .collect();
    for width in (120..500).step_by(7).map(|w| w as f32) {
        let mut start = 0;
        for (end, painted) in lines(fonts, &text, dir, width) {
            assert!(
                painted <= width + 0.02,
                "{painted} in {width}: {start}..{end}"
            );
            if let Some(next) = ends.iter().find(|&&next| next > end) {
                let more = lines(fonts, &text[start..*next], dir, 1e5)[0].1;
                assert!(more > width, "{more} fits in {width}: {start}..{next}");
            }
            start = end;
        }
        assert_eq!(start, text.len());
    }
}

/// Caladea draws a T behind a hyphen a tenth of an em nearer.
#[test]
fn a_pair_kerned_across_a_hyphen_counts_as_it_is_painted() {
    let bytes = include_bytes!("../../../ts/public/fonts/Caladea-Regular.ttf");
    let fonts = face("caladea", bytes);
    lines_are_full(&fonts, "To-Vo-Ya-", '-', ShapingDirection::Ltr);
}

/// A U+200B keeps no letters apart: they join across it where the line goes on.
#[test]
fn arabic_letters_that_join_across_a_break_count_as_they_are_painted() {
    let bytes = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let fonts = face("amiri", bytes);
    let words = "مع\u{200B}جم\u{200B}حس\u{200B}";
    lines_are_full(&fonts, words, '\u{200B}', ShapingDirection::Rtl);
}

/// Amiri moves a kaf a quarter of an em under the teh marbuta in front of it,
/// across the space; Word fills its lines by that (`word_line_ends_arabic`).
#[test]
fn a_pair_kerned_across_a_space_counts_as_it_is_painted() {
    let bytes = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let fonts = face("amiri", bytes);
    let whole = |text: &str| lines(&fonts, text, ShapingDirection::Rtl, 1e5)[0].1;
    let apart = whole("تغطية") + whole("كافية") + whole("ا ا") - 2.0 * whole("ا");
    assert!(whole("تغطية كافية") < apart - 2.0);
    lines_are_full(&fonts, "تغطية كافية ", ' ', ShapingDirection::Rtl);
}
