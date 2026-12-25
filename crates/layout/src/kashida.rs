//! Issue #1271 — the letters of a line are drawn out: `w:jc` `lowKashida`,
//! `mediumKashida` and `highKashida`.
//!
//! Word gives the room of such a line away in turns; which joint has which is
//! `text_pipeline::justify_kashida`'s. Within a turn everyone gets the same
//! part of its measure, and the next turn begins when it is full. The measures
//! are widths of a space of the text (read from Word's own PDF, on lines with
//! 3 to 290 points of room in four faces: `tools/layout-compare`,
//! `make_probes.py`, `justify-arabic` and `justify-strokes`):
//!
//! | turn | behind a typed stroke | behind a seen or a sad | in front of an alef, … | the others | spaces |
//! |---|---|---|---|---|---|
//! | ahead | 3 | | | | |
//! | first | 3 | 3 | | | |
//! | second | | | 1.5 | | 0.5 |
//! | third | | | | 1.5 | |
//! | the rest | alike | alike | alike | alike | alike |
//!
//! A joint has what stands in front of it and what stands behind it: the one
//! between a seen and an alef takes 3 and 1.5.
//!
//! The three values differ in how much of a line its words may take before it
//! wraps (`text_pipeline::Alignment::fill`), and in nothing else.
//!
//! **A joint is opened by shaping** ([`opened`]). Issue #1225 — a face may join
//! two letters above the line, as Amiri hangs a jeem from the lam in front of
//! it: a stroke laid over that joint runs across the letters. With the stroke in
//! the text the face draws the letters it has for that, which end on the line.
//! They may be of another width, so the room is measured again.
//!
//! **The strokes** ([`lay_strokes`]) are the face's own U+0640, as many as
//! cover the opening. Like Word's they overlap rather than leave a gap: the
//! first and the last end where the letters begin.

use crate::boxes::{LineBox, PositionedGlyph, StyleSpan, VisualRun};
use crate::break_rules::is_justify_space;
use crate::justify::{GlyphAt, SPACE, distribute_to_spaces, space_width, widths_of};
use crate::paragraph::{InlineObjectInfo, ParagraphConfig, RunInputs, line_runs};
use std::ops::Range;
use text_pipeline::justify_kashida::{JoinRole, Joint, TATWEEL, Turn, join_role, joins, joint};
use text_pipeline::{BidiAnalysis, ParagraphBidi};

/// The measures of a turn, in widths of a space.
const TAIL: f32 = 3.0;
const JOINT: f32 = 1.5;

/// Issue #1159 — the most Kashida strokes (Tatweel glyphs) one line may hold:
/// as many as fill an A4 page on its side from margin to margin in 8 pt
/// letters. At a character scale of 1 % a line asks for a hundred thousand of
/// them, each a glyph to keep and to paint, and nobody sees one.
pub(crate) const MAX_LINE_STROKES: usize = 500;

/// Issue #700 — one shaped cluster of a line: the glyphs of a run that share a
/// `cluster` value (a base and its marks, a ligature's one glyph, Amiri's two
/// lam-alef glyphs are two clusters), with the source characters they were
/// shaped from.
struct LineCluster {
    run: usize,
    /// Paragraph-absolute source bytes.
    src: Range<usize>,
    join: ClusterJoin,
}

/// How a cluster takes part in cursive joining, read off ALL its
/// characters (never only the first one).
#[derive(Clone, Copy)]
enum ClusterJoin {
    /// Only combining marks (a haraka in a cluster of its own): invisible
    /// to joining, it rides with the letter before it.
    Transparent,
    /// Space, punctuation, an object, a synthetic glyph: ends the word.
    Break,
    /// A letter cluster: its logical-start side joins through `first`
    /// (its first non-mark character), its logical-end side through
    /// `last` (its last one) — a lam-alef ligature receives a stroke as a
    /// lam and gives none, because it ends in an alef.
    Letter {
        first: char,
        last: char,
        /// `first` joins a letter behind it in the same glyph.
        goes_on: bool,
    },
}

/// Every cluster of `line`, visual order (runs left to right, each run's
/// glyphs left to right).
fn line_clusters(line: &LineBox, source_text: &str) -> Vec<LineCluster> {
    let mut out = Vec::new();
    for (ri, run) in line.runs.iter().enumerate() {
        let base = run.source_range.start as usize;
        let end = (run.source_range.end as usize).min(source_text.len());
        /* The run's distinct clusters, ascending — they partition its
        source bytes (exactly `format-pdf`'s `/ToUnicode` reading). */
        let mut starts: Vec<usize> = run
            .glyphs
            .iter()
            .filter(|g| !g.synthetic)
            .map(|g| base + g.cluster as usize)
            .collect();
        starts.sort_unstable();
        starts.dedup();
        for of_cluster in run
            .glyphs
            .chunk_by(|a, b| !a.synthetic && !b.synthetic && a.cluster == b.cluster)
        {
            if of_cluster[0].synthetic {
                out.push(LineCluster {
                    run: ri,
                    src: 0..0,
                    join: ClusterJoin::Break,
                });
                continue;
            }
            let start = base + of_cluster[0].cluster as usize;
            let stop = starts
                .get(starts.partition_point(|&c| c <= start))
                .copied()
                .unwrap_or(end)
                .min(end);
            let chars = source_text.get(start..stop).unwrap_or("");
            out.push(LineCluster {
                run: ri,
                src: start..stop,
                join: ClusterJoin::of(chars),
            });
        }
    }
    out
}

impl ClusterJoin {
    fn of(chars: &str) -> Self {
        let mut letters = chars
            .chars()
            .filter(|&c| join_role(c) != JoinRole::Transparent);
        let Some(first) = letters.next() else {
            return match chars.is_empty() {
                true => Self::Break,
                false => Self::Transparent,
            };
        };
        let (mut last, mut goes_on) = (first, false);
        for (i, c) in letters.enumerate() {
            goes_on |= i == 0 && joins(first, c);
            last = c;
        }
        if [first, last].map(join_role) == [JoinRole::NonJoining; 2] {
            return Self::Break;
        }
        Self::Letter {
            first,
            last,
            goes_on,
        }
    }
}

/// A joint of the line that may open.
struct Place {
    joint: Joint,
    /// The paragraph byte the strokes go in front of: the first of the letter
    /// behind the joint, whose marks and those of the letter in front of it
    /// stay with their letters.
    at: usize,
    /// The bytes of its word.
    word: Range<usize>,
    /// How wide a space of the text is.
    space: f32,
}

/// The joints of the text `[text]` of `line`, in reading order.
///
/// A word is what clusters next to each other on the line and in the text
/// make: a break ends it, and so does a gap in the text.
fn places_of(line: &LineBox, text: &Range<usize>, cfg: &ParagraphConfig<'_>) -> Vec<Place> {
    let clusters = line_clusters(line, cfg.text);
    let mut of_run: Vec<Option<Option<f32>>> = vec![None; line.runs.len()];
    let mut space_of = |run: usize| {
        *of_run[run].get_or_insert_with(|| {
            let run = &line.runs[run];
            let strokes = cfg.fonts.face(&run.font)?.glyph_id(TATWEEL);
            strokes.map(|_| space_width(run, cfg.fonts))
        })
    };
    let mut places = Vec::new();
    let word_ends = |c: &LineCluster| {
        matches!(c.join, ClusterJoin::Break) || c.src.start < text.start || c.src.start >= text.end
    };
    for word in clusters.split(word_ends) {
        let mut word: Vec<&LineCluster> = word.iter().collect();
        word.sort_unstable_by_key(|c| c.src.start);
        for word in word.chunk_by(|a, b| a.src.end == b.src.start) {
            let range = word[0].src.start..word[word.len() - 1].src.end;
            let letters: Vec<_> = word
                .iter()
                .filter_map(|c| match c.join {
                    ClusterJoin::Letter {
                        first,
                        last,
                        goes_on,
                    } => Some((c, first, last, goes_on)),
                    _ => None,
                })
                .collect();
            for (i, pair) in letters.windows(2).enumerate() {
                let [(before, _, last, _), (after, first, end, goes_on)] = *pair else {
                    continue;
                };
                let next = letters.get(i + 2).map(|&(_, next, ..)| next);
                let goes_on = goes_on || next.is_some_and(|next| joins(end, next));
                let direction = |c: &LineCluster| line.runs[c.run].direction;
                if direction(before) == direction(after)
                    && let Some(joint) = joint(last, first, goes_on)
                    && (joint.first || joint.turn != Turn::Never)
                    && let Some(space) = space_of(before.run)
                {
                    places.push(Place {
                        joint,
                        at: after.src.start,
                        word: range.clone(),
                        space,
                    });
                }
            }
        }
    }
    places.sort_unstable_by_key(|p| p.at);
    places
}

/// What everyone gets of the room of a line: of each turn the part of its
/// measure, and behind them the same for all.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Shares {
    ahead: f32,
    first: f32,
    second: f32,
    third: f32,
    alike: f32,
}

impl Shares {
    /// `room` for the joints `places` and spaces of these widths.
    fn of<'p>(places: impl Iterator<Item = &'p Place>, spaces: &[f32], room: f32) -> Self {
        let mut takers = spaces.len();
        let mut measures = [0.0, 0.0, SPACE * spaces.iter().sum::<f32>(), 0.0];
        for p in places {
            takers += 1;
            if p.joint.typed {
                measures[0] += TAIL * p.space;
            }
            if p.joint.first {
                measures[1] += TAIL * p.space;
            }
            match p.joint.turn {
                Turn::Second => measures[2] += JOINT * p.space,
                Turn::Third => measures[3] += JOINT * p.space,
                Turn::Never => {}
            }
        }
        let mut left = room.max(0.0);
        let [ahead, first, second, third] = measures.map(|measure| {
            let part = if measure > 0.0 {
                (left / measure).min(1.0)
            } else {
                0.0
            };
            left = (left - part * measure).max(0.0);
            part
        });
        Shares {
            ahead,
            first,
            second,
            third,
            alike: if takers > 0 {
                left / takers as f32
            } else {
                0.0
            },
        }
    }

    fn at(&self, place: &Place) -> f32 {
        let tail = |is: bool, share: f32| if is { share * TAIL } else { 0.0 };
        let first = tail(place.joint.typed, self.ahead) + tail(place.joint.first, self.first);
        let turn = match place.joint.turn {
            Turn::Second => self.second * JOINT,
            Turn::Third => self.third * JOINT,
            Turn::Never => 0.0,
        };
        (first + turn) * place.space + self.alike
    }

    fn of_space(&self, width: f32) -> f32 {
        self.second * SPACE * width + self.alike
    }
}

/// A glyph of a line whose joints are open.
enum Part {
    Glyph(PositionedGlyph),
    /// The stroke at the place of that index, as wide as the face draws one.
    Stroke(usize, PositionedGlyph),
}

/// A line whose joints are open: the parts of each run, and how much wider the
/// letters became by it.
struct Opened {
    runs: Vec<Vec<Part>>,
    wider: f32,
}

/// Give the letters and the `spaces` of the text `[text]` of `line` the room
/// `room`. `true`: the line asks for more strokes than [`MAX_LINE_STROKES`],
/// and some of the room stays white ([`crate::DegradeReason::KashidaCapped`]).
pub(crate) fn draw_out(
    line: &mut LineBox,
    text: &Range<usize>,
    spaces: &[GlyphAt],
    room: f32,
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
) -> bool {
    let places = places_of(line, text, cfg);
    let widths = widths_of(line, spaces, cfg.fonts);
    let mut open = vec![false; places.len()];
    let mut opened_line: Option<Opened> = None;
    /* The joints that may open beside those that are. */
    let mut others = true;
    /* A round for each turn at most, and one that ends it: what is open stays
    open. */
    let shares = loop {
        let left = room - opened_line.as_ref().map_or(0.0, |o| o.wider);
        let takers = places
            .iter()
            .zip(&open)
            .filter(|(_, open)| others || **open);
        let shares = Shares::of(takers.map(|(place, _)| place), &widths, left);
        let next: Vec<bool> = (places.iter().zip(&open))
            .map(|(place, open)| *open || (others && shares.at(place) > 0.0))
            .collect();
        if next == open {
            break shares;
        }
        match opened(line, &places, &next, cfg, bidi).filter(|o| o.wider <= room) {
            Some(line) => (open, opened_line) = (next, Some(line)),
            /* The letters that would stand there instead leave no room for a
            stroke. */
            None => others = false,
        }
    };
    let Some(opened_line) = opened_line else {
        distribute_to_spaces(line, spaces, room, cfg.fonts);
        return false;
    };
    let mut strokes_left = MAX_LINE_STROKES;
    let mut capped = false;
    for (run, parts) in line.runs.iter_mut().zip(opened_line.runs) {
        let space = shares.of_space(space_width(run, cfg.fonts));
        let base = run.source_range.start as usize;
        let mut glyphs: Vec<PositionedGlyph> = Vec::with_capacity(parts.len());
        /* A stroke is part of the glyph it follows, or of the one behind it
        where it is its run's first. */
        let mut cluster = parts.iter().find_map(|part| match part {
            Part::Glyph(g) => Some(g.cluster),
            Part::Stroke(..) => None,
        });
        let mut white = 0.0;
        for part in parts {
            match part {
                Part::Glyph(mut g) => {
                    let at = base + g.cluster as usize;
                    if !g.synthetic
                        && text.contains(&at)
                        && cfg.text[at..].starts_with(is_justify_space)
                    {
                        g.x_advance += space;
                    }
                    g.x_advance += white;
                    g.x_offset += white;
                    white = 0.0;
                    cluster = Some(g.cluster);
                    glyphs.push(g);
                }
                Part::Stroke(place, stroke) => {
                    let width = shares.at(&places[place]);
                    let stroke = PositionedGlyph {
                        cluster: cluster.unwrap_or(0),
                        ..stroke
                    };
                    if !lay_strokes(&mut glyphs, stroke, width, &mut strokes_left) {
                        capped = true;
                        match glyphs.last_mut() {
                            Some(g) => g.x_advance += width,
                            None => white += width,
                        }
                    }
                }
            }
        }
        run.glyphs = glyphs;
    }
    capped
}

/// Cover an opening of `width` with as many of `stroke`, one behind the other,
/// as it takes: the first begins where the opening does, the last ends with
/// it. A single one that is wider than the opening lies over both letters
/// alike. `false`: that is more than `left`.
fn lay_strokes(
    out: &mut Vec<PositionedGlyph>,
    stroke: PositionedGlyph,
    width: f32,
    left: &mut usize,
) -> bool {
    if width <= 0.0 {
        return true;
    }
    let wide = stroke.x_advance;
    let n = (width / wide - 1e-3).ceil().max(1.0);
    if n.is_nan() || n > *left as f32 {
        return false;
    }
    let n = n as usize;
    *left -= n;
    let step = match n {
        1 => width,
        _ => (width - wide) / (n - 1) as f32,
    };
    let over = (wide - width).max(0.0) / 2.0;
    for k in 1..=n {
        out.push(PositionedGlyph {
            x_advance: if k == n && n > 1 { wide } else { step },
            x_offset: stroke.x_offset - over,
            ..stroke.clone()
        });
    }
    true
}

/// `line` shaped again with a stroke at each of the `places` that are `open`,
/// what belongs to no word with one as it was: a tab keeps its stop, a hyphen
/// its place. `None`: the text falls apart in another way with them.
fn opened(
    line: &LineBox,
    places: &[Place],
    open: &[bool],
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
) -> Option<Opened> {
    let open: Vec<usize> = (0..places.len()).filter(|&i| open[i]).collect();
    let shaped = StrokedText::of(line, places, &open, cfg)?.runs(cfg, bidi);
    let mut wider = 0.0;
    let mut runs = Vec::with_capacity(line.runs.len());
    for run in &line.runs {
        let (base, end) = (
            run.source_range.start as usize,
            run.source_range.end as usize,
        );
        /* The words with a stroke that reach into the run, in the order their
        glyphs stand in. */
        let word_at = |at: usize| {
            let k = open.partition_point(|&i| places[i].word.end <= at);
            let word = open.get(k).map(|&i| &places[i].word)?;
            word.contains(&at).then_some(word)
        };
        let touched = open
            .iter()
            .any(|&i| places[i].word.start < end && base < places[i].word.end);
        let mut parts = Vec::with_capacity(run.glyphs.len() + if touched { open.len() } else { 0 });
        if !touched {
            parts.extend(run.glyphs.iter().cloned().map(Part::Glyph));
            runs.push(parts);
            continue;
        }
        let twin = shaped
            .iter()
            .find(|(s, _)| s.source_range == run.source_range && s.font == run.font)?;
        let mut new = twin.0.glyphs.iter().zip(&twin.1).peekable();
        let mut old = run.glyphs.iter().peekable();
        while let Some(g) = old.next() {
            let Some(word) = word_at(base + g.cluster as usize).filter(|_| !g.synthetic) else {
                parts.push(Part::Glyph(g.clone()));
                continue;
            };
            wider -= g.x_advance;
            let mine =
                |g: &PositionedGlyph| !g.synthetic && word.contains(&(base + g.cluster as usize));
            while let Some(g) = old.next_if(|g| mine(g)) {
                wider -= g.x_advance;
            }
            /* `at`: the byte the glyph stands for, a stroke the one behind
            it. */
            let of_word = |stroke: &Option<usize>, g: &PositionedGlyph| match stroke {
                Some(place) => places[*place].word == *word,
                None => word.contains(&(base + g.cluster as usize)),
            };
            while new.next_if(|(g, stroke)| !of_word(stroke, g)).is_some() {}
            while let Some((g, stroke)) = new.next_if(|(g, stroke)| of_word(stroke, g)) {
                parts.push(match *stroke {
                    Some(place) => Part::Stroke(place, g.clone()),
                    None => {
                        wider += g.x_advance;
                        Part::Glyph(g.clone())
                    }
                });
            }
        }
        runs.push(parts);
    }
    Some(Opened { runs, wider })
}

/// The text of a line with a stroke at some of its places, and everything that
/// addresses it moved along.
struct StrokedText<'p> {
    /// The bytes of the line in its paragraph.
    line: Range<usize>,
    text: String,
    spans: Vec<StyleSpan>,
    objects: Vec<InlineObjectInfo>,
    /// The place of each stroke, ascending, and the byte it goes in front of.
    strokes: Vec<(usize, &'p Place)>,
}

/// A run, and for each of its glyphs the place whose stroke it is.
type Stroked = (VisualRun, Vec<Option<usize>>);

impl<'p> StrokedText<'p> {
    fn of(
        line: &LineBox,
        places: &'p [Place],
        open: &[usize],
        cfg: &ParagraphConfig<'_>,
    ) -> Option<Self> {
        let start = line.source_start as usize;
        let end = line.runs.iter().map(|r| r.source_range.end as usize);
        let line = start..end.max()?;
        let strokes: Vec<(usize, &Place)> = open.iter().map(|&i| (i, &places[i])).collect();
        let mut text = String::with_capacity(line.len() + strokes.len() * TATWEEL.len_utf8());
        let mut from = line.start;
        for (_, place) in &strokes {
            text.push_str(cfg.text.get(from..place.at)?);
            text.push(TATWEEL);
            from = place.at;
        }
        text.push_str(cfg.text.get(from..line.end)?);
        let mut stroked = StrokedText {
            line,
            text,
            spans: Vec::new(),
            objects: Vec::new(),
            strokes,
        };
        let (from, to) = (stroked.line.start as u32, stroked.line.end as u32);
        let moved = |at: u32| stroked.moved(at.clamp(from, to) as usize) as u32;
        let spans = cfg.spans.iter().filter(|s| s.start < to && from < s.end);
        let spans = spans.map(|s| {
            let mut span = s.clone();
            (span.start, span.end) = (moved(s.start), moved(s.end));
            /* The letters that have the room of a small text move too. */
            if let Some(room) = &mut span.fx.guide {
                (room.first, room.last) = (moved(room.first), moved(room.last));
            }
            span
        });
        let objects = cfg
            .inline_objects
            .iter()
            .filter(|o| (from..to).contains(&o.at));
        let objects = objects.map(|o| InlineObjectInfo {
            at: moved(o.at),
            ..o.clone()
        });
        (stroked.spans, stroked.objects) = (spans.collect(), objects.collect());
        Some(stroked)
    }

    /// Where the byte `at` of the paragraph stands here. A stroke belongs to
    /// what ends in front of it.
    fn moved(&self, at: usize) -> usize {
        at + TATWEEL.len_utf8() * self.strokes.partition_point(|(_, p)| p.at <= at)
    }

    /// The byte of the paragraph that stands here at `at`, or the place of the
    /// stroke that does.
    fn source(&self, at: usize) -> Result<usize, usize> {
        let wide = TATWEEL.len_utf8();
        let (mut lo, mut hi) = (0, self.strokes.len());
        while lo < hi {
            let k = (lo + hi) / 2;
            if self.strokes[k].1.at + k * wide < at {
                lo = k + 1;
            } else {
                hi = k;
            }
        }
        match self.strokes.get(lo) {
            Some((place, p)) if p.at + lo * wide == at => Err(*place),
            _ => Ok(at - lo * wide),
        }
    }

    /// The runs of the line, in the bytes of the paragraph.
    fn runs(&self, cfg: &ParagraphConfig<'_>, bidi: &ParagraphBidi) -> Vec<Stroked> {
        let start = self.line.start;
        let order = bidi.line(cfg.text, self.line.clone());
        let visual_runs = order.visual_runs.into_iter().map(|run| {
            let at = |byte: usize| self.moved(start + byte) - start;
            text_pipeline::VisualRun {
                range: at(run.range.start)..at(run.range.end),
                ..run
            }
        });
        let order = BidiAnalysis {
            visual_runs: visual_runs.collect(),
            ..order
        };
        let inputs = RunInputs {
            fonts: cfg.fonts,
            spans: &self.spans,
            inline_objects: &self.objects,
        };
        line_runs(&inputs, &self.text, start, &order)
            .into_iter()
            .map(|run| self.in_paragraph(run, cfg))
            .collect()
    }

    fn in_paragraph(&self, mut run: VisualRun, cfg: &ParagraphConfig<'_>) -> Stroked {
        let first = run.source_range.start as usize;
        /* A run ends behind its last stroke: `source` of what comes next. */
        let end = |at: usize| match self.source(at) {
            Ok(at) => at,
            Err(place) => (self.strokes.iter())
                .find(|(p, _)| *p == place)
                .map_or(at, |(_, p)| p.at),
        };
        let base = end(first);
        run.source_range = base as u32..end(run.source_range.end as usize) as u32;
        let spaced = run.attrs.fx.spacing_px != 0.0;
        let natural = || {
            let face = cfg.fonts.face(&run.font)?;
            let stroke = face.glyph_metrics(TATWEEL, run.attrs.px_size).ok()?;
            Some(stroke.advance_width * run.attrs.fx.x_scale)
        };
        let natural = if spaced { natural() } else { None };
        let mut strokes = Vec::with_capacity(run.glyphs.len());
        let mut glyphs: Vec<PositionedGlyph> = Vec::with_capacity(run.glyphs.len());
        for mut g in std::mem::take(&mut run.glyphs) {
            let stroke = match self.source(first + g.cluster as usize) {
                Ok(at) => {
                    g.cluster = at.saturating_sub(base) as u32;
                    None
                }
                Err(place) => {
                    g.synthetic = true;
                    if let Some(natural) = natural {
                        (g.x_advance, g.x_offset) = (natural, 0.0);
                    }
                    /* A face may draw one in several glyphs: the widest. */
                    if let (Some(Some(last)), Some(drawn)) = (strokes.last(), glyphs.last_mut())
                        && *last == place
                    {
                        if g.x_advance > drawn.x_advance {
                            *drawn = g;
                        }
                        continue;
                    }
                    Some(place)
                }
            };
            strokes.push(stroke);
            glyphs.push(g);
        }
        run.glyphs = glyphs;
        (run, strokes)
    }
}

#[cfg(test)]
#[path = "kashida_tests.rs"]
mod tests;
