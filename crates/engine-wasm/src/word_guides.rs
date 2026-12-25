//! Issue #1189 — the small texts over the words of a paragraph as the layout
//! takes them ([`layout::WordGuide`]): what the file says of each
//! ([`engine::phonetic_guide`]), in the looks the text of the paragraph has.
//!
//! A small text is formatted like a run of its paragraph. Two things are its
//! own: its size, half of its word's where the file names none, and that it
//! shares what becomes of its word: a link, a tracked change.

use crate::{StyleContext, apply_hyperlink_overlay, apply_revision_overlay, push_run_spans};
use engine::phonetic_guide::{PhoneticGuide, raise_of};
use format_docx::schema::ct_rpr::mark_rpr_style;
use std::ops::Range;

/// The small texts of `para`, in the order of their words.
pub(crate) fn word_guides(
    para: &engine::Paragraph,
    sctx: StyleContext,
    default_size: f32,
    scale: f32,
) -> Vec<layout::WordGuide> {
    let words = para.guided_words();
    if words.is_empty() {
        return Vec::new();
    }
    let sctx = sctx.on_paragraph(para);
    let base = sctx.run_base(para.style_id.as_deref());
    let mut links = Around::new(&para.hyperlinks, |link| link.start..link.end);
    let mut changes = Around::new(&para.revisions, |change| change.start..change.end);
    let words = words.into_iter();
    words
        .filter_map(|(word, bytes)| {
            let guide = PhoneticGuide::read(bytes)?;
            let word_pt = size_at(para, &base, sctx, word.start).unwrap_or(default_size);
            let small_pt = guide.size_pt.unwrap_or(word_pt / 2.0);
            let mut text = String::new();
            let mut spans = Vec::new();
            for run in &guide.runs {
                let mut own = mark_rpr_style(&run.rpr);
                own.font_size.get_or_insert(small_pt);
                own.font_size_cs.get_or_insert(small_pt);
                let look = sctx.text_style(&base, Some(&own));
                if sctx.hidden.hides(&look) {
                    continue;
                }
                let from = text.len() as u32;
                text.push_str(&run.text);
                let part = from..text.len() as u32;
                push_run_spans(&text, &look, part, sctx, default_size, scale, &mut spans);
            }
            if text.is_empty() {
                return None;
            }
            let end = text.len() as u32;
            let links = links.the(&word).iter();
            let links: Vec<_> = links
                .map(|&link| engine::Hyperlink {
                    start: 0,
                    end,
                    ..link.clone()
                })
                .collect();
            let changes = changes.the(&word).iter();
            let changes: Vec<_> = changes
                .map(|&change| engine::Revision {
                    start: 0,
                    end,
                    ..change.clone()
                })
                .collect();
            let spans = apply_revision_overlay(apply_hyperlink_overlay(spans, &links), &changes);
            let raise_pt = guide.raise_pt.unwrap_or(raise_of(word_pt));
            Some(layout::WordGuide {
                word,
                text,
                spans,
                align: guide.align,
                raise_px: raise_pt * scale,
            })
        })
        .collect()
}

/// Which of many ranges lie around a word, asked for one word behind the other.
struct Around<'a, T, F> {
    /// Those that begin behind the last word, the first of them last.
    rest: Vec<&'a T>,
    here: Vec<&'a T>,
    bytes: F,
}

impl<'a, T, F: Fn(&T) -> Range<u32>> Around<'a, T, F> {
    fn new(all: &'a [T], bytes: F) -> Self {
        let mut rest: Vec<&T> = all.iter().rev().collect();
        rest.sort_by_key(|x| std::cmp::Reverse(bytes(x).start));
        Around {
            rest,
            here: Vec::new(),
            bytes,
        }
    }

    fn the(&mut self, word: &Range<u32>) -> &[&'a T] {
        let bytes = &self.bytes;
        while let Some(&next) = self.rest.last().filter(|x| bytes(x).start <= word.start) {
            self.rest.pop();
            self.here.push(next);
        }
        self.here.retain(|x| word.end <= bytes(x).end);
        &self.here
    }
}

/// A word with what a screen reader says behind it.
pub(crate) type GuidedWord = (Range<u32>, bridge::A11yGuide);

/// The words of `para` that have a small text to be read out.
pub(crate) fn read_aloud(para: &engine::Paragraph) -> Vec<GuidedWord> {
    let words = para.guided_words().into_iter();
    let read = words.filter_map(|(word, bytes)| {
        let text = PhoneticGuide::read(bytes)?.text();
        (!text.trim().is_empty()).then_some((word, text))
    });
    read.zip(0..)
        .map(|((bytes, text), word)| (bytes, bridge::A11yGuide { word, text }))
        .collect()
}

/// Those of `all`, in the order of the text, that have a part of it in `bytes`.
pub(crate) fn within(all: &[GuidedWord], bytes: Range<u32>) -> &[GuidedWord] {
    let from = all.partition_point(|(word, _)| word.end <= bytes.start);
    let rest = &all[from..];
    &rest[..rest.partition_point(|(word, _)| word.start < bytes.end)]
}

/// The size of the text at byte `at`; `None` where nothing names one.
fn size_at(
    para: &engine::Paragraph,
    base: &engine::SpanStyle,
    sctx: StyleContext,
    at: u32,
) -> Option<f32> {
    let k = para.spans.partition_point(|run| run.end <= at);
    let run = para.spans.get(k).filter(|run| run.start <= at);
    let look = sctx.text_style(base, run.map(|run| &run.style));
    sctx.run_face(&look, None).size
}
