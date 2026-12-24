//! Issue #1261 — the formatting marks: a dot in every space, an arrow in a
//! tab, a sign at the end of a line, a paragraph and a cell, a dotted line
//! with its name where a page, a column or a section ends.
//!
//! **They are paint.** Every one is read off a finished [`ParagraphBox`] and
//! the text it was laid out from ([`ParagraphSource`]); no line knows of them,
//! so nothing moves when they are switched on. The screen's painter
//! (`render::scene`) asks [`MarkSheet::paint`] behind the letters of each
//! paragraph; the PDF exporter has no sheet and paints none.
//!
//! The signs are paths, not letters: no face has all of them, and one that is
//! still on its way would leave holes. Their parts lie on whole pixels, so
//! that they stay sharp in small text.

use std::borrow::Cow;
use std::ops::Range;

use text_pipeline::ShapingDirection;

use crate::boxes::{LineBox, LineHyphen, ParagraphBox, PositionedGlyph, ReadsAs, VisualRun};
use crate::break_rules::INERT_BREAK;
use crate::paragraph::ParagraphConfig;
use crate::vector::{LineJoin, PathItem, VectorPath, VectorStroke};

/// The pale blue-grey of the marks, and on a dark ground.
const PALE: [u8; 4] = [0x7a, 0x8f, 0xad, 0xff];
const PALE_ON_DARK: [u8; 4] = [0xb4, 0xc6, 0xde, 0xff];

/// In smaller letters (device pixels) a sign would be a smudge.
const SMALLEST_PX: f32 = 4.0;

/// Too small for a sign, or no size at all.
fn is_tiny(px: f32) -> bool {
    px.max(0.0) < SMALLEST_PX
}

/// What the marks need to know of the paragraph a box shows. Paint only: no
/// part of any fingerprint or cache key (the key has the text already).
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphSource {
    /// The text its runs' source ranges address.
    pub text: Box<str>,
    /// Where the text a reader sees ends: what stands behind is hidden.
    pub end: u32,
    /// Issue #1077 — its line breaks that lead below the floating objects.
    pub clearing: Box<[u32]>,
    /// Size and colour of the text its mark stands behind.
    pub mark_px: f32,
    pub mark_color: [u8; 4],
}

impl ParagraphSource {
    pub(crate) fn of(cfg: &ParagraphConfig<'_>) -> std::sync::Arc<Self> {
        let last = cfg.spans.iter().rfind(|s| s.start < s.end);
        let last = last.or(cfg.spans.first());
        std::sync::Arc::new(ParagraphSource {
            text: cfg.text.into(),
            end: cfg.text.len() as u32,
            clearing: cfg.breaks.clearing.iter().map(|(at, _)| *at).collect(),
            mark_px: last.map_or(cfg.px_size_for_marker, |s| s.px_size),
            mark_color: last.map_or([0, 0, 0, 0xff], |s| s.color),
        })
    }
}

/// What ends where a break stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BreakKind {
    Page,
    Column,
    /// A section, and where the next one starts.
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
}

impl BreakKind {
    pub const ALL: [BreakKind; 6] = [
        BreakKind::Page,
        BreakKind::Column,
        BreakKind::NextPage,
        BreakKind::Continuous,
        BreakKind::EvenPage,
        BreakKind::OddPage,
    ];

    fn ends_a_section(self) -> bool {
        !matches!(self, BreakKind::Page | BreakKind::Column)
    }
}

/// The names of the breaks as laid-out lines of small letters, by
/// [`BreakKind::ALL`]; `None` leaves the dotted line alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BreakNames(pub [Option<LineBox>; BreakKind::ALL.len()]);

/// What the painter of one page needs for its marks.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkSheet<'a> {
    pub names: &'a BreakNames,
    /// The paragraphs of the page's text whose own mark ends a section.
    pub sections: Vec<(&'a ParagraphBox, BreakKind)>,
}

/// One thing to paint, in the space the paragraph was painted in.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark<'a> {
    Path(PathItem),
    /// A line of letters whose own origin is relative to the point.
    Name(Cow<'a, LineBox>, (f32, f32)),
}

/// The signs of a paragraph: one path for each colour.
#[derive(Default)]
struct Signs([VectorPath; 2]);

impl Signs {
    fn on(&mut self, color: [u8; 4]) -> &mut VectorPath {
        &mut self.0[usize::from(is_pale(color))]
    }
}

/// Whether text of this colour stands on a dark ground.
fn is_pale([r, g, b, _]: [u8; 4]) -> bool {
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) >= 160.0
}

/// Where a line stands, for the signs on it.
struct Row {
    /// The room its text was given.
    room: Range<f32>,
    /// Its text, the white space at its end included.
    text: Range<f32>,
    /// What of it shows without the signs.
    ink: Range<f32>,
    baseline: f32,
    rtl: bool,
}

impl<'a> MarkSheet<'a> {
    /// The marks of `para`, whose container stands at `(x, y)`.
    pub fn paint(&self, para: &ParagraphBox, (x, y): (f32, f32), out: &mut dyn FnMut(Mark<'a>)) {
        let Some(source) = &para.source else { return };
        let (x, y) = (x + para.origin.x, y + para.origin.y);
        let mut signs = Signs::default();
        let mut breaks: Vec<(Row, BreakKind, f32)> = Vec::new();
        for line in para.text_lines() {
            let left = x + line.origin.x;
            let width: f32 = line.runs.iter().flat_map(|r| &r.glyphs).map(advance).sum();
            let room = match line.segment_range() {
                Some(seg) => x + seg.x0..x + seg.x1,
                None => x..x + para.size.width,
            };
            let rtl = para.direction == ShapingDirection::Rtl;
            let starts = if rtl { left + width } else { left };
            let mut row = Row {
                room,
                text: left..left + width,
                ink: starts..starts,
                baseline: y + line.origin.y + line.baseline,
                rtl,
            };
            let ended = line_end(line);
            let page = row.signs_in(line, ended, source, &mut signs);
            let px = line.runs.last().map_or(source.mark_px, |r| r.attrs.px_size);
            let color = line
                .runs
                .last()
                .map_or(source.mark_color, |r| r.attrs.color);
            let ends = ended >= source.end;
            let kind = match source.text.get(ended as usize..).and_then(first) {
                _ if page => Some(BreakKind::Page),
                Some(engine::text_input::COLUMN_BREAK) => Some(BreakKind::Column),
                Some(engine::text_input::LINE_BREAK | engine::run_content::CARRIAGE_RETURN) => {
                    row.line_break(px, source.clearing.contains(&ended), signs.on(color));
                    None
                }
                _ => None,
            };
            /* A tracked paragraph mark has its own sign behind the text
            (`ParagraphBox::pilcrow`): what follows makes room for it. */
            let tracked = ends && para.pilcrow().is_some();
            if tracked {
                row.widen(0.6 * line.height);
            }
            let section = self.section_ended_by(para).filter(|_| ends);
            let mark = source.mark_px;
            let on_mark = signs.on(source.mark_color);
            if ends && !tracked && section.is_none() {
                match kind {
                    /* Behind the dots of a page break, at the far end. */
                    Some(_) => {
                        let at = row.far_end(mark, pilcrow_width(mark));
                        pilcrow(on_mark, at, row.baseline, mark);
                    }
                    None if para.flow.ends_cell => {
                        let at = row.behind(0.08 * mark, 2.0 * cell_radius(mark));
                        cell_end(on_mark, at, row.baseline, mark);
                    }
                    None => {
                        let at = row.behind(0.08 * mark, pilcrow_width(mark));
                        pilcrow(on_mark, at, row.baseline, mark);
                    }
                }
            }
            if let Some(kind) = section.or(kind) {
                breaks.push((row, kind, mark.max(0.0)));
            }
        }
        for (path, color) in signs.0.into_iter().zip([PALE, PALE_ON_DARK]) {
            if !path.is_empty() {
                out(Mark::Path(PathItem::filled(path, color)));
            }
        }
        for (row, kind, px) in breaks {
            self.break_line(&row, kind, px, is_pale(source.mark_color), out);
        }
    }

    fn section_ended_by(&self, para: &ParagraphBox) -> Option<BreakKind> {
        let mut ends = self.sections.iter();
        ends.find(|(p, _)| std::ptr::eq(*p, para)).map(|&(_, k)| k)
    }

    /// The dotted line from the end of the text to the far side of its
    /// column, the name in its middle. A line without room gets a short one
    /// that reaches into the margin.
    fn break_line(
        &self,
        row: &Row,
        kind: BreakKind,
        px: f32,
        pale: bool,
        out: &mut dyn FnMut(Mark<'a>),
    ) {
        let color = if pale { PALE_ON_DARK } else { PALE };
        let dot = (0.06 * px).round().max(1.0);
        let (gap, stub) = (GAP * px, STUB * px);
        let (from, to) = if row.rtl {
            (row.room.start, row.text.start - gap)
        } else {
            (row.text.end + gap, row.room.end)
        };
        let (from, to) = match (to - from >= stub, row.rtl) {
            (true, _) => (from, to),
            (false, true) => (to - stub, to),
            (false, false) => (from, from + stub),
        };
        let y = (row.baseline - 0.26 * px).round();
        let mut path = VectorPath::new();
        let rows: &[f32] = if kind.ends_a_section() {
            &[-1.0, 1.0]
        } else {
            &[0.0]
        };
        let mut dots = |from: f32, to: f32| {
            for shift in rows {
                let y = y + shift * dot + dot / 2.0;
                path.move_to(from.round(), y).line_to(to.round(), y);
            }
        };
        let name = self.names.0[kind as usize].as_ref();
        let name = name.filter(|n| n.width + 2.0 * (gap + stub) <= to - from);
        match name {
            None => dots(from, to),
            Some(name) => {
                let at = ((from + to - name.width) / 2.0).round();
                dots(from, at - gap);
                dots(at + name.width + gap, to);
                let small = name.runs.first().map_or(px, |r| r.attrs.px_size);
                let baseline = (y + 0.3 * small).round();
                let base = (at - name.origin.x, baseline - name.baseline - name.origin.y);
                let mut name = Cow::Borrowed(name);
                if pale {
                    for run in &mut name.to_mut().runs {
                        run.attrs.color = color;
                    }
                }
                out(Mark::Name(name, base));
            }
        }
        out(Mark::Path(PathItem::stroked(
            path,
            VectorStroke {
                dash: vec![dot, 2.0 * dot],
                join: LineJoin::Bevel,
                ..VectorStroke::solid(color, dot)
            },
        )));
    }
}

/// Between the end of a text and the dots of its break, and the least length
/// of those, in letter sizes.
const GAP: f32 = 0.25;
const STUB: f32 = 1.5;

/// The colour a name is laid out in.
pub const NAME_COLOR: [u8; 4] = PALE;

fn advance(g: &PositionedGlyph) -> f32 {
    g.x_advance
}

fn first(text: &str) -> Option<char> {
    text.chars().next()
}

/// The characters without ink of their own that are no white space.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | INERT_BREAK)
}

/// The byte behind the last character of `line`.
fn line_end(line: &LineBox) -> u32 {
    let ends = line.runs.iter().map(|r| r.source_range.end);
    ends.max().unwrap_or(line.source_start)
}

/// The text a run's glyphs show and where each one's cluster starts in it.
/// `None` for what shows something else than text.
fn shown<'t>(run: &'t VisualRun, source: &'t str) -> Option<(&'t str, Option<&'t [u32]>)> {
    match &run.reads_as {
        Some(ReadsAs::Symbol(_)) => None,
        Some(ReadsAs::Live(live)) => Some((&live.text, Some(&live.clusters))),
        None => Some((source.get(run.source_range.start as usize..)?, None)),
    }
}

impl Row {
    /// How far a sign may stand outside the room: white space hangs over the
    /// end of a full line.
    fn reaches(&self, px: f32) -> Range<f32> {
        self.room.start - 0.5 * px..self.room.end + 0.5 * px
    }

    /// Something of its own stands behind the text.
    fn widen(&mut self, by: f32) {
        if self.rtl {
            self.text.start -= by;
        } else {
            self.text.end += by;
        }
    }

    /// The left side of a sign `width` wide that stands `gap` behind the text,
    /// or behind the room where only white space goes on.
    fn behind(&self, gap: f32, width: f32) -> f32 {
        let at = if self.rtl {
            let end = self.room.start.min(self.ink.start);
            self.text.start.max(end) - gap - width
        } else {
            let end = self.room.end.max(self.ink.end);
            self.text.end.min(end) + gap
        };
        at.round()
    }

    /// The left side of a sign `width` wide at the far end of the room, with a
    /// break's dots in front of it: the room ends where they do.
    fn far_end(&mut self, px: f32, width: f32) -> f32 {
        let (dots, gap) = ((GAP + STUB) * px, 0.3 * px);
        if self.rtl {
            let at = (self.text.start - dots - gap - width).min(self.room.start);
            self.room.start = at + width + gap;
            at.round()
        } else {
            let at = (self.text.end + dots + gap).max(self.room.end - width);
            self.room.end = at - gap;
            at.round()
        }
    }

    /// The signs in the text of `line`, which ends at the byte `ended`;
    /// whether a page break ends it.
    fn signs_in(
        &mut self,
        line: &LineBox,
        ended: u32,
        source: &ParagraphSource,
        signs: &mut Signs,
    ) -> bool {
        let mut page_break = false;
        let mut pen = self.text.start;
        for run in &line.runs {
            /* The hyphen a line ends with has become one: it is seen. */
            let divides = line.hyphen == LineHyphen::Soft && run.source_range.end == ended;
            let hyphen = run.glyphs.iter().filter(|_| divides);
            let hyphen = hyphen.map(|g| g.cluster).max();
            let px = run.attrs.px_size;
            let baseline = self.baseline - run.attrs.baseline_shift_px;
            let path = signs.on(run.attrs.color);
            let shown = shown(run, &source.text);
            let mut before = None;
            for (i, glyph) in run.glyphs.iter().enumerate() {
                let from = pen;
                pen += glyph.x_advance;
                let same = before.replace(glyph.cluster) == Some(glyph.cluster);
                let c = shown.and_then(|(text, clusters)| {
                    let at = clusters.map_or(Some(glyph.cluster), |c| c.get(i).copied())?;
                    first(text.get(at as usize..)?)
                });
                let Some(c) = c.filter(|c| c.is_whitespace() || is_unseen(*c)) else {
                    self.ink.start = self.ink.start.min(from);
                    self.ink.end = self.ink.end.max(pen);
                    continue;
                };
                if c == engine::text_input::PAGE_BREAK {
                    page_break = true;
                    /* The dots start where the letters end. */
                    if self.rtl {
                        self.text.start = pen;
                    } else {
                        self.text.end = from;
                    }
                    continue;
                }
                if same || glyph.synthetic {
                    continue;
                }
                let middle = (from + pen) / 2.0;
                let reach = self.reaches(px);
                if is_tiny(px) || middle < reach.start || middle > reach.end {
                    continue;
                }
                match c {
                    '\t' => tab(path, middle, glyph.x_advance, baseline, px, self.rtl),
                    '\u{a0}' | '\u{2007}' | '\u{202f}' => {
                        ring(path, middle, baseline - 0.5 * px, (0.13 * px).max(1.5), px);
                    }
                    '\u{ad}' if hyphen == Some(glyph.cluster) => {}
                    '\u{ad}' => optional_hyphen(path, middle, baseline, px),
                    INERT_BREAK => broken_bar(path, middle, baseline, px),
                    _ => dot(path, middle, baseline - 0.26 * px, px),
                }
            }
        }
        page_break
    }

    /// The arrow back to the start of the next line. One that leads below the
    /// objects beside the line (`clears`) stands between two upright lines.
    fn line_break(&self, px: f32, clears: bool, path: &mut VectorPath) {
        if is_tiny(px) {
            return;
        }
        let w = (0.55 * px).round();
        let t = thin(px);
        let y = (self.baseline - 0.2 * px).round();
        let top = (self.baseline - 0.52 * px).round();
        let left = if clears {
            let aside = t + (0.12 * px).round().max(1.0);
            let left = self.behind(0.12 * px, w + 2.0 * aside);
            for x in [left, left + 2.0 * aside + w - t] {
                bar(path, [x, top, x + t, self.baseline.round()]);
            }
            left + aside
        } else {
            self.behind(0.12 * px, w)
        };
        let (stem, tip, tail) = if self.rtl {
            (left, left + w, left)
        } else {
            (left + w - t, left, left + w)
        };
        bar(path, [stem, top, stem + t, y]);
        arrow(path, tail, tip, y, t, px);
    }
}

/// The thickness of the lines of a sign.
fn thin(px: f32) -> f32 {
    (0.055 * px).round().max(1.0)
}

fn bar(path: &mut VectorPath, [x0, y0, x1, y1]: [f32; 4]) {
    path.move_to(x0, y0)
        .line_to(x1, y0)
        .line_to(x1, y1)
        .line_to(x0, y1)
        .close();
}

/// A closed ellipse; a negative `rx` runs the other way round, which cuts a
/// hole into what lies under it.
fn ellipse(path: &mut VectorPath, cx: f32, cy: f32, rx: f32, ry: f32) {
    const K: f32 = 0.552_284_8;
    let (kx, ky) = (rx * K, ry * K);
    path.move_to(cx - rx, cy)
        .cubic_to(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry)
        .cubic_to(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy)
        .cubic_to(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry)
        .cubic_to(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy)
        .close();
}

/// A space.
fn dot(path: &mut VectorPath, cx: f32, cy: f32, px: f32) {
    let size = (0.12 * px).round().max(1.0);
    let (x0, y0) = ((cx - size / 2.0).round(), (cy - size / 2.0).round());
    if size < 3.0 {
        bar(path, [x0, y0, x0 + size, y0 + size]);
    } else {
        let r = size / 2.0;
        ellipse(path, x0 + r, y0 + r, r, r);
    }
}

/// A space at which no line ends.
fn ring(path: &mut VectorPath, cx: f32, cy: f32, r: f32, px: f32) {
    let r = (2.0 * r).round() / 2.0;
    let (cx, cy) = ((cx - r).round() + r, (cy - r).round() + r);
    ellipse(path, cx, cy, r, r);
    let inner = r - thin(px).min(r / 2.0);
    ellipse(path, cx, cy, -inner, inner);
}

/// A tab: an arrow in the middle of its room, along the reading direction.
fn tab(path: &mut VectorPath, cx: f32, room: f32, baseline: f32, px: f32, rtl: bool) {
    let length = (0.9 * px).min(0.8 * room);
    if length < 2.0 {
        return;
    }
    let half = if rtl { -length / 2.0 } else { length / 2.0 };
    let t = thin(px);
    let y = (baseline - 0.26 * px - t / 2.0).round();
    arrow(path, (cx - half).round(), (cx + half).round(), y, t, px);
}

/// A level arrow from `tail` to `tip`; its shaft is `t` thick and starts at
/// `y`.
fn arrow(path: &mut VectorPath, tail: f32, tip: f32, y: f32, t: f32, px: f32) {
    let toward = (tip - tail).signum();
    let head = (0.26 * px).clamp(1.5, (0.7 * (tip - tail).abs()).max(1.5));
    let neck = tip - toward * head;
    bar(path, [tail.min(neck), y, tail.max(neck), y + t]);
    let (middle, half) = (y + t / 2.0, (0.6 * head).max(t));
    /* Clockwise, whichever way it points. */
    path.move_to(tip, middle)
        .line_to(neck, middle + toward * half)
        .line_to(neck, middle - toward * half)
        .close();
}

/// Where a word may be divided: over the seam of its letters, above the small
/// ones, whose ink would hide it.
fn optional_hyphen(path: &mut VectorPath, cx: f32, baseline: f32, px: f32) {
    let (w, t) = ((0.26 * px).round().max(3.0), thin(px));
    let x0 = (cx - w / 2.0).round();
    let y0 = (baseline - 0.7 * px).round();
    bar(path, [x0, y0, x0 + w, y0 + t]);
    let foot = (0.13 * px).round().max(1.0);
    bar(path, [x0 + w - t, y0 + t, x0 + w, y0 + t + foot]);
}

/// A break that does nothing where it stands.
fn broken_bar(path: &mut VectorPath, cx: f32, baseline: f32, px: f32) {
    let t = thin(px);
    let x0 = (cx - t / 2.0).round();
    let piece = (0.18 * px).round().max(1.0);
    for i in 0..3 {
        let y0 = (baseline - 0.7 * px).round() + 1.6 * piece * i as f32;
        bar(path, [x0, y0.round(), x0 + t, y0.round() + piece]);
    }
}

/// The parts of a paragraph sign across: its bowl, a stem, the gap between
/// the stems.
fn pilcrow_parts(px: f32) -> (f32, f32, f32) {
    let bowl = (0.2 * px).round().max(2.0);
    (bowl, thin(px), (0.09 * px).round().max(1.0))
}

fn pilcrow_width(px: f32) -> f32 {
    let (bowl, stem, gap) = pilcrow_parts(px);
    bowl + 2.0 * stem + gap
}

/// The end of a paragraph, from `x0` on.
fn pilcrow(path: &mut VectorPath, x0: f32, baseline: f32, px: f32) {
    if is_tiny(px) {
        return;
    }
    let (bowl, stem, gap) = pilcrow_parts(px);
    let top = (baseline - 0.68 * px).round();
    let bottom = (baseline + 0.12 * px).round();
    let low = top + (0.42 * px).round().max(3.0);
    let (first, second) = (x0 + bowl, x0 + bowl + stem + gap);
    path.move_to(first, low)
        .cubic_to(x0 - 0.3 * bowl, low, x0 - 0.3 * bowl, top, first, top)
        .close();
    bar(path, [first, top, first + stem, bottom]);
    bar(path, [first + stem, top, second, top + stem]);
    bar(path, [second, top, second + stem, bottom]);
}

fn cell_radius(px: f32) -> f32 {
    (0.24 * px).round().max(3.0)
}

/// The end of a cell, from `x0` on.
fn cell_end(path: &mut VectorPath, x0: f32, baseline: f32, px: f32) {
    if is_tiny(px) {
        return;
    }
    let reach = cell_radius(px);
    let t = thin(px);
    let (cx, cy) = (x0 + reach, (baseline - 0.3 * px).round());
    let r = 0.62 * reach;
    ellipse(path, cx, cy, r, r);
    ellipse(path, cx, cy, -(r - t).max(0.5), (r - t).max(0.5));
    /* Four rays: a line of the ring's thickness from the ring to each
    corner, clockwise like the ring's outer side. */
    let half = t / 2.0 * std::f32::consts::FRAC_1_SQRT_2;
    let near = (r - t / 2.0) * std::f32::consts::FRAC_1_SQRT_2;
    for (dx, dy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        let (nx, ny) = (-dy * half, dx * half);
        let (x0, y0) = (cx + dx * near, cy + dy * near);
        let (x1, y1) = (cx + dx * reach, cy + dy * reach);
        path.move_to(x0 - nx, y0 - ny)
            .line_to(x1 - nx, y1 - ny)
            .line_to(x1 + nx, y1 + ny)
            .line_to(x0 + nx, y0 + ny)
            .close();
    }
}

#[cfg(test)]
#[path = "format_marks_tests.rs"]
mod tests;
