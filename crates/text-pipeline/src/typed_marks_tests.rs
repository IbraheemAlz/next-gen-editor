//! Issue #852 — the marks typed text is stored with ([`typed_marks`]):
//! against the runs Word for the web wrote for the same lines, typed key by
//! key on 2026-12-24, and against what they are for: the line keeps its order.

use super::*;

const A: &str = "\u{0646}\u{0635}"; // نص

/// `text` with `A` for every `@`, and the marks of its characters: `[...]`
/// around what is marked.
fn runs(text: &str, base: ShapingDirection) -> String {
    let text = text.replace('@', A);
    let marks = typed_marks(&text, base);
    let mut out = String::new();
    let mut open = false;
    for (at, c) in text.char_indices() {
        if marks[at].rtl != open {
            out.push(if open { ']' } else { '[' });
            open = !open;
        }
        out.push(c);
    }
    out.push_str(if open { "]" } else { "" });
    out.replace(A, "@")
}

/// The lines Word typed, in a paragraph that reads from left to right, and
/// its runs. In the four marked `differs` a comma, full stop, colon, dash or
/// slash stands behind an Arabic word in front of a Latin one: Word leaves it
/// in the Arabic run and shows it on the far side of the word; here it stays
/// in the sentence, as in Google Docs.
#[test]
fn a_left_to_right_paragraph_has_words_runs() {
    let same = [
        "[@] word [@]",
        "[@] (word) [@]",
        "[@]! Word",
        "12 [@]",
        "[@ 12] word 34 [@]",
        "([@]) word",
        "word ([@]) word",
    ];
    for line in same {
        let typed = line.replace(['[', ']'], "");
        assert_eq!(runs(&typed, ShapingDirection::Ltr), line);
    }
    let differs = [
        ("word [@ (@) 12 @ 34,] end", "word [@ (@) 12 @ 34], end"),
        ("[@\u{060C} @. 50% -] word.", "[@\u{060C} @. 50%] - word."),
        ("[@:] word", "[@]: word"),
        ("[@ / @ /] word / word", "[@ / @] / word / word"),
    ];
    for (word, ours) in differs {
        let typed = word.replace(['[', ']'], "");
        assert_eq!(runs(&typed, ShapingDirection::Ltr), ours);
    }
}

/// In a right-to-left paragraph what stands beside or between opposite words
/// goes with the paragraph. Not measured in Word.
#[test]
fn a_right_to_left_paragraph_takes_what_has_no_direction() {
    for line in [
        "[@ ]word[ @]",
        "[@ (]word[) @]",
        "[@: ]word[.]",
        "word[ (@)]",
        "[@ ]one two, 12[.]",
        "[@ 50% \u{2013} $20 @]",
        "[@ 5/6/2026]",
    ] {
        let typed = line.replace(['[', ']'], "");
        assert_eq!(runs(&typed, ShapingDirection::Rtl), line);
    }
}

/// A number no letter stands in front of says nothing: a marked telephone
/// number would show its groups in turn, `3456-012`.
#[test]
fn a_number_alone_is_not_marked() {
    for number in ["12", "012-3456", "50%", "$20.50", "1,234.50", "12:30"] {
        for base in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            assert_eq!(runs(number, base), number, "{number} {base:?}");
        }
    }
    assert_eq!(runs("012-3456 @", ShapingDirection::Rtl), "012-3456[ @]");
    /* Arabic-Indic digits are Arabic text wherever they stand. */
    let digits = "\u{0665}\u{0660}%";
    assert_eq!(
        runs(digits, ShapingDirection::Ltr),
        format!("[{digits}]"),
        "with their percent sign"
    );
}

/// A number that touches a Latin letter is part of its word: `3M` behind an
/// Arabic one must not become `M3`.
#[test]
fn a_number_goes_with_the_latin_letter_it_touches() {
    assert_eq!(runs("@ 3M @", ShapingDirection::Rtl), "[@ ]3M[ @]");
    assert_eq!(runs("@ 3 M", ShapingDirection::Rtl), "[@ 3 ]M");
    let a4 = "@ A\u{0664}.\u{0665} @";
    assert_eq!(
        runs(a4, ShapingDirection::Rtl),
        "[@ ]A\u{0664}.\u{0665}[ @]"
    );
}

/// The language a number needs beside it: behind a Hebrew letter it keeps its
/// order, behind an Arabic one it does not. A letter's combining marks say
/// what the letter says.
#[test]
fn a_number_knows_the_script_in_front_of_it() {
    let hebrew = "\u{05E9}\u{05DC} 12-34";
    let marks = typed_marks(hebrew, ShapingDirection::Rtl);
    assert!(marks.iter().all(|m| m.rtl && m.hebrew));
    assert_eq!(marks[hebrew.len() - 1].kind, TypedKind::Number);
    assert_eq!(marks[hebrew.find('-').unwrap()].kind, TypedKind::Number);

    let vowelled = "\u{0643}\u{064E}\u{062A}\u{064E}\u{0628}\u{064E} 1";
    let marks = typed_marks(vowelled, ShapingDirection::Ltr);
    assert!(marks.iter().all(|m| m.rtl && !m.hebrew));
    let kinds: Vec<TypedKind> = vowelled
        .char_indices()
        .map(|(i, _)| marks[i].kind)
        .collect();
    assert_eq!(kinds[..6], [TypedKind::Letter; 6]);
}

/// What the marks are for: a document that has them shows every line in the
/// order the line had without them (UAX #9 over the whole paragraph), wrapped
/// anywhere, in paragraphs of both directions. Left out: the slash and the
/// percent sign, which Word orders in its own way.
#[test]
fn a_line_keeps_its_order_through_its_marks() {
    const ALPHABET: [char; 18] = [
        '\u{0646}', '\u{0635}', '\u{05D0}', 'a', 'b', '1', '2', '\u{0663}', ' ', ' ', '(', ')',
        '.', ',', ':', '-', '!', '\t',
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..20_000 {
        let text: String = (0..1 + next(14)).map(|_| ALPHABET[next(18)]).collect();
        for base in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let marks = typed_marks(&text, base);
            let runs: Vec<(Range<usize>, RunOrder)> = text
                .char_indices()
                .map(|(at, c)| {
                    let order = match marks[at] {
                        TypedMark { rtl: false, .. } => RunOrder::LeftToRight,
                        TypedMark { hebrew: true, .. } => RunOrder::RightToLeftHebrew,
                        _ => RunOrder::RightToLeft,
                    };
                    (at..at + c.len_utf8(), order)
                })
                .collect();
            let plain = ParagraphBidi::new(&text, base);
            let marked = ParagraphBidi::of_runs(&text, base, &runs);
            let cut = text.char_indices().nth(next(text.chars().count()));
            let cut = cut.map_or(text.len(), |(at, _)| at);
            for line in [0..text.len(), 0..cut, cut..text.len()] {
                let order = |bidi: &ParagraphBidi| -> String {
                    let shown = bidi.line(&text, line.clone());
                    super::run_order_tests::page(&text[line.clone()], &shown)
                };
                assert_eq!(
                    order(&marked),
                    order(&plain),
                    "{text:?} {base:?} {line:?} {marks:?}"
                );
            }
        }
    }
}
