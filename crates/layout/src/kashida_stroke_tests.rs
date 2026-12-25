//! Issue #1159 — the Kashida strokes of a line are bounded, whatever its text
//! asks for, and put in at once.

use super::arabic_shaping_tests::{config, span, stack};
use super::*;
use crate::kashida::MAX_LINE_STROKES;

/// The strokes of `line`.
fn strokes(line: &LineBox) -> usize {
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.filter(|g| g.synthetic).count()
}

/// `words` in letters of `px`, `scale` of their width, and behind them one word
/// that takes a line of its own: the first line is drawn out.
fn first_line(words: &str, px: f32, scale: f32, width: f32) -> (LineBox, Option<DegradeReason>) {
    let fonts = stack("amiri");
    let text = format!("{words} \u{0645}\u{0645}\u{0645}\u{0645}");
    let mut small = span(0, words.len() + 1);
    small.px_size = px;
    small.fx.x_scale = scale;
    let mut big = span(words.len() + 1, text.len());
    big.px_size = width;
    let spans = [small, big];
    let cfg = config(&fonts, &text, &spans, Alignment::LowKashida, width);
    let laid = layout_paragraph_wrapped(cfg, &[]);
    assert!(laid.paragraph.lines.len() > 1, "{px} {scale}");
    (laid.paragraph.lines[0].clone(), laid.degraded)
}

#[test]
fn a_line_at_one_percent_keeps_its_white_room() {
    for (px, scale) in [(1.0, 0.01), (12.0, 0.01), (1.0, 0.2)] {
        let (line, told) = first_line("\u{0628}\u{0628}", px, scale, 624.0);
        assert_eq!(strokes(&line), 0, "{px} {scale}");
        assert_eq!(told, Some(DegradeReason::KashidaCapped), "{px} {scale}");
        let (_, hang) = trailing_white_space(&line, "\u{0628}\u{0628} ");
        let ink = line.width - hang;
        assert!((ink - 624.0).abs() < 0.1, "{ink}: the whole width");
    }
}

/// The strokes of a whole line are counted, not those of a word.
#[test]
fn all_words_of_a_line_share_the_strokes() {
    let words = "\u{0628}\u{0628} ".repeat(3_000);
    let (line, told) = first_line(words.trim_end(), 4.0, 0.03, 2_112.0);
    assert!((1..=MAX_LINE_STROKES).contains(&strokes(&line)));
    assert_eq!(told, Some(DegradeReason::KashidaCapped));
}

/// An A4 page on its side, filled from margin to margin in 8 pt letters.
#[test]
fn text_people_read_gets_every_stroke() {
    let (line, told) = first_line("\u{0628}\u{0628}", 8.0, 1.0, 698.0);
    assert!(strokes(&line) > 300, "{}", strokes(&line));
    assert_eq!(told, None);
}
