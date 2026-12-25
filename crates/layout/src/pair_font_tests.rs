//! Issue #1489 — the two brackets or quotation marks of a pair come from one
//! face, the one the font of their run gives, whatever stands beside each: in a
//! font without Arabic letters the one beside an Arabic word came from the font
//! that stands in for those, or from a third one. Where they stand is
//! `sign_order_tests`' affair.

use crate::boxes::LineBox;
use crate::sign_order_tests::{Marks, laid_out, plain_runs, stack};
use text_pipeline::{ShapingDirection, is_paired_sign};

/// Around a Latin word, an Arabic one, a number and each other; the signs that
/// belong to a word behind it.
const LINES: [&str; 9] = [
    "مرحبا 123 (abc) عالم!",
    "مرحبا (abc) عالم.",
    "مرحبا (كتاب) عالم، ثم",
    "المادة 5 (أ) من العقد",
    "كتاب «The Sea» جديد",
    "قال \"Yes\" ثم \"نعم\".",
    "نسخة 2 [beta] {جديدة}",
    "قال “كتاب «البحر»” ثم ‘ok’",
    "(مرحبا)",
];

/// The character and the face of every glyph of `line`, by their place in
/// `text`.
fn faces(line: &LineBox, text: &str) -> Vec<(usize, char, String)> {
    let mut out = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            let c = text[at..].chars().next().expect("a letter");
            out.push((at, c, run.font.to_string()));
        }
    }
    out.sort();
    out
}

#[test]
fn both_signs_of_a_pair_come_from_the_font_of_their_run() {
    let fonts = stack();
    let named = [
        ("Liberation Serif", "liberation-serif"),
        ("Times New Roman", "liberation-serif"),
        ("Carlito", "carlito"),
        ("Liberation Sans", "liberation"),
        /* It has Arabic letters: all of the line is in it. */
        ("Amiri", "amiri"),
    ];
    let mut wrong = Vec::new();
    for text in LINES {
        for (family, id) in named {
            for base in [ShapingDirection::Rtl, ShapingDirection::Ltr] {
                for marks in [Marks::AsTyped, Marks::AllMarked, Marks::Unmarked] {
                    let spans = plain_runs(text, base, marks, family);
                    let line = laid_out(&fonts, text, base, &spans);
                    let seen = faces(&line, text);
                    for (at, c, face) in &seen {
                        let is_word = |c: char| c.is_alphabetic() && !c.is_ascii();
                        let front = text[..*at].chars().next_back();
                        let mut right = !is_paired_sign(*c) || face == id;
                        /* A stop or a comma right behind an Arabic word is in
                        the face of that word, read from the right as it is. */
                        let stop = matches!(c, '.' | '\u{60c}') && front.is_some_and(is_word);
                        if stop && base == ShapingDirection::Rtl && marks != Marks::Unmarked {
                            let word = seen.iter().rfind(|(before, ..)| before < at);
                            right = word.is_some_and(|(_, _, f)| f == face);
                        }
                        if !right {
                            wrong.push(format!(
                                "{text}, {family}, {base:?}, {marks:?}: {c:?} at {at} in {face}"
                            ));
                        }
                    }
                }
            }
        }
    }
    let first = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "{}: {first:#?}", wrong.len());
}

/// Only an Arabic font stands in for these: the signs of Arabic text are its
/// own where it has them, else those of the numbers.
/// Quotation marks typed into a left-to-right line of theirs: #1499.
#[test]
fn a_pair_in_an_arabic_font_is_of_one_font() {
    let fonts = stack();
    let ways = [
        (ShapingDirection::Rtl, Marks::AsTyped),
        (ShapingDirection::Rtl, Marks::AllMarked),
        (ShapingDirection::Rtl, Marks::Unmarked),
        (ShapingDirection::Ltr, Marks::AllMarked),
    ];
    for family in ["Traditional Arabic", "Simplified Arabic", "Sakkal Majalla"] {
        for (text, (base, marks)) in LINES.iter().flat_map(|t| ways.map(|w| (*t, w))) {
            let spans = plain_runs(text, base, marks, family);
            let seen = faces(&laid_out(&fonts, text, base, &spans), text);
            /* Noto Naskh has these two and no bracket. */
            for guillemets in [true, false] {
                let signs = seen.iter().filter(|(_, c, _)| is_paired_sign(*c));
                let signs = signs.filter(|(_, c, _)| "«»".contains(*c) == guillemets);
                let mut faces: Vec<&str> = signs.map(|(_, _, f)| f.as_str()).collect();
                faces.dedup();
                assert!(
                    faces.len() < 2,
                    "{text}, {family}, {base:?}, {marks:?}: {seen:?}"
                );
            }
        }
    }
    let spans = plain_runs(
        LINES[0],
        ShapingDirection::Rtl,
        Marks::AsTyped,
        "Traditional Arabic",
    );
    let line = laid_out(&fonts, LINES[0], ShapingDirection::Rtl, &spans);
    let seen = faces(&line, LINES[0]);
    let brackets = seen.iter().filter(|(_, c, _)| "()".contains(*c));
    assert_eq!(brackets.filter(|f| f.2 == "amiri").count(), 2, "{seen:?}");
}

/// What the font that stands in does not have comes from the font of the run
/// too, not from a third one: the same sign behind a word and behind a number.
#[test]
fn a_sign_the_arabic_font_lacks_comes_from_the_font_of_its_run() {
    let fonts = stack();
    let text = "كتاب% - قلم/ورق; نعم? 5% - 6/7";
    for (family, id) in [
        ("Times New Roman", "liberation-serif"),
        ("Calibri", "carlito"),
        ("Arial", "liberation"),
    ] {
        let base = ShapingDirection::Rtl;
        let spans = plain_runs(text, base, Marks::AsTyped, family);
        let seen = faces(&laid_out(&fonts, text, base, &spans), text);
        let signs = seen.iter().filter(|(_, c, _)| "%-/;?".contains(*c));
        let faces: Vec<&str> = signs.map(|(_, _, f)| f.as_str()).collect();
        assert_eq!(faces, [id; 8], "{family}: {seen:?}");
    }
}

/// A sign the font of the run does not have stays with its word, and one that
/// carries a mark is drawn with it by one font.
#[test]
fn no_other_sign_leaves_its_word() {
    let fonts = stack();
    let faces_in = |text: &str| {
        let base = ShapingDirection::Rtl;
        let spans = plain_runs(text, base, Marks::AsTyped, "Liberation Serif");
        faces(&laid_out(&fonts, text, base, &spans), text)
    };
    let ornate = faces_in("قال ﴿كتاب﴾ ثم، نعم. 5");
    let word = &ornate[0].2;
    assert_eq!(word, "noto-naskh");
    let letters = ornate.iter().filter(|(_, c, _)| *c != '5');
    let of_word = |f: &(usize, char, String)| f.2 == *word;
    assert!(letters.clone().all(of_word), "{ornate:?}");

    let marked = faces_in("قال (\u{64b}كتاب ثم");
    let sign: Vec<_> = marked.iter().filter(|(_, c, _)| *c == '(').collect();
    assert_eq!(sign.len(), 2, "the bracket and its mark: {marked:?}");
    assert_eq!(sign[0].2, sign[1].2);
}
