//! Issue #857 — hidden text (`<w:vanish/>`) never reaches the composer.
//!
//! A [`StyleSpan`] says that its bytes are hidden ([`SpanFx::hidden`]);
//! nothing else in this crate has to know. The two composers in
//! [`crate::paragraph`] lay out the text a reader sees — [`Shown`] takes
//! the hidden bytes out of the text, the spans, the inline objects and the
//! hyphenation ranges — and the box they built gets its source offsets
//! back. So hidden text has no glyph, no width, no height, no break
//! opportunity and no object, and a run never covers a byte of it: a
//! reader of run ranges (the PDF text layer, the caret geometry) can
//! neither leak nor address it.
//!
//! The letters on both sides of a seam are neighbours: they are shaped as
//! one text and the line may break between them only where the visible text
//! may. They never merge into one glyph, though: where a ligature would
//! span the seam ([`SpanFx::seam`]), the text behind it is shaped as a
//! buffer of its own, so every glyph stands for bytes on one side.

use std::ops::Range;
use std::sync::Arc;

use engine::{SeamSide, VisibleText};
use text_pipeline::Hyphenator;

use crate::boxes::{ParagraphBox, SpanFx, StyleSpan};
use crate::break_rules::BreakRules;
use crate::guide::WordGuide;
use crate::hyphen::AutoHyphenation;
use crate::paragraph::{InlineObjectInfo, ParagraphConfig};

/// A paragraph's text as a reader sees it, with everything that addresses
/// it moved along.
pub(crate) struct Shown<'t> {
    stored: &'t str,
    text: VisibleText<'t>,
    spans: Vec<StyleSpan>,
    objects: Vec<InlineObjectInfo>,
    hyphen_ranges: Vec<(Range<u32>, &'static Hyphenator)>,
    clearing: Vec<(u32, engine::BreakClear)>,
    guides: Vec<WordGuide>,
}

impl<'t> Shown<'t> {
    /// `cfg`'s paragraph without its hidden text; `None` — every ordinary
    /// paragraph — when it hides nothing.
    pub(crate) fn of(cfg: &ParagraphConfig<'t>) -> Option<Self> {
        if !cfg.spans.iter().any(|s| s.fx.hidden && s.start < s.end) {
            return None;
        }
        let mut hidden: Vec<(u32, u32)> = Vec::new();
        for s in cfg.spans.iter().filter(|s| s.fx.hidden && s.start < s.end) {
            match hidden.last_mut() {
                Some(last) if last.1 >= s.start => last.1 = last.1.max(s.end),
                _ => hidden.push((s.start, s.end)),
            }
        }
        let text = VisibleText::new(cfg.text, hidden);
        let shown = |at: u32| text.hidden().iter().all(|&(lo, hi)| at < lo || at >= hi);
        let spans = cfg
            .spans
            .iter()
            .filter(|s| !s.fx.hidden)
            .map(|s| {
                let seam = s.start > 0 && text.hidden().iter().any(|&(_, hi)| hi == s.start);
                StyleSpan {
                    start: text.to_visible(s.start),
                    end: text.to_visible(s.end),
                    fx: SpanFx { seam, ..s.fx },
                    ..s.clone()
                }
            })
            .collect();
        let objects = cfg
            .inline_objects
            .iter()
            .filter(|o| shown(o.at))
            .map(|o| InlineObjectInfo {
                at: text.to_visible(o.at),
                ..o.clone()
            })
            .collect();
        let hyphen_ranges = cfg
            .hyphenation
            .map_or(&[][..], |h| h.ranges)
            .iter()
            .map(|(r, h)| (text.to_visible(r.start)..text.to_visible(r.end), *h))
            .filter(|(r, _)| r.start < r.end)
            .collect();
        let clearing = cfg.breaks.clearing.iter();
        let clearing = clearing
            .filter(|(at, _)| shown(*at))
            .map(|&(at, clear)| (text.to_visible(at), clear))
            .collect();
        /* The small text over a word of which nothing shows is not seen
        either. */
        let guides = cfg.breaks.guides.iter();
        let guides = guides
            .map(|guide| WordGuide {
                word: text.to_visible(guide.word.start)..text.to_visible(guide.word.end),
                ..guide.clone()
            })
            .filter(|guide| guide.word.start < guide.word.end)
            .collect();
        Some(Shown {
            stored: cfg.text,
            text,
            spans,
            objects,
            hyphen_ranges,
            clearing,
            guides,
        })
    }

    /// Run `compose` on `cfg` with the hidden text taken out.
    pub(crate) fn compose<T>(
        &self,
        cfg: ParagraphConfig<'_>,
        compose: impl FnOnce(ParagraphConfig<'_>) -> T,
    ) -> T {
        let hyphenation = cfg.hyphenation.map(|h| AutoHyphenation {
            ranges: &self.hyphen_ranges,
            ..h.clone()
        });
        compose(ParagraphConfig {
            text: &self.text.text,
            spans: &self.spans,
            inline_objects: &self.objects,
            hyphenation: hyphenation.as_ref(),
            breaks: BreakRules {
                clearing: &self.clearing,
                guides: &self.guides,
                ..cfg.breaks
            },
            ..cfg
        })
    }

    /// Stored bytes `range` as a range of the visible text.
    pub(crate) fn range(&self, range: Range<usize>) -> Range<usize> {
        let at = |i: usize| self.text.to_visible(i as u32) as usize;
        at(range.start)..at(range.end)
    }

    /// `p`, composed from the visible text, with its stored offsets back.
    /// Bytes hidden at a line's edge belong to no run: the caret geometry
    /// gives them to a line (engine-wasm `hidden_view`).
    pub(crate) fn restore(&self, mut p: ParagraphBox) -> ParagraphBox {
        for line in &mut p.lines {
            line.source_start = self.text.to_stored(line.source_start, SeamSide::After);
            let stored = |r: &Range<u32>| {
                self.text.to_stored(r.start, SeamSide::After)
                    ..self.text.to_stored(r.end, SeamSide::Before)
            };
            for run in &mut line.runs {
                run.source_range = stored(&run.source_range);
            }
            for guide in line.runs.guides_mut() {
                guide.word = stored(&guide.word);
            }
        }
        if let Some(source) = p.source.as_mut().map(Arc::make_mut) {
            source.text = self.stored.into();
            source.end = self.text.to_stored(source.end, SeamSide::Before);
            for at in &mut source.clearing {
                *at = self.text.to_stored(*at, SeamSide::After);
            }
        }
        p
    }
}

#[cfg(test)]
#[path = "hidden_tests.rs"]
mod tests;
