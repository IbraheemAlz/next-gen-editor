//! Find and Replace in Arabic and in mixed lines, in every place text can
//! stand: marks and kashidas, whole words, capitals, a word in two formats;
//! and that what review mode records can be taken back exactly.

use super::insert_over_selection_tests::{
    HOMES, Home, enter, outline, run, saved_story, source_of,
};
use super::review_record_tests::{done, open, track};
use super::story_tab_tests::apply;
use super::*;
use bridge::{FindQuery, MatchTarget};

/// "a book"; the lines have it with vowel signs, stretched, with an article,
/// a preposition or an ending, and in two formats.
const BOOK: &str = "\u{643}\u{62A}\u{627}\u{628}";
const PEN: &str = "\u{642}\u{644}\u{645}";

fn formatted(rpr: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn lines() -> String {
    let line = |rtl: bool, content: &[String]| {
        let props = if rtl { "<w:pPr><w:bidi/></w:pPr>" } else { "" };
        format!("<w:p>{props}{}</w:p>", content.concat())
    };
    let ar = |text: &str| formatted("<w:rtl/>", text);
    let bold = |text: &str| formatted("<w:b/><w:bCs/><w:rtl/>", text);
    [
        line(false, &[run("the start")]),
        /* With vowel signs; behind an article and an "and". */
        line(
            true,
            &[ar(
                "\u{647}\u{630}\u{627} \u{643}\u{650}\u{62A}\u{64E}\u{627}\u{628}\u{64C} \
                 \u{62C}\u{62F}\u{64A}\u{62F} \u{648}\u{627}\u{644}\u{643}\u{62A}\u{627}\u{628}",
            )],
        ),
        /* Stretched; with an ending; "library", another word. */
        line(
            true,
            &[ar(
                "\u{643}\u{640}\u{640}\u{62A}\u{627}\u{628} \u{648}\u{643}\u{62A}\u{627}\u{628}\u{629} \
                 \u{648}\u{645}\u{643}\u{62A}\u{628}\u{629}",
            )],
        ),
        /* In an English line. */
        line(
            false,
            &[
                run("The word "),
                ar(BOOK),
                run(" means book; "),
                ar(BOOK),
                run(" again, Book and BOOK."),
            ],
        ),
        /* English words in an Arabic line. */
        line(
            true,
            &[
                ar("\u{643}\u{644}\u{645}\u{629} "),
                run("book"),
                ar(&format!(" \u{62A}\u{639}\u{646}\u{64A} {BOOK} \u{648} ")),
                run("book"),
                ar(" \u{645}\u{631}\u{629}"),
            ],
        ),
        /* Half of each word is bold. */
        line(
            true,
            &[
                bold("\u{643}\u{62A}"),
                ar("\u{627}\u{628} \u{62B}\u{645} "),
                run("bo"),
                formatted("<w:b/>", "ok"),
            ],
        ),
        line(false, &[run("the end")]),
    ]
    .concat()
}

#[derive(Clone, Copy, Default, Debug)]
struct Ask {
    text: &'static str,
    case: bool,
    words: bool,
    harakat: bool,
    letters: bool,
}

fn query(ask: Ask) -> FindQuery {
    FindQuery {
        text: ask.text.into(),
        match_case: ask.case,
        whole_words: ask.words,
        match_harakat: ask.harakat,
        same_letters: ask.letters,
    }
}

fn count(e: &mut Engine, ask: Ask) -> u32 {
    let (query, first_row, rows) = (query(ask), 0, 0);
    let find = Command::Find {
        query,
        first_row,
        rows,
    };
    match apply(e, find) {
        Event::FindResults { count, .. } => count,
        other => panic!("{other:?}"),
    }
}

/// What a search finds, and what the lines are once it is replaced by "a pen"
/// (`None`: as they were).
fn cases() -> Vec<(Ask, u32, [Option<String>; 5])> {
    let book = Ask {
        text: BOOK,
        ..Default::default()
    };
    let latin = Ask {
        text: "book",
        ..Default::default()
    };
    let vowels = "\u{643}\u{650}\u{62A}\u{64E}\u{627}\u{628}\u{64C}";
    let first = |a: &str, b: &str| {
        Some(format!(
            "\u{647}\u{630}\u{627} {a} \u{62C}\u{62F}\u{64A}\u{62F} \u{648}\u{627}\u{644}{b}"
        ))
    };
    let second = |a: &str, b: &str| {
        Some(format!(
            "{a} \u{648}{b}\u{629} \u{648}\u{645}\u{643}\u{62A}\u{628}\u{629}"
        ))
    };
    let third = |ar: &str, [a, b, c]: [&str; 3]| {
        Some(format!("The word {ar} means {a}; {ar} again, {b} and {c}."))
    };
    let fourth = |ar: &str, en: &str| {
        Some(format!(
            "\u{643}\u{644}\u{645}\u{629} {en} \u{62A}\u{639}\u{646}\u{64A} {ar} \u{648} {en} \
             \u{645}\u{631}\u{629}"
        ))
    };
    let fifth = |ar: &str, en: &str| Some(format!("{ar} \u{62B}\u{645} {en}"));
    let same = ["book", "Book", "BOOK"];
    let stretched = "\u{643}\u{640}\u{640}\u{62A}\u{627}\u{628}";
    vec![
        (
            book,
            8,
            [
                first(PEN, PEN),
                second(PEN, PEN),
                third(PEN, same),
                fourth(PEN, "book"),
                fifth(PEN, "book"),
            ],
        ),
        (
            Ask {
                words: true,
                ..book
            },
            6,
            [
                first(PEN, BOOK),
                second(PEN, BOOK),
                third(PEN, same),
                fourth(PEN, "book"),
                fifth(PEN, "book"),
            ],
        ),
        (
            Ask {
                harakat: true,
                ..book
            },
            7,
            [
                first(vowels, PEN),
                second(PEN, PEN),
                third(PEN, same),
                fourth(PEN, "book"),
                fifth(PEN, "book"),
            ],
        ),
        (
            Ask {
                text: "\u{643}\u{650}\u{62A}\u{64E}\u{627}\u{628}\u{64C}",
                harakat: true,
                ..book
            },
            1,
            [first(PEN, BOOK), None, None, None, None],
        ),
        (
            latin,
            6,
            [
                None,
                None,
                third(BOOK, [PEN, PEN, PEN]),
                fourth(BOOK, PEN),
                fifth(BOOK, PEN),
            ],
        ),
        (
            Ask {
                case: true,
                ..latin
            },
            4,
            [
                None,
                None,
                third(BOOK, [PEN, "Book", "BOOK"]),
                fourth(BOOK, PEN),
                fifth(BOOK, PEN),
            ],
        ),
        (
            Ask {
                text: stretched,
                ..book
            },
            8,
            [
                first(PEN, PEN),
                second(PEN, PEN),
                third(PEN, same),
                fourth(PEN, "book"),
                fifth(PEN, "book"),
            ],
        ),
    ]
}

/// The lines without the marks of what review mode records, `new` or not.
fn read(xml: &str) -> Vec<String> {
    let mut lines = outline(xml);
    lines.pop();
    lines
}

fn replace_all(ask: Ask, with: &str) -> Command {
    Command::ReplaceAllMatches {
        query: query(ask),
        replacement: with.into(),
    }
}

/// [`cases`]; beside the body the first of each script is enough.
fn cases_in(home: Home) -> Vec<(Ask, u32, [Option<String>; 5])> {
    let mut all = cases();
    if home != Home::Body {
        all.truncate(5);
        all.drain(1..4);
    }
    all
}

#[test]
fn every_word_is_found_and_replaced_in_every_place() {
    for home in HOMES {
        let source = source_of(home, &lines());
        for (ask, many, want) in cases_in(home) {
            let tag = format!("{home:?} {ask:?}");
            let mut e = open(&source);
            assert_eq!(count(&mut e, ask), many, "{tag}");
            let before = saved_story(&mut e, home);
            let old = read(&before);
            let new: Vec<String> = old
                .iter()
                .enumerate()
                .map(|(i, line)| match i {
                    1..=5 => want[i - 1].clone().unwrap_or_else(|| line.clone()),
                    _ => line.clone(),
                })
                .collect();
            for tracked in [false, true] {
                track(&mut e, tracked);
                done(apply(&mut e, replace_all(ask, PEN)));
                if tracked {
                    done(apply(&mut e, Command::RejectAllRevisions));
                    assert_eq!(saved_story(&mut e, home), before, "{tag}: rejected");
                    done(apply(&mut e, Command::Undo));
                    done(apply(&mut e, Command::AcceptAllRevisions));
                }
                assert_eq!(read(&saved_story(&mut e, home)), new, "{tag} {tracked}");
                if tracked {
                    done(apply(&mut e, Command::Undo));
                }
                done(apply(&mut e, Command::Undo));
                assert_eq!(saved_story(&mut e, home), before, "{tag}: one step");
            }
        }
    }
}

/// One after the other with Replace, from a click in front of the first: the
/// same text as Replace All, and the same look.
#[test]
fn replace_one_by_one_ends_like_replace_all() {
    for home in HOMES {
        let source = source_of(home, &lines());
        for (ask, many, _) in cases_in(home) {
            let tag = format!("{home:?} {ask:?}");
            let mut all = open(&source);
            done(apply(&mut all, replace_all(ask, PEN)));
            let mut e = open(&source);
            enter(&mut e, home);
            for left in (0..many).rev() {
                let to = MatchTarget::Next;
                let query = query(ask);
                done(apply(&mut e, Command::GoToMatch { query, to }));
                let query = self::query(ask);
                let replacement = PEN.into();
                let cmd = Command::ReplaceMatch { query, replacement };
                done(apply(&mut e, cmd));
                assert_eq!(count(&mut e, ask), left, "{tag}");
            }
            let [one, both] = [&mut e, &mut all].map(|e| saved_story(e, home));
            assert_eq!(one, both, "{tag}");
        }
    }
}
