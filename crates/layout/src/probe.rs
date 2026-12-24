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

use crate::paragraph::{ParagraphConfig, measure_text, paragraph_bidi};
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use text_pipeline::{ParagraphBidi, Script, ShapingDirection, is_complex_script, script_of};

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
        }
    }

    /// The advance of `text[piece]` on a line that starts at byte `line`.
    pub(crate) fn advance(&self, line: usize, piece: Range<usize>) -> f32 {
        let cfg = self.cfg;
        let runs = self.runs.get_or_init(|| Runs::of(cfg.text, &self.bidi));
        let first = runs.order.partition_point(|(r, _)| r.end <= piece.start);
        let mut parts = runs.order[first..]
            .iter()
            .take_while(|(run, _)| run.start < piece.end)
            .map(|(run, direction)| {
                let from = run.start.max(piece.start);
                (
                    from..run.end.min(piece.end),
                    *direction,
                    runs.around(run, line, from),
                )
            })
            .peekable();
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
}
