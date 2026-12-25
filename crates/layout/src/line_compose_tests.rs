//! The greedy line composer's breaking and per-line BiDi, end to end
//! through [`layout_paragraph`]:
//!
//! * issue #706 — UAX #9 levels are resolved over the PARAGRAPH (X1-I2)
//!   and only reordered per line (L1-L2): a line's visual order does not
//!   depend on where the paragraph wrapped;
//! * issue #676 — text after a class-B character (U+2029 / U+0085) on a
//!   line is laid out like the rest of the line;
//! * issue #702 — white space at the end of a wrapped line hangs: it takes
//!   no part in the fit test, the alignment width or justification;
//! * issue #703 — a forced break inside an over-long word lands on a
//!   grapheme-cluster boundary outside any shaped ligature, and the words
//!   after it break at their ordinary opportunities again.

use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const PX: f32 = 10.0;

fn face(id: &str, bytes: &[u8]) -> Arc<LoadedFont> {
    Arc::new(LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
}

fn stack() -> FontStack {
    let mut faces = HashMap::new();
    faces.insert(
        "latin".to_string(),
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
    );
    faces.insert(
        "naskh".to_string(),
        face(
            "naskh",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    );
    FontStack::from_faces(faces, "latin")
}

fn span(len: usize) -> StyleSpan {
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
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

fn lay(
    fonts: &FontStack,
    text: &str,
    max_width: f32,
    dir: ShapingDirection,
    alignment: Alignment,
) -> ParagraphBox {
    layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans: &[span(text.len())],
        base_direction: dir,
        max_width,
        line_height: 14.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: Default::default(),
        font_line: None,
    })
}

/// Natural one-line width of `text` laid out in the paragraph direction.
fn natural(fonts: &FontStack, text: &str, dir: ShapingDirection) -> f32 {
    let para = lay(fonts, text, 1.0e6, dir, Alignment::Start);
    assert_eq!(para.lines.len(), 1, "{text:?} is one line");
    para.lines[0].width
}

/// Byte range of line `i` (runs, or the bare start of a runless line).
fn line_range(para: &ParagraphBox, i: usize) -> (usize, usize) {
    let l = &para.lines[i];
    let start = l.source_start as usize;
    let end = l
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    (start, end)
}

fn line_texts<'a>(text: &'a str, para: &ParagraphBox) -> Vec<&'a str> {
    (0..para.lines.len())
        .map(|i| {
            let (s, e) = line_range(para, i);
            &text[s..e]
        })
        .collect()
}

/// The source text of each run of line `i`, in VISUAL order.
fn visual_pieces<'a>(text: &'a str, para: &ParagraphBox, i: usize) -> Vec<&'a str> {
    para.lines[i]
        .runs
        .iter()
        .map(|r| &text[r.source_range.start as usize..r.source_range.end as usize])
        .collect()
}

fn is_hanging(c: char) -> bool {
    c == ' '
}

/// Physical `(left, right)` extent of a line's INK — every glyph except
/// the white space it ends with — in paragraph-box px.
fn ink_extent(line: &LineBox, text: &str) -> (f32, f32) {
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    let ink_end = start + text[start..end].trim_end_matches(is_hanging).len();
    let mut pen = line.origin.x;
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            if at < ink_end {
                lo = lo.min(pen);
                hi = hi.max(pen + g.x_advance);
            }
            pen += g.x_advance;
        }
    }
    (lo, hi)
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.05, "{what}: {a} vs {b}");
}

/* ---------------- issue #706: paragraph levels, line reorder ---------- */

/// UAX #9 W2: a European number after an Arabic letter is an Arabic number
/// — also when a line break (here a U+2028 soft break) separates them. The
/// two numbers and the space between them form one right-to-left sequence,
/// so on the second line `456` is drawn LEFT of `123`.
#[test]
fn numbers_after_arabic_keep_their_paragraph_level_across_a_soft_break() {
    let fonts = stack();
    let text = "abc عربي\u{2028}123 456 xyz";
    let para = lay(&fonts, text, 1.0e6, ShapingDirection::Ltr, Alignment::Start);
    assert_eq!(para.lines.len(), 2);
    let pieces = visual_pieces(text, &para, 1);
    let at = |needle: &str| {
        pieces
            .iter()
            .position(|p| p.contains(needle))
            .unwrap_or_else(|| panic!("{needle} in {pieces:?}"))
    };
    assert!(at("456") < at("123"), "visual order {pieces:?}");
    assert!(at("123") < at("xyz"), "visual order {pieces:?}");
}

/// The same paragraph wrapped by WIDTH: the second line's visual order is
/// the paragraph's, whatever the wrap position.
#[test]
fn numbers_after_arabic_keep_their_paragraph_level_across_a_wrap() {
    let fonts = stack();
    let text = "abcdefgh عربي 123 456 xyz";
    let first = natural(&fonts, "abcdefgh عربي ", ShapingDirection::Ltr);
    let more = natural(&fonts, "abcdefgh عربي 123", ShapingDirection::Ltr);
    assert!(natural(&fonts, "123 456 xyz", ShapingDirection::Ltr) < first);
    let para = lay(
        &fonts,
        text,
        (first + more) / 2.0,
        ShapingDirection::Ltr,
        Alignment::Start,
    );
    assert_eq!(line_texts(text, &para), ["abcdefgh عربي ", "123 456 xyz"]);
    let pieces = visual_pieces(text, &para, 1);
    let at = |needle: &str| pieces.iter().position(|p| p.contains(needle)).unwrap();
    assert!(at("456") < at("123"), "visual order {pieces:?}");
}

/// An RLE embedding opened on the first line still holds on the second:
/// the Latin words inside it read right to left there too.
#[test]
fn an_embedding_opened_on_an_earlier_line_holds_on_the_next() {
    let fonts = stack();
    let text = "x \u{202E}abc\u{2028}def ghi\u{202C} y";
    let para = lay(&fonts, text, 1.0e6, ShapingDirection::Ltr, Alignment::Start);
    assert_eq!(para.lines.len(), 2);
    let run_of = |needle: &str| {
        para.lines[1]
            .runs
            .iter()
            .find(|r| {
                text[r.source_range.start as usize..r.source_range.end as usize].contains(needle)
            })
            .unwrap_or_else(|| panic!("{needle}"))
    };
    /* RLO overrides every letter to R: "def ghi" reads right to left; the
    PDF closes it before " y". */
    assert_eq!(run_of("def").direction, ShapingDirection::Rtl);
    assert_eq!(run_of("ghi").direction, ShapingDirection::Rtl);
    assert_eq!(run_of("y").direction, ShapingDirection::Ltr);
}

/* ---------------- issue #676: class-B characters ---------------------- */

/// Every byte of a line with a paragraph separator / next line inside it
/// is covered by a run (painted, hit-testable), in either direction.
#[test]
fn text_after_a_paragraph_separator_on_a_line_is_laid_out() {
    let fonts = stack();
    for text in [
        "abc\u{2029}def",
        "abc\u{85}def",
        "abc\u{2029}عربي\u{85}xyz",
        "عربي\u{2029}abc",
        "a\nb\u{1C}c",
    ] {
        for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let para = lay(&fonts, text, 1.0e6, dir, Alignment::Start);
            assert_eq!(para.lines.len(), 1, "{text:?}");
            let mut covered: Vec<(usize, usize)> = para.lines[0]
                .runs
                .iter()
                .map(|r| (r.source_range.start as usize, r.source_range.end as usize))
                .collect();
            covered.sort();
            let mut at = 0;
            for (s, e) in covered {
                assert_eq!(s, at, "{text:?} {dir:?}: a gap before byte {s}");
                at = e;
            }
            assert_eq!(at, text.len(), "{text:?} {dir:?}: the tail is missing");
        }
    }
}

/// The pieces either side of a paragraph separator follow the reading
/// order of the paragraph: left to right in an LTR paragraph, right to
/// left in an RTL one.
#[test]
fn pieces_around_a_paragraph_separator_follow_the_reading_order() {
    let fonts = stack();
    let text = "abc\u{2029}xyz";
    let ltr = lay(&fonts, text, 1.0e6, ShapingDirection::Ltr, Alignment::Start);
    let p = visual_pieces(text, &ltr, 0);
    let at = |pieces: &[&str], n: &str| pieces.iter().position(|p| p.contains(n)).unwrap();
    assert!(at(&p, "abc") < at(&p, "xyz"), "{p:?}");
    let rtl = lay(&fonts, text, 1.0e6, ShapingDirection::Rtl, Alignment::Start);
    let p = visual_pieces(text, &rtl, 0);
    assert!(at(&p, "xyz") < at(&p, "abc"), "{p:?}");
}

/* ---------------- issue #702: hanging trailing white space ------------ */

/// A word that fits only without the space after it stays on the line.
#[test]
fn a_word_that_fits_without_its_trailing_space_stays_on_the_line() {
    let fonts = stack();
    let max = natural(&fonts, "aaa bbb", ShapingDirection::Ltr) + 0.5;
    assert!(natural(&fonts, "aaa bbb ", ShapingDirection::Ltr) > max);
    let text = "aaa bbb ccc";
    let para = lay(&fonts, text, max, ShapingDirection::Ltr, Alignment::Start);
    assert_eq!(line_texts(text, &para), ["aaa bbb ", "ccc"]);
}

fn wrapped(fonts: &FontStack, words: &str, dir: ShapingDirection) -> (String, f32) {
    /* Room for two words and a bit, never three. */
    let text = format!("{words} {words} {words} {words} {words}");
    let two = natural(fonts, &format!("{words} {words}"), dir);
    let three = natural(fonts, &format!("{words} {words} {words}"), dir);
    (text, (two + three) / 2.0)
}

/// End (right) alignment of an LTR paragraph: every wrapped line's ink
/// reaches the right margin, not one space short of it.
#[test]
fn right_aligned_wrapped_lines_reach_the_margin() {
    let fonts = stack();
    let (text, max) = wrapped(&fonts, "word", ShapingDirection::Ltr);
    let para = lay(&fonts, &text, max, ShapingDirection::Ltr, Alignment::End);
    assert!(para.lines.len() >= 3);
    for (i, line) in para.lines.iter().enumerate() {
        let (_, right) = ink_extent(line, &text);
        close(right, max, &format!("line {i} right edge"));
    }
}

/// Centred wrapped lines centre their ink.
#[test]
fn centred_wrapped_lines_centre_their_ink() {
    let fonts = stack();
    let (text, max) = wrapped(&fonts, "word", ShapingDirection::Ltr);
    let para = lay(&fonts, &text, max, ShapingDirection::Ltr, Alignment::Center);
    for (i, line) in para.lines.iter().enumerate() {
        let (left, right) = ink_extent(line, &text);
        close((left + right) / 2.0, max / 2.0, &format!("line {i} centre"));
    }
}

/// Justified lines are flush on both margins; the trailing space keeps its
/// natural advance (it is not a justification target).
#[test]
fn justified_wrapped_lines_are_flush_and_the_trailing_space_is_not_stretched() {
    let fonts = stack();
    for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
        let words = if dir == ShapingDirection::Ltr {
            "word"
        } else {
            "كتب"
        };
        let (text, max) = wrapped(&fonts, words, dir);
        let space = natural(&fonts, &format!("{words} "), dir) - natural(&fonts, words, dir);
        for alignment in [
            Alignment::Justify,
            Alignment::Distribute,
            Alignment::LowKashida,
            Alignment::MediumKashida,
            Alignment::HighKashida,
        ] {
            let para = lay(&fonts, &text, max, dir, alignment);
            let last = para.lines.len() - 1;
            let dir = (dir, alignment);
            assert!(last >= 2, "{dir:?}");
            for (i, line) in para.lines.iter().enumerate().take(last) {
                let (left, right) = ink_extent(line, &text);
                close(left, 0.0, &format!("{dir:?} line {i} left edge"));
                close(right, max, &format!("{dir:?} line {i} right edge"));
                let (start, end) = line_range(&para, i);
                assert!(text[start..end].ends_with(' '));
                let trailing: f32 = line
                    .runs
                    .iter()
                    .flat_map(|r| {
                        r.glyphs
                            .iter()
                            .filter(move |g| (r.source_range.start + g.cluster) as usize == end - 1)
                    })
                    .map(|g| g.x_advance)
                    .sum();
                close(trailing, space, &format!("{dir:?} line {i} trailing space"));
            }
        }
    }
}

/// An RTL paragraph: start-aligned wrapped lines meet the right margin with
/// their ink, end-aligned (left) ones the left margin — the trailing space
/// (visually leftmost at the paragraph level, UAX #9 L1) hangs past it.
#[test]
fn rtl_wrapped_lines_meet_the_margin_with_their_ink() {
    let fonts = stack();
    let (text, max) = wrapped(&fonts, "كتب", ShapingDirection::Rtl);
    let start = lay(&fonts, &text, max, ShapingDirection::Rtl, Alignment::Start);
    let end = lay(&fonts, &text, max, ShapingDirection::Rtl, Alignment::End);
    assert!(start.lines.len() >= 3);
    for i in 0..start.lines.len() {
        let (_, right) = ink_extent(&start.lines[i], &text);
        close(right, max, &format!("start line {i} right edge"));
        let (left, _) = ink_extent(&end.lines[i], &text);
        close(left, 0.0, &format!("end line {i} left edge"));
    }
}

/// Spaces never wrap: a line of a word and a long run of spaces stays one
/// line (the spaces hang), and the word is not force-broken.
#[test]
fn trailing_spaces_never_force_a_break() {
    let fonts = stack();
    let text = format!("word{}next", " ".repeat(60));
    let max = natural(&fonts, "word next", ShapingDirection::Ltr);
    let para = lay(&fonts, &text, max, ShapingDirection::Ltr, Alignment::Start);
    let lines = line_texts(&text, &para);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0].trim_end(), "word");
    assert_eq!(lines[1], "next");
}

/* ---------------- issue #703: forced breaks ---------------------------- */

/// Every line boundary of `para` that falls inside `text`.
fn boundaries(para: &ParagraphBox) -> Vec<usize> {
    (1..para.lines.len())
        .map(|i| para.lines[i].source_start as usize)
        .collect()
}

/// A forced break never separates a combining mark from its base: a
/// haraka, a Latin combining accent, a ZWJ emoji sequence.
#[test]
fn a_forced_break_never_splits_a_grapheme_cluster() {
    let fonts = stack();
    for unit in [
        "\u{0628}\u{064E}",                            // beh + fatha
        "\u{0645}\u{064F}\u{0651}",                    // meem + damma + shadda
        "e\u{0301}",                                   // e + combining acute
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", // family ZWJ sequence
        "\u{1F1F8}\u{1F1E6}",                          // a flag (regional pair)
        "a\u{FE0F}",                                   // base + variation selector
    ] {
        let text = unit.repeat(40);
        for dir in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let para = lay(&fonts, &text, 40.0, dir, Alignment::Start);
            assert!(para.lines.len() > 2, "{unit:?}: the fixture wraps");
            for b in boundaries(&para) {
                assert_eq!(
                    b % unit.len(),
                    0,
                    "{unit:?} {dir:?}: a line starts inside a cluster at byte {b}"
                );
            }
        }
    }
}

/// A forced break does not split the mandatory lam-alef ligature — Amiri
/// draws it as two contextual glyphs, so the rule cannot come from the
/// shaped clusters alone.
#[test]
fn a_forced_break_never_splits_a_lam_alef_ligature() {
    let fonts = stack();
    let unit = "\u{0644}\u{0627}";
    let text = unit.repeat(40);
    for max in (20..80).step_by(3) {
        let para = lay(
            &fonts,
            &text,
            max as f32,
            ShapingDirection::Rtl,
            Alignment::Start,
        );
        assert!(para.lines.len() > 2, "the fixture wraps");
        for b in boundaries(&para) {
            assert_eq!(
                b % unit.len(),
                0,
                "width {max}: a line starts between lam and alef at {b}"
            );
        }
    }
}

/// After an over-long word is force-broken, the words that follow it break
/// at their spaces — never mid-word.
#[test]
fn words_after_a_force_broken_word_break_at_their_spaces() {
    let fonts = stack();
    let max = natural(&fonts, "yyyy zzzz", ShapingDirection::Ltr) + 1.0;
    let long = "x".repeat(60);
    let text = format!("{long} yyyy zzzz wwww vvvv");
    let para = lay(&fonts, &text, max, ShapingDirection::Ltr, Alignment::Start);
    let tail = long.len();
    for b in boundaries(&para) {
        if b <= tail {
            continue;
        }
        assert_eq!(
            &text[b - 1..b],
            " ",
            "a line starts mid-word at {b}: {:?}",
            line_texts(&text, &para)
        );
    }
}

/// A column one word wide: every word gets its own line, none is cut.
#[test]
fn a_one_word_column_puts_each_word_on_its_own_line() {
    let fonts = stack();
    /* Room for a word, its space and part of the next word — so the
    fixture needs no hanging, and a character-level break could cut the
    next word. */
    let max = (natural(&fonts, "bbbb ", ShapingDirection::Ltr)
        + natural(&fonts, "bbbb cccc", ShapingDirection::Ltr))
        / 2.0;
    let text = "aaaa bbbb cccc dddd eeee";
    let para = lay(&fonts, text, max, ShapingDirection::Ltr, Alignment::Start);
    assert_eq!(
        line_texts(text, &para),
        ["aaaa ", "bbbb ", "cccc ", "dddd ", "eeee"]
    );
}
