//! Issue #1271 — `w:jc` `distribute`: what moves apart, and by how much.
//! Measured in Word's own PDF (`tools/layout-compare`, `make_probes.py`,
//! `justify-strokes`), which draws these very texts.

use super::*;
use crate::boxes::{ParagraphBox, StyleSpan};
use crate::layout_paragraph;
use crate::paragraph::arabic_shaping_tests::{config, span, stack};
use text_pipeline::ShapingDirection;

const LINE: f32 = 300.0;

fn near(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.05, "{what}: {a}, not {b}");
}

/// The text as a document holds it: every run says how it reads.
fn spans(runs: &[(&str, RunOrder)]) -> (String, Vec<StyleSpan>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    for (run, order) in runs {
        let mut s = span(text.len(), text.len() + run.len());
        s.fx.order = Some(*order);
        text.push_str(run);
        spans.push(s);
    }
    (text, spans)
}

fn lay(
    text: &str,
    spans: &[StyleSpan],
    alignment: Alignment,
    base: ShapingDirection,
    width: f32,
) -> ParagraphBox {
    let fonts = stack("amiri");
    layout_paragraph(ParagraphConfig {
        base_direction: base,
        ..config(&fonts, text, spans, alignment, width)
    })
}

/// How far each character of a line goes, from left to right.
fn advances(line: &LineBox, text: &str) -> Vec<(char, f32)> {
    let mut out: Vec<(usize, f32)> = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            match out.last_mut() {
                Some(last) if last.0 == at => last.1 += g.x_advance,
                _ => out.push((at, g.x_advance)),
            }
        }
    }
    let of = |(at, advance): (usize, f32)| (text[at..].chars().next().unwrap(), advance);
    out.into_iter().map(of).collect()
}

/// How much further each character of the one line of `text` goes than in a
/// line nobody stretches, and where that line begins and ends.
fn moved(runs: &[(&str, RunOrder)], base: ShapingDirection) -> (Vec<(char, f32)>, f32, f32) {
    let (text, spans) = spans(runs);
    let line = |alignment| lay(&text, &spans, alignment, base, LINE).lines.remove(0);
    let (plain, spread) = (line(Alignment::Start), line(Alignment::Distribute));
    let by = advances(&spread, &text)
        .into_iter()
        .zip(advances(&plain, &text))
        .map(|((c, now), (_, was))| (c, now - was));
    let left = spread.origin.x;
    (by.collect(), left, left + spread.width)
}

const LTR: RunOrder = RunOrder::LeftToRight;
const RTL: RunOrder = RunOrder::RightToLeft;

/// "Distributed", "2026", "well-known", "no break" with a no-break space: from
/// margin to margin, every two characters as far apart as the next two.
#[test]
fn the_letters_of_a_line_move_apart_alike() {
    for text in [
        "Distributed",
        "2026",
        "well-known",
        "no\u{A0}break",
        "AV",
        "e\u{301}te\u{301}",
    ] {
        let (by, left, right) = moved(&[(text, LTR)], ShapingDirection::Ltr);
        near(left, 0.0, text);
        near(right, LINE, text);
        let (last, front) = by.split_last().unwrap();
        near(last.1, 0.0, text);
        assert!(front[0].1 > 5.0, "{text}: {by:?}");
        for (c, by) in front {
            near(*by, front[0].1, &format!("{text}, {c}"));
        }
    }
}

/// "in by the fifth working day.": a space takes half its width more than the
/// two gaps beside it.
#[test]
fn a_space_takes_half_its_width_ahead_of_the_letters() {
    let text = "in by the fifth";
    let (by, _, right) = moved(&[(text, LTR)], ShapingDirection::Ltr);
    near(right, LINE, text);
    let gap = by[0].1;
    /* Liberation Sans: a space is 0.278 em. */
    let half = 0.278 * 24.0 / 2.0;
    for (c, by) in &by[..by.len() - 1] {
        match c {
            ' ' => near(*by, 2.0 * gap + half, text),
            c if *c == text.chars().nth(1).unwrap() || *by < gap - 0.05 => {
                /* The letter in front of a space: its gap is the space's. */
                near(*by, 0.0, &format!("{text}, {c}"));
            }
            c => near(*by, gap, &format!("{text}, {c}")),
        }
    }
}

/// A line that wrapped has less room than half its spaces: its letters stay.
#[test]
fn a_line_that_wrapped_moves_its_spaces_only() {
    let text = "The harbour handled eleven percent more containers than in the year before";
    let (_, spans) = spans(&[(text, LTR)]);
    let lay = |alignment| lay(text, &spans, alignment, ShapingDirection::Ltr, 620.0);
    let (both, spread) = (lay(Alignment::Justify), lay(Alignment::Distribute));
    let line = |p: &ParagraphBox| advances(&p.lines[0], text);
    assert_eq!(both.lines.len(), 2);
    for ((c, a), (_, b)) in line(&both).into_iter().zip(line(&spread)) {
        near(a, b, &format!("{c}"));
    }
    /* The last one is spread, that of `both` is not. */
    let ends = |p: &ParagraphBox| p.lines[1].origin.x + p.lines[1].width;
    near(ends(&spread), 620.0, "the last line");
    assert!(ends(&both) < 400.0);
}

/// "العقد الأول", "دار", and "Word" and numbers in a right-to-left run: the
/// spaces take it all, and a line without one is centred.
#[test]
fn arabic_letters_stay_together_and_a_single_word_is_centred() {
    let rtl = ShapingDirection::Rtl;
    for text in ["العقد الأول", "العقد 480,000", "Word 2026"] {
        let (by, left, right) = moved(&[(text, RTL)], rtl);
        near(left, 0.0, text);
        near(right, LINE, text);
        for (c, by) in by.iter().filter(|(c, _)| *c != ' ') {
            near(*by, 0.0, &format!("{text}, {c}"));
        }
    }
    for text in ["المحاكم", "دار", "Word", "2026"] {
        let (by, left, right) = moved(&[(text, RTL)], rtl);
        assert!(by.iter().all(|(_, by)| *by == 0.0), "{text}: {by:?}");
        near(left, LINE - right, text);
        assert!(left > 100.0, "{text}: {left}");
    }
    /* Arabic letters no run says anything about. */
    let (_, left, right) = moved(&[("دار", LTR)], ShapingDirection::Ltr);
    near(left, LINE - right, "دار");
}

/// Latin letters beside an Arabic word move apart, the word stays one.
#[test]
fn an_arabic_word_stays_whole_beside_latin_letters() {
    let runs = [("كتاب ", RTL), ("Word", LTR)];
    let (by, left, right) = moved(&runs, ShapingDirection::Rtl);
    near(left, 0.0, "left");
    near(right, LINE, "right");
    let gap = by[0].1;
    assert!(gap > 10.0, "{by:?}");
    for (i, (c, by)) in by.iter().enumerate() {
        match c {
            'W' | 'o' | 'r' => near(*by, gap, "a Latin letter"),
            ' ' => assert!(*by > 2.0 * gap, "{by}"),
            _ => near(*by, 0.0, &format!("{i} {c}")),
        }
    }
}

/// "tab", a tab, "one": what stands in front of the tab keeps its place.
#[test]
fn only_the_text_behind_a_tab_is_spread() {
    let (by, _, right) = moved(&[("tab\tone", LTR)], ShapingDirection::Ltr);
    near(right, LINE, "right");
    assert!(by[..4].iter().all(|(_, by)| *by == 0.0), "{by:?}");
    assert!(by[4].1 > 50.0, "{by:?}");
    near(by[4].1, by[5].1, "alike");
}

/// The line is as wide as its cell: another width is another line. An empty
/// one stays where it is.
#[test]
fn a_distributed_line_goes_by_the_width_it_has() {
    let (text, spans) = spans(&[("Distributed", LTR)]);
    let at = |width| {
        lay(
            &text,
            &spans,
            Alignment::Distribute,
            ShapingDirection::Ltr,
            width,
        )
    };
    let (narrow, wide) = (at(LINE), at(2.0 * LINE));
    assert_eq!(narrow.flow.fits_from, None);
    near(wide.lines[0].width, 2.0 * narrow.lines[0].width, "twice");
    for alignment in [Alignment::Distribute, Alignment::Start] {
        let empty = lay("", &[], alignment, ShapingDirection::Rtl, LINE);
        assert_eq!(empty.lines.len(), 1);
        near(empty.lines[0].origin.x, LINE, "the caret of an empty line");
    }
}
