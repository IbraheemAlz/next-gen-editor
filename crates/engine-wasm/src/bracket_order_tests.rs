//! Issue #1449 — `مرحبا 123 (abc) عالم!` in Arial showed the space of ` (` on
//! the wrong side of the bracket: such lines typed and out of a file, their
//! letters as they are marked, clicked, walked over and printed.

use super::full_stop_tests::{Place, document, faces, go, shell};
use super::nav_cursor_tests::apply;
use super::review_record_tests::open;
use super::visual_walk_tests::{Runs, there_and_back};
use super::*;
use format_docx::test_fixtures as fixtures;

const SENTENCE: &str = "مرحبا 123 (abc) عالم!";
const FAMILIES: [&str; 3] = ["Arial", "Times New Roman", "Calibri"];

/// Lines out of a comparison with Word, and other signs between an Arabic word
/// or a number and a Latin word. No number stands behind a Latin word: in a
/// marked run it would not stay with it (#852).
const LINES: [&str; 12] = [
    "المادة 5 (أ) من العقد",
    SENTENCE,
    "سنة 2026 (أولا) ثم 12 - 15 [ب]",
    "مرحبا (كتاب) 123",
    "السعر 50 % (خصم)",
    "نسخة 2 [beta] جديدة",
    "كتاب «The Sea» جديد",
    "قال 3 مرات \"Yes\" ثم خرج",
    "رقم 7 - abc / ثم 12",
    "طلب 45 / (Word) الآن",
    "المقاس 10 - \"XL\" فقط",
    "الرمز 9 !? (ok) تم",
];

/// The letters of `text` in a right-to-left paragraph from left to right, each
/// with its place in the text and whether it is read from the left.
fn ordered(text: &str) -> Vec<(usize, char, bool)> {
    let bidi = text_pipeline::ParagraphBidi::new(text, ShapingDirection::Rtl);
    let mut out = Vec::new();
    for run in bidi.line(text, 0..text.len()).visual_runs {
        let ltr = run.direction == ShapingDirection::Ltr;
        let letters = text[run.range.clone()].char_indices();
        let mut letters: Vec<_> = letters
            .map(|(i, c)| (run.range.start + i, c, ltr))
            .collect();
        if !ltr {
            letters.reverse();
        }
        out.extend(letters);
    }
    out
}

/// The same as text: a bracket by its own name, whichever way it is drawn.
fn on_paper(text: &str) -> String {
    ordered(text).into_iter().map(|(_, c, _)| c).collect()
}

#[test]
fn the_sentence_itself() {
    let (hello, world): (String, String) = (
        "مرحبا".chars().rev().collect(),
        "عالم".chars().rev().collect(),
    );
    assert_eq!(on_paper(SENTENCE), format!("!{world} )abc( 123 {hello}"));
}

fn at(block: u32, offset: usize) -> BridgeLogicalPos {
    bpos_top(block, offset as u32)
}

fn select(e: &mut Engine, block: u32, from: usize, to: usize) -> Vec<BridgeRect> {
    let (start, end) = (at(block, from), at(block, to));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    let Event::SelectionChanged { rects, .. } = apply(e, Command::SetSelection { range, caret })
    else {
        panic!("a selection");
    };
    rects
}

/// What is wrong with paragraph `block`, whose letters have to stand on the
/// page, under the highlight and under the mouse as on paper.
fn misplaced(e: &mut Engine, block: u32, text: &str, what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    for (i, c, ltr) in ordered(text) {
        let ends = [i, i + c.len_utf8()];
        match select(e, block, ends[0], ends[1])[..] {
            [rect] => seen.push((rect, c, if ltr { ends } else { [ends[1], ends[0]] })),
            ref more => wrong.push(format!("{c:?} at {i} is marked at {} places", more.len())),
        }
    }
    /* Two places of the text meet where the direction changes: either is right. */
    let sides = |&(rect, _, [left, right]): &(BridgeRect, char, [usize; 2])| {
        [(rect.x, left), (rect.x + rect.w, right)]
    };
    let sides: Vec<(f32, usize)> = seen.iter().flat_map(sides).collect();
    for (rect, c, _) in &seen {
        for (part, side) in [(0.2, rect.x), (0.8, rect.x + rect.w)] {
            let (x, y) = (rect.x + rect.w * part, rect.y + rect.h / 2.0);
            let click = BridgePoint { x, y };
            let Event::SelectionChanged { caret: bar, .. } =
                apply(e, Command::PlaceCaretAtPoint { page: 0, at: click })
            else {
                panic!("a click on {c:?}");
            };
            let caret = e.selection.as_ref().expect("a caret").caret.clone();
            let meet = |(x, i): &(f32, usize)| (x - side).abs() < 0.5 && caret == at(block, *i);
            let drawn = (bar.x - 1.0..=bar.x + bar.w + 1.0).contains(&side);
            if !drawn || !sides.iter().any(meet) {
                let where_to = (caret.offset, bar.x, side);
                wrong.push(format!("a click on {c:?}, at {part} of it: {where_to:?}"));
            }
        }
    }
    seen.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let read: String = seen.iter().map(|(_, c, _)| c).collect();
    if read != on_paper(text) {
        wrong.push(format!("{read:?}, not {:?}", on_paper(text)));
    }
    wrong
        .into_iter()
        .map(|w| format!("{what}, {text}: {w}"))
        .collect()
}

/// The signs, the numbers and the Latin letters of a line. The PDF names the
/// sign that is drawn: a bracket counts the same whichever way it is open.
fn signs(line: &str) -> String {
    let arabic = |c: char| c.is_alphabetic() && !c.is_ascii();
    let kept = line.chars().filter(|&c| !arabic(c) && c != '\n');
    let one_way = |c| match c {
        '(' => ')',
        '[' => ']',
        '\u{ab}' => '\u{bb}',
        c => c,
    };
    kept.map(one_way).collect()
}

fn printed(e: &Engine) -> String {
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    signs(&format_pdf::test_support::extracted_text(&bytes).concat())
}

/// Out of a file, its runs marked as Word marks them.
#[test]
fn signs_of_a_file_stand_as_in_word() {
    let marked = |text: &str, family: &str| {
        let run = |piece: &str, rtl: &str| {
            format!(
                "<w:r><w:rPr><w:rFonts w:ascii=\"{family}\" w:hAnsi=\"{family}\" \
                 w:cs=\"{family}\"/>{rtl}</w:rPr><w:t xml:space=\"preserve\">{piece}</w:t></w:r>"
            )
        };
        let mut runs = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            let latin = rest.starts_with(|c: char| c.is_ascii_alphabetic());
            let other = |c: char| c.is_ascii_alphabetic() != latin && (!latin || c != ' ');
            let mut piece = &rest[..rest.find(other).unwrap_or(rest.len())];
            if latin {
                piece = piece.trim_end();
            }
            runs += &run(piece, if latin { "" } else { "<w:rtl/>" });
            rest = &rest[piece.len()..];
        }
        format!("<w:p><w:pPr><w:bidi/></w:pPr>{runs}</w:p>")
    };
    let mut wrong = Vec::new();
    for family in FAMILIES {
        let body: String = LINES.iter().map(|text| marked(text, family)).collect();
        let sect = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>";
        let bytes = fixtures::settings_docx(&body, sect, "", "");
        let mut e = shell(open(&bytes), faces().len());
        let paper = printed(&e);
        for (n, text) in LINES.iter().enumerate() {
            wrong.extend(misplaced(&mut e, n as u32, text, family));
            let line = signs(&on_paper(text));
            if !paper.contains(&line) {
                wrong.push(format!("{family}, {text}: no {line:?} in {paper:?}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Typed letter by letter, the caret walked through the line and back.
#[test]
fn signs_stand_right_while_they_are_typed() {
    let mut wrong = Vec::new();
    for family in FAMILIES {
        for text in LINES {
            let mut e = shell(open(&document(family, 24)), faces().len());
            go(&mut e, Place::RightToLeftParagraph, family, 24);
            for c in text.chars() {
                let (at, text) = (None, c.to_string());
                apply(&mut e, Command::InsertText { at, text });
            }
            wrong.extend(misplaced(&mut e, 1, text, family));
        }
        let sentence = tests::test_engine_with_doc(seeded_document(SENTENCE));
        let mut e = shell(sentence, faces().len());
        apply(&mut e, Command::SelectAll);
        let attrs = bridge::TextAttrsPatch {
            font_family: Some(family.to_string()),
            ..Default::default()
        };
        apply(&mut e, Command::ApplyFormatting { range: None, attrs });
        wrong.extend(misplaced(&mut e, 0, SENTENCE, family));
        wrong.extend(there_and_back(&mut e, true, Runs::AsTyped, family).err());
    }
    assert_eq!(wrong, Vec::<String>::new());
}
