//! Epic #555 rows 20 / 22 — the ONE word model (clean-room cursor memo
//! §5 / §6; issue #598).
//!
//! A paragraph's text is cut into UNITS: UAX #29 word segments
//! (`split_word_bound_indices` — a contraction `isn't`, one ideograph, a
//! letter with its combining marks, an Arabic word with its tatweel and
//! harakat all stay whole) classified as
//!
//! - **text** — a segment with a letter or a digit;
//! - **punctuation** — a class of its own (symbols too);
//! - **separators** — horizontal white space: space, tab, no-break space;
//! - **objects** — a non-text element, a word by itself: an inline
//!   object's `U+FFFC` sentinel, and a line / page break (the model's
//!   `U+2028` / `U+000C`, any UAX #29 newline).
//!
//! Issue #743 (epic #733 row B5: Word for the web AND Google Docs) — a
//! FULL STOP between letters or digits ends the word, as punctuation of
//! its own, although UAX #29 joins across it (WB6 / WB7, WB11 / WB12
//! MidNumLet): `123.45` is `123` `.` `45`, `www.example.org` is `www` `.`
//! `example` `.` `org` ([`is_full_stop`]). The apostrophe still joins
//! (`don't` stays one word); a script change does not split a word
//! (`abcعربي` is one — Google Docs agrees, only Word for the web splits it,
//! so ours is kept by owner decision).
//!
//! Adjacent punctuation and adjacent separators merge into one unit each.
//!
//! A WORD is a non-separator unit plus the separators that follow it;
//! separators at the very start of the text are a word of their own. So
//! `word, next` holds the words `word`, `, ` and `next`, and every byte
//! belongs to exactly one word. The Arabic comma and question mark right
//! behind a text unit belong to its word (epic #555; Word for the web AND
//! Google Docs, 2026-12-25): `عليكم، كيف؟` holds `عليكم، ` and `كيف؟`
//! ([`joins_its_word`]). They stay units of their own: "whole words only"
//! finds `عليكم` there, and Shift+F3 leaves them alone. This is what
//!
//! - a double-click selects (memo §6: "a double-clicked word includes its
//!   trailing spaces"; a double-click ON the spaces selects the word they
//!   trail) — `Paragraph::word_bounds` → [`word_at`];
//! - a drag after a double-click grows by (engine-wasm
//!   `SelectUnitsInPage`, through the same `word_bounds`);
//! - Ctrl+Right steps to the end of ([`word_stop_forward`]: the start of
//!   the next word) and Ctrl+Left to the start of ([`word_stop_backward`])
//!   — memo §5: Ctrl+Right skips a run of one class, then the separators
//!   after it; Ctrl+Left skips separators, then a run of one class;
//! - Ctrl+Delete / Ctrl+Backspace delete up to (the same two stops).
//!
//! Never classify words anywhere else: every caller goes through this
//! module.

use crate::text_input::{is_break, is_space_or_break};
use unicode_segmentation::UnicodeSegmentation;

/// The class of a word unit (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordClass {
    Text,
    Punctuation,
    Separator,
    Object,
}

/// One unit of [`word_units`]: `[start, end)` and its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordUnit {
    pub start: usize,
    pub end: usize,
    pub class: WordClass,
}

fn classify(segment: &str) -> WordClass {
    if segment.starts_with('\u{FFFC}') || segment.chars().all(is_break) {
        WordClass::Object
    } else if segment.chars().all(char::is_whitespace) {
        WordClass::Separator
    } else if segment.chars().any(char::is_alphanumeric) {
        WordClass::Text
    } else {
        WordClass::Punctuation
    }
}

/// Issue #743 — a full stop: UAX #29 lets it join two letters / digits
/// into one word (MidNumLet), Word and Google Docs end the word there. The
/// ASCII full stop and its one-dot-leader / small / fullwidth forms; the
/// other MidNumLet characters (the apostrophes `'` `’` `＇`) keep joining.
fn is_full_stop(c: char) -> bool {
    matches!(c, '.' | '\u{2024}' | '\u{FE52}' | '\u{FF0E}')
}

/// Issue #743 — `segment` (a UAX #29 word segment starting at byte
/// `start`) cut around every [`is_full_stop`] cluster inside it, each a
/// piece of its own. Cuts fall on grapheme-cluster boundaries only (a
/// mark stays with its base), so a word stop is always a caret stop.
/// `(start, end)` pieces, in order, covering the segment; a segment
/// without a full stop is one piece.
fn split_segment(start: usize, segment: &str, out: &mut Vec<(usize, usize)>) {
    let mut piece = start;
    for (i, cluster) in segment.grapheme_indices(true) {
        let at = start + i;
        if cluster.chars().next().is_some_and(is_full_stop) {
            if at > piece {
                out.push((piece, at));
            }
            out.push((at, at + cluster.len()));
            piece = at + cluster.len();
        }
    }
    if start + segment.len() > piece {
        out.push((piece, start + segment.len()));
    }
}

/// The units of `text`, in logical order, covering it (module docs).
pub fn word_units(text: &str) -> Vec<WordUnit> {
    let mut units: Vec<WordUnit> = Vec::new();
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    for (start, segment) in text.split_word_bound_indices() {
        pieces.clear();
        if classify(segment) == WordClass::Text {
            split_segment(start, segment, &mut pieces);
        } else {
            pieces.push((start, start + segment.len()));
        }
        for &(start, end) in &pieces {
            let class = classify(&text[start..end]);
            match units.last_mut() {
                Some(last)
                    if last.class == class
                        && matches!(class, WordClass::Punctuation | WordClass::Separator) =>
                {
                    last.end = end;
                }
                _ => units.push(WordUnit { start, end, class }),
            }
        }
    }
    units
}

/// Issue #1229 — the text unit a caret at byte `at` is in or touches, without
/// the spaces behind it; of two that meet there the one that begins. `None`
/// where the caret touches no letter or digit.
pub fn text_at_caret(text: &str, at: usize) -> Option<(usize, usize)> {
    let units = word_units(text);
    let touched = |u: &&WordUnit| u.class == WordClass::Text && (u.start..=u.end).contains(&at);
    let unit = units.iter().rev().find(touched)?;
    Some((unit.start, unit.end))
}

/// The signs that belong to the word they stand behind (module docs).
/// `U+061B`, the Arabic semicolon, is not measured.
fn joins_its_word(c: char) -> bool {
    matches!(c, '\u{060C}' | '\u{061F}')
}

/// The words of `text` — `[start, end)` each, in logical order, covering
/// it: every non-separator unit with the separators after it (module
/// docs).
pub fn words(text: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut behind_text = false;
    for unit in word_units(text) {
        let mut start = unit.start;
        if behind_text && unit.class == WordClass::Punctuation {
            let signs = &text[unit.start..unit.end];
            start = unit.end - signs.trim_start_matches(joins_its_word).len();
        }
        behind_text = unit.class == WordClass::Text;
        match out.last_mut() {
            Some(last) if unit.class == WordClass::Separator => last.1 = unit.end,
            Some(last) if start > unit.start => {
                last.1 = start;
                if start < unit.end {
                    out.push((start, unit.end));
                }
            }
            _ => out.push((unit.start, unit.end)),
        }
    }
    out
}

/// The word holding byte `off` of `text`; at (or past) the end of the
/// text, its last word. `(0, 0)` for an empty text. What a double-click
/// on the character at `off` selects.
pub fn word_at(text: &str, off: usize) -> (usize, usize) {
    let words = words(text);
    words
        .iter()
        .copied()
        .find(|w| off < w.1)
        .or_else(|| words.last().copied())
        .unwrap_or((0, 0))
}

/// Issue #847 — the word a caret at byte `off` of `text` stands in or
/// touches, WITHOUT the separators after it: what Shift+F3 and a click with
/// the Format Painter act on. The word the character after the caret
/// belongs to, else (a caret at a word's end) the one before it; `None`
/// when neither character is part of a [`WordClass::Text`] unit.
pub fn bare_word_at(text: &str, off: usize) -> Option<(usize, usize)> {
    let units = word_units(text);
    let text_units = || units.iter().filter(|u| u.class == WordClass::Text);
    text_units()
        .find(|u| u.start <= off && off < u.end)
        .or_else(|| text_units().find(|u| u.end == off))
        .map(|u| (u.start, u.end))
}

/// Where Ctrl+Right (logical forward) stops from byte `off` of `text`: the
/// end of the word holding `off` — the start of the next word, punctuation
/// run or object, else the end of the text. Also the far end of a
/// Ctrl+Delete.
pub fn word_stop_forward(text: &str, off: usize) -> usize {
    words(text)
        .into_iter()
        .find(|w| off < w.1)
        .map_or(text.len(), |w| w.1)
}

/// Where Ctrl+Left (logical backward) stops from byte `off` of `text`: the
/// start of the word holding the character before `off` (`0` at the
/// start). Also the near end of a Ctrl+Backspace.
pub fn word_stop_backward(text: &str, off: usize) -> usize {
    words(text)
        .into_iter()
        .rev()
        .find(|w| w.0 < off)
        .map_or(0, |w| w.0)
}

/// Issue #738 — where the separators that `text[..end]` ends in begin:
/// the start of the separator unit closing at `end`, or `end` itself when
/// the character before it is not a separator. A wrapped line's End stops
/// there (Word for the web): its trailing spaces hang past the line.
pub fn trailing_separators_start(text: &str, end: usize) -> usize {
    let end = end.min(text.len());
    if !text.is_char_boundary(end) {
        return end;
    }
    word_units(&text[..end])
        .last()
        .filter(|u| u.class == WordClass::Separator)
        .map_or(end, |u| u.start)
}

/// Issues #598 / #605 — the end of the part of `[start, end)` that text
/// typed or pasted over it replaces. A selection that ends in separators
/// after a word, right before the next word — what a double-click selects —
/// keeps those separators, so typing (an IME commit, any paste: single- or
/// multi-line plain text, HTML) over a double-clicked word does not glue
/// the new text to the next word (`one two three`: a double-click on `two`
/// selects `two `; typing `X` gives `one X three`, never `one Xthree` —
/// Google Docs keeps the space too, the owner's call over Word for the web,
/// 2026-12-23). `typed` is the inserted text, or for a multi-paragraph
/// insert its LAST paragraph's text (what touches the next word). `end`
/// itself when the selection is only separators, reaches the end of the
/// text or is followed by more separators, or when `typed` is empty or
/// ends in a separator of its own.
pub fn typing_replace_end(text: &str, start: usize, end: usize, typed: &str) -> usize {
    if start >= end || end >= text.len() || typed.chars().next_back().is_none_or(is_space_or_break)
    {
        return end;
    }
    let units = word_units(text);
    let ends_in_separators = units
        .iter()
        .find(|u| u.start < end && end <= u.end)
        .filter(|u| u.class == WordClass::Separator && u.end == end);
    let followed_by_a_word = units
        .iter()
        .find(|u| u.start == end)
        .is_some_and(|u| u.class != WordClass::Separator);
    match ends_in_separators {
        Some(sep) if followed_by_a_word && sep.start > start => sep.start,
        _ => end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word_texts(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|(s, e)| &text[s..e]).collect()
    }

    fn selected(text: &str, off: usize) -> &str {
        let (s, e) = word_at(text, off);
        &text[s..e]
    }

    #[test]
    fn a_word_carries_its_trailing_separators_and_punctuation_is_its_own() {
        assert_eq!(word_texts("word, next"), vec!["word", ", ", "next"]);
        assert_eq!(word_texts("a   b"), vec!["a   ", "b"]);
        assert_eq!(word_texts("  lead in"), vec!["  ", "lead ", "in"]);
        assert_eq!(word_texts("wait... go"), vec!["wait", "... ", "go"]);
        assert_eq!(word_texts("tab\there"), vec!["tab\t", "here"]);
        assert_eq!(word_texts("nb\u{A0}sp"), vec!["nb\u{A0}", "sp"]);
        assert_eq!(word_texts(""), Vec::<&str>::new());
    }

    #[test]
    fn a_double_click_selects_the_word_under_it_with_its_trailing_spaces() {
        let text = "word, next";
        for off in 0..4 {
            assert_eq!(selected(text, off), "word", "at {off}");
        }
        assert_eq!(selected(text, 4), ", ", "the comma");
        assert_eq!(selected(text, 5), ", ", "the space after the comma");
        assert_eq!(selected(text, 6), "next");
        assert_eq!(selected(text, 10), "next", "the end of the text");
        assert_eq!(selected("hello world", 2), "hello ");
        assert_eq!(
            selected("hello world", 5),
            "hello ",
            "a space belongs to the word it trails"
        );
        assert_eq!(selected("  lead", 1), "  ", "leading spaces are their own");
        assert_eq!(word_at("", 0), (0, 0));
        assert_eq!(word_at("abc", 99), (0, 3));
    }

    /// An Arabic word with a tatweel and harakat is one text unit: the marks
    /// never split it.
    #[test]
    fn arabic_with_tatweel_and_harakat_is_one_word() {
        let w1 = "كتـــاب";
        let w2 = "جَدِّيدٌ";
        let text = format!("{w1} {w2} end");
        let [first, second] = [w1, w2].map(|w| format!("{w} "));
        assert_eq!(word_texts(&text), vec![&first, &second, "end"]);
        /* Every byte offset inside the first word (on a char boundary)
        selects the whole word: a tatweel or a mark is never a seam. */
        for (i, _) in w1.char_indices() {
            assert_eq!(selected(&text, i), first, "at {i}");
        }
        let w2_at = text.find(w2).expect("w2");
        for (i, _) in w2.char_indices() {
            assert_eq!(selected(&text, w2_at + i), format!("{w2} "), "at {i}");
        }
    }

    /// Word for the web and Google Docs, 2026-12-25 (rows W1 and D1): no stop
    /// in front of the Arabic comma and question mark, a double click takes
    /// them; the Latin signs and the brackets are words of their own.
    #[test]
    fn the_arabic_comma_and_question_mark_belong_to_their_word() {
        let text = "السلام عليكم، كيف (الحال)؟ نعم؟";
        let all = vec!["السلام ", "عليكم، ", "كيف ", "(", "الحال", ")؟ ", "نعم؟"];
        assert_eq!(word_texts(text), all);
        let word = text.find("عليكم").unwrap();
        let comma = text.find('،').unwrap();
        for off in [word, comma - 2, comma, comma + 2] {
            assert_eq!(selected(text, off), "عليكم، ", "at {off}");
        }
        assert_eq!(word_stop_forward(text, word), text.find("كيف").unwrap());
        assert_eq!(word_stop_backward(text, comma + 3), word);
        assert_eq!(word_stop_backward(text, comma), word);

        /* What stands behind them is a word of its own, and so are they where
        they stand behind no letter. */
        assert_eq!(word_texts("حقا؟! نعم"), vec!["حقا؟", "! ", "نعم"]);
        assert_eq!(word_texts("حقا؟؟"), vec!["حقا؟؟"]);
        assert_eq!(word_texts("قال ، ثم"), vec!["قال ", "، ", "ثم"]);
        assert_eq!(word_texts("،ثم"), vec!["،", "ثم"]);
        assert_eq!(word_texts("عام ٢٠٢٦، ثم"), vec!["عام ", "٢٠٢٦، ", "ثم"]);
        assert_eq!(word_texts("نعم, نعم."), vec!["نعم", ", ", "نعم", "."]);
        assert_eq!(word_texts("نعم؛ لا"), vec!["نعم", "؛ ", "لا"]);

        /* Whole words, Shift+F3 and the Format Painter: the letters alone. */
        assert_eq!(bare_word_at(text, word), Some((word, comma)));
        assert_eq!(text_at_caret(text, comma), Some((word, comma)));
    }

    /// Issue #743 — Word for the web and Google Docs end a word at a full
    /// stop between letters / digits and keep the apostrophe inside (epic
    /// #733 row B5); a script change does not end a word (row B6, Google
    /// Docs = ours).
    #[test]
    fn a_full_stop_ends_a_word() {
        let text = "123.45 four-five don't";
        assert_eq!(selected(text, 1), "123", "a double-click on `12`");
        assert_eq!(selected(text, 3), ".", "the full stop is punctuation");
        assert_eq!(selected(text, 4), "45 ");
        assert_eq!(selected(text, 8), "four");
        assert_eq!(selected(text, 18), "don't", "the apostrophe joins");
        assert_eq!(selected("don\u{2019}t", 1), "don\u{2019}t");

        let text = "a@b.com www.example.org";
        assert_eq!(selected(text, 2), "b", "a double-click on `b`");
        assert_eq!(selected(text, 5), "com ");
        assert_eq!(selected(text, 13), "example");
        assert_eq!(
            word_texts(text),
            vec![
                "a", "@", "b", ".", "com ", "www", ".", "example", ".", "org"
            ]
        );
        assert_eq!(word_texts("x\u{FF0E}y"), vec!["x", "\u{FF0E}", "y"]);
        /* Punctuation runs still merge: `e.g.` ends in one `.` unit. */
        assert_eq!(word_texts("e.g. so"), vec!["e", ".", "g", ". ", "so"]);

        /* Kept as before (owner decision: Google Docs = ours). */
        assert_eq!(word_texts("abcعربي end"), vec!["abcعربي ", "end"]);
        let harakat = "كَتَبَ الوَلَدُ";
        assert_eq!(selected(harakat, 2), "كَتَبَ ", "every haraka stays inside");

        /* Ctrl+Right / Ctrl+Left stop at the same edges. */
        assert_eq!(word_stop_forward("123.45", 0), 3);
        assert_eq!(word_stop_forward("123.45", 3), 4);
        assert_eq!(word_stop_backward("123.45", 6), 4);
        assert_eq!(word_stop_backward("123.45", 4), 3);
    }

    #[test]
    fn a_line_end_stops_before_the_separators_it_ends_in() {
        let text = "alpha beta  gamma";
        assert_eq!(trailing_separators_start(text, 6), 5, "`alpha |`");
        assert_eq!(trailing_separators_start(text, 12), 10, "two spaces");
        assert_eq!(trailing_separators_start(text, 10), 10, "no separator");
        assert_eq!(trailing_separators_start(text, 99), 17, "past the end");
        assert_eq!(trailing_separators_start("tab\t", 4), 3);
        assert_eq!(trailing_separators_start("   ", 3), 0);
        assert_eq!(trailing_separators_start("", 0), 0);
    }

    /// A non-text element is a word by itself: an inline object, a line
    /// break, a page break.
    #[test]
    fn objects_and_breaks_are_words_by_themselves() {
        assert_eq!(
            word_texts("a\u{FFFC}\u{FFFC} b"),
            vec!["a", "\u{FFFC}", "\u{FFFC} ", "b"]
        );
        assert_eq!(
            word_texts("end\u{2028}next"),
            vec!["end", "\u{2028}", "next"]
        );
        assert_eq!(selected("end \u{2028}next", 1), "end ");
        assert_eq!(word_texts("one\u{000C}two"), vec!["one", "\u{000C}", "two"]);
        assert_eq!(word_texts("one\u{000E}two"), vec!["one", "\u{000E}", "two"]);
    }

    /// The motions step over the same words: Ctrl+Right lands on a word's
    /// end, Ctrl+Left on the start of the word before the caret — for
    /// every offset of every sample.
    #[test]
    fn the_word_stops_are_the_word_edges() {
        for text in [
            "word, next",
            "a   b",
            "  lead in  ",
            "wait... go!",
            "isn't 3.14 done",
            "a@b.com www.example.org 1,000",
            "a\u{FFFC}\u{FFFC}b",
            "كتـــاب، جدّيد end",
            "end\u{2028}next",
            "",
        ] {
            for off in 0..=text.len() {
                if !text.is_char_boundary(off) {
                    continue;
                }
                if off < text.len() {
                    assert_eq!(word_stop_forward(text, off), word_at(text, off).1);
                } else {
                    assert_eq!(word_stop_forward(text, off), text.len());
                }
                if off > 0 {
                    let before = text[..off].char_indices().next_back().expect("char").0;
                    assert_eq!(word_stop_backward(text, off), word_at(text, before).0);
                } else {
                    assert_eq!(word_stop_backward(text, off), 0);
                }
            }
        }
    }

    #[test]
    fn typing_over_a_double_clicked_word_keeps_its_trailing_spaces() {
        let text = "word, next";
        /* `, ` before `next`: the comma is replaced, the space stays. */
        assert_eq!(typing_replace_end(text, 4, 6, "X"), 5);
        let text = "one two three";
        assert_eq!(typing_replace_end(text, 4, 8, "X"), 7, "`two ` keeps ` `");
        assert_eq!(typing_replace_end(text, 0, 8, "X"), 7, "a drag too");
        assert_eq!(typing_replace_end(text, 4, 7, "X"), 7, "no space selected");
        assert_eq!(typing_replace_end(text, 3, 4, "X"), 4, "only a space");
        assert_eq!(typing_replace_end(text, 4, 8, "X "), 8, "typed space");
        assert_eq!(typing_replace_end(text, 4, 8, ""), 8, "nothing typed");
        assert_eq!(typing_replace_end(text, 8, 13, "X"), 13, "to the end");
        assert_eq!(
            typing_replace_end("one two  three", 4, 8, "X"),
            8,
            "more separators follow"
        );
        assert_eq!(typing_replace_end(text, 4, 4, "X"), 4, "a caret");
    }
}
