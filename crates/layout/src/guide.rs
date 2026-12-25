//! Issue #1189 — the small text over a word that says how it is read
//! (`<w:ruby>`, ECMA-376 §17.3.3.25), set by the terms of the W3C's note on
//! ruby (simple ruby, <https://www.w3.org/TR/simple-ruby/>).
//!
//! The composers of [`crate::paragraph`] know little of it. The word is text of
//! the line; [`Guided`] measures the two before a line is filled and tells the
//! letters of a word that is narrower than its small text to take the room it
//! lacks ([`SpanFx::guide`]): they do that where every advance comes from, so a
//! line breaks, justifies and places its caret by them. No line ends inside
//! such a word ([`crate::BreakRules::guides`]), and the line reaches up as far
//! as the small text does ([`crate::line_pitch`]). Where the lines stand, the
//! small texts are set over their words ([`Guided::over_words`]).
//!
//! * The narrower of the two stands within the width of the other as the file
//!   says ([`shares`]).
//! * Letters that are joined are never pulled apart: where they would be, they
//!   stay together in the middle (CSS Text, "cursive scripts").
//! * A word is never made wider than the column. A small text that is, and one
//!   over a word that does not fit on a line itself, stands out on both sides.

use crate::boxes::{LineBox, ParagraphBox, SpanFx, StyleSpan};
use crate::break_rules::BreakRules;
use crate::line_pitch::largest_face;
use crate::paragraph::{ParagraphConfig, set_line};
use crate::probe::Probe;
use engine::phonetic_guide::GuideAlign;
use std::ops::Range;
use text_pipeline::justify_kashida::{JoinRole, join_role};

/// A word with a small text over it, as the composer is handed it.
#[derive(Debug, Clone, PartialEq)]
pub struct WordGuide {
    /// The word's bytes in the text of the paragraph.
    pub word: Range<u32>,
    pub text: String,
    /// The look of `text`, as a paragraph's spans are of its text.
    pub spans: Vec<StyleSpan>,
    pub align: GuideAlign,
    /// From the baseline of the word up to that of the small text.
    pub raise_px: f32,
}

/// What a small text asks of the letters of its word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideRoom {
    /// Room to the left of the letter at byte `first`, the leftmost.
    pub left: f32,
    pub first: u32,
    /// Room between each two letters.
    pub gap: f32,
    /// Room to the right of the letter at byte `last`, the rightmost.
    pub right: f32,
    pub last: u32,
    /// How far the small text reaches up from the word's baseline.
    pub reach: f32,
}

/// A small text over its word, on the line that holds the word.
#[derive(Debug, Clone, PartialEq)]
pub struct GuideBox {
    /// The word's bytes in the text of the paragraph.
    pub word: Range<u32>,
    /// What the runs of `line` address.
    pub text: String,
    /// Its origin counts from where the word's line starts on its baseline
    /// ([`LineBox::foot`]).
    pub line: LineBox,
}

/// How `n` letters share `extra` room: what goes to the left of them, between
/// each two, and to the right of them. `spreads`: they may be pulled apart.
fn shares(align: GuideAlign, spreads: bool, extra: f32, n: usize) -> (f32, f32, f32) {
    let apart = spreads && n > 1;
    match align {
        GuideAlign::Left => (0.0, 0.0, extra),
        GuideAlign::Right => (extra, 0.0, 0.0),
        GuideAlign::DistributeLetter if apart => (0.0, extra / (n - 1) as f32, 0.0),
        GuideAlign::DistributeSpace if apart => {
            let gap = extra / n as f32;
            (gap / 2.0, gap, gap / 2.0)
        }
        _ => (extra / 2.0, 0.0, extra / 2.0),
    }
}

/// Whether the letters of `text` may be pulled apart.
fn spreads(text: &str) -> bool {
    !text.chars().any(|c| join_role(c) == JoinRole::Letter)
}

/// The words of `guides` that are words of `text`: in it, one behind the other.
fn words_of<'g>(guides: &'g [WordGuide], text: &str) -> Vec<&'g WordGuide> {
    let mut end = 0;
    let stands = |guide: &&WordGuide| {
        let Range { start, end: to } = guide.word;
        let in_text = start < to && text.get(start as usize..to as usize).is_some();
        let free = in_text && start >= end;
        if free {
            end = to;
        }
        free
    };
    guides.iter().filter(stands).collect()
}

/// `spans` cut where a word begins or ends, so that no glyph stands on both
/// sides ([`SpanFx::seam`]).
fn cut(spans: &[StyleSpan], words: &[&WordGuide]) -> Vec<StyleSpan> {
    let mut borders: Vec<u32> = Vec::with_capacity(2 * words.len());
    for guide in words {
        if borders.last() != Some(&guide.word.start) {
            borders.push(guide.word.start);
        }
        borders.push(guide.word.end);
    }
    let mut out = Vec::with_capacity(spans.len() + borders.len());
    for span in spans {
        let from = borders.partition_point(|&b| b < span.start);
        let mut start = span.start;
        let mut seam = span.fx.seam;
        for &border in &borders[from..] {
            if border > start && border < span.end {
                out.push(part(span, start..border, seam));
                start = border;
            } else if border >= span.end {
                break;
            }
            seam = true;
        }
        out.push(part(span, start..span.end, seam));
    }
    out
}

fn part(span: &StyleSpan, bytes: Range<u32>, seam: bool) -> StyleSpan {
    StyleSpan {
        start: bytes.start,
        end: bytes.end,
        fx: SpanFx { seam, ..span.fx },
        ..span.clone()
    }
}

/// The paragraph's words that have a small text, measured, and its spans with
/// the room those texts ask for.
pub(crate) struct Guided {
    spans: Vec<StyleSpan>,
    /// Ascending; the small texts stand at no place yet.
    set: Vec<(GuideAlign, GuideBox)>,
    /// A word would be wider in a wider column.
    held_back: bool,
}

impl Guided {
    /// `None`: the paragraph has no such word, or its spans know of them
    /// already.
    pub(crate) fn of(cfg: &ParagraphConfig<'_>) -> Option<Self> {
        if cfg.breaks.guides.is_empty() || cfg.spans.iter().any(|s| s.fx.guide.is_some()) {
            return None;
        }
        let words = words_of(cfg.breaks.guides, cfg.text);
        let mut spans = cut(cfg.spans, &words);
        let mut set = Vec::with_capacity(words.len());
        let mut held_back = false;
        let column = crate::paragraph::narrowest_line(cfg);
        let mut rooms: Vec<(Range<u32>, GuideRoom)> = Vec::with_capacity(words.len());
        {
            let cfg = cfg.with_spans(&spans);
            let probe = Probe::new(&cfg);
            for guide in words {
                let mut line = set_line(cfg.fonts, &guide.text, &guide.spans, cfg.base_direction);
                let word = guide.word.start as usize..guide.word.end as usize;
                let letters = probe.letters(word.clone());
                let (Some(&(first, _)), Some(&(last, _))) = (letters.first(), letters.last())
                else {
                    /* Nothing of the word shows. */
                    continue;
                };
                if line.runs.iter().all(|run| run.glyphs.is_empty()) {
                    continue;
                }
                let (ascent, descent) = largest_face(cfg.fonts, &line).unwrap_or_default();
                (line.baseline, line.height) = (ascent, ascent + descent);
                let own: f32 = letters.iter().map(|(_, width)| width).sum();
                let wide = line.width.min(column);
                held_back |= wide < line.width;
                let (left, gap, right) = shares(
                    guide.align,
                    spreads(&cfg.text[word]),
                    (wide - own).max(0.0),
                    letters.len(),
                );
                line.origin.y = -guide.raise_px - ascent;
                let room = GuideRoom {
                    left,
                    first: first as u32,
                    gap,
                    right,
                    last: last as u32,
                    reach: guide.raise_px + ascent,
                };
                rooms.push((guide.word.clone(), room));
                let stands = GuideBox {
                    word: guide.word.clone(),
                    text: guide.text.clone(),
                    line,
                };
                set.push((guide.align, stands));
            }
        }
        if set.is_empty() {
            return None;
        }
        for span in &mut spans {
            let at = rooms.partition_point(|(word, _)| word.end <= span.start);
            let room = rooms.get(at).filter(|(word, _)| word.start <= span.start);
            span.fx.guide = room.map(|&(_, room)| room);
        }
        /* Words that no span covers would be asked for again and again. */
        spans.iter().find(|s| s.fx.guide.is_some())?;
        Some(Guided {
            spans,
            set,
            held_back,
        })
    }

    /// Run `compose` on `cfg` with the room in its spans.
    pub(crate) fn compose<T>(
        &self,
        cfg: ParagraphConfig<'_>,
        compose: impl FnOnce(ParagraphConfig<'_>) -> T,
    ) -> T {
        compose(ParagraphConfig {
            spans: &self.spans,
            ..cfg
        })
    }

    /// `p`, composed with the room, with the small texts over their words. One
    /// whose word is on two lines, for it is longer than a line, stands over
    /// the beginning of it: where only the rest of the word is in `p`, it goes
    /// on from another page, and has none.
    pub(crate) fn over_words(&self, mut p: ParagraphBox) -> ParagraphBox {
        if self.held_back {
            p.flow.fits_from = None;
        }
        let from = p.lines.first().map_or(0, |line| line.source_start);
        let begins = |(_, small): &(GuideAlign, GuideBox)| small.word.start >= from;
        let mut open: Vec<bool> = self.set.iter().map(begins).collect();
        for line in &mut p.lines {
            let mut here: Vec<(usize, f32, f32)> = Vec::new();
            let mut x = 0.0_f32;
            for run in &line.runs {
                let start = x;
                x += run.glyphs.iter().map(|g| g.x_advance).sum::<f32>();
                let bytes = &run.source_range;
                let k = self.set.partition_point(|(_, g)| g.word.end <= bytes.start);
                let over = self.set.get(k).filter(|(_, g)| g.word.start < bytes.end);
                if over.is_none() || !open[k] || run.glyphs.is_empty() {
                    continue;
                }
                match here.iter_mut().rev().find(|(of, ..)| *of == k) {
                    Some((_, _, right)) => *right = x,
                    None => here.push((k, start, x)),
                }
            }
            if here.is_empty() {
                continue;
            }
            let stand = here.into_iter().map(|(k, left, right)| {
                open[k] = false;
                let (align, small) = &self.set[k];
                stand_over(small.clone(), *align, (left, right))
            });
            let stand = stand.collect();
            line.runs.set_guides(stand);
        }
        p
    }
}

/// `small` over the word that reaches from `left` to `right` on its line.
fn stand_over(mut small: GuideBox, align: GuideAlign, (left, right): (f32, f32)) -> GuideBox {
    let line = &mut small.line;
    let extra = right - left - line.width;
    if extra < 0.0 {
        /* It stands out, on the sides its word leaves it. */
        let (before, _, _) = shares(align, false, extra, 1);
        line.origin.x = left + before;
        return small;
    }
    let letters = |line: &LineBox| {
        let runs = line.runs.iter().flat_map(|r| {
            let letters = r.glyphs.chunk_by(|a, b| a.cluster == b.cluster);
            letters.filter(|l| l.iter().map(|g| g.x_advance).sum::<f32>() > 0.0)
        });
        runs.count()
    };
    let n = letters(line);
    let (before, gap, _) = shares(align, spreads(&small.text), extra, n);
    line.origin.x = left + before;
    if gap > 0.0 {
        let mut behind = n;
        for run in &mut line.runs {
            for letter in run.glyphs.chunk_by_mut(|a, b| a.cluster == b.cluster) {
                if letter.iter().map(|g| g.x_advance).sum::<f32>() <= 0.0 {
                    continue;
                }
                behind -= 1;
                if behind > 0
                    && let Some(last) = letter.last_mut()
                {
                    last.x_advance += gap;
                    line.width += gap;
                }
            }
        }
    }
    small
}

/// Put the room `room` around the letters `glyphs` of a word, those of one
/// stretch that starts at byte `from`, from left to right.
pub(crate) fn make_room(glyphs: &mut [text_pipeline::ShapedGlyph], from: u32, room: &GuideRoom) {
    if room.left == 0.0 && room.gap == 0.0 && room.right == 0.0 {
        return;
    }
    for letter in glyphs.chunk_by_mut(|a, b| a.cluster == b.cluster) {
        if letter.iter().map(|g| g.x_advance).sum::<f32>() <= 0.0 {
            continue;
        }
        let at = from + letter[0].cluster;
        if at == room.first {
            letter[0].x_advance += room.left;
            letter[0].x_offset += room.left;
        }
        if let Some(last) = letter.last_mut() {
            last.x_advance += if at == room.last {
                room.right
            } else {
                room.gap
            };
        }
    }
}

impl BreakRules<'_> {
    /// Whether byte `at` is inside a word that has a small text: no line ends
    /// there.
    pub fn inside_a_guided_word(&self, at: usize) -> bool {
        self.guided_word_around(at).is_some()
    }

    /// The word with a small text that byte `at` is inside of.
    pub(crate) fn guided_word_around(&self, at: usize) -> Option<Range<usize>> {
        let k = self.guides.partition_point(|g| g.word.end as usize <= at);
        let word = &self.guides.get(k)?.word;
        ((word.start as usize) < at).then_some(word.start as usize..word.end as usize)
    }
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
