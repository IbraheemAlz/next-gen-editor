//! Issue #997 — how wide a piece of a paragraph is on its line.
//!
//! The filler adds up the widths of the pieces between two break
//! opportunities, and [`crate::paragraph::build_line`] shapes the line they
//! make, one directional run after the other. A piece of neutral characters
//! alone (the dash between two Arabic words, an emoji) says nothing about its
//! script: on the line it takes that of the letters its directional run holds
//! in front of it, or behind it when it leads the run, and with the script the
//! face. The probe looks the letters up, so what it measures is what the line
//! paints.
//!
//! Issue #704 — a line may end behind a hyphen or a U+200B as well as behind a
//! space, and there the text goes on: the pair is kerned, and Arabic letters
//! join. Such a piece is as wide as the line becomes by it ([`Probe::advance`]).
//! Issue #108 — behind a space so few faces do it that only a word that would
//! not fit is asked ([`Probe::kerns_spaces`]).
//!
//! Issue #1160 — a line reads what it holds, not what is left of the text: of a
//! piece that goes on for pages only the beginning is shaped, as much of it as
//! overflows the line ([`Probe::opening`]).

use crate::paragraph::{
    ParagraphConfig, ink_end, measure_clusters, measure_text, paragraph_bidi, style_at,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use text_pipeline::justify_kashida::{JoinRole, join_role, joins};
use text_pipeline::{
    ParagraphBidi, Script, ShapingDirection, grapheme_boundaries, has_script, is_complex_script,
    script_of,
};

/// Issue #1160 — a piece of more bytes than this is not measured whole to learn
/// that it does not fit.
pub(crate) const LONG_PIECE: usize = 256;

/// Issue #1293 — nor is one of more bytes than this that opens its line, when
/// the line in front held fewer of them.
const SHORT_PIECE: usize = 32;

/// How many bytes an [`Opening`] starts with, before one says better.
const FIRST_LOOK: usize = LONG_PIECE / 8;

/// How many characters in front of a break say how the letters behind it look
/// when both stand on one line. Amiri hangs a letter from the third in front
/// of it, and between them may stand signs and a U+200B.
const REACH: usize = 12;

/// How many cluster boundaries at the end of an [`Opening`] do not count yet:
/// what follows may still change the letters in front of them.
const UNSETTLED: usize = 8;

/// Issue #703 — U+0644 ARABIC LETTER LAM, and the alefs it forms the
/// mandatory lam-alef ligature with (U+0622 / U+0623 / U+0625 / U+0627).
pub(crate) const ARABIC_LAM: char = '\u{0644}';
pub(crate) const ARABIC_ALEFS: [char; 4] = ['\u{0622}', '\u{0623}', '\u{0625}', '\u{0627}'];

/// A script and its complex-script class, what one shaped piece has one of.
type ScriptClass = (Script, bool);

#[cfg(test)]
#[path = "probe_before_tests.rs"]
pub(crate) mod before;

/// The width probe of one paragraph.
pub(crate) struct Probe<'c, 'a> {
    pub cfg: &'c ParagraphConfig<'a>,
    /// The paragraph's UAX #9 levels (#706).
    pub bidi: ParagraphBidi,
    runs: OnceCell<Runs>,
    /// The last piece measured: `(from, to, lead, advance)`. The one that
    /// overflows a line opens the next one, which asks for it again.
    last: Cell<(usize, usize, Option<ScriptClass>, f32)>,
    /// How wide a U+0020 is: by style span, and by the script it stands in.
    spaces: RefCell<Vec<(SpaceKind, f32)>>,
    /// [`Probe::joint`], by style span and letter.
    joints: RefCell<Vec<((usize, char), f32)>>,
    /// The last opening, and the start of the line it was measured for.
    opening: RefCell<Option<(usize, Rc<Opening>)>>,
    /// What the last opening took to overflow its line: how many bytes for
    /// each unit of its width, and how many in all.
    pace: Cell<Option<(f32, usize)>>,
    #[cfg(test)]
    pace_before: Cell<usize>,
    /// The last ink end found: `(from, to, ink)`.
    ink: Cell<(usize, usize, usize)>,
    /// See [`Self::kerns_spaces`].
    kerns_spaces: OnceCell<bool>,
}

/// Issue #1160 — the beginning of a piece of text, shaped as one: as much of
/// it as overflows a line, or all of it.
#[derive(Debug)]
pub(crate) struct Opening {
    pub(crate) range: Range<usize>,
    /// The grapheme cluster boundaries inside it, ascending.
    pub(crate) stops: Vec<Stop>,
}

/// A place between two grapheme clusters of an [`Opening`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stop {
    pub(crate) at: usize,
    /// The width of the text in front of it.
    pub(crate) width: f32,
    /// Issue #703 — a word longer than its line may be cut here: a shaped
    /// cluster starts (never inside a ligature glyph), and no lam is parted
    /// from the alef behind it (the mandatory ligature, which a face may draw
    /// as two contextual glyphs: Amiri does). In a text without any glyph (no
    /// face resolved) every place is one.
    pub(crate) cut: bool,
    /// Issue #1293 — the text in front of it, shaped by itself, looks as it
    /// does here ([`text_pipeline::ShapedGlyph::ends_clean`]).
    ends_clean: bool,
    /// And so does the text behind it.
    begins_clean: bool,
}

impl Stop {
    /// Whether the text here is that of its two sides, each shaped by itself.
    fn is_clean(&self) -> bool {
        self.ends_clean && self.begins_clean
    }
}

impl Opening {
    /// Whether its text is wider than `room` whatever comes behind it.
    pub(crate) fn overflows(&self, room: f32) -> bool {
        let settled = self.stops.len().checked_sub(UNSETTLED);
        /* Not by a rounding error: the caller measures what is that close. */
        settled.is_some_and(|k| self.stops[k].width > room + 0.1)
    }

    /// How many of its stops the text reaches within `room`.
    pub(crate) fn within(&self, room: f32) -> usize {
        self.stops.partition_point(|s| s.width <= room)
    }
}

type SpaceKind = (usize, ShapingDirection, Option<ScriptClass>);

/// What the text is made of, ascending.
struct Runs {
    /// The directional runs of the text on one line.
    order: Vec<(Range<usize>, ShapingDirection)>,
    /// The stretches of them in one script class, from its first letter to its
    /// last.
    letters: Vec<(Range<usize>, ScriptClass)>,
}

/// The directional runs of the line `text[line]`, ascending.
fn runs_of_line(
    text: &str,
    bidi: &ParagraphBidi,
    line: Range<usize>,
) -> Vec<(Range<usize>, ShapingDirection)> {
    let runs = bidi.line(text, line.clone()).visual_runs.into_iter();
    let in_text = |run: Range<usize>| line.start + run.start..line.start + run.end;
    let mut runs: Vec<_> = runs.map(|r| (in_text(r.range), r.direction)).collect();
    runs.sort_unstable_by_key(|(run, _)| run.start);
    runs
}

impl Runs {
    fn of(text: &str, bidi: &ParagraphBidi) -> Self {
        let order = runs_of_line(text, bidi, 0..text.len());
        let mut letters: Vec<(Range<usize>, ScriptClass)> = Vec::new();
        for (run, _) in &order {
            for (at, c) in text[run.clone()].char_indices() {
                let script = script_of(c);
                if script == Script::Common {
                    continue;
                }
                let class = (script, is_complex_script(c));
                let at = run.start + at;
                match letters.last_mut() {
                    Some((last, same)) if *same == class && last.start >= run.start => {
                        last.end = at + c.len_utf8();
                    }
                    _ => letters.push((at..at + c.len_utf8(), class)),
                }
            }
        }
        Runs { order, letters }
    }

    /// The script class of the neutral characters at `at` in the directional
    /// run `run` of a line that starts at `line`; `None` when there are none,
    /// or no letter in the run says it.
    fn around(&self, run: &Range<usize>, line: usize, at: usize) -> Option<ScriptClass> {
        let from = run.start.max(line);
        let next = self.letters.partition_point(|(l, _)| l.start < at);
        let behind = self.letters.get(next).filter(|(l, _)| l.start < run.end);
        if behind.is_some_and(|(l, _)| l.start == at) {
            return None;
        }
        let before = self.letters[..next].last().filter(|(l, _)| l.end > from);
        before.or(behind).map(|(_, class)| *class)
    }
}

impl<'c, 'a> Probe<'c, 'a> {
    pub(crate) fn new(cfg: &'c ParagraphConfig<'a>) -> Self {
        Probe {
            cfg,
            bidi: paragraph_bidi(cfg),
            runs: OnceCell::new(),
            last: Cell::new((0, 0, None, 0.0)),
            spaces: RefCell::default(),
            joints: RefCell::default(),
            opening: RefCell::new(None),
            pace: Cell::new(None),
            #[cfg(test)]
            pace_before: Cell::new(0),
            ink: Cell::new((0, 0, 0)),
            kerns_spaces: OnceCell::new(),
        }
    }

    /// The parts of `text[piece]` that are shaped apart, ascending, on a line
    /// that starts at byte `line`: one per directional run, with the script
    /// class of the neutral characters it starts with.
    fn parts(
        &self,
        line: usize,
        piece: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, ShapingDirection, Option<ScriptClass>)> {
        let runs = self
            .runs
            .get_or_init(|| Runs::of(self.cfg.text, &self.bidi));
        let first = runs.order.partition_point(|(r, _)| r.end <= piece.start);
        runs.order[first..]
            .iter()
            .take_while(move |(run, _)| run.start < piece.end)
            .map(move |(run, direction)| {
                let from = run.start.max(piece.start);
                (
                    from..run.end.min(piece.end),
                    *direction,
                    runs.around(run, line, from),
                )
            })
    }

    /// The advance of `text[piece]` on a line that starts at byte `line`: how
    /// much wider the line becomes by it.
    pub(crate) fn advance(&self, line: usize, piece: Range<usize>) -> f32 {
        let from = self.hangs_on(line, piece.start);
        if from == piece.start {
            return self.joint(line, piece.start) + self.alone(line, piece);
        }
        self.alone(line, from..piece.end) - self.alone(line, from..piece.start)
    }

    /// Where the letters in front of byte `at` start that are shaped with the
    /// one there: `at` itself behind a white space, at the start of the line,
    /// and where the two neither join nor are kerned.
    fn hangs_on(&self, line: usize, at: usize) -> usize {
        let cfg = self.cfg;
        let mut front = cfg.text[line..at].char_indices().rev().peekable();
        if front.peek().is_none_or(|&(_, c)| c.is_whitespace()) {
            return at;
        }
        let Some(next) = cfg.text[at..].chars().next() else {
            return at;
        };
        let kerned = || {
            let span = cfg.spans.partition_point(|s| s.end as usize <= at);
            let fx = cfg.spans.get(span).map(|s| &s.fx);
            fx.is_some_and(|fx| !fx.unkerned)
        };
        let mut letters = front
            .clone()
            .filter(|&(_, c)| join_role(c) != JoinRole::Transparent);
        let joined = letters.next().is_some_and(|(_, c)| joins(c, next));
        if !joined && !kerned() {
            return at;
        }
        let near = front.by_ref().take(REACH);
        let near = near.take_while(|(_, c)| !c.is_whitespace());
        near.last().map_or(at, |(from, _)| line + from)
    }

    /// Issue #912 — how much the letter at `at` moves to the space in front of
    /// it on a line that starts at byte `line`: the line is shaped as a whole,
    /// and many faces kern a space with the T or the A behind it.
    fn joint(&self, line: usize, at: usize) -> f32 {
        let cfg = self.cfg;
        let behind_space = at > line && cfg.text.as_bytes()[at - 1] == b' ';
        let kerned = |s: &crate::StyleSpan| !s.fx.unkerned && (s.start as usize) < at;
        if !behind_space || !style_at(cfg.spans, at as u32).is_some_and(kerned) {
            return 0.0;
        }
        let letter = cfg.text[at..].chars().next();
        let Some(letter) = letter.filter(|&c| c.is_alphabetic() && !is_complex_script(c)) else {
            return 0.0;
        };
        let span = cfg.spans.partition_point(|s| s.end as usize <= at);
        let known = self
            .joints
            .borrow()
            .iter()
            .find(|j| j.0 == (span, letter))
            .copied();
        if let Some((_, joint)) = known {
            return joint;
        }
        let wide = |piece: Range<usize>| self.alone(line, piece);
        let end = at + letter.len_utf8();
        let joint = wide(at - 1..end) - wide(at - 1..at) - wide(at..end);
        self.joints.borrow_mut().push(((span, letter), joint));
        joint
    }

    /// Issue #108 — whether the text has letters of a complex script, which
    /// are always kerned, in a face that kerns across a space: a line of it is
    /// not as wide as its words are together.
    pub(crate) fn kerns_spaces(&self) -> bool {
        *self.kerns_spaces.get_or_init(|| {
            let cfg = self.cfg;
            let runs = self.runs.get_or_init(|| Runs::of(cfg.text, &self.bidi));
            let mut complex = (runs.letters.iter()).filter(|(_, (_, complex))| *complex);
            complex.any(|(letters, (script, _))| {
                let first = (cfg.spans).partition_point(|s| s.end as usize <= letters.start);
                let spans = cfg.spans[first..].iter();
                let mut spans = spans.take_while(|s| (s.start as usize) < letters.end);
                spans.any(|s| {
                    let of = s.face_for(true);
                    let face =
                        (cfg.fonts).resolve_detailed(*script, of.font_family, of.bold, of.italic);
                    face.is_some_and(|r| r.face.kerns_spaces())
                })
            })
        })
    }

    /// The advance of `text[piece]` on a line that starts at byte `line`,
    /// whatever is in front of it.
    pub(crate) fn alone(&self, line: usize, piece: Range<usize>) -> f32 {
        let cfg = self.cfg;
        let mut parts = self.parts(line, piece.clone()).peekable();
        /* Behind its first part a piece is the same on every line. */
        let lead = parts.peek().and_then(|(.., lead)| *lead);
        let (from, to, same, advance) = self.last.get();
        if (from, to, same) == (piece.start, piece.end, lead) {
            return advance;
        }
        let advance = parts
            .map(|(part, direction, lead)| {
                measure_text(
                    cfg.fonts,
                    &cfg.text[part.clone()],
                    part.start as u32,
                    cfg.spans,
                    direction,
                    cfg.inline_objects,
                    lead,
                )
            })
            .sum();
        self.last.set((piece.start, piece.end, lead, advance));
        advance
    }

    /// Issue #1189 — the letters of `text[word]` that have a width, on a line
    /// with the word: the byte each begins at and how wide it is, from left to
    /// right. Where the word is read in both directions its parts follow each
    /// other as the paragraph reads.
    pub(crate) fn letters(&self, word: Range<usize>) -> Vec<(usize, f32)> {
        let rtl = |direction| matches!(direction, ShapingDirection::Rtl);
        let mut parts: Vec<_> = self.parts(word.start, word.clone()).collect();
        if rtl(self.cfg.base_direction) {
            parts.reverse();
        }
        let mut out: Vec<(usize, f32)> = Vec::new();
        for (part, direction, lead) in parts {
            let mut glyphs = Vec::new();
            measure_clusters(self.cfg, part, direction, lead, &mut glyphs);
            if rtl(direction) {
                glyphs.reverse();
            }
            let letters = glyphs.chunk_by(|a, b| a.at == b.at);
            let widths = letters.map(|l| (l[0].at, l.iter().map(|g| g.advance).sum::<f32>()));
            out.extend(widths.filter(|&(_, width)| width > 0.0));
        }
        out
    }

    /// The advance of the U+0020s of `text[piece]` together, on a line that
    /// starts at byte `line`: what justification changes. The room of a box
    /// that begins or ends with one, and of a small text over it, is not.
    pub(crate) fn spaces(&self, line: usize, piece: Range<usize>) -> f32 {
        let cfg = self.cfg;
        let runs = self.runs.get_or_init(|| Runs::of(cfg.text, &self.bidi));
        let mut known = self.spaces.borrow_mut();
        let mut wide = 0.0;
        for (at, _) in cfg.text[piece.clone()].match_indices(' ') {
            let at = piece.start + at;
            let in_run = runs.order.partition_point(|(r, _)| r.end <= at);
            let Some((run, direction)) = runs.order.get(in_run) else {
                continue;
            };
            let span = cfg.spans.partition_point(|s| s.end as usize <= at);
            let kind = (span, *direction, runs.around(run, line, at));
            wide += match known.iter().find(|(k, _)| *k == kind) {
                Some((_, width)) => *width,
                None => {
                    let mut look = cfg.spans.get(span).cloned();
                    if let Some(look) = &mut look {
                        (look.fx.letters.border, look.fx.guide) = (None, None);
                    }
                    let width = measure_text(
                        cfg.fonts,
                        " ",
                        at as u32,
                        look.as_slice(),
                        kind.1,
                        cfg.inline_objects,
                        kind.2,
                    );
                    known.push((kind, width));
                    width
                }
            };
        }
        wide
    }

    /// Issue #1160 — the beginning of `text[piece]` on a line that starts at
    /// byte `line`: all of it, or as much as overflows `room` whatever comes
    /// behind it.
    pub(crate) fn opening(&self, line: usize, piece: Range<usize>, room: f32) -> Rc<Opening> {
        if let Some((of, last)) = &*self.opening.borrow()
            && (*of, last.range.start) == (line, piece.start)
            && last.range.end <= piece.end
            && last.overflows(room)
        {
            return Rc::clone(last);
        }
        let text = self.cfg.text;
        let end_of = |len: usize| {
            let end = piece.start.saturating_add(len).min(piece.end);
            let mut ends = end..piece.end;
            ends.find(|&at| text.is_char_boundary(at))
                .unwrap_or(piece.end)
        };
        /* An eighth more than it took last time. A narrow line, which takes
        less than a first look, tries with a quarter more. */
        let took = self.pace.get().map_or(FIRST_LOOK, |(_, took)| took);
        let mut len = match took.saturating_add(took / 8) {
            len if self.pace.get().is_none() || len < FIRST_LOOK => FIRST_LOOK.min(took + took / 4),
            len => len,
        };
        let opening = loop {
            let opening = self.measured(line, piece.start..end_of(len));
            /* Signs are set by the first letter behind them, so where a row of
            them ends its line depends on whether that is in sight: less than a
            first look counts only where that would say the same. */
            let says_enough = || {
                len >= FIRST_LOOK
                    || opening.within(room) + UNSETTLED < opening.stops.len()
                        && self.is_settled(&opening, end_of(FIRST_LOOK))
            };
            if opening.range.end == piece.end || opening.overflows(room) && says_enough() {
                break opening;
            }
            /* The whole beginning anew, twice as long: twice the work of the
            last round, however many there are. */
            len = match len < FIRST_LOOK {
                true => FIRST_LOOK,
                false => len.saturating_mul(2),
            };
        };
        let opening = Rc::new(opening);
        let full = opening.within(room);
        if let Some(settled) = opening.stops.get(full + UNSETTLED)
            && room > 0.0
        {
            let held = full
                .checked_sub(1)
                .map_or(piece.start, |k| opening.stops[k].at);
            let each = (held - piece.start) as f32 / room;
            self.pace.set(Some((each, settled.at - piece.start)));
        }
        *self.opening.borrow_mut() = Some((line, Rc::clone(&opening)));
        opening
    }

    /// Issue #1293 — whether the beginning of `opening` that overflows its line
    /// looks as it does in all of the text up to `end`: signs are set by the
    /// first letter of their stretch, which may stand behind the opening, and
    /// can be narrower then.
    pub(crate) fn is_settled(&self, opening: &Opening, end: usize) -> bool {
        let letter = |text: Range<usize>| self.cfg.text[text].chars().any(has_script);
        let settled = opening.stops.len().checked_sub(UNSETTLED);
        let from = settled.map_or(opening.range.start, |k| opening.stops[k].at);
        letter(from..opening.range.end) || !letter(opening.range.end..end)
    }

    /// Issue #1160 — whether a piece of `len` bytes that starts at `from` may
    /// well be longer than a line of the width `room`: a line first reads as
    /// much of it as it holds ([`Self::opening`]).
    pub(crate) fn is_long(&self, from: usize, len: usize, room: f32) -> bool {
        /* Before the first opening: what letters half as wide as high take. */
        let of_half_ems = || {
            let cfg = self.cfg;
            let bytes = cfg.text[from..].chars().next().map_or(1, char::len_utf8);
            let px = style_at(cfg.spans, from as u32).map_or(0.0, |s| s.px_size * s.fx.x_scale);
            bytes as f32 / (px / 2.0).max(1.0)
        };
        let each = || self.pace.get().map_or_else(of_half_ems, |(each, _)| each);
        len > SHORT_PIECE && len as f32 > room * each()
    }

    /// `text[piece]`, shaped as a whole and measured cluster by cluster.
    fn measured(&self, line: usize, piece: Range<usize>) -> Opening {
        self.shaped(self.parts(line, piece.clone()), piece)
    }

    /// `text[piece]` as the only text of a line, like
    /// [`crate::paragraph::build_line`] shapes it.
    fn as_a_line(&self, piece: Range<usize>) -> Opening {
        let runs = runs_of_line(self.cfg.text, &self.bidi, piece.clone());
        self.shaped(runs.into_iter().map(|(run, way)| (run, way, None)), piece)
    }

    fn shaped(
        &self,
        parts: impl Iterator<Item = (Range<usize>, ShapingDirection, Option<ScriptClass>)>,
        piece: Range<usize>,
    ) -> Opening {
        let cfg = self.cfg;
        let mut glyphs = Vec::new();
        for (part, direction, lead) in parts {
            measure_clusters(cfg, part, direction, lead, &mut glyphs);
        }
        let blank = glyphs.is_empty();
        debug_assert!(glyphs.is_sorted_by_key(|g| g.at));
        let mut glyphs = glyphs.into_iter().peekable();
        let mut width = 0.0;
        let mut in_front = piece.start;
        let stops = grapheme_boundaries(&cfg.text[piece.clone()])
            .skip(1)
            .map(|at| piece.start + at)
            .take_while(|&at| at < piece.end)
            .map(|at| {
                while let Some(glyph) = glyphs.next_if(|g| g.at < at) {
                    width += glyph.advance;
                }
                let first = glyphs.peek().filter(|g| g.at == at);
                let lam = cfg.text[in_front..].starts_with(ARABIC_LAM);
                in_front = at;
                Stop {
                    at,
                    width,
                    cut: (blank || first.is_some())
                        && !(lam && cfg.text[at..].starts_with(ARABIC_ALEFS)),
                    ends_clean: first.is_some_and(|g| g.ends_clean),
                    begins_clean: first.is_some_and(|g| g.begins_clean),
                }
            })
            .collect();
        Opening {
            range: piece,
            stops,
        }
    }

    /// Whether [`Self::parts`] of `text[piece]`, on a line that starts at byte
    /// `line`, are those of a line that holds nothing else
    /// ([`Self::as_a_line`]). Its directional runs may be fewer: two that other
    /// text keeps apart are one where they stand side by side. And the signs a
    /// run starts with go by the first letter behind them.
    fn stands_alone(&self, line: usize, piece: Range<usize>) -> bool {
        let mut runs = runs_of_line(self.cfg.text, &self.bidi, piece.clone()).into_iter();
        self.parts(line, piece).all(|(part, direction, lead)| {
            let class = |c| (script_of(c), is_complex_script(c));
            let mut letters = self.cfg.text[part.clone()].chars().map(class);
            let says_so = lead.is_none_or(|lead| {
                /* Digits beside East Asian text are Latin (#415). */
                lead.0 != Script::EastAsian
                    && letters.find(|(script, _)| *script != Script::Common) == Some(lead)
            });
            says_so && runs.next() == Some((part, direction))
        }) && runs.next().is_none()
    }

    /// The last of `stops` from which on the text of the line that starts at
    /// byte `line` can be shaped by itself.
    fn last_clean(&self, line: usize, stops: &[Stop]) -> Option<usize> {
        let mut stops = stops.iter();
        stops.rposition(|s| s.is_clean() && !self.is_made_latin(line, s.at))
    }

    /// Issue #415 — whether the text at `at` is a sign beside East Asian
    /// letters that an ASCII one in front of it makes Latin. Measured without
    /// that one it would be theirs, and could take another face.
    fn is_made_latin(&self, line: usize, at: usize) -> bool {
        let text = self.cfg.text;
        let neutral = |c: &char| script_of(*c) == Script::Common;
        let sign = text[at..].chars().next();
        let Some(sign) = sign.filter(|c| !c.is_ascii() && neutral(c)) else {
            return false;
        };
        let part = self.parts(line, at..at + sign.len_utf8()).next();
        let beside = part.and_then(|(_, _, lead)| lead);
        let mut in_front = text[line..at].chars().rev().take_while(neutral);
        beside.is_some_and(|(script, _)| script == Script::EastAsian)
            && in_front.any(|c| c.is_ascii())
    }

    /// Issue #1293 — whether the text of `opening` in front of its stop `k`,
    /// set by itself like the line it would make, goes into `room`. It is not
    /// shaped again where it looks as in the opening; else its last letters
    /// are, from a clean cut so far in front that its end does not matter
    /// there, and where there is none all of it.
    pub(crate) fn fits(&self, line: usize, opening: &Opening, k: usize, room: f32) -> bool {
        let (start, stop) = (opening.range.start, opening.stops[k]);
        let whole = || self.advance(line, start..stop.at) <= room;
        let far = &opening.stops[..(k + 1).saturating_sub(UNSETTLED)];
        let width = if stop.ends_clean {
            stop.width
        } else if let Some(from) = self.last_clean(line, far) {
            /* Nothing in front of a clean cut hangs on what is behind it. */
            far[from].width + self.alone(line, far[from].at..stop.at)
        } else {
            return whole();
        };
        /* What adding up as many widths in another order may round away. */
        let rounded = (4 * k + 32) as f32 * f32::EPSILON * room.abs();
        match (width - room).abs() <= rounded {
            true => whole(),
            false => width <= room,
        }
    }

    /// Issue #703 — where the text of `opening` is cut whose line is full behind
    /// the byte `fit`: at the last place at or in front of it where a word may be
    /// cut ([`Stop::cut`]), else at the first one behind it; as the text up to
    /// `end`, a few letters more, looks on a line of its own.
    pub(crate) fn cut(
        &self,
        line: usize,
        opening: &Opening,
        fit: usize,
        end: usize,
    ) -> Option<usize> {
        let (start, stops) = (opening.range.start, &opening.stops[..]);
        let before = |stops: &[Stop], at: usize| stops.partition_point(|s| s.at < at);
        let around_fit = |held: &[Stop], window: &[Stop]| {
            let (inside, behind) = window.split_at(before(window, fit + 1));
            let in_front = inside.iter().rev().chain(held.iter().rev());
            let mut places = in_front.chain(behind.iter().take_while(|s| s.at < end));
            places.find(|s| s.cut).map(|s| s.at)
        };
        if self.stands_alone(line, start..end) {
            let last = before(stops, end);
            let known = stops.get(last).is_some_and(|s| s.at == end && s.ends_clean);
            if known || opening.range.end == end {
                return around_fit(&[], stops);
            }
            let far = &stops[..(last + 1).saturating_sub(UNSETTLED)];
            if let Some(from) = self.last_clean(line, far)
                && stops[from].at <= fit
            {
                let window = self.measured(line, stops[from].at..end);
                return around_fit(&stops[..=from], &window.stops);
            }
        }
        around_fit(&[], &self.as_a_line(start..end).stops)
    }

    /// The end of the ink of `text[from..to]` ([`ink_end`]). The lines of a
    /// long word ask for the end of the same white space.
    pub(crate) fn ink_end(&self, from: usize, to: usize) -> usize {
        let (first, end, ink) = self.ink.get();
        if end == to && first <= from {
            return ink.max(from);
        }
        let ink = ink_end(self.cfg.text, from, to);
        self.ink.set((from, to, ink));
        ink
    }
}

#[cfg(test)]
#[path = "probe_hanging_tests.rs"]
mod hanging_tests;
