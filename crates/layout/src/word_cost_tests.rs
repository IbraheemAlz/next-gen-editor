//! Issues #1293 / #1287 — a letter of a word that goes on over many lines
//! costs what a letter between spaces costs, and so does one whose neighbours
//! look different. Counted in glyphs shaped and pieces of formatting cut, not
//! in seconds; and every line is what it was before.

use super::arabic_shaping_tests::{config, span};
use super::long_word_tests::Rng;
use super::*;
use crate::hyphen::AutoHyphenation;
use crate::probe::before::AS_BEFORE;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use text_pipeline::Hyphenator;

const LTR: ShapingDirection = ShapingDirection::Ltr;
const RTL: ShapingDirection = ShapingDirection::Rtl;

/// Faces with pairs, ligatures, joined letters and real bold and slanted files.
fn faces() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let face = text_pipeline::LoadedFont::parse(id.into(), bytes.to_vec()).expect("a font");
        (id.to_string(), Arc::new(face))
    };
    let faces = HashMap::from([
        face(
            "latin",
            include_bytes!("../../../ts/public/fonts/LiberationSans-Regular.ttf"),
        ),
        face(
            "latin:bold",
            include_bytes!("../../../ts/public/fonts/LiberationSans-Bold.ttf"),
        ),
        face(
            "latin:italic",
            include_bytes!("../../../ts/public/fonts/LiberationSans-Italic.ttf"),
        ),
        face(
            "carlito",
            include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
        ),
        face(
            "amiri",
            include_bytes!("../../../ts/public/fonts/Amiri-Regular.ttf"),
        ),
        face(
            "noto-naskh",
            include_bytes!("../../../ts/public/fonts/NotoNaskhArabic-Regular.ttf"),
        ),
        face(
            "scheherazade",
            include_bytes!("../../../ts/public/fonts/ScheherazadeNew-Regular.ttf"),
        ),
    ]);
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["amiri".to_string()])
        .with_priority(Script::Latin, &["latin"])
        .with_priority(Script::Common, &["latin"])
}

/// What a layout costs, whatever the machine.
#[derive(Debug, Clone, Copy)]
struct Work {
    glyphs: usize,
    pieces: usize,
    lines: usize,
}

fn work(cfg: ParagraphConfig<'_>) -> Work {
    SHAPED_GLYPHS.set(0);
    CUT_PIECES.set(0);
    let lines = layout_paragraph(cfg).lines.len();
    Work {
        glyphs: SHAPED_GLYPHS.get(),
        pieces: CUT_PIECES.get(),
        lines,
    }
}

/// `unit` over and over, `letters` long.
fn letters_of(unit: &str, letters: usize) -> String {
    unit.chars().cycle().take(letters).collect()
}

/// Issue #1293 — what a key costs that is typed at the end of a paragraph of
/// 630 letters: its layout, in lines of 600 px.
#[test]
fn a_letter_of_an_endless_word_costs_what_it_costs_in_words() {
    let fonts = faces();
    let of = |unit: &str, base: ShapingDirection| {
        let text = letters_of(unit, 630);
        let spans = [span(0, text.len())];
        work(ParagraphConfig {
            base_direction: base,
            ..config(&fonts, &text, &spans, Alignment::Start, 600.0)
        })
    };
    let arabic = "\u{0627}\u{0644}\u{0634}\u{0645}\u{0633} \u{0648}\u{0627}\u{0644}\u{0642}\u{0645}\u{0631} \u{0641}\u{064A} \u{0627}\u{0644}\u{0633}\u{0645}\u{0627}\u{0621} ";
    let latin = "the quick brown fox jumps over a lazy dog ";
    for (name, words, word, base) in [
        ("letters", latin, latin.replace(' ', ""), LTR),
        ("dots", latin, ".".into(), LTR),
        ("a line to fill in", latin, "_".into(), LTR),
        ("Arabic letters", arabic, arabic.replace(' ', ""), RTL),
    ] {
        let (words, word) = (of(words, base), of(&word, base));
        println!("{name}: {word:?}, in words {words:?}");
        assert!(word.lines > 3, "{name}: {word:?}");
        /* Joined letters are shaped again at every place a line may end. */
        assert!(
            word.glyphs * 10 <= words.glyphs * 14,
            "{name}: {word:?}, in words {words:?}"
        );
    }
}

/// Issue #1287 — code copied out of an editor that colours it: a run for every
/// letter, no space.
#[test]
fn a_word_in_many_colours_costs_its_length() {
    let fonts = faces();
    for (name, look) in [
        ("colours", (|_, s| s) as fn(usize, StyleSpan) -> StyleSpan),
        ("bold and slanted", |i, s| StyleSpan {
            bold: i % 2 == 0,
            italic: i % 2 == 1,
            ..s
        }),
    ] {
        for width in [60.0, 600.0] {
            let costs = [500, 2_000].map(|letters| {
                let text = letters_of("functionreturnthis.key=", letters);
                let look = |i: usize| StyleSpan {
                    color: [(i % 7) as u8, 0, 0, 255],
                    ..look(i, span(i, i + 1))
                };
                let spans: Vec<StyleSpan> = (0..text.len()).map(look).collect();
                let cost = work(ParagraphConfig {
                    base_direction: LTR,
                    ..config(&fonts, &text, &spans, Alignment::Start, width)
                });
                println!("{name} in {width}, {letters} letters: {cost:?}");
                assert!(cost.lines > 8, "{name}: {cost:?}");
                [cost.glyphs, cost.pieces].map(|n| n * 10 / letters)
            });
            /* In tenths for each letter; a line of five letters looks at twice
            as many behind them. */
            let most = if width < 100.0 { 50 } else { 27 };
            assert!(
                costs.iter().flatten().all(|&c| c <= most),
                "{name} in {width}: {costs:?}"
            );
        }
    }
}

/// Text with every kind of neighbour that changes a letter's width or its
/// glyph.
const LATIN: [&str; 20] = [
    "a",
    "fi",
    "ffl",
    "ti",
    "tt",
    "W",
    "AV",
    "To",
    "m",
    "i",
    "r,",
    "1",
    "/",
    ".",
    "_",
    "ffi",
    "e\u{0301}",
    "\u{00A0}",
    "x",
    "o",
];
const ARABIC: [&str; 20] = [
    "\u{0628}",
    "\u{0633}",
    "\u{0644}\u{0627}",
    "\u{0645}\u{064E}",
    "\u{0649}",
    "\u{0646}",
    "\u{0640}",
    "\u{0661}",
    "\u{060C}",
    "\u{0627}",
    "\u{0648}",
    "\u{062F}",
    "\u{0631}",
    "\u{0627}\u{0644}\u{0644}\u{0647}",
    "\u{0645}\u{062D}\u{0645}\u{062F}",
    "\u{0647}",
    "\u{0643}",
    "\u{0644}\u{0650}",
    "\u{0644}\u{062C}",
    "\u{0640}\u{0640}\u{0640}",
];
const OTHER: [&str; 11] = [
    "\u{6F22}\u{5B57}",
    "\u{0431}\u{0436}",
    "\u{0915}\u{094D}\u{0937}\u{093F}",
    "\u{1F469}\u{200D}\u{1F4BB}",
    "\u{2060}",
    "\u{200D}",
    "\u{03B1}",
    "\u{05D0}",
    "\u{0E01}\u{0E33}",
    "\u{200B}",
    "\u{00AD}",
];

/// What a line to fill in is made of.
const ROWS: [&str; 7] = [".", "_", "\u{2026}", "=", "\u{0640}", "\u{060C}", "a"];

struct Sample {
    text: String,
    spans: Vec<StyleSpan>,
    objects: Vec<InlineObjectInfo>,
}

/// A look a run may have. Half of them differ in nothing a letter's shape
/// depends on.
fn look(rng: &mut Rng, last: &StyleSpan) -> StyleSpan {
    let mut s = StyleSpan {
        color: [rng.below(200) as u8, 0, 0, 255],
        ..last.clone()
    };
    if rng.below(2) == 0 {
        return s;
    }
    s.px_size = [9.0, 16.0, 16.0, 31.0][rng.below(4)];
    s.bold = rng.below(3) == 0;
    s.italic = rng.below(4) == 0;
    s.caps_transform = rng.below(12) == 0;
    let families = [
        None,
        None,
        Some("Carlito"),
        Some("Amiri"),
        Some("Noto Naskh Arabic"),
        Some("Scheherazade New"),
    ];
    s.font_family = families[rng.below(families.len())].map(str::to_string);
    s.fx.spacing_px = [0.0, 0.0, 0.0, 2.5, -1.0][rng.below(5)];
    s.fx.x_scale = [1.0, 1.0, 1.0, 0.8, 1.5][rng.below(5)];
    s.fx.unkerned = rng.below(3) == 0;
    s.fx.unjoined = rng.below(3) == 0;
    let mut language = |of: [&str; 4]| LanguageForms::of(of[rng.below(4)]);
    s.fx.language = language(["", "", "tr", "ro"]);
    s.fx.language_cs = language(["", "", "ur", "sd"]);
    s.fx.seam = rng.below(12) == 0;
    s
}

/// A paragraph of words of all lengths, many of them longer than a line.
fn sample(rng: &mut Rng) -> Sample {
    let mut made = Sample {
        text: String::new(),
        spans: vec![],
        objects: vec![],
    };
    let marked = rng.below(2) == 0;
    let mut now = span(0, 0);
    /* The look of the text from here on. */
    let mut cut = |text: &str, next: StyleSpan, spans: &mut Vec<StyleSpan>| {
        let end = text.len() as u32;
        let last = std::mem::replace(&mut now, StyleSpan { start: end, ..next });
        if last.start < end {
            spans.push(StyleSpan { end, ..last });
        }
        now.clone()
    };
    let mut last = span(0, 0);
    for _ in 0..=rng.below(5) {
        /* How often the look changes in this word: never, now and then, with
        every letter. */
        let changes = [0, 9, 1][rng.below(3)];
        let from: &[&str] = [&LATIN[..], &ARABIC[..]][rng.below(2)];
        let row = (rng.below(4) == 0).then(|| ROWS[rng.below(ROWS.len())]);
        let (long, others) = match row {
            Some(_) => ([20, 90, 200], 160),
            None => ([4, 20, 90], 40),
        };
        for _ in 0..=long[rng.below(3)] {
            let piece = match rng.below(others) {
                0 => OTHER[rng.below(OTHER.len())],
                1 => LATIN[rng.below(LATIN.len())],
                2 => ARABIC[rng.below(ARABIC.len())],
                _ => row.unwrap_or_else(|| from[rng.below(from.len())]),
            };
            if changes > 0 && rng.below(changes) == 0 {
                let mut next = look(rng, &last);
                let rtl = piece.chars().any(text_pipeline::is_complex_script);
                next.fx.order = marked.then_some(match rtl {
                    true => RunOrder::RightToLeft,
                    false => RunOrder::LeftToRight,
                });
                /* Now and then between a letter and its mark. */
                let inside = rng.below(6) == 0 && piece.chars().count() > 1;
                let first = piece.chars().next().map_or(0, char::len_utf8);
                let (in_front, behind) = piece.split_at(if inside { first } else { 0 });
                made.text.push_str(in_front);
                last = cut(&made.text, next, &mut made.spans);
                made.text.push_str(behind);
            } else {
                made.text.push_str(piece);
            }
            /* No line ends behind an opening bracket, whatever stands between. */
            if rng.below(60) == 0 {
                made.text.push_str("(  ");
            }
            if rng.below(40) == 0 {
                let kind = match rng.below(2) {
                    0 => InlineObjectInfoKind::Image {
                        picture: crate::InlinePicture::Media("rId9".into()),
                        foot: crate::boxes::Point::default(),
                    },
                    _ => InlineObjectInfoKind::NoteMarker {
                        text: "12".into(),
                        anchor: None,
                    },
                };
                made.objects.push(InlineObjectInfo {
                    at: made.text.len() as u32,
                    width_px: [4.0, 30.0, 90.0][rng.below(3)],
                    height_px: 20.0,
                    kind,
                });
                made.text.push('\u{FFFC}');
            }
        }
        made.text
            .push_str([" ", " ", "  ", "\t", "\u{2028}", "-"][rng.below(6)]);
    }
    cut(&made.text, span(0, 0), &mut made.spans);
    made
}

/// A paragraph as the editor lays it out and as it did before issue #1293.
fn now_and_before<'a>(configured: impl Fn() -> ParagraphConfig<'a>) -> [ParagraphBox; 2] {
    [false, true].map(|as_before| {
        AS_BEFORE.set(as_before);
        let made = layout_paragraph(configured());
        AS_BEFORE.set(false);
        made
    })
}

/// A bracket of Amiri is wider in a text without a Latin letter: a row of them
/// is not cut on a line that holds it with the name behind it.
#[test]
fn a_row_of_signs_is_as_wide_as_the_letter_behind_it_says() {
    let fonts = faces();
    let lines = |text: &str, width: f32| {
        let spans = [StyleSpan {
            font_family: Some("Amiri".into()),
            ..span(0, text.len())
        }];
        let cfg = config(&fonts, text, &spans, Alignment::Start, width);
        layout_paragraph(ParagraphConfig {
            base_direction: LTR,
            ..cfg
        })
        .lines
    };
    /* Lines in front say how much of a word to look at. */
    let in_front = format!("{} ", "a".repeat(200));
    for signs in (20..170).step_by(6) {
        let word = format!("{}Name", "(".repeat(signs));
        let width = lines(&word, 10_000.0)[0].width + 1.0;
        let made = lines(&format!("{in_front}{word}"), width);
        let last = made.last().expect("a line").source_start as usize;
        assert_eq!(last, in_front.len(), "{signs} signs in {width}");
    }
}

/// Where a row of signs is cut depends on whether the name behind it was in
/// sight, so a line looks as far ahead as it did.
#[test]
fn a_row_of_signs_is_cut_where_it_was() {
    let fonts = faces();
    for (front, signs, width) in [
        ("", ".".repeat(64), 360.0),
        ("", ".".repeat(157), 360.0),
        ("", "(".repeat(28), 200.0),
        ("", "(".repeat(49), 360.0),
        ("", "(".repeat(79), 360.0),
        ("Word", ".".repeat(55), 360.0),
    ] {
        let text = format!("{front}{signs}NameName");
        let spans = [
            StyleSpan {
                px_size: 16.0,
                ..span(0, front.len())
            },
            StyleSpan {
                font_family: Some("Amiri".into()),
                ..span(front.len(), text.len())
            },
        ];
        let spans = &spans[usize::from(front.is_empty())..];
        let set = || ParagraphConfig {
            base_direction: LTR,
            ..config(&fonts, &text, spans, Alignment::Start, width)
        };
        let [now, before] = now_and_before(set);
        assert!(now == before, "{}", explain(&set(), &now, &before));
    }
}

/// Issue #415 — beside East Asian letters a sign behind an ASCII one is Latin
/// and has the face of Latin text. So it has where only the last letters of a
/// line are measured again.
#[test]
fn signs_behind_a_bracket_keep_their_face_beside_east_asian_letters() {
    let fonts = faces();
    let word = format!("({}{}", "\u{2026}".repeat(12), "\u{060C}".repeat(12));
    let text = format!("{}\u{6F22}", word.repeat(3));
    let spans = [StyleSpan {
        font_family: Some("Carlito".into()),
        ..span(0, text.len())
    }];
    for width in (100..320).step_by(4) {
        let set = || ParagraphConfig {
            base_direction: LTR,
            ..config(&fonts, &text, &spans, Alignment::Start, width as f32)
        };
        let [now, before] = now_and_before(set);
        assert!(now == before, "{}", explain(&set(), &now, &before));
    }
}

/// Every paragraph is laid out twice: as the editor does and as it did before
/// issue #1293. More of them, and others: `CASES=2000 SEED=7`.
#[test]
fn a_paragraph_is_what_it_was_before() {
    let cases = std::env::var("CASES").map_or(40, |n| n.parse().expect("CASES"));
    let seed = std::env::var("SEED").map_or(0x1293_1287, |n| n.parse().expect("SEED"));
    let fonts = faces();
    let mut rng = Rng(seed);
    let stops = [(70.0, crate::tabs::TabKind::Left, None)];
    let (mut lines, mut apart) = (0, Vec::new());
    for case in 0..cases {
        let made = sample(&mut rng);
        let ranges = [(0..made.text.len() as u32, Hyphenator::en_us())];
        let hyphenation = AutoHyphenation {
            ranges: &ranges,
            zone_px: 0.0,
            consecutive_limit: 0,
            no_caps: false,
        };
        for _ in 0..3 {
            let width = [7.0, 45.0, 130.0, 420.0][rng.below(4)];
            let base = [LTR, RTL][rng.below(2)];
            let alignment = [Alignment::Start, Alignment::Justify, Alignment::Center][rng.below(3)];
            let first = [0.0, 25.0][rng.below(2)];
            let hyphenates = rng.below(4) == 0;
            let stops = &stops[rng.below(2)..];
            let configured = || ParagraphConfig {
                inline_objects: &made.objects,
                base_direction: base,
                first_line_indent_px: first,
                hyphenation: hyphenates.then_some(&hyphenation),
                tab_stops_px: stops,
                ..config(&fonts, &made.text, &made.spans, alignment, width)
            };
            let [now, before] = now_and_before(configured);
            lines += now.lines.len();
            if now != before {
                let what = format!("case {case} of seed {seed}, {width} px");
                apart.push(format!("{what}: {}", explain(&configured(), &now, &before)));
            }
        }
    }
    println!("{lines} lines");
    for what in apart.iter().take(6) {
        println!("{what}");
    }
    assert!(apart.is_empty(), "{} paragraphs are others", apart.len());
}

/// The first line two layouts of one paragraph end apart, and what the probe
/// knows of the letters around its end: how wide the text in front of each is in
/// the long word, and how wide alone.
fn explain(cfg: &ParagraphConfig<'_>, now: &ParagraphBox, before: &ParagraphBox) -> String {
    let lines = |p: &ParagraphBox| -> Vec<Range<usize>> {
        let of = |l: &LineBox| {
            let bytes = l.runs.iter().map(|r| &r.source_range);
            let start = bytes.clone().map(|r| r.start).min()?;
            Some(start as usize..bytes.map(|r| r.end).max()? as usize)
        };
        p.lines.iter().filter_map(of).collect()
    };
    let (now, before) = (lines(now), lines(before));
    let Some((now, before)) = now.iter().zip(&before).find(|(a, b)| a != b) else {
        return "the same line ends, other glyphs".into();
    };
    let (start, last) = (now.start, now.end.max(before.end));
    let probe = Probe::new(cfg);
    let opening = probe.opening(start, start..cfg.text.len(), cfg.max_width);
    let near = opening.stops.iter().filter(|s| s.at + 24 > now.end);
    let near = near.take_while(|s| s.at <= last + 8).map(|s| {
        let alone = probe.advance(start, start..s.at);
        format!("\n  {s:?}, alone {alone}")
    });
    let near: String = near.collect();
    let text = &cfg.text[start..last];
    format!("the line {now:?} was {before:?}: {text:?}{near}")
}
