//! Issue #1040 — a field whose result has the searched word twice: going to
//! either, replacing it, what the box and the highlight take from it, in every
//! story, in both directions, and that the event log and a snapshot know which
//! one it was.

use crate::insert_over_selection_tests::{
    HOMES, Home, at, enter, outline, run, saved_story, select, source_of,
};
use crate::replay_journal_tests::{Session, recover_from, state_parts};
use crate::review_record_tests::{done, open, p, track};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{FindQuery, MatchTarget};

/// A word: once in line 1, twice in the field of line 2 and once behind it,
/// once in line 3.
struct Text {
    word: &'static str,
    before: &'static str,
    /// The text in front of the field, its result, the text behind it.
    field: [&'static str; 3],
    after: &'static str,
    rtl: bool,
}

const LATIN: Text = Text {
    word: "cat",
    before: "a cat here",
    field: ["See ", "cat and cat", " and a cat."],
    after: "the last cat",
    rtl: false,
};

const ARABIC: Text = Text {
    word: "\u{643}\u{62A}\u{627}\u{628}",
    before: "\u{647}\u{630}\u{627} \u{643}\u{62A}\u{627}\u{628} \u{647}\u{646}\u{627}",
    field: [
        "\u{627}\u{646}\u{638}\u{631} ",
        "\u{643}\u{62A}\u{627}\u{628} \u{648}\u{643}\u{62A}\u{627}\u{628}",
        " \u{623}\u{648} \u{643}\u{62A}\u{627}\u{628}.",
    ],
    after: "\u{622}\u{62E}\u{631} \u{643}\u{62A}\u{627}\u{628}",
    rtl: true,
};

type Place = (u32, (u32, u32));

impl Text {
    fn lines(&self) -> String {
        let line = |content: String| match self.rtl {
            true => format!("<w:p><w:pPr><w:bidi/></w:pPr>{content}</w:p>"),
            false => format!("<w:p>{content}</w:p>"),
        };
        let [front, result, behind] = self.field.map(run);
        [
            p("the start"),
            line(run(self.before)),
            line(format!(
                "{front}<w:fldSimple w:instr=\" REF pets \\h \">{result}</w:fldSimple>{behind}"
            )),
            line(run(self.after)),
            p("the end"),
        ]
        .concat()
    }

    /// The matches in reading order; 1 and 2 are in the field.
    fn places(&self) -> Vec<Place> {
        let lines = [self.before.into(), self.field.concat(), self.after.into()];
        let mut out = Vec::new();
        for (line, text) in (1..).zip(&lines) {
            let len = self.word.len();
            let found = text.match_indices(self.word);
            out.extend(found.map(|(at, _)| (line, (at as u32, (at + len) as u32))));
        }
        assert_eq!(out.len(), 5);
        out
    }

    /// The field.
    fn whole(&self) -> Place {
        let from = self.field[0].len();
        (2, (from as u32, (from + self.field[1].len()) as u32))
    }

    /// What is selected at match `i`: a selection never cuts a field.
    fn selected(&self, i: usize) -> Place {
        match i {
            1 | 2 => self.whole(),
            _ => self.places()[i],
        }
    }

    fn open(&self, home: Home) -> Engine {
        open(&source_of(home, &self.lines()))
    }
}

fn q(text: &str) -> FindQuery {
    FindQuery {
        text: text.into(),
        ..Default::default()
    }
}

fn index(i: usize) -> MatchTarget {
    MatchTarget::Index { index: i as u32 }
}

fn go(word: &str, to: MatchTarget) -> Command {
    Command::GoToMatch { query: q(word), to }
}

fn replace(word: &str, with: &str) -> Command {
    Command::ReplaceMatch {
        query: q(word),
        replacement: with.into(),
    }
}

/// How many matches there are and which one is the current one.
fn found(e: &mut Engine, word: &str) -> (u32, Option<u32>) {
    let (query, first_row, rows) = (q(word), 0, 0);
    match apply(
        e,
        Command::Find {
            query,
            first_row,
            rows,
        },
    ) {
        Event::FindResults { count, current, .. } => (count, current),
        other => panic!("{other:?}"),
    }
}

fn selection(e: &Engine) -> (BridgeLogicalPos, BridgeLogicalPos) {
    let sel = e.selection.as_ref().expect("a selection");
    ordered(sel.anchor.clone(), sel.caret.clone())
}

fn seed(e: &mut Engine) -> String {
    match apply(e, Command::GetFindSeed) {
        Event::FindSeed { text } => text.expect("words"),
        other => panic!("{other:?}"),
    }
}

/// The highlights of the first page: of the other matches, of the one pointed
/// out.
fn highlights(e: &mut Engine, word: &str) -> (Vec<BridgeRect>, Vec<BridgeRect>) {
    let query = q(word);
    let (first_page, last_page) = (0, 0);
    let evt = apply(
        e,
        Command::GetFindHighlights {
            query,
            first_page,
            last_page,
        },
    );
    let Event::FindHighlights { mut pages, .. } = evt else {
        panic!("{evt:?}");
    };
    let page = pages.pop().expect("page 1");
    assert!(pages.is_empty());
    (page.rects, page.current)
}

#[test]
fn next_and_previous_go_to_both() {
    for home in HOMES {
        for text in [LATIN, ARABIC] {
            let mut e = text.open(home);
            enter(&mut e, home);
            select(&mut e, home, 0, (0, 0));
            assert_eq!(found(&mut e, text.word), (5, None), "{home:?}");
            let next = [0, 1, 2, 3, 4, 0].map(|i| (MatchTarget::Next, i));
            let back = [4, 3, 2, 1, 0, 4].map(|i| (MatchTarget::Previous, i));
            for (to, i) in next.into_iter().chain(back) {
                let tag = format!("{home:?} {}: {to:?} to {i}", text.word);
                done(apply(&mut e, go(text.word, to)));
                let (line, (from, end)) = text.selected(i);
                let want = (at(home, line, from), at(home, line, end));
                assert_eq!(selection(&e), want, "{tag}");
                assert_eq!(found(&mut e, text.word), (5, Some(i as u32)), "{tag}");
                assert_eq!(seed(&mut e), text.word, "{tag}");
            }
        }
    }
}

/// Each of the two, with and without review mode: the other one stays, the
/// next one is the one behind it, and Undo takes the one step back.
#[test]
fn replace_changes_the_one_gone_to() {
    for home in HOMES {
        for (text, with) in [(LATIN, "cats"), (ARABIC, "\u{643}\u{62A}\u{628}")] {
            for tracked in [false, true] {
                for i in [1, 2] {
                    let tag = format!("{home:?} {}: {i}, tracked {tracked}", text.word);
                    let mut e = text.open(home);
                    enter(&mut e, home);
                    if tracked {
                        track(&mut e, true);
                    }
                    let before = saved_story(&mut e, home);
                    let steps = e.undo.depth();
                    done(apply(&mut e, go(text.word, index(i))));
                    done(apply(&mut e, replace(text.word, with)));
                    assert_eq!(e.undo.depth(), steps + 1, "{tag}");
                    let new = match tracked {
                        true => format!("<{with}>-{}-", text.word),
                        false => with.to_owned(),
                    };
                    let (one, two) = text.field[1].split_at(match i {
                        1 => text.word.len(),
                        _ => text.field[1].len() - text.word.len(),
                    });
                    let result = match i {
                        1 => format!("{new}{two}"),
                        _ => format!("{one}{new}"),
                    };
                    let [front, _, behind] = text.field;
                    let now = outline(&saved_story(&mut e, home));
                    let want = format!("{front}{{REF pets \\h:{result}}}{behind}");
                    assert_eq!(now[2], want, "{tag}");
                    /* Next goes on behind what was put in. */
                    done(apply(&mut e, go(text.word, MatchTarget::Next)));
                    let places = match text.rtl {
                        true => 4,
                        false => 5, /* "cats" has a cat in it */
                    };
                    let next = i as u32 + (places - 4);
                    assert_eq!(found(&mut e, text.word), (places, Some(next)), "{tag}");
                    done(apply(&mut e, Command::Undo));
                    assert_eq!(saved_story(&mut e, home), before, "{tag}: undone");
                }
            }
        }
    }
}

/// `ReplaceMatch` is in the log as it was sent: what it changes is said by the
/// row before it, and by a snapshot taken there.
#[test]
fn the_log_and_a_snapshot_know_which_one() {
    for home in HOMES {
        for text in [LATIN, ARABIC] {
            for keys in [
                vec![index(2)],
                vec![index(1), MatchTarget::Next],
                vec![index(3), MatchTarget::Previous],
            ] {
                let tag = format!("{home:?} {}: {keys:?}", text.word);
                let mut s = Session::new(text.open(home));
                let base = s.e.snapshot_bytes().expect("a snapshot");
                for to in keys {
                    done(s.run(go(text.word, to)));
                }
                let there = s.e.snapshot_bytes().expect("a snapshot");
                done(s.run(replace(text.word, "x")));
                let live = state_parts(&s.e);
                let now = outline(&saved_story(&mut s.e, home));
                assert!(now[2].contains(&format!("x}}{}", text.field[2])), "{tag}");
                let (last, _) = recover_from(&there, &s.journal[s.journal.len() - 1..]);
                assert!(state_parts(&last) == live, "{tag}: from the snapshot");
                let (all, _) = recover_from(&base, &s.journal);
                assert!(state_parts(&all) == live, "{tag}: from the log");
            }
        }
    }
}

/// The selection covers the whole field; the highlight says which of the two.
#[test]
fn the_highlight_points_at_it() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    for home in HOMES {
        for text in [LATIN, ARABIC] {
            let mut e = text.open(home);
            enter(&mut e, home);
            for i in 0..5 {
                let tag = format!("{home:?} {}: {i}", text.word);
                let evt = apply(&mut e, go(text.word, index(i)));
                let Event::SelectionChanged { rects, .. } = evt else {
                    panic!("{tag}: {evt:?}");
                };
                let (others, current) = highlights(&mut e, text.word);
                assert_eq!(others.len() + current.len(), 5, "{tag}");
                if !matches!(i, 1 | 2) {
                    assert!(current.is_empty(), "{tag}: {current:?}");
                    continue;
                }
                assert_eq!(current.len(), 1, "{tag}");
                let one = current[0];
                let left = rects.iter().map(|r| r.x).fold(f32::MAX, f32::min);
                let right = rects.iter().map(|r| r.x + r.w).fold(f32::MIN, f32::max);
                assert!(near(one.y, rects[0].y), "{tag}");
                assert!(one.w < (right - left) / 2.0, "{tag}");
                let at_side = match (i == 1) != text.rtl {
                    true => near(one.x, left),
                    false => near(one.x + one.w, right),
                };
                assert!(at_side, "{tag}: {one:?} in {rects:?}");
            }
            /* Nobody went to a match: the first the selection covers. */
            let (line, range) = text.whole();
            select(&mut e, home, line, (0, 0));
            assert!(highlights(&mut e, text.word).1.is_empty(), "{home:?}");
            select(&mut e, home, line, range);
            assert_eq!(found(&mut e, text.word), (5, Some(1)), "{home:?}");
            assert_eq!(highlights(&mut e, text.word).1.len(), 1, "{home:?}");
            assert_eq!(seed(&mut e), text.field[1], "{home:?}: the words selected");
        }
    }
}

/// A longer word keeps the match it grew from; another selection ends it.
#[test]
fn a_growing_word_stays_at_its_match() {
    let mut e = LATIN.open(Home::Body);
    done(apply(&mut e, go("cat", index(2))));
    done(apply(&mut e, go("cat and", MatchTarget::FromSelection)));
    assert_eq!(found(&mut e, "cat and"), (2, Some(1)));
    done(apply(&mut e, go("cat and", MatchTarget::Next)));
    assert_eq!(found(&mut e, "cat and"), (2, Some(0)));
    done(apply(&mut e, go("cat and", MatchTarget::Previous)));
    done(apply(&mut e, go("cat", MatchTarget::FromSelection)));
    assert_eq!(found(&mut e, "cat"), (5, Some(2)));
    select(&mut e, Home::Body, 3, (0, 0));
    assert_eq!(found(&mut e, "cat"), (5, None));
    select(&mut e, Home::Body, 2, LATIN.whole().1);
    assert_eq!(found(&mut e, "cat"), (5, Some(1)));
}

#[test]
fn replace_all_takes_them_all_in_one_step() {
    for home in HOMES {
        let mut e = LATIN.open(home);
        enter(&mut e, home);
        done(apply(&mut e, go("cat", index(2))));
        let steps = e.undo.depth();
        let (query, replacement) = (q("cat"), "dog".into());
        done(apply(
            &mut e,
            Command::ReplaceAllMatches { query, replacement },
        ));
        assert_eq!(e.undo.depth(), steps + 1, "{home:?}");
        assert_eq!(found(&mut e, "cat"), (0, None), "{home:?}");
        assert_eq!(found(&mut e, "dog").0, 5, "{home:?}");
    }
}
