//! Issue #1271 — which letters are drawn out, by how much, and how it looks.

use super::*;
use crate::boxes::ParagraphBox;
use crate::paragraph::arabic_shaping_tests::{SHIPPED, config, drawn_out, span, stack};
use crate::paragraph::{layout_paragraph, layout_paragraph_fragment};
use crate::{BreakRules, WrapCutout, layout_paragraph_wrapped};
use text_pipeline::{Alignment, FontStack};

const PX: f32 = 24.0;
const KASHIDA: [Alignment; 3] = [
    Alignment::LowKashida,
    Alignment::MediumKashida,
    Alignment::HighKashida,
];

fn near(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.05, "{what}: {a}, not {b}");
}

/// A place of each kind, in a text whose spaces are `space` wide.
fn place(typed: bool, first: bool, turn: Turn, space: f32) -> Place {
    Place {
        joint: Joint { typed, first, turn },
        at: 0,
        word: 0..1,
        space,
    }
}

/// Lines of Word's own PDF (Times New Roman 14: a space is 3.5 pt wide): how
/// many joints of a kind, and what Word gave to each and to a space.
#[test]
fn a_line_shares_its_room_as_words_does() {
    use Turn::{Never, Second, Third};
    let typed = |turn| place(true, true, turn, 3.5);
    let seen = |turn| place(false, true, turn, 3.5);
    let other = |turn| place(false, false, turn, 3.5);
    let lines = [
        (13.0, vec![(2, seen(Never), 6.5)], (9, 0.0)),
        (
            36.4,
            vec![(1, seen(Never), 10.5), (11, other(Second), 1.78)],
            (13, 0.43),
        ),
        (
            47.1,
            vec![
                (2, seen(Never), 10.5),
                (9, other(Second), 2.27),
                (4, other(Third), 0.0),
            ],
            (9, 0.54),
        ),
        (
            94.0,
            vec![(7, other(Second), 5.26), (12, other(Third), 3.04)],
            (11, 1.81),
        ),
        (
            19.4,
            vec![(2, typed(Third), 9.68), (6, seen(Never), 0.0)],
            (10, 0.0),
        ),
        (
            79.5,
            vec![(1, typed(Never), 16.17), (11, seen(Third), 5.75)],
            (10, 0.0),
        ),
        /* Lines Shift+Enter ends: "المحاكم", "تسليم العقد". */
        (
            287.7,
            vec![(2, other(Second), 71.92), (2, other(Third), 71.92)],
            (0, 0.0),
        ),
        (
            274.8,
            vec![
                (1, seen(Third), 48.79),
                (1, other(Second), 38.09),
                (4, other(Third), 38.32),
            ],
            (1, 34.61),
        ),
    ];
    for (room, kinds, (spaces, of_space)) in lines {
        let places = || {
            kinds
                .iter()
                .flat_map(|(n, place, _)| std::iter::repeat_n(place, *n))
        };
        let shares = Shares::of(places(), &vec![3.5; spaces], room);
        for (_, place, want) in &kinds {
            let got = shares.at(place);
            assert!(
                (got - want).abs() < 0.25,
                "{room}, {:?}: {got}, not {want}",
                place.joint
            );
        }
        let given: f32 = places().map(|p| shares.at(p)).sum();
        if spaces > 0 {
            let got = shares.of_space(3.5);
            assert!(
                (got - of_space).abs() < 0.25,
                "{room}: {got}, not {of_space}"
            );
        }
        near(
            given + spaces as f32 * shares.of_space(3.5),
            room,
            "all of it",
        );
    }
}

/// The glyphs of `line` from left to right: id, where the pen stands, how far
/// it goes, and whether it is a stroke.
fn drawn(line: &LineBox) -> Vec<(u16, f32, f32, bool)> {
    let mut pen = 0.0;
    let mut out = Vec::new();
    for g in line.runs.iter().flat_map(|r| &r.glyphs) {
        out.push((g.id, pen, g.x_advance, g.synthetic));
        pen += g.x_advance;
    }
    out
}

fn letters(line: &LineBox) -> Vec<u16> {
    let all = drawn(line).into_iter();
    all.filter(|g| !g.3).map(|g| g.0).collect()
}

fn strokes(line: &LineBox) -> usize {
    drawn(line).iter().filter(|g| g.3).count()
}

/// The text of a line whose every stroke is a character, one for each opening.
fn typed(line: &LineBox, text: &str) -> String {
    let mut at: Vec<usize> = Vec::new();
    for run in &line.runs {
        let base = run.source_range.start as usize;
        for pair in run.glyphs.windows(2) {
            if pair[0].synthetic != pair[1].synthetic && pair[1].synthetic {
                /* From right to left: the stroke stands behind the letter that
                comes next in the text. */
                at.push(base + pair[0].cluster as usize);
            }
        }
    }
    at.sort_unstable();
    let mut out = String::new();
    let mut from = 0;
    for at in at {
        out.push_str(&text[from..at]);
        out.push(TATWEEL);
        from = at;
    }
    out + &text[from..]
}

const EVERYDAY: &str = "الجامعة الحكومة ثم لم المجلس المحكمة العمل التعليم الصحة المستشفى \
                        الاقتصاد السياسة المدينة الشركة الخدمات المشروع النجاح الحياة اليوم \
                        البحث العلمي في مجال اللغة نحو نجم بحر حجم لحم محمد يحيى سمير كتبي منه";

fn whole<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    alignment: Alignment,
) -> ParagraphConfig<'a> {
    config(fonts, text, spans, alignment, 10_000.0)
}

/// Issue #1225 — a word with strokes has the letters its face draws beside a
/// stroke, in every face of the application.
#[test]
fn a_drawn_out_word_is_the_word_its_face_draws_with_strokes_in_it() {
    for face in SHIPPED {
        let fonts = stack(face);
        let mut changed = 0;
        for word in EVERYDAY.split_whitespace() {
            let spans = [span(0, word.len())];
            let cfg = whole(&fonts, word, &spans, Alignment::HighKashida);
            let line = drawn_out(&cfg, 60.0);
            let typed = typed(&line, word);
            assert!(typed.contains(TATWEEL), "{face}: {word}");
            let spans = [span(0, typed.len())];
            let want = drawn_out(&whole(&fonts, &typed, &spans, Alignment::Start), 0.0);
            let is_letter =
                |g: &&PositionedGlyph| !typed[g.cluster as usize..].starts_with(TATWEEL);
            let want: Vec<u16> = (want.runs[0].glyphs.iter().filter(is_letter))
                .map(|g| g.id)
                .collect();
            assert_eq!(letters(&line), want, "{face}: {word} is {typed}");
            let spans = [span(0, word.len())];
            let plain = drawn_out(&whole(&fonts, word, &spans, Alignment::Start), 0.0);
            changed += usize::from(letters(&plain) != want);
        }
        /* Amiri hangs a jeem, a hah or a meem from the letter in front of it. */
        assert_eq!(changed > 10, face == "amiri", "{face}: {changed} words");
    }
}

/// The strokes of an opening lie on it from end to end, and the line ends
/// where it has to.
#[test]
fn the_strokes_leave_no_gap_and_the_line_is_full() {
    for face in SHIPPED {
        let fonts = stack(face);
        let spans = [span(0, EVERYDAY.len())];
        let plain = drawn_out(&whole(&fonts, EVERYDAY, &spans, Alignment::Start), 0.0);
        let natural = fonts.face(face).unwrap();
        let natural = natural.glyph_metrics(TATWEEL, PX).unwrap().advance_width;
        for room in [1.0, 20.0, 150.0, 900.0, 4_000.0] {
            let line = drawn_out(&whole(&fonts, EVERYDAY, &spans, KASHIDA[0]), room);
            near(line.width, plain.width + room, "the line");
            let all = drawn(&line);
            for (i, g) in all.iter().enumerate().filter(|(_, g)| g.3) {
                let last = !all.get(i + 1).is_some_and(|next| next.3);
                assert!(g.2 <= natural + 0.01, "{face}, {room}: a gap of {}", g.2);
                assert!(g.2 > 0.0, "{face}, {room}");
                let alone = last && (i == 0 || !all[i - 1].3);
                if last && !alone {
                    near(g.2, natural, "the last one ends where the opening does");
                }
            }
        }
    }
}

/// `both` and `distribute` never draw a letter out: the spaces take the room
/// (issue #1271).
#[test]
fn a_justified_arabic_line_moves_its_spaces_only() {
    for (face, alignment) in [
        ("amiri", Alignment::Justify),
        ("noto-naskh", Alignment::Justify),
        ("amiri", Alignment::Distribute),
    ] {
        let fonts = stack(face);
        let spans = [span(0, EVERYDAY.len())];
        let plain = drawn_out(&whole(&fonts, EVERYDAY, &spans, Alignment::Start), 0.0);
        let line = drawn_out(&whole(&fonts, EVERYDAY, &spans, alignment), 100.0);
        let gaps = EVERYDAY.matches(' ').count() as f32;
        for (a, b) in drawn(&plain).iter().zip(drawn(&line)) {
            assert_eq!(a.0, b.0);
            let grown = b.2 - a.2;
            assert!(grown.abs() < 0.01 || (grown - 100.0 / gaps).abs() < 0.01);
        }
        near(line.width, plain.width + 100.0, "the line");
    }
}

fn lay(
    fonts: &FontStack,
    text: &str,
    alignment: Alignment,
    width: f32,
    breaks: BreakRules<'static>,
) -> ParagraphBox {
    let spans = [span(0, text.len())];
    let cfg = ParagraphConfig {
        breaks,
        ..config(fonts, text, &spans, alignment, width)
    };
    layout_paragraph(cfg)
}

fn ends(para: &ParagraphBox) -> Vec<u32> {
    let end = |l: &LineBox| l.runs.iter().map(|r| r.source_range.end).max();
    para.lines.iter().filter_map(end).collect()
}

/// The more a value draws out, the fewer words it takes on a line: `medium` as
/// many as fit nine tenths of it, `high` eight.
#[test]
fn a_line_keeps_room_for_its_strokes() {
    let fonts = stack("noto-naskh");
    let text = EVERYDAY.repeat(3);
    let plain = BreakRules {
        squeeze_spaces: false,
        ..BreakRules::default()
    };
    let at = |alignment, width| lay(&fonts, &text, alignment, width, plain);
    let narrow = |width| ends(&at(Alignment::Justify, width));
    assert_eq!(ends(&at(Alignment::LowKashida, 400.0)), narrow(400.0));
    assert_eq!(ends(&at(Alignment::MediumKashida, 400.0)), narrow(360.0));
    assert_eq!(ends(&at(Alignment::HighKashida, 400.0)), narrow(320.0));
    for alignment in KASHIDA {
        let para = at(alignment, 400.0);
        let (last, full) = para.lines.split_last().unwrap();
        for line in full {
            assert!(strokes(line) > 0);
            near(line.origin.x + line.width, 400.0, "from margin to margin");
        }
        assert_eq!(strokes(last), 0, "the last line stays as it is");
    }
    /* A word is on its line whatever the line keeps free. */
    let word = "الاقتصادية";
    let wide = lay(&fonts, word, Alignment::Start, 400.0, plain).lines[0].width;
    let text = format!("{word} {word}");
    let para = lay(&fonts, &text, Alignment::HighKashida, wide + 1.0, plain);
    assert_eq!(para.lines.len(), 2);
}

/// The line is not squeezed for one more word: that is `both`'s.
#[test]
fn a_line_with_strokes_is_not_squeezed() {
    let fonts = stack("noto-naskh");
    let text = "وافق الطرفان على هذه الشروط والأحكام الواردة في العقد";
    let five = "وافق الطرفان على هذه الشروط";
    let wide = lay(
        &fonts,
        five,
        Alignment::Start,
        1_000.0,
        BreakRules::default(),
    )
    .lines[0]
        .width;
    let at = |alignment| lay(&fonts, text, alignment, wide - 2.0, BreakRules::default());
    let five = five.len() as u32 + 1;
    assert_eq!(ends(&at(Alignment::Justify))[0], five);
    assert!(ends(&at(Alignment::LowKashida))[0] < five);
}

/// Marks stay with their letters, a word of two looks is one word, and what is
/// no Arabic letter is left alone.
#[test]
fn a_stroke_goes_with_the_letter_in_front_of_it() {
    let fonts = stack("noto-naskh");
    let text = "بِسْمِ abc 123";
    let teh = "بِسْ".len();
    let mut spans = [span(0, teh), span(teh, text.len())];
    spans[1].px_size = PX + 6.0;
    let cfg = whole(&fonts, text, &spans, Alignment::LowKashida);
    let plain = drawn_out(&whole(&fonts, text, &spans, Alignment::Start), 0.0);
    let line = drawn_out(&cfg, 40.0);
    near(line.width, plain.width + 40.0, "the line");
    assert_eq!(line.runs.len(), plain.runs.len());
    for (a, b) in plain.runs.iter().zip(line.runs.iter()) {
        assert_eq!((&a.source_range, &a.attrs), (&b.source_range, &b.attrs));
        /* What each letter and mark stands for, in the same order. */
        let of = |run: &VisualRun| -> Vec<u32> {
            let own = run.glyphs.iter().filter(|g| !g.synthetic);
            own.map(|g| g.cluster).collect()
        };
        assert_eq!(of(a), of(b));
        let latin = text[a.source_range.start as usize..].starts_with(|c: char| c.is_ascii());
        assert!(!latin || b.glyphs.iter().all(|g| !g.synthetic));
    }
    /* The seam of the two looks opens too, in the look of the seen. */
    let of_seen = |r: &&VisualRun| r.source_range.start == 0;
    let first = line.runs.iter().find(of_seen).unwrap();
    assert!(first.glyphs[0].synthetic, "{first:?}");
}

/// A face without the character draws no stroke and no gap: the spaces take
/// the room.
#[test]
fn a_line_that_cannot_be_drawn_out_moves_its_spaces() {
    let fonts = stack("noto-naskh");
    for text in ["one two three four", "دار ورد ذا", "الأول الأول"] {
        let spans = [span(0, text.len())];
        let plain = drawn_out(&whole(&fonts, text, &spans, Alignment::Start), 0.0);
        let line = drawn_out(&whole(&fonts, text, &spans, Alignment::HighKashida), 30.0);
        assert_eq!(strokes(&line), 0, "{text}");
        assert_eq!(letters(&line), letters(&plain));
        near(line.width, plain.width + 30.0, text);
    }
}

/// Beside a float, and in the fragment of a cut paragraph, a line is drawn out
/// as it is in the whole one.
#[test]
fn every_composer_draws_out() {
    let fonts = stack("noto-naskh");
    let spans = [span(0, EVERYDAY.len())];
    let cfg = || config(&fonts, EVERYDAY, &spans, Alignment::MediumKashida, 400.0);
    let whole = layout_paragraph(cfg());
    let far = WrapCutout {
        x0: 0.0,
        x1: 10.0,
        y0: 5_000.0,
        y1: 5_010.0,
    };
    let beside = layout_paragraph_wrapped(cfg(), &[far]).paragraph;
    let ends = ends(&whole);
    let from = ends[0] as usize;
    let part = layout_paragraph_fragment(cfg(), from..ends[2] as usize);
    for (i, line) in whole.lines.iter().enumerate() {
        assert_eq!(drawn(line), drawn(&beside.lines[i]), "line {i}");
        if let Some(part) = i.checked_sub(1).and_then(|i| part.lines.get(i)) {
            assert_eq!(drawn(line), drawn(part), "line {i}");
        }
    }
    assert_eq!(part.lines.len(), 2);
}
