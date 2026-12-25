//! Issue #1160 — a line reads what it holds, not what is left of the text: a
//! text without a place to break costs its length, not the square of it.

use super::arabic_shaping_tests::{config, span, stack};
use super::*;
use crate::hyphen::AutoHyphenation;
use crate::probe::{ARABIC_ALEFS, ARABIC_LAM};

/// xorshift64*.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize) % n
    }
}

/// What [`crate::probe::Stop::cut`] was before issue #1293, word for word:
/// where a forced break may fall strictly inside `[start..end)`, ascending, as
/// [`build_line`] shapes that text.
fn forced_break_stops(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    start: usize,
    end: usize,
) -> Vec<usize> {
    let line = build_line(cfg, bidi, start, end);
    let mut clusters: Vec<usize> = line
        .runs
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .map(move |g| (r.source_range.start + g.cluster) as usize)
        })
        .collect();
    clusters.sort_unstable();
    clusters.dedup();
    let graphemes: Vec<usize> = grapheme_boundaries(&cfg.text[start..end]).collect();
    graphemes
        .windows(2)
        .map(|w| (start + w[0], start + w[1]))
        .filter(|&(_, b)| b < end)
        .filter(|&(_, b)| clusters.is_empty() || clusters.binary_search(&b).is_ok())
        .filter(|&(prev, b)| {
            /* The grapheme before `b` starts with its base letter. */
            let base = cfg.text[prev..].chars().next();
            let next = cfg.text[b..].chars().next();
            !(base == Some(ARABIC_LAM) && next.is_some_and(|c| ARABIC_ALEFS.contains(&c)))
        })
        .map(|(_, b)| b)
        .collect()
}

/// What [`char_break_fit_width`] was before issue #1293, word for word.
pub(super) fn cut_before(
    probe: &Probe<'_, '_>,
    line_start: usize,
    text: std::ops::Range<usize>,
    max_width: f32,
) -> usize {
    let (start, hard_end) = (text.start, text.end);
    let cfg = probe.cfg;
    let opening = probe.opening_before(line_start, start..hard_end, max_width);
    let prefixes = &opening.stops;
    let guess = opening.within(max_width);
    let around = |k: usize| prefixes.get(k).map_or(opening.range.end, |s| s.at);
    let joined = cfg.text[around(guess.saturating_sub(5))..around(guess)]
        .chars()
        .any(text_pipeline::is_complex_script);
    let back = if joined { 4 } else { 1 };
    let full = first_misfit(prefixes.len(), guess, back, |k| {
        probe.advance(line_start, start..prefixes[k].at) <= max_width
    });
    let fit = full.checked_sub(1).map(|k| prefixes[k].at);
    let overflow_at = around(full);
    let lookahead = grapheme_boundaries(&cfg.text[overflow_at..hard_end])
        .skip(1)
        .take(FORCED_BREAK_LOOKAHEAD)
        .last()
        .unwrap_or(0);
    let stops = forced_break_stops(cfg, &probe.bidi, start, overflow_at + lookahead);
    let at = fit
        .and_then(|f| stops.iter().rev().find(|&&s| s <= f).copied())
        .or(stops.first().copied())
        .or(prefixes.first().map(|s| s.at))
        .unwrap_or(hard_end);
    if at >= probe.ink_end(start, hard_end) {
        hard_end
    } else {
        at
    }
}

/// What [`char_break_fit_width`] was before the issue: the prefixes of the
/// text one by one, each shaped anew, up to the first that does not fit.
fn cut_one_by_one(probe: &Probe<'_, '_>, start: usize, hard_end: usize, max_width: f32) -> usize {
    let cfg = probe.cfg;
    let mut fit: Option<usize> = None;
    let mut first: Option<usize> = None;
    let mut overflow_at = hard_end;
    for off in grapheme_boundaries(&cfg.text[start..hard_end]).skip(1) {
        let at = start + off;
        if at >= hard_end {
            break;
        }
        first.get_or_insert(at);
        if probe.advance(start, start..at) <= max_width {
            fit = Some(at);
        } else {
            overflow_at = at;
            break;
        }
    }
    let lookahead = grapheme_boundaries(&cfg.text[overflow_at..hard_end])
        .skip(1)
        .take(FORCED_BREAK_LOOKAHEAD)
        .last()
        .unwrap_or(0);
    let stops = forced_break_stops(cfg, &probe.bidi, start, overflow_at + lookahead);
    let at = fit
        .and_then(|f| stops.iter().rev().find(|&&s| s <= f).copied())
        .or(stops.first().copied())
        .or(first)
        .unwrap_or(hard_end);
    if at >= ink_end(cfg.text, start, hard_end) {
        hard_end
    } else {
        at
    }
}

/// Pieces of text with every kind of neighbour that changes a letter's width.
const PIECES: [&str; 24] = [
    "a",
    "fi",
    "ffl",
    "W",
    "AV",
    "To",
    "m",
    "i",
    "1",
    "/",
    "\u{00A0}",
    " ",
    "e\u{0301}",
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
    "\u{1F469}\u{200D}\u{1F4BB}",
];

/// A text of `n` pieces, most of them from one script at a time, in spans of
/// several sizes.
fn mixed(rng: &mut Rng, n: usize) -> (String, Vec<StyleSpan>) {
    let (mut text, mut spans) = (String::new(), Vec::new());
    while spans.len() < 1 + n / 40 {
        let start = text.len();
        let (from, many) = [(0, 13), (13, 10), (0, PIECES.len())][rng.below(3)];
        for _ in 0..=rng.below(40) {
            text.push_str(PIECES[from + rng.below(many)]);
        }
        spans.push(StyleSpan {
            px_size: [9.0, 16.0, 40.0][rng.below(3)],
            bold: rng.below(4) == 0,
            ..span(start, text.len())
        });
    }
    (text, spans)
}

#[test]
fn a_word_is_cut_where_it_was_cut_before() {
    for face in ["amiri", "noto-naskh"] {
        let fonts = stack(face);
        let mut rng = Rng(0x1160_1160);
        for case in 0..16 {
            let (text, spans) = mixed(&mut rng, 20 + case * 6);
            let mut cfg = config(&fonts, &text, &spans, Alignment::Start, 0.0);
            if case % 2 == 0 {
                cfg.base_direction = ShapingDirection::Ltr;
            }
            let probe = Probe::new(&cfg);
            let places: Vec<usize> = grapheme_boundaries(&text).collect();
            for _ in 0..6 {
                let start = places[rng.below(places.len() - 1)];
                let end = [text.len(), places[places.len() - 1 - rng.below(3)]][rng.below(2)];
                let width = [3.0, 25.0, 120.0, 300.0][rng.below(4)];
                if start >= end {
                    continue;
                }
                let new = char_break_fit_width(&probe, start, start, end, width);
                assert_eq!(
                    new,
                    cut_one_by_one(&probe, start, end, width),
                    "{face}, case {case}: [{start}..{end}) in {width} of {text:?}"
                );
                let opening = probe.opening(start, start..end, width);
                if opening.overflows(width) {
                    assert!(probe.advance(start, start..end) > width, "{face}, {text:?}");
                }
            }
        }
    }
}

/// The glyphs shaped to lay out `cfg`, and its lines.
fn cost(cfg: ParagraphConfig<'_>) -> (usize, usize) {
    SHAPED_GLYPHS.set(0);
    let lines = layout_paragraph(cfg).lines.len();
    (SHAPED_GLYPHS.get(), lines)
}

#[test]
fn a_text_without_a_break_costs_its_length() {
    let fonts = stack("amiri");
    let zero_width = "\u{2060}".repeat(500);
    for (name, unit, front) in [
        ("letters", "x", ""),
        ("Arabic letters", "\u{0628}\u{0633}\u{0645}", ""),
        ("no-break spaces", "ab\u{00A0}", ""),
        ("both directions", "x\u{0628}\u{2060}", ""),
        (
            "letters behind characters without a width",
            "x",
            zero_width.as_str(),
        ),
        (
            "letters among characters without a width",
            "x\u{2060}\u{2060}",
            "",
        ),
    ] {
        for (width, letters) in [(30.0, 200), (600.0, 1_000)] {
            let costs = [letters, 2 * letters].map(|letters| {
                let n = letters / unit.chars().count();
                let text = format!("{front}{}", unit.repeat(n));
                let spans = [span(0, text.len())];
                let cfg = config(&fonts, &text, &spans, Alignment::Start, width);
                let (glyphs, lines) = cost(cfg);
                assert!(lines > 4, "{name} in {width}: {lines} lines");
                glyphs / text.chars().count()
            });
            /* A narrow line is one or two letters, and a letter more is seen
            at each of them. */
            let most = if width < 100.0 { 90 } else { 12 };
            assert!(
                costs.iter().all(|&c| c <= most),
                "{name} in {width}: {costs:?}"
            );
        }
    }
}

#[test]
fn a_word_of_thousands_of_letters_is_not_hyphenated() {
    let fonts = stack("amiri");
    let text = format!("Some words, {} and the end.", "hyphenation".repeat(60));
    let spans = [span(0, text.len())];
    let ranges = [(0..text.len() as u32, text_pipeline::Hyphenator::en_us())];
    let hyphenation = AutoHyphenation {
        ranges: &ranges,
        zone_px: 0.0,
        consecutive_limit: 0,
        no_caps: false,
    };
    let [plain, hyphenated] = [None, Some(&hyphenation)].map(|hyphenation| {
        cost(ParagraphConfig {
            base_direction: ShapingDirection::Ltr,
            hyphenation,
            ..config(&fonts, &text, &spans, Alignment::Start, 300.0)
        })
    });
    assert_eq!(hyphenated.1, plain.1, "lines");
    assert!(
        hyphenated.0 <= plain.0 + text.len(),
        "{hyphenated:?}, {plain:?}"
    );
}
