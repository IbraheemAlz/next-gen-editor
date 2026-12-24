//! Issues #852 / #959 — [`ParagraphBidi::of_runs`] against Word: what Word for
//! the web printed on 2026-12-24 for every line, in a left-to-right and in a
//! right-to-left paragraph. `R` is a run marked `<w:rtl/>`, `U` one that is
//! not; `one` / `two` / `three` stand for the Arabic words.

use super::*;

const ONE: &str = "واحد";
const TWO: &str = "اثنان";
const THREE: &str = "ثلاثة";
const HEBREW: &str = "שלום";

/// `text` with the English number words as Arabic words.
fn arabic(text: &str) -> String {
    text.replace("three", THREE)
        .replace("two", TWO)
        .replace("one", ONE)
}

/// How the line reads on the page from left to right: every run in visual
/// order, a right-to-left one character by character from its end with its
/// brackets mirrored, the Arabic words named again.
pub(super) fn page(text: &str, line: &BidiAnalysis) -> String {
    let mut out = String::new();
    for run in &line.visual_runs {
        let piece = &text[run.range.clone()];
        if run.direction == ShapingDirection::Ltr {
            out.push_str(piece);
            continue;
        }
        out.extend(piece.chars().rev().map(|c| match c {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            c => c,
        }));
    }
    let back = |word: &str| word.chars().rev().collect::<String>();
    out.replace(&back(THREE), "three")
        .replace(&back(TWO), "two")
        .replace(&back(ONE), "one")
        .replace(&back(HEBREW), "shalom")
}

fn shown(runs: &[(RunOrder, &str)], base: ShapingDirection) -> String {
    let mut text = String::new();
    let mut marks = Vec::new();
    for (order, piece) in runs {
        let from = text.len();
        text.push_str(&arabic(piece));
        marks.push((from..text.len(), *order));
    }
    let bidi = ParagraphBidi::of_runs(&text, base, &marks);
    page(&text, &bidi.line(&text, 0..text.len()))
}

use RunOrder::{LeftToRight as U, RightToLeft as R, RightToLeftHebrew as H};

/// The runs of a line, then the page in a left-to-right and in a
/// right-to-left paragraph.
type Line = (
    &'static [(RunOrder, &'static str)],
    &'static str,
    &'static str,
);

const LINES: &[Line] = &[
    (&[(U, "one two|")], "two one|", "two one|"),
    (&[(R, "one two|")], "|two one", "|two one"),
    (
        &[(U, "one (two) three.")],
        "three (two) one.",
        "three (two) one.",
    ),
    (
        &[(R, "one (two) three.")],
        ".three (two) one",
        ".three (two) one",
    ),
    (&[(R, "one"), (U, " "), (R, "two")], "one two", "two one"),
    (&[(R, "one "), (U, "word")], " oneword", "word one"),
    (&[(U, "word "), (R, "one")], "word one", "oneword "),
    (
        &[(R, "one"), (U, " word "), (R, "two")],
        "one word two",
        "two word one",
    ),
    (
        &[(R, "one "), (U, "word"), (R, " two")],
        " onewordtwo ",
        "two word one",
    ),
    (
        &[(U, "word "), (R, "12 34 "), (U, "end")],
        "word  34 12end",
        "end 34 12word ",
    ),
    (
        &[(R, "one "), (U, "12 34 end")],
        " one12 34 end",
        "12 34 end one",
    ),
    (
        &[(R, "one 12-34 5/6 50% 1,234.5")],
        "1,234.5 %50 6/5 34-12 one",
        "1,234.5 %50 6/5 34-12 one",
    ),
    (
        &[(R, "one abc def two")],
        "two abc def one",
        "two abc def one",
    ),
    (&[(U, "(word) 12.")], "(word) 12.", "(word) 12."),
    (&[(U, "12 34")], "12 34", "12 34"),
    (&[(R, "12 34")], "34 12", "34 12"),
    (
        &[(U, "one: word, two!")],
        "one: word, two!",
        "one: word, two!",
    ),
    (
        &[(U, "abc ("), (R, "one"), (U, ") def")],
        "abc (one) def",
        ") defoneabc (",
    ),
    (&[(U, "word.")], "word.", "word."),
    (&[(R, "one"), (U, ".")], "one.", ".one"),
    (&[(R, "5/6/2026")], "2026/6/5", "2026/6/5"),
    (&[(R, "50%")], "%50", "%50"),
    (&[(R, "-5 +7")], "7+ 5-", "7+ 5-"),
    (&[(R, "12:30 3.5")], "3.5 12:30", "3.5 12:30"),
    (&[(R, "$50 #7")], "7# 50$", "7# 50$"),
    (&[(R, "(12) [3]")], "[3] (12)", "[3] (12)"),
    (&[(R, "one (word) two")], "two (word) one", "two (word) one"),
    (&[(R, "one word (two)")], "(two) word one", "(two) word one"),
    (&[(R, "word (two) 12")], "12 (two) word", "12 (two) word"),
    (
        &[(R, "one www.a.com/b two")],
        "two www.a.com/b one",
        "two www.a.com/b one",
    ),
    (&[(R, "one A4 B-5 two")], "two A4 B-5 one", "two A4 B-5 one"),
    (
        &[(H, "שלום 12-34 5/6 50%")],
        "50% 5/6 12-34 shalom",
        "50% 5/6 12-34 shalom",
    ),
    (&[(H, "12-34 5/6 50%")], "50% 5/6 12-34", "50% 5/6 12-34"),
    (
        &[(R, "one "), (U, "12-34 5/6")],
        " one12-34 5/6",
        "12-34 5/6 one",
    ),
];

#[test]
fn runs_are_ordered_as_word_orders_them() {
    let mut wrong = Vec::new();
    for (runs, in_ltr, in_rtl) in LINES {
        for (base, want) in [
            (ShapingDirection::Ltr, in_ltr),
            (ShapingDirection::Rtl, in_rtl),
        ] {
            let got = shown(runs, base);
            if got != *want {
                wrong.push(format!("{runs:?} in {base:?}: {got:?}, Word {want:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Text that says nothing in a left-to-right paragraph is plain UAX #9, and
/// the runs' own cuts change nothing: only what they say does.
#[test]
fn unmarked_runs_in_a_left_to_right_paragraph_are_plain_bidi() {
    for text in [
        "abc عربي (123) xyz.",
        "عربي 50% - word, نص",
        "",
        "a\u{2029}ب",
    ] {
        let plain = ParagraphBidi::new(text, ShapingDirection::Ltr);
        let runs: Vec<_> = text
            .char_indices()
            .map(|(at, c)| (at..at + c.len_utf8(), U))
            .collect();
        for runs in [&runs[..], &[]] {
            let own = ParagraphBidi::of_runs(text, ShapingDirection::Ltr, runs);
            assert_eq!(own.levels, plain.levels, "{text:?}");
        }
    }
}

/// Runs over text of every kind: each byte of every line keeps a place.
#[test]
fn every_byte_of_marked_text_is_ordered() {
    let text = "abc\u{2029}عربي\u{85}123 عربي\u{2067}x\u{2069}\n(a) ب";
    let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    for every in 1..5 {
        let runs: Vec<_> = cuts
            .chunks(every)
            .enumerate()
            .map(|(k, chunk)| {
                let end = cuts.get((k + 1) * every).copied().unwrap_or(text.len());
                (chunk[0]..end, [U, R, H][k % 3])
            })
            .collect();
        for base in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let bidi = ParagraphBidi::of_runs(text, base, &runs);
            let mut ranges: Vec<_> = bidi
                .line(text, 0..text.len())
                .visual_runs
                .into_iter()
                .map(|r| r.range)
                .collect();
            ranges.sort_by_key(|r| r.start);
            let covered = ranges.iter().fold(0, |at, r| {
                assert_eq!(r.start, at);
                r.end
            });
            assert_eq!(covered, text.len());
        }
    }
}

/// Rule L1 holds for runs too: a tab, and the white space a line ends with,
/// stand where the paragraph puts them, whatever their run says.
#[test]
fn tabs_and_the_space_behind_a_line_belong_to_the_paragraph() {
    let two_columns: &[(RunOrder, &str)] = &[(R, "one \ttwo 12  ")];
    assert_eq!(shown(two_columns, ShapingDirection::Ltr), "one \t12 two  ");
    assert_eq!(shown(two_columns, ShapingDirection::Rtl), "  12 two\t one");
    let island: &[(RunOrder, &str)] = &[(R, "one"), (U, " word  ")];
    assert_eq!(shown(island, ShapingDirection::Rtl), "   wordone");
    /* The same on every line of a paragraph that wraps. */
    let text = arabic("one word two");
    let at = text.find("word").unwrap();
    let marks = [(0..at, R), (at..at + 5, U), (at + 5..text.len(), R)];
    let bidi = ParagraphBidi::of_runs(&text, ShapingDirection::Rtl, &marks);
    let first = bidi.line(&text, 0..at + 5);
    assert_eq!(page(&text[..at + 5], &first), " word one");
    assert!(first.visual_runs[0].direction == ShapingDirection::Rtl);
}
