//! Epic #555 row 2 — لا is two letters to the caret, however a face draws it:
//! the arrows, a click and Shift stop in the middle of the sign, what is typed
//! there stands between the two, Backspace takes the lam and Delete the alef.
//! Measured in Word for the web and in Google Docs.

use super::full_stop_tests::{PLACES, document, faces, go, shell};
use super::nav_cursor_tests::apply;
use super::review_record_tests::{open, track};
use super::*;

/// The faces of the editor with Arabic letters: in Noto the alef is a glyph
/// without a width, in Amiri two halves meet, in the other two the pair is one
/// glyph.
const FACES: [&str; 4] = ["NotoNaskhArabic", "Amiri", "Cairo", "ScheherazadeNew"];

/// Words with the pair in them: what stands in front of it, the lam and the
/// alef with their marks, what stands behind.
const WORDS: [[&str; 4]; 10] = [
    ["", "ل", "ا", ""],
    ["", "ل", "أ", ""],
    ["", "ل", "إ", ""],
    ["", "ل", "آ", ""],
    ["", "لَ", "ا", ""],
    ["", "لَّ", "ا", ""],
    ["", "لِ", "أَ", ""],
    ["س", "ل", "ا", "م"],
    ["ا", "ل", "أ", "مر"],
    ["الذين ", "ل", "ا", " يبخلون"],
];

fn engine_in(face: &str, doc: DocumentTree) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    let root = env!("CARGO_MANIFEST_DIR");
    let path = format!("{root}/../../ts/public/fonts/{face}-Regular.ttf");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let font = LoadedFont::parse("test-arabic".to_string(), bytes).expect("a face");
    e.fonts.insert("test-arabic".to_string(), Arc::new(font));
    e
}

/// Where the caret is, and where it stands: the bar is drawn to the left of its
/// place in text read from the right (issue #1233).
fn caret(e: &mut Engine) -> (u32, f32) {
    let (at, bar) = bar(e);
    (at, bar.x + bar.w)
}

fn bar(e: &mut Engine) -> (u32, BridgeRect) {
    match e.selection_changed() {
        Event::SelectionChanged { caret, .. } => {
            let at = e.selection.as_ref().expect("a caret").caret.offset;
            (at, caret)
        }
        other => panic!("{other:?}"),
    }
}

fn put(e: &mut Engine, offset: u32) {
    let at = bpos_top(0, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

fn press(e: &mut Engine, direction: MoveDirection, extend: bool) -> (u32, f32) {
    apply(e, Command::MoveCaret { direction, extend });
    caret(e)
}

fn text(e: &Engine) -> String {
    e.undo
        .current()
        .nth_paragraph(0)
        .expect("text")
        .text
        .clone()
}

/// Every face with every word: a new engine, and where the pair begins, where
/// its middle is and where it ends.
fn every_pair(mut look_at: impl FnMut(&str, Engine, [u32; 3])) {
    for face in FACES {
        for [front, lam, alef, behind] in WORDS {
            let word = [front, lam, alef, behind].concat();
            let start = front.len();
            let middle = start + lam.len();
            let places = [start, middle, middle + alef.len()].map(|at| at as u32);
            let what = format!("{word} in {face}");
            look_at(&what, engine_in(face, seeded_document(&word)), places);
        }
    }
}

/// `x` is well inside of `from`..`to`.
#[track_caller]
fn in_the_middle(x: f32, from: f32, to: f32, what: &str) {
    let part = (x - from) / (to - from);
    assert!((0.3..=0.7).contains(&part), "{what}: at {part} of the sign");
}

#[test]
fn the_arrows_stop_in_the_middle_of_the_sign() {
    every_pair(|what, mut e, [start, middle, end]| {
        put(&mut e, start);
        let (_, right) = caret(&mut e);
        let (at, x) = press(&mut e, MoveDirection::Left, false);
        assert_eq!(at, middle, "{what}");
        let (at, left) = press(&mut e, MoveDirection::Left, false);
        assert_eq!(at, end, "{what}");
        in_the_middle(x, right, left, what);
        assert_eq!(press(&mut e, MoveDirection::Right, false), (middle, x));
        assert_eq!(press(&mut e, MoveDirection::Right, false), (start, right));
    });
}

#[test]
fn a_letter_goes_between_the_two_after_a_click() {
    every_pair(|what, mut e, [start, middle, end]| {
        put(&mut e, end);
        let (_, left) = caret(&mut e);
        put(&mut e, start);
        let (_, right) = caret(&mut e);
        let line = e.document_geometry().expect("the lines").remove(0);
        for part in [0.4, 0.6] {
            let at = BridgePoint {
                x: left + (right - left) * part,
                y: line.y_top + line.height / 2.0,
            };
            apply(&mut e, Command::PlaceCaretAtPoint { page: 0, at });
            assert_eq!(caret(&mut e).0, middle, "{what}, a click at {part}");
        }
        let before = text(&e);
        let (at, letter) = (None, "ن".to_string());
        apply(&mut e, Command::InsertText { at, text: letter });
        let (front, behind) = before.split_at(middle as usize);
        assert_eq!(text(&e), format!("{front}ن{behind}"), "{what}");
    });
}

/// With Shift one letter is marked, half of the sign.
#[test]
fn shift_marks_half_of_the_sign() {
    every_pair(|what, mut e, [start, middle, end]| {
        put(&mut e, end);
        let (_, left) = caret(&mut e);
        put(&mut e, start);
        let (_, right) = caret(&mut e);
        for (reached, least, most) in [(middle, 0.3, 0.7), (end, 0.99, 1.01)] {
            let (at, _) = press(&mut e, MoveDirection::Left, true);
            assert_eq!(at, reached, "{what}");
            let Event::SelectionChanged { rects, .. } = e.selection_changed() else {
                panic!("a selection");
            };
            let part = rects.iter().map(|r| r.w).sum::<f32>() / (right - left);
            assert!((least..=most).contains(&part), "{what}: {part} is marked");
        }
    });
}

#[test]
fn backspace_takes_the_lam_and_delete_the_alef() {
    every_pair(|what, mut e, [start, middle, end]| {
        let before = text(&e);
        let without = |from: u32, to: u32| {
            let (from, to) = (from as usize, to as usize);
            format!("{}{}", &before[..from], &before[to..])
        };
        let by_word = false;
        put(&mut e, middle);
        let forward = true;
        apply(&mut e, Command::DeleteAtCaret { forward, by_word });
        assert_eq!(text(&e), without(middle, end), "{what}");
        apply(&mut e, Command::Undo);
        assert_eq!(text(&e), before, "{what}, undone");

        /* A mark of the lam goes first, one at a time (issue #776). */
        put(&mut e, middle);
        let marks = before[start as usize..middle as usize].chars().count();
        for _ in 0..marks {
            let forward = false;
            apply(&mut e, Command::DeleteAtCaret { forward, by_word });
        }
        assert_eq!(text(&e), without(start, middle), "{what}");
    });
}

/// The two in two runs, a mark in a third between them, and an alef that was
/// typed later while changes are recorded.
#[test]
fn the_two_letters_may_look_different() {
    let run = |start: u32, end: u32, red: bool| engine::StyleRun {
        start,
        end,
        style: engine::SpanStyle {
            color: red.then_some([200, 0, 0, 255]),
            rtl: Some(true),
            ..Default::default()
        },
    };
    for face in FACES {
        for (word, from, to, middle) in [
            ("لام", 2, 4, 2),
            ("لام", 0, 2, 2),
            ("لَام", 2, 4, 4),
            ("لَام", 4, 6, 4),
        ] {
            let mut doc = seeded_document(word);
            let mut p = doc.nth_paragraph(0).expect("text").clone();
            let all = word.len() as u32;
            let runs = [
                run(0, from, false),
                run(from, to, true),
                run(to, all, false),
            ];
            p.spans = runs.into_iter().filter(|r| r.start < r.end).collect();
            doc.blocks.set(0, engine::Block::Paragraph(p));
            let mut e = engine_in(face, doc);
            let what = format!("{word} in {face}, {from}..{to} red");
            put(&mut e, 0);
            let (_, right) = caret(&mut e);
            let (at, x) = press(&mut e, MoveDirection::Left, false);
            assert_eq!(at, middle, "{what}");
            let (_, left) = press(&mut e, MoveDirection::Left, false);
            in_the_middle(x, right, left, &what);
        }
        let mut e = engine_in(face, seeded_document("ل"));
        track(&mut e, true);
        put(&mut e, 2);
        let (at, alef) = (None, "ا".to_string());
        apply(&mut e, Command::InsertText { at, text: alef });
        let (end, left) = caret(&mut e);
        let (middle, x) = press(&mut e, MoveDirection::Right, false);
        let (start, right) = press(&mut e, MoveDirection::Right, false);
        assert_eq!([start, middle, end], [0, 2, 4], "{face}, recorded");
        in_the_middle(x, right, left, &format!("{face}, recorded"));
    }
}

/// In every place text is typed in the arrows meet every letter once, each
/// further left on its line than the one before.
#[test]
fn in_every_place_of_a_document() {
    const TEXT: &str = "لا لَا لأ لإ لآ سلام";
    let letters = grapheme_slots::grapheme_boundaries(TEXT);
    for family in ["Noto Naskh Arabic", "Amiri", "Cairo", "Scheherazade New"] {
        let bytes = document(family, 28);
        for place in PLACES {
            let what = format!("{family}, {place:?}");
            let mut e = shell(open(&bytes), faces().len());
            go(&mut e, place, family, 28);
            let (at, text) = (None, TEXT.to_string());
            apply(&mut e, Command::InsertText { at, text });
            let mut met = vec![bar(&mut e)];
            for _ in 1..letters.len() {
                press(&mut e, MoveDirection::Right, false);
                met.push(bar(&mut e));
            }
            met.reverse();
            let start = met[0].0;
            let stops: Vec<u32> = met.iter().map(|(at, _)| at - start).collect();
            assert_eq!(stops, letters, "{what}");
            for pair in met.windows(2) {
                let [(at, a), (next, b)] = [&pair[0], &pair[1]];
                let further = b.y > a.y + a.h / 2.0 || b.x < a.x - 0.5;
                assert!(further, "{what}: {at} at {a:?}, {next} at {b:?}");
            }
            for (at, _) in &met[1..] {
                let (on, _) = press(&mut e, MoveDirection::Left, false);
                assert_eq!(on, *at, "{what}, on again");
            }
        }
    }
}
