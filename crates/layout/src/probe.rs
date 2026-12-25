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
//!
//! Issue #1160 — a line reads what it holds, not what is left of the text: of a
//! piece that goes on for pages only the beginning is shaped, as much of it as
//! overflows the line ([`Probe::opening`]).

use crate::paragraph::{ParagraphConfig, ink_end, measure_clusters, measure_text, paragraph_bidi};
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use text_pipeline::justify_kashida::{JoinRole, join_role, joins};
use text_pipeline::{
    ParagraphBidi, Script, ShapingDirection, grapheme_boundaries, is_complex_script, script_of,
};

/// Issue #1160 — a piece of more bytes than this is not measured whole to learn
/// that it does not fit.
pub(crate) const LONG_PIECE: usize = 256;

/// How many characters in front of a break say how the letters behind it look
/// when both stand on one line. Amiri hangs a letter from the third in front
/// of it, and between them may stand signs and a U+200B.
const REACH: usize = 12;

/// How many cluster boundaries at the end of an [`Opening`] do not count yet:
/// what follows may still change the letters in front of them.
const UNSETTLED: usize = 8;

/// A script and its complex-script class, what one shaped piece has one of.
type ScriptClass = (Script, bool);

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
    /// The last opening, and the start of the line it was measured for.
    opening: RefCell<Option<(usize, Rc<Opening>)>>,
    /// How many bytes the last opening took to overflow its line: the next
    /// line will hardly need more.
    pace: Cell<usize>,
    /// The last ink end found: `(from, to, ink)`.
    ink: Cell<(usize, usize, usize)>,
}

/// Issue #1160 — the beginning of a piece of text, shaped as one: as much of
/// it as overflows a line, or all of it.
#[derive(Debug)]
pub(crate) struct Opening {
    pub(crate) range: Range<usize>,
    /// The grapheme cluster boundaries inside it, ascending, each with the
    /// width of the text in front of it.
    pub(crate) stops: Vec<(usize, f32)>,
}

impl Opening {
    /// Whether its text is wider than `room` whatever comes behind it.
    pub(crate) fn overflows(&self, room: f32) -> bool {
        let settled = self.stops.len().checked_sub(UNSETTLED);
        /* Not by a rounding error: the caller measures what is that close. */
        settled.is_some_and(|k| self.stops[k].1 > room + 0.1)
    }

    /// How many of its stops the text reaches within `room`.
    pub(crate) fn within(&self, room: f32) -> usize {
        self.stops.partition_point(|&(_, width)| width <= room)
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

impl Runs {
    fn of(text: &str, bidi: &ParagraphBidi) -> Self {
        let mut order: Vec<(Range<usize>, ShapingDirection)> = bidi
            .line(text, 0..text.len())
            .visual_runs
            .into_iter()
            .map(|run| (run.range, run.direction))
            .collect();
        order.sort_unstable_by_key(|(range, _)| range.start);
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
            opening: RefCell::new(None),
            pace: Cell::new(0),
            ink: Cell::new((0, 0, 0)),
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
            return self.alone(line, piece);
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

    /// The advance of `text[piece]` by itself.
    fn alone(&self, line: usize, piece: Range<usize>) -> f32 {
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

    /// The advance of the U+0020s of `text[piece]` together, on a line that
    /// starts at byte `line`: what justification changes.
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
                    let width = measure_text(
                        cfg.fonts,
                        " ",
                        at as u32,
                        cfg.spans,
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
        let mut len = self.pace.get().max(LONG_PIECE / 8);
        let opening = loop {
            let end = piece.start.saturating_add(len).min(piece.end);
            let end = (end..piece.end)
                .find(|&at| text.is_char_boundary(at))
                .unwrap_or(piece.end);
            let opening = self.measured(line, piece.start..end);
            if end == piece.end || opening.overflows(room) {
                break Rc::new(opening);
            }
            /* The whole beginning anew, twice as long: twice the work of the
            last round, however many there are. */
            len = len.saturating_mul(2);
        };
        if let Some(&(at, _)) = opening.stops.get(opening.within(room) + UNSETTLED) {
            let took = at - piece.start;
            self.pace.set(took + took / 8);
        }
        *self.opening.borrow_mut() = Some((line, Rc::clone(&opening)));
        opening
    }

    /// `text[piece]`, shaped as a whole and measured cluster by cluster.
    fn measured(&self, line: usize, piece: Range<usize>) -> Opening {
        let cfg = self.cfg;
        let mut clusters: Vec<(usize, f32)> = Vec::new();
        for (part, direction, lead) in self.parts(line, piece.clone()) {
            measure_clusters(cfg, part, direction, lead, &mut clusters);
        }
        let mut clusters = clusters.into_iter().peekable();
        let mut width = 0.0;
        let stops = grapheme_boundaries(&cfg.text[piece.clone()])
            .skip(1)
            .map(|at| piece.start + at)
            .take_while(|&at| at < piece.end)
            .map(|at| {
                while let Some((_, advance)) = clusters.next_if(|&(from, _)| from < at) {
                    width += advance;
                }
                (at, width)
            })
            .collect();
        Opening {
            range: piece,
            stops,
        }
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
