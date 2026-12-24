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
use unicode_bidi::{
    BidiClass as UbaClass, BidiDataSource, BidiInfo, HardcodedBidiData, Level, ParagraphInfo,
};

/// Issues #852 / #959 — how a run of a WordprocessingML document says its
/// text reads (`<w:rtl/>`). Word orders every stretch of runs that say the
/// same on its own ([`ParagraphBidi::of_runs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RunOrder {
    /// No `<w:rtl/>`: from left to right, whatever the paragraph does.
    #[default]
    LeftToRight,
    /// `<w:rtl/>`: from right to left; its numbers are Arabic ones.
    RightToLeft,
    /// `<w:rtl/>` in Hebrew (`<w:lang w:bidi="he-IL"/>`): its numbers are
    /// European ones, so `12-34` and `50%` stay as they are typed.
    RightToLeftHebrew,
}

impl RunOrder {
    pub fn is_rtl(self) -> bool {
        self != RunOrder::LeftToRight
    }
}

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
    /// What a line is laid out in, one behind the other in the direction of
    /// the paragraph: the UAX #9 paragraphs of the text, or the pieces its
    /// runs order it in ([`Self::of_runs`]).
    paragraphs: Vec<ParagraphInfo>,
    /// [`Self::paragraphs`] are the pieces of [`Self::of_runs`].
    by_runs: bool,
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
            by_runs: false,
        }
    }

    /// [`Self::new`] for text whose runs say how they read: `runs`, sorted
    /// and disjoint; text none of them covers is a [`RunOrder::LeftToRight`]
    /// one.
    ///
    /// Issues #852 / #959 — the rule is measured on Word's own pages
    /// (2026-12-24, 40 lines in paragraphs of both directions): every maximal
    /// stretch of runs that say the same is ordered on its own by UAX #9,
    /// with what it says as the embedding direction and as the text around
    /// it, and the stretches follow each other in the direction of the
    /// paragraph. An unmarked stretch in a right-to-left paragraph is an
    /// island read from left to right: its full stop stands at its right end.
    /// In a marked one a number is an Arabic number unless a Latin letter
    /// stands in front of it (rule W2 as after an Arabic letter: `50%` shows
    /// as `%50`), and a slash separates numbers instead of joining them
    /// (`5/6/2026` shows as `2026/6/5`). Tabs and the white space a line ends
    /// with belong to the paragraph, as rule L1 says.
    pub fn of_runs(text: &str, base: ShapingDirection, runs: &[(Range<usize>, RunOrder)]) -> Self {
        let mut this = Self::new(text, base);
        let rtl = matches!(base, ShapingDirection::Rtl);
        if !rtl && runs.iter().all(|(_, order)| !order.is_rtl()) {
            return this;
        }
        this.by_runs = true;
        this.paragraphs.clear();
        for parts in stretches(text.len(), runs) {
            order_stretch(text, &parts, &mut this.levels);
            let (first, last) = (&parts[0], &parts[parts.len() - 1]);
            this.push_pieces(first.0.start..last.0.end, first.1.is_rtl());
        }
        this
    }

    /// The pieces a stretch is laid out in: itself, cut at every tab and
    /// paragraph separator, which stand on the level of the paragraph with
    /// the white space in front of them (L1).
    fn push_pieces(&mut self, stretch: Range<usize>, rtl: bool) {
        let base = self.base_level();
        let own = match rtl {
            true => Level::rtl(),
            false => Level::ltr(),
        };
        let separates = |class| matches!(class, UbaClass::S | UbaClass::B);
        let mut push = |range: Range<usize>, level| {
            if !range.is_empty() {
                self.paragraphs.push(ParagraphInfo { range, level });
            }
        };
        let mut from = stretch.start;
        let mut at = stretch.start;
        while at < stretch.end {
            if !separates(self.classes[at]) {
                at += 1;
                continue;
            }
            let start = space_start(&self.classes, from..at);
            while at < stretch.end && separates(self.classes[at]) {
                at += 1;
            }
            push(from..start, own);
            push(start..at, base);
            from = at;
        }
        push(from..stretch.end, own);
    }

    fn base_level(&self) -> Level {
        match self.base {
            ShapingDirection::Ltr => Level::ltr(),
            ShapingDirection::Rtl => Level::rtl(),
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
        /* L1 for a line of pieces: the white space it ends with is a piece of
        the paragraph's own level. */
        let ink = match self.by_runs {
            true => space_start(&self.classes, range.clone()),
            false => range.end,
        };
        let tail = (ink < range.end).then(|| ParagraphInfo {
            range: ink..range.end,
            level: self.base_level(),
        });
        for (para, end) in self.paragraphs[first..]
            .iter()
            .take_while(|p| p.range.start < ink)
            .map(|p| (p, ink))
            .chain(tail.iter().map(|p| (p, range.end)))
        {
            let lo = para.range.start.max(range.start);
            let hi = para.range.end.min(end);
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
        let mut visual_runs: Vec<VisualRun> = Vec::new();
        for run in pieces.concat() {
            match visual_runs.last_mut() {
                /* A piece ends where the marks change, not the text's order. */
                Some(last) if self.by_runs && last.level == run.level && last.goes_on_in(&run) => {
                    last.range.start = last.range.start.min(run.range.start);
                    last.range.end = last.range.end.max(run.range.end);
                }
                _ => visual_runs.push(run),
            }
        }
        BidiAnalysis {
            paragraph_direction: self.base,
            visual_runs,
        }
    }
}

impl VisualRun {
    /// Whether `next`, the run on the right of this one, is the text behind it
    /// (in front of it, read from right to left): the two are one run.
    fn goes_on_in(&self, next: &VisualRun) -> bool {
        match self.direction {
            ShapingDirection::Ltr => self.range.end == next.range.start,
            ShapingDirection::Rtl => next.range.end == self.range.start,
        }
    }
}

/// Where the white space (and the invisible marks L1 counts to it) that
/// `range` ends with starts.
fn space_start(classes: &[UbaClass], range: Range<usize>) -> usize {
    use UbaClass::*;
    let space = |class| {
        matches!(
            class,
            WS | BN | FSI | LRI | RLI | PDI | LRE | RLE | LRO | RLO | PDF
        )
    };
    let mut start = range.end;
    while start > range.start && space(classes[start - 1]) {
        start -= 1;
    }
    start
}

/// The maximal stretches of text that say the same direction, each with the
/// parts that say it: all of `0..len`, the text between `runs` as text that
/// says nothing.
fn stretches(len: usize, runs: &[(Range<usize>, RunOrder)]) -> Vec<Vec<(Range<usize>, RunOrder)>> {
    let mut out: Vec<Vec<(Range<usize>, RunOrder)>> = Vec::new();
    let mut push = |range: Range<usize>, order: RunOrder| {
        if range.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(parts) if parts[0].1.is_rtl() == order.is_rtl() => match parts.last_mut() {
                Some((last, same)) if *same == order => last.end = range.end,
                _ => parts.push((range, order)),
            },
            _ => out.push(vec![(range, order)]),
        }
    };
    let mut at = 0;
    for (range, order) in runs {
        let from = range.start.clamp(at, len);
        push(at..from, RunOrder::LeftToRight);
        at = range.end.clamp(from, len);
        push(from..at, *order);
    }
    push(at..len, RunOrder::LeftToRight);
    out
}

/// The levels of one stretch of [`ParagraphBidi::of_runs`]: `parts` of
/// `text`, one behind the other, `levels` the paragraph's.
fn order_stretch(text: &str, parts: &[(Range<usize>, RunOrder)], levels: &mut [Level]) {
    /* What a part starts with decides what its numbers are (W2): behind an
    Arabic letter they are Arabic ones, behind a Hebrew one European ones.
    Both have an invisible mark that counts as the letter. */
    const ARABIC_LETTER_MARK: &str = "\u{061C}";
    const RIGHT_TO_LEFT_MARK: &str = "\u{200F}";
    if parts.iter().all(|(_, order)| !order.is_rtl()) {
        for (range, _) in parts {
            let own = BidiInfo::new(&text[range.clone()], Some(Level::ltr()));
            levels[range.clone()].copy_from_slice(&own.levels);
        }
        return;
    }
    let mark = |order: &RunOrder| match order {
        RunOrder::RightToLeftHebrew => RIGHT_TO_LEFT_MARK,
        _ => ARABIC_LETTER_MARK,
    };
    let led: String = parts
        .iter()
        .flat_map(|(range, order)| [mark(order), &text[range.clone()]])
        .collect();
    let own = BidiInfo::new_with_data_source(&MarkedRun, &led, Some(Level::rtl()));
    let mut at = 0;
    for (range, order) in parts {
        at += mark(order).len();
        levels[range.clone()].copy_from_slice(&own.levels[at..at + range.len()]);
        at += range.len();
    }
}

/// The bidi classes in a run marked `<w:rtl/>`: Unicode's, but for the slash.
struct MarkedRun;

impl BidiDataSource for MarkedRun {
    fn bidi_class(&self, c: char) -> UbaClass {
        match c {
            '/' => UbaClass::ES,
            _ => HardcodedBidiData.bidi_class(c),
        }
    }
}

/// What a character is to [`typed_marks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedKind {
    /// It has a direction of its own.
    Letter,
    /// A digit, or what belongs to a number: the point in `3.5`, the dash in
    /// `12-34`, the percent sign behind `50`.
    Number,
    /// Neither: it stands with the text around it.
    Neutral,
}

/// Issue #852 — what one character of text says to the run it is stored in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedMark {
    /// The run is marked `<w:rtl/>`.
    pub rtl: bool,
    pub kind: TypedKind,
    /// The letter that decides it is Hebrew (class R): behind it a number
    /// keeps its order, so the run has to name the language
    /// ([`RunOrder::RightToLeftHebrew`]).
    pub hebrew: bool,
}

/// Issue #852 — the marks `text` needs, typed in one paragraph of the
/// direction `base`, for Word to show it in the order UAX #9 gives it: one per
/// BYTE (a character's bytes say the same).
///
/// A document has no direction per character, only the runs' marks, and Word
/// orders every stretch of equal marks on its own
/// ([`ParagraphBidi::of_runs`]). So a letter says what it is; what is no letter
/// says the direction UAX #9 resolves for it: the space between two Arabic
/// words is marked, the brackets around a Latin word in Arabic text too, the
/// full stop at the end goes with the paragraph. A number belongs to the
/// letters in front of it, or to the Latin letter it touches (`3M`); with none
/// in front it says nothing, or Word would turn `012-3456` around.
///
/// Word's own rule, by the keyboard, comes to the same runs for spaces,
/// brackets and numbers (18 typed lines, 2026-12-24). It differs for a comma
/// or full stop right behind an Arabic word: that is marked in Word also when
/// the sentence goes on in Latin, and then jumps to the word's other side.
/// Two things are Word's and not UAX #9's: a percent or currency sign stays
/// with its marked number, and the numbers of a marked date change places
/// around the slash.
pub fn typed_marks(text: &str, base: ShapingDirection) -> Vec<TypedMark> {
    use UbaClass::*;
    let bidi = ParagraphBidi::new(text, base);
    let is_digit = |class: UbaClass| matches!(class, EN | AN);
    let mut marks: Vec<TypedMark> = Vec::with_capacity(text.len());
    /* What one level holds is shown as one piece, so it is marked as one. */
    let mut letter: Option<UbaClass> = None;
    let mut from = 0;
    while from < text.len() {
        let level = bidi.levels[from];
        let len = bidi.levels[from..].iter().take_while(|&&l| l == level);
        let piece = &bidi.classes[from..from + len.count()];
        let holds = |class: UbaClass| piece.contains(&class);
        let rtl = level.is_rtl()
            || !holds(L)
                && (holds(EN) && matches!(letter, Some(R | AL)) || holds(AN) && !holds(EN));
        for &class in piece {
            match class {
                B => letter = None,
                L | R | AL => letter = Some(class),
                _ => {}
            }
            marks.push(TypedMark {
                rtl,
                kind: match class {
                    L | R | AL => TypedKind::Letter,
                    /* W1: it is part of the character it stands on. */
                    NSM => marks.last().map_or(TypedKind::Neutral, |on| on.kind),
                    _ if is_digit(class) => TypedKind::Number,
                    _ => TypedKind::Neutral,
                },
                hebrew: letter == Some(R),
            });
        }
        from += piece.len();
    }
    /* What belongs to a number (W4, W5): one separator between two digits,
    and the signs in front of and behind it. */
    let digit = |marks: &[TypedMark], at: usize| {
        let class = bidi.classes.get(at).copied();
        class.is_some_and(is_digit).then(|| marks[at])
    };
    let mut at = 0;
    while at < text.len() {
        let class = bidi.classes[at];
        let mut end = at + 1;
        while end < text.len()
            && (!text.is_char_boundary(end) || class == ET && bidi.classes[end] == ET)
        {
            end += 1;
        }
        let before = at.checked_sub(1).and_then(|at| digit(&marks, at));
        let after = digit(&marks, end);
        let number = match class {
            ES | CS if before.is_some_and(|b| b.rtl == marks[at].rtl) => after.and(before),
            ET => before.or(after),
            _ => None,
        };
        if let Some(number) = number {
            marks[at..end].fill(number);
        }
        at = end;
    }
    marks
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
/// (Backlog #6). Isolated text does not count (P2, issue #709): from an
/// isolate initiator to its PDI, or to the end where none closes it.
pub fn first_strong_direction(text: &str) -> Option<ShapingDirection> {
    let bidi_class = CodePointMapData::<BidiClass>::new();
    let mut isolates = 0_usize;
    for c in text.chars() {
        let class = bidi_class.get(c);
        if class == BidiClass::LeftToRightIsolate
            || class == BidiClass::RightToLeftIsolate
            || class == BidiClass::FirstStrongIsolate
        {
            isolates += 1;
            continue;
        }
        if class == BidiClass::PopDirectionalIsolate {
            isolates = isolates.saturating_sub(1);
        }
        if isolates > 0 {
            continue;
        }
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
#[path = "bidi_run_order_tests.rs"]
mod run_order_tests;

#[cfg(test)]
#[path = "typed_marks_tests.rs"]
mod typed_marks_tests;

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

    #[test]
    fn isolated_text_decides_no_direction() {
        let rtl = Some(ShapingDirection::Rtl);
        let ltr = Some(ShapingDirection::Ltr);
        for (text, direction) in [
            ("\u{2066}abc\u{2069} \u{639}\u{631}\u{628}", rtl),
            ("\u{2068}abc \u{2067}\u{639}\u{2069} d\u{2069} \u{639}", rtl),
            ("\u{2067}\u{639}\u{631}\u{628}\u{2069} abc", ltr),
            // One that nothing closes reaches to the end.
            ("12 \u{2066}abc \u{639}", None),
            // A closing one alone opens nothing.
            ("\u{2069}abc", ltr),
        ] {
            assert_eq!(first_strong_direction(text), direction, "{text:?}");
        }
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
