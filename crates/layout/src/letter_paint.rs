//! Issues #1342 / #1208 / #912: what is drawn at letters besides themselves,
//! for both painters (the display list and the PDF): the line under them in
//! every kind Word has, one or two lines through them, the box around them,
//! the marks on each of them, and what an outline, a shadow and relief make
//! of them.
//!
//! Lengths are parts of the text's size ("em") or points, measured in the PDF
//! Word for the web makes of 8 to 48 pt letters in four fonts (2026-12-25). On
//! a screen a straight line lies on whole pixels (issue #1213,
//! [`BorderUnits`]).
//!
//! * Neighbours that have the same kind of line under them have ONE line, at
//!   one height and as thick as their sizes ask for on average.
//! * A pattern has the same length under letters of any size. It counts from
//!   where the first of the runs with this line began, so nothing shows where
//!   two of them meet ([`stretches`]).
//! * A wave is as fine as Word's, 2 pt long. Smaller than 8 pixels it is drawn
//!   column by column, neighbours touching, and never under 4 pixels long and
//!   2 deep: what is finer looks like dashes. A larger one is one smooth
//!   stroke whose crests lie on whole pixels. The PDF has the stroke always.
//! * The box closes around the runs beside each other that have the same one
//!   (ECMA-376 17.3.2.4), as high as the largest of their faces. Its line and
//!   the space inside it take room in the text line: at the sides where the
//!   box begins and ends ([`make_room`]), above and below everywhere. At the
//!   end of a line it closes behind the last word, and no line goes on under
//!   the blank there ([`end_with_ink`]), unless the document asks for one
//!   ([`LetterFx::blank_lined`]).
//! * A mark stands over (under) the middle of its letter; the line grows by
//!   [`mark_room`], out of the line spacing where that leaves enough.
//!
//! Issue #422: a pattern has at most [`crate::MAX_PATTERN_TILES`] pieces. A
//! stretch that needs more (a run as wide as a giant picture in the line) is
//! one solid line, one without an end is none.

use crate::border_paint::{BorderPiece, BorderUnits, box_pieces};
use crate::boxes::{LineBox, PositionedGlyph, StyleSpan, TextAttrs, VisualRun};
use crate::pattern::{MAX_PATTERN_TILES, pattern_tile_bound};
use crate::vector::{LineJoin, PathItem, VectorPath, VectorStroke};
use engine::{
    BorderLine, BorderStroke, BorderStyle, CellBorders, EmphasisMark, LetterEffect, LinePattern,
    UnderlineStyle,
};

/// How thick a line under or through text is.
pub const LINE_EM: f64 = 0.06;
/// How far under the letters' foot an underline begins.
pub const UNDER_EM: f64 = 0.1;
/// How high over their foot the middle of a strike-through lies (half of a
/// small letter).
pub const THROUGH_EM: f64 = 0.25;
/// Where a heavy, a double and a wavy line begin under the foot, and the second
/// of two; how thick a heavy one is, and each of two; how deep a wave is.
const HIGH_EM: f64 = 0.055;
const SECOND_EM: f64 = 0.133;
const HEAVY_EM: f64 = 0.08;
const HALF_EM: f64 = 0.028;
const SWING_EM: f64 = 0.04;
/// Points, at every size: from crest to crest, the pen of a wave and of a heavy
/// one, and from one of two waves to the other.
const WAVE_PT: f64 = 2.0;
const WAVE_PEN_PT: (f64, f64) = (0.25, 1.0);
const WAVES_APART_PT: f64 = 0.75;

/// What is drawn at the letters of a piece of text ([`crate::SpanFx`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LetterFx {
    /// The colour of the line under them; `None`: their own.
    pub line_color: Option<[u8; 4]>,
    pub double_strike: bool,
    pub border: Option<TextBorder>,
    pub mark: EmphasisMark,
    pub effect: LetterEffect,
    /// Ascent and descent of their face, for the box and the marks. The layout
    /// fills it in ([`settle`]).
    pub reach: (f32, f32),
    /// Whether their advances hold the room of the box at its left and its
    /// right end ([`make_room`]).
    pub ends: (bool, bool),
    /// How wide the blank at their left and at their right is that the line was
    /// broken at ([`end_with_ink`]).
    pub blank: (f32, f32),
    /// Issue #1483 — the line under them goes on under that blank: the
    /// document has `<w:ulTrailSpace/>`.
    pub blank_lined: bool,
}

/// `<w:bdr>`, resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextBorder {
    pub line: BorderLine,
    pub size_eighth_pt: u16,
    pub space_pt: u16,
    /// `None`: automatic, black.
    pub color: Option<[u8; 4]>,
    pub shadow: bool,
    /// The room its line and the space inside it take, in layout px.
    pub room_px: f32,
}

impl TextBorder {
    /// `None` for a line that draws nothing. `scale`: layout px per point.
    pub fn of(s: &BorderStroke, scale: f32) -> Option<TextBorder> {
        let line = s.style.line();
        let space_pt = s.space_pt.unwrap_or(0);
        let thick = crate::border_paint::border_thickness(s, BorderUnits::layout(scale));
        (line != BorderLine::None).then_some(TextBorder {
            line,
            size_eighth_pt: s.size_eighth_pt,
            space_pt,
            color: s.color,
            shadow: s.shadow,
            room_px: thick as f32 + f32::from(space_pt) * scale,
        })
    }

    fn stroke(&self) -> BorderStroke {
        BorderStroke {
            style: BorderStyle::from_token(self.line.token()),
            size_eighth_pt: self.size_eighth_pt,
            color: self.color,
            shadow: self.shadow,
            ..BorderStroke::default()
        }
    }
}

/// One thing to paint, y down.
#[derive(Debug, Clone, PartialEq)]
pub enum LetterInk {
    /// `[x0, y0, x1, y1]`, filled.
    Rect([f64; 4], [u8; 4]),
    Border(BorderPiece),
    Path(PathItem),
}

/// A line under or through a stretch of text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLine {
    pub x: (f64, f64),
    /// Where its pattern begins to count.
    pub origin: f64,
    /// [`BorderUnits::row`] of the letters' baseline, and how far under it the
    /// line begins (its middle, of one through the letters).
    pub foot: f64,
    pub down: f64,
    /// The size of the text.
    pub px: f64,
    pub color: [u8; 4],
}

type Emit<'a> = &'a mut dyn FnMut(LetterInk);

impl TextLine {
    fn fill(&self, (x0, x1): (f64, f64), top: f64, height: f64, emit: Emit) {
        if x1 > x0 {
            emit(LetterInk::Rect([x0, top, x1, top + height], self.color));
        }
    }

    fn is_finite(&self) -> bool {
        let at = [self.x.0, self.x.1, self.origin, self.foot, self.down];
        at.iter().all(|v| v.is_finite()) && self.px.is_finite()
    }

    /// Through the letters: one line, or two with their thickness between.
    pub fn through(&self, double: bool, units: BorderUnits, emit: Emit) {
        if !self.is_finite() {
            return;
        }
        let thick = units.thick(self.px * LINE_EM);
        let x = units.span(self.x.0, self.x.1);
        let high = if double { thick * 3.0 } else { thick };
        let top = units.at(self.foot + self.down - high / 2.0);
        self.fill(x, top, thick, emit);
        if double {
            self.fill(x, top + thick * 2.0, thick, emit);
        }
    }

    /// Under the letters.
    pub fn under(&self, style: UnderlineStyle, units: BorderUnits, emit: Emit) {
        let Some((pattern, heavy, double)) = style.drawn().filter(|_| self.is_finite()) else {
            return;
        };
        let (x0, x1) = units.span(self.x.0, self.x.1);
        let row = |em: f64| units.at(self.foot + self.down + self.px * (em - UNDER_EM));
        let thin = units.thick(self.px * LINE_EM);
        let (top, thick) = if heavy {
            /* A pixel more at least, or it is not another line. */
            let least = if units.whole { thin + 1.0 } else { thin };
            (row(HIGH_EM), units.thick(self.px * HEAVY_EM).max(least))
        } else {
            (row(UNDER_EM), thin)
        };
        let pieces = match pattern {
            LinePattern::Solid if double => {
                let (top, thick) = (row(HIGH_EM), units.thick(self.px * HALF_EM));
                self.fill((x0, x1), top, thick, emit);
                let second = row(SECOND_EM).max(top + thick * 2.0);
                return self.fill((x0, x1), second, thick, emit);
            }
            LinePattern::Solid => return self.fill((x0, x1), top, thick, emit),
            LinePattern::Wave => {
                return self.waves((x0, x1), row(HIGH_EM), (heavy, double), units, emit);
            }
            LinePattern::Dots => &[1.5, 1.5][..],
            LinePattern::Dashes => &[4.0, 2.0],
            LinePattern::LongDashes => &[8.0, 4.0],
            LinePattern::DotDash => &[3.0, 1.0, 1.0, 1.0],
            LinePattern::DotDotDash => &[2.25, 0.75, 0.75, 0.75, 0.75, 0.75],
        };
        let long = |pt: &f64| units.length(pt * units.per_pt);
        let pitch = pieces.iter().map(long).sum::<f64>();
        let mut x = self.first_tile(x0, pitch, units);
        let Some(bound) = pattern_tile_bound(x, x1, pitch) else {
            return self.fill((x0, x1), top, thick, emit);
        };
        for _ in 0..bound {
            for (i, piece) in pieces.iter().enumerate() {
                if x >= x1 {
                    return;
                }
                let end = x + long(piece);
                if i % 2 == 0 {
                    self.fill((x.max(x0), end.min(x1)), top, thick, emit);
                }
                x = end;
            }
        }
    }

    /// Where the last tile of `pitch` begins that begins at or before `x0`.
    fn first_tile(&self, x0: f64, pitch: f64, units: BorderUnits) -> f64 {
        let origin = units.at(self.origin);
        origin + ((x0 - origin) / pitch).floor().max(0.0) * pitch
    }

    /// One wave or two, the first with its crests at `top`.
    fn waves(
        &self,
        x: (f64, f64),
        top: f64,
        (heavy, double): (bool, bool),
        units: BorderUnits,
        emit: Emit,
    ) {
        let pt = |v: f64| v * units.per_pt;
        let screen = units.min_line >= 1.0;
        let (long, deep) = if screen { (4.0, 2.0) } else { (0.0, 0.25) };
        let mut pen = units.thick(pt(WAVE_PEN_PT.0));
        if heavy {
            pen = units.thick(pt(WAVE_PEN_PT.1)).max(pen + units.min_line);
        }
        let half = units.length(pt(WAVE_PT)).max(long) / 2.0;
        /* Two take the room of one. */
        let less = if double { pt(WAVES_APART_PT) } else { 0.0 };
        let swing = units.length(self.px * SWING_EM - less).max(deep);
        let apart = units.length(pt(WAVES_APART_PT)).max(pen * 3.0);
        for n in 0..=u8::from(double) {
            let top = top + f64::from(n) * apart;
            self.wave(x, (top, swing), (half, pen), units, emit);
        }
    }

    fn wave(
        &self,
        (x0, x1): (f64, f64),
        (top, swing): (f64, f64),
        (half, thick): (f64, f64),
        units: BorderUnits,
        emit: Emit,
    ) {
        let tiles = pattern_tile_bound(x0, x1, half);
        let wide = x1 - x0 > 2.0 * MAX_PATTERN_TILES as f64;
        if tiles.is_none() || wide {
            return self.fill((x0, x1), top + units.at(swing / 2.0), thick, emit);
        }
        if x1 <= x0 {
            return;
        }
        let origin = units.at(self.origin);
        if units.whole && half < 4.0 {
            /* The columns that look alike, together. What lies between the
            rows of two columns belongs to the later one. */
            let row = |x: f64| top + (swing * fall((x - origin) / half)).round();
            let mut before = row(if x0 > origin { x0 - 1.0 } else { x0 });
            let mut piece = (x0, before, 0.0);
            for i in 0..(x1 - x0) as u32 {
                let x = x0 + f64::from(i);
                let now = row(x);
                let from = now.min(before + 1.0);
                let high = now.max(before - 1.0) + thick - from;
                before = now;
                if (from, high) != (piece.1, piece.2) {
                    self.fill((piece.0, x), piece.1, piece.2, emit);
                    piece = (x, from, high);
                }
            }
            return self.fill((piece.0, x1), piece.1, piece.2, emit);
        }
        /* One that goes on begins under the end of the one before it: where
        their colours change there is no gap on a slope. */
        let begin = if x0 > origin {
            (x0 - thick / 2.0).max(origin)
        } else {
            x0
        };
        let crest = if units.whole { top + thick / 2.0 } else { top };
        let path = wave_path((begin, x1), origin, half, (crest, swing));
        let mut pen = VectorStroke::solid(self.color, thick as f32);
        pen.join = LineJoin::Round;
        emit(LetterInk::Path(PathItem::stroked(path, pen)));
    }
}

/// How far a wave has fallen, 0 to 1, `u` half periods after a crest.
fn fall(u: f64) -> f64 {
    let turn = u.rem_euclid(2.0);
    let s = if turn < 1.0 { turn } else { 2.0 - turn };
    s * s * (3.0 - 2.0 * s)
}

/// The curve of [`fall`] from `x.0` to `x.1`: `swing` deep under `crest`.
/// Between two turns it is one cubic whose x grows evenly, so a part of it is
/// a cubic too.
fn wave_path(x: (f64, f64), origin: f64, half: f64, (crest, swing): (f64, f64)) -> VectorPath {
    let mut path = VectorPath::new();
    let slope = |u: f64| {
        let turn = u.rem_euclid(2.0);
        let s = turn.fract();
        let steep = 6.0 * s * (1.0 - s);
        if turn < 1.0 { steep } else { -steep }
    };
    let y = |u: f64| crest + swing * fall(u);
    let mut u = (x.0 - origin) / half;
    let end = (x.1 - origin) / half;
    path.move_to(x.0 as f32, y(u) as f32);
    /* The caller has counted the tiles; two are cut ones. */
    for _ in 0..MAX_PATTERN_TILES + 4 {
        if u >= end {
            break;
        }
        let next = (u.floor() + 1.0).min(end);
        if next <= u {
            break;
        }
        let third = (next - u) / 3.0;
        /* The slope at the end of this piece, not of the one behind it. */
        let last = if next.fract() == 0.0 {
            0.0
        } else {
            slope(next)
        };
        let first = if u.fract() == 0.0 { 0.0 } else { slope(u) };
        let at = |v: f64| (origin + v * half) as f32;
        path.cubic_to(
            at(u + third),
            (y(u) + swing * first * third) as f32,
            at(next - third),
            (y(next) - swing * last * third) as f32,
            at(next),
            y(next) as f32,
        );
        u = next;
    }
    path
}

/// How much higher (deeper) than its face a letter with the mark reaches, in
/// parts of its size.
pub(crate) fn mark_room(mark: EmphasisMark) -> (f32, f32) {
    match mark {
        EmphasisMark::None => (0.0, 0.0),
        EmphasisMark::UnderDot => (0.0, 0.285),
        _ => (0.292, 0.0),
    }
}

/// The marks on the letters of `run`, which begins at `x` and stands on
/// `foot`.
fn marks(run: &VisualRun, x: f64, foot: f64, units: BorderUnits, emit: Emit) {
    let letters = run.attrs.fx.letters;
    let em = f64::from(run.attrs.px_size);
    let (ascent, descent) = (f64::from(letters.reach.0), f64::from(letters.reach.1));
    /* At one height over every usual face, higher over one that is higher. */
    let over = |least: f64, far: f64| -(least * em).max(ascent + far * em);
    let down = match letters.mark {
        EmphasisMark::None => return,
        EmphasisMark::Dot => over(1.113, 0.126),
        EmphasisMark::Comma => over(1.05, 0.081),
        EmphasisMark::Circle => over(0.965, 0.002),
        EmphasisMark::UnderDot => (0.27 * em).max(descent + 0.030 * em),
    };
    /* The same place between the pixels, so that all marks look alike. */
    let place = |v: f64| if units.whole { v.floor() + 0.5 } else { v };
    let y = place(foot + down);
    let mut path = VectorPath::new();
    let line = (0.023 * em).max(units.min_line);
    let mut pen = x;
    for letter in run
        .glyphs
        .chunk_by(|a, b| a.cluster == b.cluster || b.synthetic)
    {
        let own = |g: &&PositionedGlyph| !g.synthetic;
        let width = letter.iter().filter(own).map(|g| g.x_advance).sum::<f32>();
        let is_letter = |g: &PositionedGlyph| {
            g.id != 0 && g.inline_picture.is_none() && g.float.is_none() && g.leader.is_none()
        };
        if width > 0.0 && letter.iter().any(is_letter) {
            let cx = place(pen + f64::from(width) / 2.0);
            let disc = |d: f64| {
                let r = (d * em / 2.0) as f32;
                VectorPath::ellipse(cx as f32, y as f32, r, r)
            };
            path.append(&match letters.mark {
                EmphasisMark::Comma => sesame(cx, y, em),
                EmphasisMark::Circle => disc(0.21 - line / em),
                EmphasisMark::UnderDot => disc(0.126),
                _ => disc(0.113),
            });
        }
        pen += f64::from(letter.iter().map(|g| g.x_advance).sum::<f32>());
    }
    if path.is_empty() || !(x.is_finite() && y.is_finite()) {
        return;
    }
    let color = run.attrs.color;
    emit(LetterInk::Path(match letters.mark {
        EmphasisMark::Circle => PathItem::stroked(path, VectorStroke::solid(color, line as f32)),
        _ => PathItem::filled(path, color),
    }));
}

/// The comma-like mark around (`cx`, `cy`): thin at the upper left, round at
/// the lower right.
fn sesame(cx: f64, cy: f64, em: f64) -> VectorPath {
    let (w, h) = (0.21 * em, 0.25 * em);
    let at = |x: f64, y: f64| ((cx + (x - 0.5) * w) as f32, (cy + (y - 0.5) * h) as f32);
    let mut path = VectorPath::new();
    let (x, y) = at(0.0, 0.0);
    path.move_to(x, y);
    for [a, b, c] in [
        [(0.45, 0.12), (1.0, 0.42), (1.0, 0.76)],
        [(1.0, 0.92), (0.90, 1.0), (0.76, 1.0)],
        [(0.52, 1.0), (0.46, 0.52), (0.0, 0.0)],
    ] {
        let [a, b, c] = [a, b, c].map(|(x, y)| at(x, y));
        path.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
    }
    path.close();
    path
}

/// Neighbouring runs that have one line, one box, …: `key` of each, `None` for
/// a run without; `same` whether the next one goes on with it.
fn stretches<K: Copy>(
    runs: &[(&VisualRun, f64, f64)],
    key: impl Fn(&VisualRun) -> Option<K>,
    same: impl Fn(&K, &K) -> bool,
    mut each: impl FnMut(K, &[(&VisualRun, f64, f64)]),
) {
    let mut i = 0;
    while i < runs.len() {
        let Some(own) = key(runs[i].0).filter(|_| runs[i].2 > runs[i].1) else {
            i += 1;
            continue;
        };
        let goes_on = |r: &(&VisualRun, f64, f64)| key(r.0).is_some_and(|next| same(&own, &next));
        let more = runs[i + 1..].iter().take_while(|r| goes_on(r)).count();
        each(own, &runs[i..=i + more]);
        i += 1 + more;
    }
}

/// Whether anything is drawn at the letters of `run` ([`at_letters`]).
pub fn has_ink(run: &VisualRun) -> bool {
    let (a, l) = (&run.attrs, &run.attrs.fx.letters);
    a.underline.is_visible()
        || a.strike
        || l.double_strike
        || l.border.is_some()
        || l.mark != EmphasisMark::None
}

/// What is drawn at the letters of a line that begins at `x` and stands on
/// `baseline`: over the letters, for a line goes through some of them.
pub fn at_letters(
    line: &LineBox,
    (x, baseline): (f64, f64),
    units: BorderUnits,
    emit: &mut dyn FnMut(LetterInk),
) {
    if !line.runs.iter().any(has_ink) {
        return;
    }
    let mut pen = 0.0_f32;
    let runs: Vec<(&VisualRun, f64, f64)> = line
        .runs
        .iter()
        .map(|run| {
            let from = pen;
            pen += run.glyphs.iter().map(|g| g.x_advance).sum::<f32>();
            let blank = run.attrs.fx.letters.blank;
            (
                run,
                x + f64::from(from + blank.0),
                x + f64::from(pen - blank.1),
            )
        })
        .collect();
    let line_foot = units.row(baseline);
    let own_foot = |a: &TextAttrs| units.row(baseline - f64::from(a.baseline_shift_px));

    let boxed = |run: &VisualRun| run.attrs.fx.letters.border;
    stretches(&runs, boxed, PartialEq::eq, |border, runs| {
        text_box(&border, runs, line_foot, units, emit);
    });

    /* One of another colour goes on with the pattern. */
    let under = |run: &VisualRun| {
        let a = &run.attrs;
        let has = a.underline.is_visible() && run.math.is_none();
        has.then_some((a.underline, a.fx.letters.line_color.unwrap_or(a.color)))
    };
    let kind = |a: &(UnderlineStyle, [u8; 4]), b: &(UnderlineStyle, [u8; 4])| a.0 == b.0;
    let mut lined = runs.clone();
    for (run, x0, x1) in &mut lined {
        let letters = &run.attrs.fx.letters;
        if letters.blank_lined {
            *x0 -= f64::from(letters.blank.0);
            *x1 += f64::from(letters.blank.1);
        }
    }
    stretches(&lined, under, kind, |(style, _), whole| {
        let origin = whole[0].1;
        let px = size_of(whole);
        stretches(whole, under, PartialEq::eq, |(_, color), part| {
            let line = TextLine {
                x: (part[0].1, part[part.len() - 1].2),
                origin,
                foot: line_foot,
                down: px * UNDER_EM,
                px,
                color,
            };
            line.under(style, units, emit);
        });
    });

    let through = |run: &VisualRun| {
        let a = &run.attrs;
        let double = a.fx.letters.double_strike;
        let has = (a.strike || double) && run.math.is_none();
        has.then_some((double, a.px_size, a.baseline_shift_px, a.color))
    };
    stretches(
        &runs,
        through,
        PartialEq::eq,
        |(double, px, _, color), part| {
            let line = TextLine {
                x: (part[0].1, part[part.len() - 1].2),
                origin: part[0].1,
                foot: own_foot(&part[0].0.attrs),
                down: f64::from(px) * -THROUGH_EM,
                px: f64::from(px),
                color,
            };
            line.through(double, units, emit);
        },
    );

    for &(run, x0, x1) in &runs {
        let foot = own_foot(&run.attrs);
        if let Some(math) = &run.math {
            if x1 > x0 {
                in_formula(run, math, (x0, foot), units, emit);
            }
            continue;
        }
        let blank = f64::from(run.attrs.fx.letters.blank.0);
        marks(run, x0 - blank, foot, units, emit);
    }
}

/// The size of the text in `runs`, on average where it has more than one.
fn size_of(runs: &[(&VisualRun, f64, f64)]) -> f64 {
    let px = |r: &(&VisualRun, f64, f64)| f64::from(r.0.attrs.px_size);
    let first = px(&runs[0]);
    if runs.iter().all(|r| px(r) == first) {
        return first;
    }
    let wide = |r: &(&VisualRun, f64, f64)| r.2 - r.1;
    runs.iter().map(|r| px(r) * wide(r)).sum::<f64>() / runs.iter().map(wide).sum::<f64>()
}

/// Issue #899 — the lines of a formula follow its own lines and parts.
fn in_formula(
    run: &VisualRun,
    math: &crate::math::MathBox,
    (x, foot): (f64, f64),
    units: BorderUnits,
    emit: Emit,
) {
    let a = &run.attrs;
    let letters = a.fx.letters;
    let line = |s: &crate::math::MathStroke, color| TextLine {
        x: (x + f64::from(s.x0), x + f64::from(s.x1)),
        origin: x + f64::from(s.x0),
        foot,
        down: f64::from(s.y),
        px: f64::from(s.px_size),
        color,
    };
    if a.underline.is_visible() {
        for s in math.underlines() {
            let color = letters.line_color.unwrap_or(a.color);
            line(&s, color).under(a.underline, units, emit);
        }
    }
    if a.strike || letters.double_strike {
        for s in math.strikes() {
            line(&s, a.color).through(letters.double_strike, units, emit);
        }
    }
}

/// The room of the box around `letters` in the text line, where the box begins
/// and where it ends: `glyphs` (visual order) are those of the bytes `range`.
pub(crate) fn make_room(
    spans: &[StyleSpan],
    range: &std::ops::Range<u32>,
    letters: &mut LetterFx,
    glyphs: &mut [text_pipeline::ShapedGlyph],
    direction: text_pipeline::ShapingDirection,
) {
    let Some(border) = letters.border else {
        return;
    };
    let of = |byte: u32| crate::paragraph::style_at(spans, byte);
    let goes_on = |byte: u32| of(byte).is_some_and(|s| s.fx.letters.border == Some(border));
    let begins = !range.start.checked_sub(1).is_some_and(goes_on);
    let ends = !goes_on(range.end);
    letters.ends = match direction {
        text_pipeline::ShapingDirection::Rtl => (ends, begins),
        _ => (begins, ends),
    };
    if letters.ends.0
        && let Some(first) = glyphs.first_mut()
    {
        first.x_advance += border.room_px;
        first.x_offset += border.room_px;
    }
    if letters.ends.1
        && let Some(last) = glyphs.last_mut()
    {
        last.x_advance += border.room_px;
    }
}

/// The box around `runs`, its lines right outside of what the faces reach.
fn text_box(
    border: &TextBorder,
    runs: &[(&VisualRun, f64, f64)],
    foot: f64,
    units: BorderUnits,
    emit: Emit,
) {
    let (mut top, mut bottom) = (f64::MAX, f64::MIN);
    for (run, ..) in runs {
        let (up, down) = run.attrs.fx.letters.reach;
        let shift = f64::from(run.attrs.baseline_shift_px);
        top = top.min(foot - shift - f64::from(up));
        bottom = bottom.max(foot - shift + f64::from(down));
    }
    let stroke = border.stroke();
    let out = f64::from(border.space_pt) * units.per_pt
        + crate::border_paint::border_thickness(&stroke, units) / 2.0;
    let (first, last) = (&runs[0], &runs[runs.len() - 1]);
    let room = |has: bool| if has { f64::from(border.room_px) } else { 0.0 };
    let sides = [
        first.1 + room(first.0.attrs.fx.letters.ends.0) - out,
        top - out,
        last.2 - room(last.0.attrs.fx.letters.ends.1) + out,
        bottom + out,
    ];
    if !sides.iter().all(|v| v.is_finite()) {
        return;
    }
    let edge = || Some(stroke.clone());
    let edges = CellBorders {
        top: edge(),
        left: edge(),
        bottom: edge(),
        right: edge(),
        ..CellBorders::default()
    };
    box_pieces(sides.map(|v| v as f32), &edges, units, &mut |p| {
        emit(LetterInk::Border(p));
    });
}

/// How the letters of a run are drawn: `copies` first, each moved right and
/// down and in its colour, then themselves.
#[derive(Debug, Clone, PartialEq)]
pub struct Letters {
    pub copies: Vec<([f64; 2], [u8; 4])>,
    pub color: [u8; 4],
    /// Only their contour, this wide.
    pub contour: Option<f64>,
}

const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];
/// Behind a shadow's and a relief's letters.
const PALE: [u8; 4] = [0xC0, 0xC0, 0xC0, 255];
const GREY: [u8; 4] = [0x99, 0x99, 0x99, 255];

/// What the effect of a run makes of its letters, as Word prints them.
pub fn letters(attrs: &TextAttrs, units: BorderUnits) -> Letters {
    let px = f64::from(attrs.px_size);
    let plain = Letters {
        copies: Vec::new(),
        color: attrs.color,
        contour: None,
    };
    if attrs.fx.letters.effect == LetterEffect::Plain || !px.is_finite() {
        return plain;
    }
    let far = units.length(px / 24.0);
    let near = units.length(units.per_pt);
    let contour = Some(units.thick(units.per_pt / 4.0));
    let relief = |lower: [u8; 4], upper: [u8; 4]| Letters {
        copies: vec![([near, near], lower), ([-near, -near], upper)],
        ..plain.clone()
    };
    match attrs.fx.letters.effect {
        LetterEffect::Plain => plain,
        LetterEffect::Outline => Letters { contour, ..plain },
        LetterEffect::Shadow => Letters {
            copies: vec![([far, far], PALE)],
            ..plain
        },
        LetterEffect::OutlineShadow => Letters {
            copies: vec![([far, far], PALE), ([0.0, 0.0], WHITE)],
            contour,
            ..plain
        },
        LetterEffect::Emboss => relief(GREY, BLACK),
        LetterEffect::Imprint => relief(BLACK, GREY),
    }
}

/// Finish the runs of a line, or of a part of one: each knows how far its face
/// reaches where something is drawn by that, and of a line under the words
/// only, and of marks, nothing is on white space.
///
/// `text` begins at the byte `.1` of the paragraph.
pub(crate) fn settle(
    fonts: &text_pipeline::FontStack,
    text: (&str, usize),
    runs: &mut Vec<VisualRun>,
) {
    let by_word = |a: &TextAttrs| {
        a.underline == UnderlineStyle::Words || a.fx.letters.mark != EmphasisMark::None
    };
    let any = |a: &TextAttrs| by_word(a) || a.fx.letters.border.is_some();
    if !runs.iter().any(|r| any(&r.attrs)) {
        return;
    }
    for mut run in std::mem::take(runs) {
        if any(&run.attrs) {
            run.attrs.fx.letters.reach =
                crate::line_pitch::letters_of(fonts, &run).unwrap_or_default();
        }
        if by_word(&run.attrs) && run.math.is_none() {
            apart_from_blanks(text, run, runs);
        } else {
            runs.push(run);
        }
    }
}

/// The blank a line was broken at hangs past it (issue #702): nothing is drawn
/// there, and the box around the words closes before it. `ink`: the byte the
/// blank begins at.
pub(crate) fn end_with_ink(line: &mut LineBox, ink: usize) {
    let ink = ink as u32;
    let hangs = |r: &VisualRun| r.source_range.end > ink && r.math.is_none() && has_ink(r);
    if ink <= line.source_start || !line.runs.iter().any(hangs) {
        return;
    }
    for run in line.runs.iter_mut().filter(|r| hangs(r)) {
        let from = ink.saturating_sub(run.source_range.start);
        let blank = run.glyphs.iter().filter(|g| g.cluster >= from);
        let blank = blank.map(|g| g.x_advance).sum();
        /* The room of a box that ends here is the blank's. */
        let letters = &mut run.attrs.fx.letters;
        match run.direction {
            text_pipeline::ShapingDirection::Rtl => {
                letters.blank.0 = blank;
                letters.ends.0 = false;
            }
            _ => {
                letters.blank.1 = blank;
                letters.ends.1 = false;
            }
        }
    }
}

/// `run` cut where white space begins and ends, the pieces of white space
/// without what only letters have. No glyph moves.
fn apart_from_blanks((text, before): (&str, usize), run: VisualRun, out: &mut Vec<VisualRun>) {
    let start = run.source_range.start;
    let blank = |g: &PositionedGlyph| {
        let at = ((start + g.cluster) as usize).checked_sub(before);
        let c = at
            .and_then(|at| text.get(at..))
            .and_then(|t| t.chars().next());
        c.is_some_and(char::is_whitespace)
    };
    let pieces: Vec<&[PositionedGlyph]> =
        run.glyphs.chunk_by(|a, b| blank(a) == blank(b)).collect();
    let first = |p: &[PositionedGlyph]| p.iter().map(|g| g.cluster).min().unwrap_or(0);
    let rtl = run.direction == text_pipeline::ShapingDirection::Rtl;
    let last = pieces.len().saturating_sub(1);
    for (i, piece) in pieces.iter().enumerate() {
        /* Visual order: the text after a piece is to its right, in a run from
        right to left to its left. */
        let (after, is_first) = if rtl {
            (i.checked_sub(1), i == last)
        } else {
            (Some(i + 1).filter(|next| *next <= last), i == 0)
        };
        let lo = if is_first { 0 } else { first(piece) };
        let hi = after.map_or(run.source_range.end, |next| start + first(pieces[next]));
        let mut own = VisualRun {
            glyphs: piece.to_vec(),
            source_range: start + lo..hi.max(start + lo),
            ..run.clone()
        };
        for g in &mut own.glyphs {
            g.cluster = g.cluster.saturating_sub(lo);
        }
        if piece.first().is_some_and(blank) {
            own.attrs.fx.letters.mark = EmphasisMark::None;
            if own.attrs.underline == UnderlineStyle::Words {
                own.attrs.underline = UnderlineStyle::None;
            }
        }
        out.push(own);
    }
}

#[cfg(test)]
#[path = "letter_paint_tests.rs"]
mod tests;
