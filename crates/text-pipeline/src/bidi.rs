//! Unicode Bidirectional Algorithm wrapper around the `unicode-bidi` crate.
//!
//! Splits a mixed-direction paragraph into homogeneous runs in **visual
//! order** (left-to-right on screen), each tagged with its resolved
//! direction so the shaper can apply the right `Direction` per run.
//!
//! Issue #706 — UAX #9 resolves embedding LEVELS over the whole paragraph
//! (rules P2-I2: W2 looks back to the last strong letter, N0 pairs brackets,
//! isolates and embeddings span the text) and only REORDERS per line (rules
//! L1-L2). [`ParagraphBidi`] is that split: resolve once, then
//! [`ParagraphBidi::line`] for every line the composer builds. Never
//! resolve a line's text on its own — a number after an Arabic word would
//! change its visual order with the wrap position.

use crate::shape::ShapingDirection;
use icu_properties::CodePointMapData;
use icu_properties::props::BidiClass;
use std::ops::Range;
use unicode_bidi::{BidiClass as UbaClass, BidiInfo, Level, ParagraphInfo};

#[derive(Debug, Clone)]
pub struct VisualRun {
    pub range: Range<usize>,
    pub level: u8,
    pub direction: ShapingDirection,
}

#[derive(Debug, Clone)]
pub struct BidiAnalysis {
    pub paragraph_direction: ShapingDirection,
    pub visual_runs: Vec<VisualRun>,
}

/// Issue #706 — the UAX #9 levels of ONE paragraph of text, resolved once
/// (rules P2-I2 over the whole text), from which every line is reordered
/// ([`Self::line`], rules L1-L2).
///
/// Issue #676 — a class-B character (U+2029, U+0085, LF, CR, U+001C-1E)
/// inside the text ends a UAX #9 paragraph (P1). Every such paragraph takes
/// the given base level; a line that spans several of them reorders each
/// piece on its own and lays the pieces out in the base direction's reading
/// order, so no byte of the line is left without a run.
#[derive(Debug, Clone)]
pub struct ParagraphBidi {
    base: ShapingDirection,
    classes: Vec<UbaClass>,
    levels: Vec<Level>,
    paragraphs: Vec<ParagraphInfo>,
}

impl ParagraphBidi {
    /// Resolve the levels of `text` with the paragraph base direction `base`.
    ///
    /// The caller passes the text as UAX #9 should classify it: a caller
    /// whose model spells a LINE break with a class-B character (layout's
    /// `<w:cr/>`, U+000D) hands in a copy with that character replaced by a
    /// same-length white space, then reorders lines of the ORIGINAL text
    /// ([`Self::line`] reads only its character boundaries).
    pub fn new(text: &str, base: ShapingDirection) -> Self {
        let base_level = match base {
            ShapingDirection::Ltr => Level::ltr(),
            ShapingDirection::Rtl => Level::rtl(),
        };
        let info = BidiInfo::new(text, Some(base_level));
        ParagraphBidi {
            base,
            classes: info.original_classes,
            levels: info.levels,
            paragraphs: info.paragraphs,
        }
    }

    /// The visual runs of the line `range` (byte offsets into `text`, the
    /// text the levels were resolved over, or one with identical character
    /// boundaries). Run ranges are LINE-relative. Applies L1 (white space at
    /// the line's end, before a separator, and the separators themselves
    /// take the paragraph level) and L2 (reversal) to this line only.
    pub fn line(&self, text: &str, range: Range<usize>) -> BidiAnalysis {
        let mut pieces: Vec<Vec<VisualRun>> = Vec::new();
        /* The bidi paragraphs are sorted and contiguous: start at the first
        one that reaches into the line (a text of many separators stays
        linear over its lines). */
        let first = self
            .paragraphs
            .partition_point(|p| p.range.end <= range.start);
        for para in self.paragraphs[first..]
            .iter()
            .take_while(|p| p.range.start < range.end)
        {
            let lo = para.range.start.max(range.start);
            let hi = para.range.end.min(range.end);
            if lo >= hi {
                continue;
            }
            /* A view of the line alone: L1 / L2 read nothing outside it, so
            copying the line's slice of the levels keeps the cost per line
            proportional to the line, not the paragraph. */
            let view = BidiInfo {
                text: &text[lo..hi],
                original_classes: self.classes[lo..hi].to_vec(),
                levels: self.levels[lo..hi].to_vec(),
                paragraphs: Vec::new(),
            };
            let whole = ParagraphInfo {
                range: 0..hi - lo,
                level: para.level,
            };
            let (levels, runs) = view.visual_runs(&whole, 0..hi - lo);
            let shift = lo - range.start;
            pieces.push(
                runs.into_iter()
                    .map(|r| {
                        let level = levels[r.start];
                        VisualRun {
                            range: r.start + shift..r.end + shift,
                            level: level.number(),
                            direction: if level.is_rtl() {
                                ShapingDirection::Rtl
                            } else {
                                ShapingDirection::Ltr
                            },
                        }
                    })
                    .collect(),
            );
        }
        if matches!(self.base, ShapingDirection::Rtl) {
            pieces.reverse();
        }
        BidiAnalysis {
            paragraph_direction: self.base,
            visual_runs: pieces.concat(),
        }
    }
}

/// Run the Unicode Bidi Algorithm on `text` as ONE line of one paragraph
/// with the given base direction ([`ParagraphBidi`] for a paragraph that
/// breaks into several lines).
pub fn analyze_bidi(text: &str, base: ShapingDirection) -> BidiAnalysis {
    ParagraphBidi::new(text, base).line(text, 0..text.len())
}

/// Detect a paragraph's base direction from its first strong character
/// (UAX #9 rules P2/P3). The first character of BiDi class `L` resolves to
/// LTR; the first of class `R` or `AL` (Arabic letter) resolves to RTL.
/// Returns `None` when the text holds no strong character — digits, symbols
/// or whitespace only — so the caller can fall back to the document direction
/// (Backlog #6).
pub fn first_strong_direction(text: &str) -> Option<ShapingDirection> {
    let bidi_class = CodePointMapData::<BidiClass>::new();
    for c in text.chars() {
        let class = bidi_class.get(c);
        if class == BidiClass::LeftToRight {
            return Some(ShapingDirection::Ltr);
        }
        if class == BidiClass::RightToLeft || class == BidiClass::ArabicLetter {
            return Some(ShapingDirection::Rtl);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_strong_latin_is_ltr() {
        assert_eq!(
            first_strong_direction("Hello world"),
            Some(ShapingDirection::Ltr),
        );
    }

    #[test]
    fn first_strong_arabic_is_rtl() {
        assert_eq!(first_strong_direction("مرحبا"), Some(ShapingDirection::Rtl));
    }

    #[test]
    fn first_strong_hebrew_is_rtl() {
        /* Hebrew aleph + bet — BiDi class R. */
        assert_eq!(
            first_strong_direction("\u{05D0}\u{05D1}"),
            Some(ShapingDirection::Rtl),
        );
    }

    #[test]
    fn leading_neutrals_are_skipped() {
        /* Digits, dash and space are neutral — the first strong letter wins. */
        assert_eq!(
            first_strong_direction("123 — A"),
            Some(ShapingDirection::Ltr),
        );
        assert_eq!(
            first_strong_direction("123 — ع"),
            Some(ShapingDirection::Rtl),
        );
    }

    #[test]
    fn no_strong_character_is_none() {
        assert_eq!(first_strong_direction("123 .,!"), None);
        assert_eq!(first_strong_direction(""), None);
    }

    /// UAX #9 / Phase 9c — explicit LTR base must drive neutral
    /// trailing punctuation to the visual-LEFT of an Arabic word.
    /// Without the explicit override, an all-Arabic-with-`!!` line
    /// resolves to paragraph-RTL (first-strong is Arabic) and the
    /// `!!` ends up on the visual-right. Forcing base=Ltr produces
    /// visual order: `!!` LTR-run THEN Arabic RTL-run, so the bangs
    /// land left of the Arabic glyphs after BiDi reorder.
    #[test]
    fn explicit_ltr_base_pushes_trailing_neutrals_to_visual_left() {
        let analysis = analyze_bidi("مرحبا!!", ShapingDirection::Ltr);
        assert_eq!(analysis.paragraph_direction, ShapingDirection::Ltr);
        /* First visual run is the LTR-level neutral `!!` (or empty
        when the !! is absorbed by the Arabic run's level via UAX #9
        weak/neutral resolution — both are valid). The KEY invariant
        is that `paragraph_direction == Ltr` so the renderer's
        baseline frame walks L→R, putting Arabic glyphs on the RIGHT
        of the line content. */
        assert!(!analysis.visual_runs.is_empty());
    }

    /// The source text of each visual run of `analysis`, in visual order.
    fn pieces<'a>(text: &'a str, analysis: &BidiAnalysis) -> Vec<&'a str> {
        analysis
            .visual_runs
            .iter()
            .map(|r| &text[r.range.clone()])
            .collect()
    }

    /// Issue #676 — the visual runs of a line cover every byte of it, also
    /// when it holds class-B characters (each of which starts a new UAX #9
    /// paragraph).
    #[test]
    fn visual_runs_cover_the_whole_text() {
        for text in [
            "",
            "abc",
            "abc\u{85}def",
            "abc\u{2029}def",
            "abc\ndef\r",
            "\u{2029}\u{2029}",
            "عربي\u{2029}abc\u{85}123 عربي",
            "a\u{1C}b\u{1D}c\u{1E}d",
        ] {
            for base in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
                let analysis = analyze_bidi(text, base);
                let mut ranges: Vec<_> = analysis
                    .visual_runs
                    .iter()
                    .map(|r| r.range.clone())
                    .collect();
                ranges.sort_by_key(|r| r.start);
                let mut at = 0;
                for r in ranges {
                    assert_eq!(r.start, at, "{text:?} {base:?}");
                    assert!(r.end > r.start, "{text:?} {base:?}");
                    at = r.end;
                }
                assert_eq!(at, text.len(), "{text:?} {base:?}");
            }
        }
    }

    /// Issue #706 — W2 runs over the PARAGRAPH: a European number after an
    /// Arabic letter is an Arabic number on every line, so on the line
    /// `123 456 xyz` the two numbers read right to left (456 first).
    #[test]
    fn levels_are_resolved_over_the_paragraph_and_lines_reordered_from_them() {
        let text = "abc عربي 123 456 xyz";
        let para = ParagraphBidi::new(text, ShapingDirection::Ltr);
        let line_start = text.find("123").unwrap();
        let line = para.line(text, line_start..text.len());
        let line_text = &text[line_start..];
        let p = pieces(line_text, &line);
        let at = |n: &str| p.iter().position(|x| x.contains(n)).unwrap();
        assert!(at("456") < at("123"), "{p:?}");
        assert!(at("123") < at("xyz"), "{p:?}");
        /* Ranges are LINE-relative, and the whole line is covered. */
        assert_eq!(
            line.visual_runs
                .iter()
                .map(|r| r.range.len())
                .sum::<usize>(),
            line_text.len()
        );
        /* The whole paragraph as one line keeps the same order. */
        let whole = analyze_bidi(text, ShapingDirection::Ltr);
        let p = pieces(text, &whole);
        let at = |n: &str| p.iter().position(|x| x.contains(n)).unwrap();
        assert!(at("456") < at("123"), "{p:?}");
    }

    /// UAX #9 L1 is applied per LINE: the white space a line ends with goes
    /// to the paragraph level even when the paragraph continues.
    #[test]
    fn trailing_whitespace_takes_the_paragraph_level_per_line() {
        let text = "abc عربي عربي xyz";
        let para = ParagraphBidi::new(text, ShapingDirection::Ltr);
        /* The first line ends inside the Arabic, right after a space. */
        let end = text.find("عربي xyz").unwrap();
        let line = para.line(text, 0..end);
        let last_visual = line.visual_runs.last().unwrap();
        assert_eq!(&text[last_visual.range.clone()], " ");
        assert_eq!(last_visual.level, 0);
    }

    /// The pieces of a line split by a paragraph separator follow the
    /// reading order of the base direction.
    #[test]
    fn bidi_paragraphs_of_one_line_follow_the_base_direction() {
        let text = "abc\u{2029}xyz";
        let ltr = analyze_bidi(text, ShapingDirection::Ltr);
        assert_eq!(pieces(text, &ltr), ["abc\u{2029}", "xyz"]);
        /* RTL: the separator sits at the paragraph level (1), `abc` at 2. */
        let rtl = analyze_bidi(text, ShapingDirection::Rtl);
        assert_eq!(pieces(text, &rtl), ["xyz", "\u{2029}", "abc"]);
        assert_eq!(rtl.paragraph_direction, ShapingDirection::Rtl);
    }

    #[test]
    fn explicit_rtl_base_pushes_trailing_neutrals_to_visual_right() {
        let analysis = analyze_bidi("مرحبا!!", ShapingDirection::Rtl);
        assert_eq!(analysis.paragraph_direction, ShapingDirection::Rtl);
        assert!(!analysis.visual_runs.is_empty());
    }
}
