//! Issue #1227 — Left and Right along lines of Arabic text, Latin words,
//! numbers, signs and objects, from one end to the other and back, with and
//! without Shift: every press goes one place on in the text and moves the drawn
//! caret, every place of the text is met, and the walk ends.

use super::nav_cursor_tests::{apply, engine_with};
use super::varied_documents::Rng;
use super::*;
use bridge::{Direction, HeaderFooterArea};
use std::collections::BTreeSet;
use unicode_segmentation::UnicodeSegmentation;

/// Where the caret is, and where it is drawn.
#[derive(Clone, PartialEq)]
pub(super) struct Place {
    pub(super) at: BridgeLogicalPos,
    /// The line it is on: its paragraph and where it starts.
    pub(super) line: BridgeLogicalPos,
    pub(super) x: f32,
    /// Inside the formula there.
    inside: Option<SelectionKind>,
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let steps = self.at.path.steps.iter().map(|s| match s {
            BridgePathStep::Block { idx } => format!("{idx}"),
            BridgePathStep::Cell { row, col } => format!("r{row}c{col}"),
        });
        let path = steps.collect::<Vec<_>>().join("/");
        let (at, line, x) = (self.at.offset, self.line.offset, self.x);
        write!(f, "{path}:{at} at {x:.1} on {line}")?;
        match self.inside {
            Some(_) => write!(f, " in a formula"),
            None => Ok(()),
        }
    }
}

pub(super) fn place(e: &mut Engine) -> Place {
    let mut sel = e.selection.clone().expect("a caret");
    /* With Shift: where the next press goes on from. */
    (_, sel.caret) = e.extension_ends().expect("a caret");
    let geom = e.geometry_at_caret(&sel.caret).expect("the lines");
    let inside = matches!(sel.kind, SelectionKind::Equation { .. });
    let line = match inside {
        true => geom.iter().find(|l| {
            let holds = |r: &RunGeom| r.formula.is_some() && r.src_start == sel.anchor.offset;
            l.path == sel.anchor.path && l.runs.iter().any(holds)
        }),
        false => caret_line(&geom, &sel.caret, e.caret_line_hint),
    }
    .expect("the caret is on a line");
    let x = match inside {
        true => match e.selection_changed() {
            Event::SelectionChanged { caret, .. } => caret.x,
            other => panic!("{other:?}"),
        },
        false => slot_x_for_byte_with_affinity(line, sel.caret.offset, e.caret_affinity),
    };
    Place {
        at: sel.caret,
        line: BridgeLogicalPos {
            path: line.path.clone(),
            offset: line.start_byte,
        },
        x,
        inside: inside.then_some(sel.kind),
    }
}

/// What is wrong with a walk, in a sentence.
pub(super) type Walked<T> = Result<T, String>;

/// All that is wrong, at once.
fn all_well(complaints: impl IntoIterator<Item = Walked<()>>) {
    let all: Vec<String> = complaints.into_iter().filter_map(Result::err).collect();
    let some = &all[..all.len().min(12)];
    assert!(all.is_empty(), "{} walks: {some:#?}", all.len());
}

/// Whether `direction` leads on in the text from `at`.
fn leads_on(e: &Engine, at: &BridgeLogicalPos, direction: MoveDirection) -> bool {
    let rtl = e.paragraph_direction_at(&at.path) == ShapingDirection::Rtl;
    (direction == MoveDirection::Right) != rtl
}

/// Every place `direction` leads to, until the caret rests.
fn walk(e: &mut Engine, direction: MoveDirection, extend: bool) -> Walked<Vec<Place>> {
    let mut all = vec![place(e)];
    loop {
        let before = all[all.len() - 1].clone();
        apply(e, Command::MoveCaret { direction, extend });
        let now = place(e);
        if now == before {
            return Ok(all);
        }
        /* Into a formula and out of it the caret may stay where it is. */
        if now.inside.is_none() && before.inside.is_none() {
            let (first, second) = match leads_on(e, &before.at, direction) {
                true => (&before.at, &now.at),
                false => (&now.at, &before.at),
            };
            let on = first != second && ordered(first.clone(), second.clone()).0 == *first;
            /* With Shift one sees what is taken, not where the caret stands. */
            let moved = now.line != before.line || (now.x - before.x).abs() > 0.5;
            let seen = extend || moved;
            if !(on && seen) {
                return Err(format!("{direction:?}: {before:?} -> {now:?}"));
            }
        }
        all.push(now);
        if all.len() == 5_000 {
            return Err(format!("{direction:?}: does not end"));
        }
    }
}

/// Every place a reader sees in the text of the story in front.
fn places_of_the_text(e: &Engine) -> BTreeSet<(usize, u32)> {
    e.with_selection_doc(|d| {
        let walk = CaretWalk::of(d);
        let mut all = BTreeSet::new();
        for (n, path) in doc_paragraph_paths(d).iter().enumerate() {
            let seen = walk.steps(path).expect("a paragraph");
            let ends = seen.text.grapheme_indices(true).map(|(i, _)| i);
            for at in ends.chain([seen.text.len()]) {
                all.insert((n, seen.to_stored(at as u32, SeamSide::Before)));
            }
        }
        all
    })
}

fn met(e: &Engine, places: &[Place]) -> Vec<(usize, u32)> {
    let paths = e.with_selection_doc(doc_paragraph_paths);
    let number = |p: &Place| {
        let path = bridge_to_engine_path(p.at.path.clone());
        paths.iter().position(|q| *q == path).expect("a paragraph")
    };
    let text = places.iter().filter(|p| p.inside.is_none());
    text.map(|p| (number(p), p.at.offset)).collect()
}

/// How sure the text is to have one place on the page for each of its own.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Runs {
    /// Marked by this editor: as the rules of Unicode order the text.
    AsTyped,
    /// Marked by whoever wrote the file.
    Anyhow,
}

/// A walk ends at the end of the text.
fn to_the_end(e: &Engine, last: &Place) -> Walked<()> {
    let ends = e.with_selection_doc(|d| {
        let end = story_edge_pos(d, true);
        end == last.at || CaretWalk::of(d).nothing_between(&last.at, &end)
    });
    match ends {
        true => Ok(()),
        false => Err(format!("the walk ends at {last:?}")),
    }
}

/// The whole story, there and back, plainly and with Shift. `rtl`: the way its
/// paragraphs are read.
pub(super) fn there_and_back(e: &mut Engine, rtl: bool, runs: Runs, what: &str) -> Walked<()> {
    go_through(e, rtl, runs).map_err(|why| format!("{what}: {why}"))
}

fn go_through(e: &mut Engine, rtl: bool, runs: Runs) -> Walked<()> {
    let (on, back) = match rtl {
        true => (MoveDirection::Left, MoveDirection::Right),
        false => (MoveDirection::Right, MoveDirection::Left),
    };
    let start = e.with_selection_doc(|d| story_edge_pos(d, false));
    let range = BridgeLogicalRange {
        start: start.clone(),
        end: start.clone(),
    };
    let caret = start;
    apply(e, Command::SetSelection { range, caret });
    walk(e, back, false)?;
    let there = walk(e, on, false)?;
    let mut again = walk(e, back, false)?;
    again.reverse();
    let same = |a: &Place, b: &Place| {
        (&a.at, &a.line, &a.inside) == (&b.at, &b.line, &b.inside) && (a.x - b.x).abs() < 0.1
    };
    let differs = there.iter().zip(&again).position(|(a, b)| !same(a, b));
    if differs.is_some() || there.len() != again.len() {
        let i = differs.unwrap_or(there.len().min(again.len()));
        let near = |all: &[Place]| all[i.saturating_sub(2)..(i + 2).min(all.len())].to_vec();
        return Err(format!("there {:?}, back {:?}", near(&there), near(&again)));
    }
    to_the_end(e, &there[there.len() - 1])?;
    if runs == Runs::AsTyped {
        let met = met(e, &there);
        let all: BTreeSet<_> = met.iter().copied().collect();
        let text = places_of_the_text(e);
        /* What has no width and is no letter (a soft hyphen) is at the place of
        what stands beside it. */
        let is_letter = |at: &BridgeLogicalPos| {
            let path = bridge_to_engine_path(at.path.clone());
            e.with_selection_doc(|d| {
                let rest = d.paragraph_at_path(&path)?.text.get(at.offset as usize..)?;
                rest.chars().next()
            })
            .is_some_and(char::is_alphabetic)
        };
        let drawn = |at: &BridgeLogicalPos| {
            let geom = e.geometry_at_caret(at).expect("the lines");
            let line = caret_line(&geom, at, LineHint::Following).expect("a line");
            let x = slot_x_for_byte(line, at.offset);
            let mut on_it = there.iter().filter(|p| p.line.offset == line.start_byte);
            !is_letter(at) && on_it.any(|p| p.at.path == at.path && (p.x - x).abs() < 0.5)
        };
        let paths = e.with_selection_doc(doc_paragraph_paths);
        let mut missed = text.difference(&all).filter(|(n, at)| {
            !drawn(&BridgeLogicalPos {
                path: to_bridge_pos(EnginePos::new(paths[*n].clone(), 0)).path,
                offset: *at,
            })
        });
        if let Some(at) = missed.next() {
            return Err(format!("never at {at:?} and {} more", missed.count()));
        }
        if let Some(at) = all.difference(&text).next() {
            return Err(format!("{at:?} is no place in the text"));
        }
        let mut seen = BTreeSet::new();
        for (p, at) in there.iter().filter(|p| p.inside.is_none()).zip(met) {
            if !seen.insert(at) {
                return Err(format!("again at {p:?}"));
            }
        }
    }
    let shift = |why: String| format!("with Shift, {why}");
    let held = walk(e, on, true).map_err(shift)?;
    to_the_end(e, &held[held.len() - 1]).map_err(shift)?;
    /* Issue #1456 — its end is drawn where the caret stands there, also behind
    a field it took whole. */
    let caret = |p: &Place| there.iter().find(|q| q.at == p.at && q.inside.is_none());
    let elsewhere =
        |p: &&Place| caret(p).is_some_and(|q| q.line == p.line && (q.x - p.x).abs() > 0.5);
    if let Some(p) = held.iter().find(elsewhere) {
        let caret = caret(p);
        return Err(shift(format!(
            "the end is drawn at {p:?}, not at {caret:?}"
        )));
    }
    let anchor = e.selection.clone().expect("a selection").anchor;
    /* A floating object at that end stays outside of it (#987). */
    let rests = |p: BridgeLogicalPos| e.with_selection_doc(|d| CaretWalk::of(d).before_floats(p));
    let other_end = rests(held[0].at.clone());
    assert_eq!(rests(anchor), other_end, "Shift holds the other end");
    walk(e, back, true).map_err(shift)?;
    Ok(())
}

pub(super) fn typed(e: &mut Engine, text: &str) {
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            apply(e, Command::SplitParagraph { at: None });
        }
        if !line.is_empty() {
            let text = line.to_string();
            apply(e, Command::InsertText { at: None, text });
        }
    }
}

pub(super) fn read_all(e: &mut Engine, rtl: bool) {
    apply(e, Command::SelectAll);
    let direction = match rtl {
        true => Direction::Rtl,
        false => Direction::Ltr,
    };
    apply(
        e,
        Command::SetParagraphDirection {
            range: None,
            direction,
        },
    );
}

pub(super) const LINES: [&str; 22] = [
    "قال الأستاذ: لا إله إلا الله",
    "إلا",
    "سعر 25 ريال",
    "هذا Word جيد",
    "رقم ٢٥ هنا",
    "نص (Word) نص",
    "English كلمة here",
    "كتب محمد Word 2024 في 25 يوم.",
    "The word مرحبا means 25 hello",
    "قال: «Word 2024»، ثم ٢٤/١٢ و 24/12/2026!",
    "كَتَبَ لا 50% (٣,٥) Word-2 إلا",
    "Word",
    "25",
    "«",
    "هذا Word",
    "Word هذا",
    "25 ريال",
    "سعر 25",
    "abc 12 ابج 34 def ٥٦ دهو",
    "a\tب 1\tc د",
    "سطر Word\u{2028}Word سطر 2",
    "plain English, 25 words (or so)",
];

#[test]
fn the_arrows_go_through_the_whole_line() {
    all_well([true, false].into_iter().flat_map(|rtl| {
        LINES.map(|text| {
            let mut e = engine_with(DocumentTree::from_text(""));
            typed(&mut e, text);
            read_all(&mut e, rtl);
            let what = format!("{text:?}, rtl {rtl}");
            there_and_back(&mut e, rtl, Runs::AsTyped, &what)
        })
    }));
}

/// In front of a number in an Arabic line the caret is on its right side.
#[test]
fn a_number_and_a_latin_word_are_entered_from_the_right() {
    for text in ["سعر 25 ريال", "هذا Word جيد", "رقم ٢٥ هنا", "نص (Word) نص"]
    {
        let mut e = engine_with(DocumentTree::from_text(""));
        typed(&mut e, text);
        let home = bpos_top(0, 0);
        let range = BridgeLogicalRange {
            start: home.clone(),
            end: home.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret: home });
        let there = walk(&mut e, MoveDirection::Left, false).expect(text);
        assert_eq!(
            there.last().unwrap().at.offset as usize,
            text.len(),
            "{text}"
        );
        let word = text.find(|c: char| c.is_ascii_alphanumeric() || "٢".contains(c));
        let word = word.unwrap() as u32;
        let front = there.iter().position(|p| p.at.offset == word).unwrap();
        assert!(there[front + 1].x < there[front].x);
        let inner: Vec<u32> = there[front + 1..].iter().map(|p| p.at.offset).collect();
        assert!(inner[0] > word, "{text}: {inner:?}");
    }
}

#[test]
fn over_several_lines_and_paragraphs() {
    let long = "هذه فقرة طويلة نكتبها كي تمتد على أكثر من سطر واحد في الصفحة مع كلمة Microsoft \
                Word في نهايته، ونرى أين يبدأ السطر الأول (25%) وأين يبدأ Office 365 السطر الثاني \
                وما بعده من الأسطر في عام 2026 وما يليه من أعوام ٢٠٢٧ و ٢٠٢٨.";
    let english = "This is a paragraph in English that goes on over several lines of the page, with \
                   مرحبا بكم في مكة and the year 2026 or ٢٠٢٧ in it, so that a line starts with a \
                   word that is read the other way, as كتاب does here, and here again: كتاب جديد.";
    all_well([true, false].into_iter().flat_map(|rtl| {
        [long, english].map(|text| {
            let mut e = engine_with(DocumentTree::from_text(""));
            typed(&mut e, &format!("{text}\n\nWord 25\n{text} {text}\nابج"));
            read_all(&mut e, rtl);
            let what = format!("rtl {rtl}: {text:.40}");
            there_and_back(&mut e, rtl, Runs::AsTyped, &what)
        })
    }));
}

/// Cells, a header, a note, a text box.
#[test]
fn in_every_home_of_text() {
    let mut walked = Vec::new();
    for rtl in [true, false] {
        let first = if rtl {
            "ابج 25 Word"
        } else {
            "abc كلمة 25"
        };
        let mut e = engine_with(DocumentTree::from_text(""));
        typed(&mut e, first);
        apply(&mut e, Command::InsertTableAtCaret { rows: 2, cols: 2 });
        for text in ["سعر 25 ريال", "English كلمة", "", "Word"] {
            typed(&mut e, text);
            let direction = MoveDirection::NextCell;
            apply(
                &mut e,
                Command::MoveCaret {
                    direction,
                    extend: false,
                },
            );
        }
        read_all(&mut e, rtl);
        let what = format!("cells, rtl {rtl}");
        walked.push(cells_there_and_back(&mut e, rtl).map_err(|why| format!("{what}: {why}")));

        for home in ["header", "note", "text box"] {
            let mut e = engine_with(DocumentTree::from_text("page"));
            apply(
                &mut e,
                match home {
                    "note" => Command::InsertFootnote {
                        at: Some(bpos_top(0, 4)),
                    },
                    "header" => Command::EnterHeaderFooter {
                        page: 0,
                        area: HeaderFooterArea::Header,
                        slot: None,
                    },
                    _ => Command::InsertTextBox {
                        at: None,
                        width_emu: 1_000_000,
                        height_emu: 900_000,
                    },
                },
            );
            assert!(e.story_active());
            typed(&mut e, "سعر 25 ريال Word\nEnglish كلمة here (25)");
            read_all(&mut e, rtl);
            let what = format!("{home}, rtl {rtl}");
            walked.push(there_and_back(&mut e, rtl, Runs::AsTyped, &what));
        }
    }
    all_well(walked);
}

/// Shift+arrows select whole rows of a table, so only the plain walk.
fn cells_there_and_back(e: &mut Engine, rtl: bool) -> Walked<()> {
    let (on, back) = match rtl {
        true => (MoveDirection::Left, MoveDirection::Right),
        false => (MoveDirection::Right, MoveDirection::Left),
    };
    apply(
        e,
        Command::MoveCaret {
            direction: MoveDirection::DocHome,
            extend: false,
        },
    );
    walk(e, back, false)?;
    let there = walk(e, on, false)?;
    let again = walk(e, back, false)?;
    let text = places_of_the_text(e);
    for places in [there, again] {
        let all: BTreeSet<_> = met(e, &places).into_iter().collect();
        if all != text {
            return Err(format!("{all:?} of {text:?}"));
        }
    }
    Ok(())
}

const WORDS: [&str; 34] = [
    "كلمة",
    "في",
    "لا",
    "كَتَبَ",
    "إلى",
    "مكة",
    "الأول",
    "ؤ",
    "و",
    "Word",
    "a",
    "of",
    "Office",
    "it's",
    "25",
    "2026",
    "3.5",
    "1,000",
    "٢٥",
    "٣",
    "50%",
    "24/12",
    "(",
    ")",
    "«",
    "»",
    ".",
    "،",
    "؟",
    "-",
    "/",
    "\"",
    "\u{2028}",
    "\t",
];

fn some_text(r: &mut Rng, words: usize) -> String {
    let mut out = String::new();
    for _ in 0..words {
        out.push_str(r.pick::<&str>(&WORDS));
        if r.chance(70) {
            out.push(' ');
        }
    }
    out
}

/// `doc` with pictures, in the text and floating, at places of its text.
fn with_pictures(r: &mut Rng, mut doc: DocumentTree) -> DocumentTree {
    for block in 0..doc.blocks.len() {
        for _ in 0..r.below(3) {
            let p = doc.blocks[block].as_paragraph().expect("text");
            let bounds: Vec<usize> = p.text.grapheme_indices(true).map(|(i, _)| i).collect();
            let at = bounds.get(r.below(bounds.len() + 1)).copied();
            let at = at.unwrap_or(p.text.len()) as u32;
            let png = engine::ImageBlob {
                content_type: "image/png".into(),
                data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
            };
            let at = EnginePos::new(EngineBlockPath::top(block as u32), at);
            doc = doc.insert_inline_image_at(at, png, 300_000, 200_000);
            if r.chance(40) {
                let mut p = doc.blocks[block].as_paragraph().expect("text").clone();
                let objects = p.inline_objects.len();
                p.inline_objects[r.below(objects)].anchor = Some(Box::default());
                doc.blocks.set(block, engine::Block::Paragraph(p));
            }
        }
    }
    doc
}

/// `doc` with a floating picture at byte `at` of its first paragraph.
fn with_a_float(doc: &DocumentTree, at: u32) -> DocumentTree {
    let png = engine::ImageBlob {
        content_type: "image/png".into(),
        data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
    };
    let at = EnginePos::new(EngineBlockPath::top(0), at);
    let mut doc = doc.insert_inline_image_at(at, png, 300_000, 200_000);
    let mut p = doc.blocks[0].as_paragraph().expect("text").clone();
    p.inline_objects[0].anchor = Some(Box::default());
    doc.blocks.set(0, engine::Block::Paragraph(p));
    doc
}

/// A floating picture has no place in its line: the letters beside it keep
/// theirs, to the pixel, and one press goes over one of them.
#[test]
fn a_floating_picture_moves_no_letter() {
    const PICTURE: u32 = '\u{FFFC}'.len_utf8() as u32;
    let mut walked = Vec::new();
    for (text, rtl) in [("Head of it", false), ("رأس النص", true)] {
        let mut e = engine_with(DocumentTree::from_text(""));
        typed(&mut e, text);
        read_all(&mut e, rtl);
        let places = |e: &Engine, picture: Option<u32>| {
            let geom = e.geometry_at_caret(&bpos_top(0, 0)).expect("the lines");
            let of_text = |s: &CaretSlot| match picture {
                Some(at) if s.byte == at => None,
                Some(at) if s.byte > at => Some((s.byte - PICTURE, s.x)),
                _ => Some((s.byte, s.x)),
            };
            let mut all: Vec<(u32, f32)> = geom[0].slots.iter().filter_map(of_text).collect();
            all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            all.dedup_by(|a, b| a.0 == b.0 && (a.1 - b.1).abs() < 0.01);
            all
        };
        let alone = places(&e, None);
        /* In front of a word: letters that join would be drawn apart. */
        let starts = |at: &usize| text[..*at].is_empty() || text[..*at].ends_with(' ');
        for at in text.char_indices().map(|(at, _)| at).filter(starts) {
            let doc = with_a_float(e.undo.current(), at as u32);
            let mut e = engine_with(doc);
            let beside = places(&e, Some(at as u32));
            assert_eq!(alone.len(), beside.len(), "{text:?}, a picture at {at}");
            for (a, b) in alone.iter().zip(&beside) {
                let same = a.0 == b.0 && (a.1 - b.1).abs() < 0.01;
                assert!(same, "{text:?}, a picture at {at}: {a:?} is at {b:?}");
            }
            let what = format!("{text:?}, a picture at {at}");
            walked.push(there_and_back(&mut e, rtl, Runs::AsTyped, &what));
        }
    }
    all_well(walked);
}

/// A floating picture where a line ends stands on that line, the text behind it
/// on the next one: the caret goes on into it.
#[test]
fn past_a_floating_picture_between_two_lines() {
    let mut walked = Vec::new();
    for rtl in [true, false] {
        let mut e = engine_with(DocumentTree::from_text(""));
        typed(&mut e, &"هذا Word ثم 25 من English كلمة ".repeat(8));
        read_all(&mut e, rtl);
        let lines = e.geometry_at_caret(&bpos_top(0, 0)).expect("the lines");
        let starts: Vec<u32> = lines.iter().map(|l| l.start_byte).skip(1).collect();
        assert!(starts.len() > 1, "several lines");
        for start in starts {
            let mut e = engine_with(with_a_float(e.undo.current(), start));
            let what = format!("rtl {rtl}, a picture in front of {start}");
            walked.push(there_and_back(&mut e, rtl, Runs::Anyhow, &what));
        }
    }
    all_well(walked);
}

/// The end of a selection stays off hidden text (#857): beside words that are
/// read two ways the next press goes on past it all the same.
#[test]
fn shift_goes_on_past_hidden_text() {
    let mut walked = Vec::new();
    for (text, rtl) in [("abc العربية def", false), ("سعر Word هنا", true)] {
        let ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
        for at in ends {
            let mut e = engine_with(DocumentTree::from_text(""));
            typed(&mut e, &format!("{}xyz{}", &text[..at], &text[at..]));
            read_all(&mut e, rtl);
            let [from, to] = [at, at + 3].map(|o| to_engine_pos(bpos_top(0, o as u32)));
            let hidden = SpanStyle {
                vanish: Some(true),
                ..Default::default()
            };
            let mut e = engine_with(e.undo.current().apply_style(from, to, hidden));
            let (on, back) = match rtl {
                true => (MoveDirection::Left, MoveDirection::Right),
                false => (MoveDirection::Right, MoveDirection::Left),
            };
            let mut both_ways = || {
                let held = walk(&mut e, on, true)?;
                to_the_end(&e, &held[held.len() - 1])?;
                walk(&mut e, back, true).map(|_| ())
            };
            walked.push(both_ways().map_err(|why| format!("hidden at {at} of {text:?}: {why}")));
        }
    }
    all_well(walked);
}

/// Runs marked at random, as another program may have left them.
fn marked_anyhow(r: &mut Rng, mut doc: DocumentTree) -> DocumentTree {
    for block in 0..doc.blocks.len() {
        let mut p = doc.blocks[block].as_paragraph().expect("text").clone();
        let bounds: Vec<usize> = p.text.grapheme_indices(true).map(|(i, _)| i).collect();
        let mut from = 0;
        let mut spans = Vec::new();
        for &at in &bounds {
            if at > from && r.chance(25) {
                spans.push((from, at));
                from = at;
            }
        }
        spans.push((from, p.text.len()));
        p.spans = spans
            .into_iter()
            .filter(|(from, to)| from < to)
            .map(|(from, to)| engine::StyleRun {
                start: from as u32,
                end: to as u32,
                style: SpanStyle {
                    rtl: r.chance(50).then_some(true),
                    ..Default::default()
                },
            })
            .collect();
        doc.blocks.set(block, engine::Block::Paragraph(p));
    }
    doc
}

/// `FROM=4 ROUNDS=100` walks through more of them.
#[test]
fn any_mix_of_words() {
    let number = |name: &str, or: u64| {
        let set = std::env::var(name).ok();
        set.and_then(|s| s.parse().ok()).unwrap_or(or)
    };
    let from = number("FROM", 0);
    all_well((from..from + number("ROUNDS", 4)).flat_map(|seed| {
        let mut r = Rng::new(seed);
        let rtl = r.chance(60);
        let mut e = engine_with(DocumentTree::from_text(""));
        for n in 0..1 + r.below(3) {
            if n > 0 {
                apply(&mut e, Command::SplitParagraph { at: None });
            }
            let words = [3, 8, 24][r.below(3)];
            typed(&mut e, &some_text(&mut r, words));
        }
        read_all(&mut e, rtl);
        let what = format!("seed {seed}, rtl {rtl}");
        let words = there_and_back(&mut e, rtl, Runs::AsTyped, &what);
        let pictures = with_pictures(&mut r, e.undo.current().clone());
        let mut e = engine_with(pictures.clone());
        let what = format!("{what}, pictures");
        let objects = there_and_back(&mut e, rtl, Runs::Anyhow, &what);
        let mut e = engine_with(marked_anyhow(&mut r, pictures));
        let what = format!("{what}, marked anyhow");
        [
            words,
            objects,
            there_and_back(&mut e, rtl, Runs::Anyhow, &what),
        ]
    }));
}

/// Equations, pictures, note marks and fields in Arabic and in English lines:
/// the arrows go into a formula from both sides and out again.
#[test]
fn past_equations_pictures_and_note_marks() {
    let mut walked = Vec::new();
    for (text, rtl) in [
        ("ابج دهو", true),
        ("abc def", false),
        ("سعر Word هنا", true),
        ("say كلمة now", false),
    ] {
        let mut places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        places.push(text.len());
        for at in places {
            for object in ["equation", "picture", "note", "field", "field code"] {
                let new = engine_with(DocumentTree::from_text(""));
                let mut e = super::formula_tests::with_fonts(new);
                typed(&mut e, text);
                read_all(&mut e, rtl);
                let caret = bpos_top(0, at as u32);
                let range = BridgeLogicalRange {
                    start: caret.clone(),
                    end: caret.clone(),
                };
                let put = Command::SetSelection {
                    range,
                    caret: caret.clone(),
                };
                apply(&mut e, put);
                match object {
                    "equation" => {
                        let linear = "x+y".to_string();
                        let replace = false;
                        apply(&mut e, Command::InsertEquation { linear, replace });
                    }
                    "picture" => {
                        let png = engine::ImageBlob {
                            content_type: "image/png".into(),
                            data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
                        };
                        let doc = e.undo.current().clone();
                        let at = to_engine_pos(caret);
                        e = engine_with(doc.insert_inline_image_at(at, png, 300_000, 200_000));
                    }
                    "note" => {
                        apply(&mut e, Command::InsertFootnote { at: Some(caret) });
                        apply(&mut e, Command::ExitHeaderFooter);
                    }
                    _ => {
                        let kind = bridge::FieldKind::Page;
                        let at = Some(caret);
                        apply(&mut e, Command::InsertField { at, kind });
                        let enabled = object == "field code";
                        apply(&mut e, Command::SetFieldCodeView { enabled });
                    }
                }
                let what = format!("{object} at {at} of {text:?}");
                walked.push(there_and_back(&mut e, rtl, Runs::AsTyped, &what));
            }
        }
    }
    all_well(walked);
}

/// From the first paragraph into the third and back.
fn passes(e: &mut Engine, rtl: bool, extend: bool) -> Walked<()> {
    let (on, back) = match rtl {
        true => (MoveDirection::Left, MoveDirection::Right),
        false => (MoveDirection::Right, MoveDirection::Left),
    };
    apply(
        e,
        Command::MoveCaret {
            direction: MoveDirection::DocHome,
            extend: false,
        },
    );
    let text = e.undo.current().to_plain_text();
    let most = 2 * text.graphemes(true).count() + 10;
    for (direction, goal) in [(on, 2), (back, 0)] {
        let mut trace = Vec::new();
        while !matches!(place(e).at.path.steps[0], BridgePathStep::Block { idx } if idx == goal) {
            apply(e, Command::MoveCaret { direction, extend });
            trace.push(place(e));
            if trace.len() > most {
                let last = &trace[trace.len() - 4..];
                return Err(format!("{direction:?}, Shift {extend}: caught at {last:?}"));
            }
        }
    }
    Ok(())
}

/// A placeholder and a check box are one thing to the caret: a step into one
/// selects it, the next one leaves it on the other side, wherever it stands in
/// its line and whichever way it is read.
#[test]
fn past_placeholders_and_check_boxes() {
    const BOX: &str = "<w14:checkbox \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
         <w14:checked w14:val=\"0\"/></w14:checkbox>";
    const PROMPT: &str = "<w:showingPlcHdr/><w:text/>";
    let run = |text: &str, rtl: bool| {
        let mark = if rtl { "<w:rtl/>" } else { "" };
        format!("<w:r><w:rPr>{mark}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let control = |props: &str, text: &str, rtl: bool| {
        format!(
            "<w:sdt><w:sdtPr><w:id w:val=\"7\"/>{props}</w:sdtPr>\
             <w:sdtContent>{}</w:sdtContent></w:sdt>",
            run(text, rtl)
        )
    };
    let objects = [
        ("Latin prompt", control(PROMPT, "Click here", false)),
        ("Arabic prompt", control(PROMPT, "انقر هنا", true)),
        (
            "long Latin prompt",
            control(PROMPT, &"Click here to enter text. ".repeat(8), false),
        ),
        (
            "long Arabic prompt",
            control(PROMPT, &"انقر هنا لإدخال النص. ".repeat(8), true),
        ),
        ("check box", control(BOX, "\u{2610}", false)),
        ("Arabic check box", control(BOX, "\u{2610}", true)),
    ];
    let mut walked = Vec::new();
    for rtl in [true, false] {
        let [before, after] = match rtl {
            true => ["الاسم: ", " ريال"],
            false => ["Name: ", " here"],
        }
        .map(|text| run(text, rtl));
        let bidi = if rtl { "<w:bidi/>" } else { "" };
        let paragraph = |inner: &str| format!("<w:p><w:pPr>{bidi}</w:pPr>{inner}</w:p>");
        for (what, object) in &objects {
            for (place, line) in [
                ("alone", object.clone()),
                ("first", format!("{object}{after}")),
                ("in the middle", format!("{before}{object}{after}")),
                ("last", format!("{before}{object}")),
            ] {
                let first = paragraph(&run("ab", false));
                let body = [first.clone(), paragraph(&line), first].concat();
                let bytes = format_docx::test_fixtures::docx_with_body(&body);
                let doc = format_docx::read_docx(&bytes).expect("it opens").document;
                for extend in [false, true] {
                    let mut e = engine_with(doc.clone());
                    let what = format!("{what}, {place}, rtl {rtl}");
                    let passed = passes(&mut e, rtl, extend);
                    walked.push(passed.map_err(|why| format!("{what}: {why}")));
                }
            }
        }
    }
    all_well(walked);
}

/// With Shift, one press takes a placeholder whole and one press gives it
/// back, in a line of either direction.
#[test]
fn shift_takes_a_placeholder_in_one_press() {
    const PROMPT: &str = "<w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:showingPlcHdr/><w:text/></w:sdtPr>\
         <w:sdtContent><w:r><w:t>Click here</w:t></w:r></w:sdtContent></w:sdt>";
    for rtl in [false, true] {
        let (before, after, bidi, mark, on, back) = match rtl {
            false => (
                "abc ",
                " def",
                "",
                "",
                MoveDirection::Right,
                MoveDirection::Left,
            ),
            true => (
                "ابج ",
                " دهو",
                "<w:bidi/>",
                "<w:rtl/>",
                MoveDirection::Left,
                MoveDirection::Right,
            ),
        };
        let run = |text: &str| {
            format!("<w:r><w:rPr>{mark}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
        };
        let (first, last) = (run(before), run(after));
        let body = format!("<w:p><w:pPr>{bidi}</w:pPr>{first}{PROMPT}{last}</w:p>");
        let bytes = format_docx::test_fixtures::docx_with_body(&body);
        let mut e = engine_with(format_docx::read_docx(&bytes).expect("it opens").document);
        let start = before.len() as u32;
        let end = start + "Click here".len() as u32;
        let anchor = bpos_top(0, start - 1);
        let range = BridgeLogicalRange {
            start: anchor.clone(),
            end: anchor.clone(),
        };
        let caret = anchor.clone();
        apply(&mut e, Command::SetSelection { range, caret });
        for (direction, leads_to) in [
            (on, start),
            (on, end),
            (on, end + 1),
            (back, end),
            (back, start),
            (back, start - 1),
        ] {
            let extend = true;
            apply(&mut e, Command::MoveCaret { direction, extend });
            let sel = e.selection.clone().unwrap();
            let ends = (sel.anchor, sel.caret.offset);
            assert_eq!(ends, (anchor.clone(), leads_to), "rtl {rtl}, {direction:?}");
        }
    }
}

/// `25` marked as Arabic in front of an unmarked `abc`: the page shows `abc25`,
/// and the seam of the two is its left and its right edge.
#[test]
fn a_seam_at_both_edges_of_the_line() {
    let mut doc = DocumentTree::from_text("25abc");
    let mut p = doc.blocks[0].as_paragraph().expect("text").clone();
    p.props.direction = Some(engine::TextDirection::Rtl);
    p.spans = vec![engine::StyleRun {
        start: 0,
        end: 2,
        style: SpanStyle {
            rtl: Some(true),
            ..Default::default()
        },
    }];
    doc.blocks.set(0, engine::Block::Paragraph(p));
    let mut e = engine_with(doc);
    all_well([there_and_back(&mut e, true, Runs::Anyhow, "25abc")]);
}
