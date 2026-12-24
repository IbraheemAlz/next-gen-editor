//! Issue #859 — a [`ChartSpec`] as the items of one drawing: paths for
//! everything drawn, laid-out paragraphs for every text.
//!
//! Measures are Word's own page rendering of a probe document
//! (`charts-1.png` of the 2026-12-24 oracle set), in points; `u` is the
//! layout's px per point.

use super::super::*;
use super::scale::{Fixed, Scale, label_step, value_scale};
use engine::chart::{
    BlanksAs, ChartAxis, ChartFont, ChartGrouping, ChartLine, ChartPaint, ChartPlot, ChartSeries,
    ChartShape, ChartSpec, LabelPosition, LegendPosition, MarkerSymbol, PlotKind, TickLabels,
    TickMark, format_number,
};
use layout::{
    DrawingBox, DrawingItem, DrawingText, PathItem, Point, Transform, VectorPath, VectorStroke,
};
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::hash::{Hash, Hasher};

mod axes;

use axes::Plane;

/// Free room along the chart's edges.
const PAD: f32 = 7.0;
/// Free room right of the plot (and left of it, without value labels).
const PLOT_SIDE: f32 = 10.8;
/// Under the title / between the labels of the category axis and a legend.
const TITLE_GAP: f32 = 12.3;
const LEGEND_GAP: f32 = 9.2;
/// From an axis to its labels.
const VALUE_LABEL_GAP: f32 = 9.1;
const CATEGORY_LABEL_GAP: f32 = 6.4;
const TICK: f32 = 3.0;
/// The line of an axis / a grid line / the frame the file does not format.
const THIN: f32 = 0.36;
const FRAME_RADIUS: f32 = 9.6;
const FRAME_GREY: [u8; 4] = [0x86, 0x86, 0x86, 0xFF];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];
const WHITE: [u8; 4] = [0xFF; 4];
/// A line series the file gives no width.
const SERIES_LINE: f32 = 1.5;
const MARKER: f32 = 5.0;
/// Points a drawing takes; a larger chart is named, not drawn.
const MAX_DRAWN_POINTS: usize = 40_000;
/// Legend entries looked at.
const MAX_LEGEND_ENTRIES: usize = 256;
/// Data labels one chart shows.
const MAX_DATA_LABELS: usize = 1000;
/// Between a point, a bar's end or a pie's edge and its data label.
const NOTE_GAP: f32 = 2.5;
/// Drawings the memo holds.
const MEMO: usize = 32;

/// A drawing's memo key, and the drawing.
type Drawn = (u64, Arc<DrawingBox>);

thread_local! {
    /// The charts drawn last: a paragraph laid out again (beside a float, at
    /// a page break) takes the drawing it had.
    static MEMO_TABLE: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
    #[cfg(test)]
    pub(super) static DRAWN_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The drawing of `spec`, `size` px large at `u` px per point. Built once per
/// chart, size, scale and set of loaded faces.
pub(super) fn drawn(spec: &ChartSpec, size: Size, u: f32, fonts: &FontStack) -> Arc<DrawingBox> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    spec.key.hash(&mut h);
    size.width.to_bits().hash(&mut h);
    size.height.to_bits().hash(&mut h);
    u.to_bits().hash(&mut h);
    fonts.fingerprint().hash(&mut h);
    let key = h.finish();
    let known = MEMO_TABLE.with_borrow_mut(|m| {
        let at = m.iter().position(|(k, d)| *k == key && d.size == size)?;
        let hit = m.remove(at);
        m.push(hit.clone());
        Some(hit.1)
    });
    if let Some(d) = known {
        return d;
    }
    let mut p = Painter {
        items: Vec::new(),
        fonts,
        u,
        width: size.width,
        height: size.height,
        notes: Vec::new(),
    };
    if size.width.is_finite() && size.height.is_finite() && u > 0.0 {
        p.chart(spec, size);
    }
    #[cfg(test)]
    DRAWN_COUNT.set(DRAWN_COUNT.get() + 1);
    let drawing = Arc::new(DrawingBox {
        size,
        items: p.items,
        key,
        live: None,
    });
    MEMO_TABLE.with_borrow_mut(|m| {
        if m.len() >= MEMO {
            m.remove(0);
        }
        m.push((key, drawing.clone()));
    });
    drawing
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn is_empty(&self) -> bool {
        !(self.w > 0.0 && self.h > 0.0)
    }
}

/// Where the lines of a label stand in its box.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Start,
    Centre,
    End,
}

/// One text, laid out: its box is as wide as its widest line.
struct Label {
    text: String,
    block: ParagraphBox,
    w: f32,
    h: f32,
}

/// The picture of a legend entry.
struct Key {
    fill: Option<[u8; 4]>,
    line: Option<VectorStroke>,
    marker: Option<Marker>,
}

struct Entry {
    key: Key,
    label: Label,
}

#[derive(Clone)]
struct Marker {
    symbol: MarkerSymbol,
    size: f32,
    fill: Option<[u8; 4]>,
    line: Option<VectorStroke>,
}

struct Painter<'a> {
    items: Vec<DrawingItem>,
    fonts: &'a FontStack,
    /// Px per point.
    u: f32,
    /// The chart's own box.
    width: f32,
    height: f32,
    /// Data labels with their place: painted over every bar and line.
    notes: Vec<(Label, f32, f32)>,
}

impl Painter<'_> {
    fn chart(&mut self, spec: &ChartSpec, size: Size) {
        let u = self.u;
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: size.width,
            h: size.height,
        };
        if whole.is_empty() {
            return;
        }
        self.frame(spec, whole);
        let points: usize = spec.series().map(|s| s.values.len().max(1)).sum();
        /* What decides the kind of chart: a file may name a group in front
        of it and put no series into it. */
        let leading = spec.plots.iter().find(|p| !p.series.is_empty());
        let Some(plot) = leading.filter(|_| points <= MAX_DRAWN_POINTS) else {
            self.named_frame(spec, whole);
            return;
        };
        let mut area = Rect {
            x: 0.0,
            y: PAD * u,
            w: whole.w,
            h: whole.h - 2.0 * PAD * u,
        };
        let overlaid = self.title(spec, whole, &mut area);
        let legend = self.legend(spec, plot, whole, &mut area);
        match plot.kind {
            PlotKind::Pie { .. } | PlotKind::Doughnut { .. } => self.round(spec, plot, area),
            _ => self.axes_plot(spec, plot.kind, area),
        }
        for (label, x, y) in std::mem::take(&mut self.notes) {
            self.text(label, x, y);
        }
        for (label, x, y) in legend.into_iter().chain(overlaid) {
            self.text(label, x, y);
        }
    }

    /// The chart's own box.
    fn frame(&mut self, spec: &ChartSpec, whole: Rect) {
        let u = self.u;
        let width = spec.frame.line.width_pt.unwrap_or(THIN) * u;
        let inset = (width / 2.0).min(whole.w.min(whole.h) / 4.0);
        let r = Rect {
            x: inset,
            y: inset,
            w: whole.w - 2.0 * inset,
            h: whole.h - 2.0 * inset,
        };
        let radius = if spec.rounded {
            (FRAME_RADIUS * u).min(r.w.min(r.h) / 4.0)
        } else {
            0.0
        };
        let stroke = self.stroke(&spec.frame.line, FRAME_GREY, THIN);
        self.shape(rounded(r, radius), spec.frame.fill.or(WHITE), stroke);
    }

    /// A chart that is not drawn: its frame names it.
    fn named_frame(&mut self, spec: &ChartSpec, whole: Rect) {
        let font = ChartFont {
            color: Some(spec.font.color.unwrap_or(BLACK)),
            ..spec.font.clone()
        };
        let limit = (whole.w - 2.0 * PAD * self.u).max(self.u);
        let label = self.label(&spec.label(), &font, Some(limit), Side::Centre);
        let (x, y) = ((whole.w - label.w) / 2.0, (whole.h - label.h) / 2.0);
        self.text(label, x, y);
    }

    /// The title at the top; takes its room from `area` unless it lies over
    /// the plot (then the label comes back, to be painted last).
    fn title(
        &mut self,
        spec: &ChartSpec,
        whole: Rect,
        area: &mut Rect,
    ) -> Option<(Label, f32, f32)> {
        let u = self.u;
        let text = spec.title_text()?;
        let own = spec.title.as_ref();
        let base = ChartFont {
            size_pt: Some(spec.font.size_pt.unwrap_or(10.0) * 1.4),
            ..spec.font.clone()
        };
        let font = own.map_or(base.clone(), |t| t.font.over(&base));
        let limit = (whole.w - 2.0 * PAD * u).max(u);
        let label = self.label(&text, &font, Some(limit), Side::Centre);
        let (x, y) = ((whole.w - label.w) / 2.0, PAD * u);
        if own.is_some_and(|t| t.overlay) {
            return Some((label, x, y));
        }
        /* A title never takes more than half the chart. */
        let taken = (label.h + TITLE_GAP * u).min(area.h / 2.0);
        area.y += taken;
        area.h -= taken;
        self.text(label, x, y);
        None
    }

    /* ------------------------------ legend ------------------------------ */

    /// What the legend lists: the points of a pie, else the series. `plot`
    /// has a series.
    fn legend_entries(
        &mut self,
        spec: &ChartSpec,
        plot: &ChartPlot,
        font: &ChartFont,
    ) -> Vec<Entry> {
        let hidden = |i: usize| {
            spec.legend
                .as_ref()
                .is_some_and(|l| l.hidden.contains(&(i as u32)))
        };
        let mut out = Vec::new();
        if by_point(plot) {
            let s = &plot.series[0];
            let n = s.values.len().max(s.categories.len());
            for i in (0..n.min(MAX_LEGEND_ENTRIES)).filter(|i| !hidden(*i)) {
                let text = match s.categories.get(i).filter(|c| !c.is_empty()) {
                    Some(c) => c.clone(),
                    None => (i + 1).to_string(),
                };
                let shape = point_shape(plot, s, i);
                let label = self.label(&text, font, None, Side::Start);
                out.push(Entry {
                    key: Key {
                        fill: shape.fill.or(series_color(spec, i as u32)),
                        line: None,
                        marker: None,
                    },
                    label,
                });
            }
            return out;
        }
        /* Areas, columns, lines, points; of each the second axes' last. */
        let mut plots: Vec<&ChartPlot> = spec.plots.iter().collect();
        engine::sort::by_key(&mut plots, |p| (p.kind.layer(), p.second));
        let mut i = 0usize;
        for plot in plots {
            for s in &plot.series {
                let at = i;
                i += 1;
                if hidden(at) || out.len() >= MAX_LEGEND_ENTRIES {
                    continue;
                }
                let color = series_color(spec, s.idx);
                let key = match plot.kind {
                    PlotKind::Line | PlotKind::Scatter { .. } => Key {
                        fill: None,
                        line: (plot.kind != PlotKind::Scatter { lines: false })
                            .then(|| self.stroke(&s.shape.line, color, SERIES_LINE))
                            .flatten(),
                        marker: self.marker(s, color),
                    },
                    _ => Key {
                        fill: s.shape.fill.or(color),
                        line: None,
                        marker: None,
                    },
                };
                let name = if s.name.is_empty() {
                    format!("Series{}", at + 1)
                } else {
                    s.name.clone()
                };
                let label = self.label(&name, font, None, Side::Start);
                out.push(Entry { key, label });
            }
        }
        out
    }

    /// The legend: its keys painted, its labels returned with their place;
    /// its room is taken from `area`.
    fn legend(
        &mut self,
        spec: &ChartSpec,
        plot: &ChartPlot,
        whole: Rect,
        area: &mut Rect,
    ) -> Vec<(Label, f32, f32)> {
        let u = self.u;
        let Some(legend) = &spec.legend else {
            return Vec::new();
        };
        let font = legend.font.over(&spec.font);
        let entries = self.legend_entries(spec, plot, &font);
        if entries.is_empty() {
            return Vec::new();
        }
        let em = font.size_pt.unwrap_or(10.0) * u;
        let key_w = if entries.iter().any(|e| e.key.line.is_some()) {
            1.9 * em
        } else {
            0.55 * em
        };
        let (key_gap, apart) = (0.28 * em, 0.8 * em);
        let row_h = entries.iter().map(|e| e.label.h).fold(0.0, f32::max);
        let width = |e: &Entry| key_w + key_gap + e.label.w;
        /* Rows of entries: one per row beside the plot, filled above and
        below it. */
        let beside = !matches!(
            legend.position,
            LegendPosition::Bottom | LegendPosition::Top
        );
        let limit = if beside { 0.0 } else { whole.w - 2.0 * PAD * u };
        let mut rows: Vec<(Vec<Entry>, f32)> = Vec::new();
        for e in entries {
            let w = width(&e);
            match rows.last_mut() {
                Some((row, used)) if *used + apart + w <= limit => {
                    *used += apart + w;
                    row.push(e);
                }
                _ => rows.push((vec![e], w)),
            }
        }
        let pitch = if beside { row_h * 1.35 } else { row_h };
        /* What does not fit is left out, as Word leaves it out. */
        let room = if beside { area.h } else { area.h / 2.0 };
        rows.truncate(((room / pitch.max(0.1)) as usize).max(1));
        let block_w = rows.iter().map(|(_, w)| *w).fold(0.0, f32::max);
        let block_h = pitch * rows.len() as f32;
        let (x0, y0) = match legend.position {
            LegendPosition::Bottom => (0.0, area.bottom() - 2.4 * u - block_h),
            LegendPosition::Top => (0.0, area.y),
            LegendPosition::Left => (PAD * u, area.y + (area.h - block_h) / 2.0),
            LegendPosition::TopRight => (whole.w - PAD * u - block_w, area.y),
            LegendPosition::Right => (
                whole.w - PAD * u - block_w,
                area.y + (area.h - block_h) / 2.0,
            ),
        };
        if !legend.overlay {
            match legend.position {
                LegendPosition::Bottom => area.h = y0 - LEGEND_GAP * u - area.y,
                LegendPosition::Top => {
                    area.y += block_h + LEGEND_GAP * u;
                    area.h -= block_h + LEGEND_GAP * u;
                }
                LegendPosition::Left => {
                    area.x += PAD * u + block_w;
                    area.w -= PAD * u + block_w;
                }
                _ => area.w = x0 - area.x,
            }
        }
        let mut labels = Vec::new();
        for (r, (row, used)) in rows.into_iter().enumerate() {
            let mut x = if beside { x0 } else { (whole.w - used) / 2.0 };
            let y = y0 + r as f32 * pitch;
            for e in row {
                let w = width(&e);
                self.legend_key(&e.key, x, y + row_h / 2.0, key_w, 0.55 * em);
                let at = x + key_w + key_gap;
                labels.push((e.label, at, y));
                x += w + apart;
            }
        }
        labels
    }

    fn legend_key(&mut self, key: &Key, x: f32, middle: f32, w: f32, side: f32) {
        if let Some(line) = &key.line {
            let y = middle;
            self.path(PathItem::stroked(
                VectorPath::line(Point { x, y }, Point { x: x + w, y }),
                line.clone(),
            ));
        }
        if let Some(m) = &key.marker {
            self.mark(
                m,
                Point {
                    x: x + w / 2.0,
                    y: middle,
                },
            );
        }
        if let Some(fill) = key.fill {
            self.path(PathItem::filled(
                VectorPath::rect(x + (w - side) / 2.0, middle - side / 2.0, side, side),
                fill,
            ));
        }
    }

    /* ---------------------------- bars, lines ---------------------------- */

    fn bars(
        &mut self,
        spec: &ChartSpec,
        plot: &ChartPlot,
        plane: &Plane,
        count: usize,
        gap: f64,
        overlap: f64,
    ) {
        let stacked = plot.grouping != ChartGrouping::Standard;
        let n = if stacked { 1 } else { plot.series.len().max(1) };
        let (gap, overlap) = (gap as f32 / 100.0, overlap as f32 / 100.0);
        /* One bar's width, as a share of the axis. */
        let bar = 1.0 / count as f32 / (n as f32 - (n - 1) as f32 * overlap + gap).max(0.01);
        let stacks = stack(plot, count);
        /* What is not stacked stands on the category axis. */
        let foot = |v: f64| {
            if stacked {
                plane.scale.at(v)
            } else {
                plane.base
            }
        };
        for (k, s) in plot.series.iter().enumerate() {
            let first = if stacked {
                0.0
            } else {
                k as f32 * bar * (1.0 - overlap)
            };
            let mut groups: Vec<(ChartShape, VectorPath)> = Vec::new();
            for (i, span) in stacks[k].iter().enumerate() {
                let Some((from, to)) = *span else { continue };
                let along = i as f32 / count as f32 + bar * gap / 2.0 + first;
                let (p, q) = (plane.point(along, foot(from)), plane.at(along + bar, to));
                let (x, y) = (p.x.min(q.x), p.y.min(q.y));
                let (w, h) = ((p.x - q.x).abs(), (p.y - q.y).abs());
                let auto = if stacked {
                    LabelPosition::Centre
                } else {
                    LabelPosition::OutsideEnd
                };
                let middle = along + bar / 2.0;
                let ends = (plane.point(middle, foot(from)), plane.at(middle, to));
                self.note(spec, s, i, None, ends, auto);
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                let mut shape = point_shape(plot, s, i);
                if shape.fill == ChartPaint::Auto {
                    let c = if by_point(plot) { i as u32 } else { s.idx };
                    shape.fill = ChartPaint::Solid(series_color(spec, c));
                }
                let path = match groups.iter_mut().find(|(g, _)| *g == shape) {
                    Some((_, path)) => path,
                    None => {
                        groups.push((shape, VectorPath::new()));
                        &mut groups.last_mut().expect("just pushed").1
                    }
                };
                path.move_to(x, y)
                    .line_to(x + w, y)
                    .line_to(x + w, y + h)
                    .line_to(x, y + h)
                    .close();
            }
            for (shape, path) in groups {
                let stroke = self.outline(&shape.line);
                let fill = match shape.fill {
                    ChartPaint::Solid(c) => Some(c),
                    _ => None,
                };
                self.shape(path, fill, stroke);
            }
        }
    }

    fn lines(&mut self, spec: &ChartSpec, plot: &ChartPlot, plane: &Plane, count: usize) {
        let stacks = stack(plot, count);
        for (k, s) in plot.series.iter().enumerate() {
            let color = series_color(spec, s.idx);
            /* Runs of points joined by a line. */
            let mut runs: Vec<Vec<Point>> = vec![Vec::new()];
            for (i, span) in stacks[k].iter().enumerate() {
                let along = plane.along.label(i);
                match (span, spec.blanks) {
                    (Some((_, v)), _) => {
                        let p = plane.at(along, *v);
                        runs.last_mut().expect("one run").push(p);
                        self.note(spec, s, i, None, (p, p), LabelPosition::Right);
                    }
                    (None, BlanksAs::Zero) => {
                        let p = plane.at(along, 0.0);
                        runs.last_mut().expect("one run").push(p);
                    }
                    (None, BlanksAs::Span) => {}
                    (None, BlanksAs::Gap) => runs.push(Vec::new()),
                }
            }
            self.joined(s, color, &runs, true);
        }
    }

    /// The points of a series: each run joined by its line, a marker on
    /// every point.
    fn joined(&mut self, s: &ChartSeries, color: [u8; 4], runs: &[Vec<Point>], lines: bool) {
        if lines && let Some(mut stroke) = self.stroke(&s.shape.line, color, SERIES_LINE) {
            stroke.cap = layout::LineCap::Round;
            stroke.join = layout::LineJoin::Round;
            let mut path = VectorPath::new();
            for run in runs.iter().filter(|r| r.len() > 1) {
                curve(&mut path, run, s.smooth);
            }
            self.path(PathItem::stroked(path, stroke));
        }
        if let Some(m) = self.marker(s, color) {
            for p in runs.iter().flatten() {
                self.mark(&m, *p);
            }
        }
    }

    fn scatter(&mut self, spec: &ChartSpec, plot: &ChartPlot, plane: &Plane, lines: bool) {
        let inside = |v: f64| plane.scale.min <= v && v <= plane.scale.max;
        for s in &plot.series {
            let mut runs: Vec<Vec<Point>> = vec![Vec::new()];
            for (i, v) in s.values.iter().enumerate() {
                match (x_value(s, i).and_then(|x| plane.along.value(x)), v) {
                    /* A point beyond fixed limits is not on the plot. */
                    (Some(at), Some(v)) if inside(*v) => {
                        let p = plane.at(at, *v);
                        runs.last_mut().expect("one run").push(p);
                        self.note(spec, s, i, None, (p, p), LabelPosition::Right);
                    }
                    _ if spec.blanks == BlanksAs::Span => {}
                    _ => runs.push(Vec::new()),
                }
            }
            self.joined(s, series_color(spec, s.idx), &runs, lines);
        }
    }

    fn areas(&mut self, spec: &ChartSpec, plot: &ChartPlot, plane: &Plane, count: usize) {
        let stacks = stack(plot, count);
        let stacked = plot.grouping != ChartGrouping::Standard;
        let foot = |v: f64| {
            if stacked {
                plane.scale.at(v)
            } else {
                plane.base
            }
        };
        for (k, s) in plot.series.iter().enumerate() {
            let mut outline = Vec::with_capacity(2 * count);
            let mut base = Vec::with_capacity(count);
            for (i, span) in stacks[k].iter().enumerate() {
                let Some((from, to)) = *span else { continue };
                let along = plane.along.label(i);
                let ends = (plane.point(along, foot(from)), plane.at(along, to));
                base.push(ends.0);
                outline.push(ends.1);
                self.note(spec, s, i, None, ends, LabelPosition::Centre);
            }
            outline.extend(base.into_iter().rev());
            if outline.len() < 4 {
                continue;
            }
            let fill = s.shape.fill.or(series_color(spec, s.idx));
            let stroke = self.outline(&s.shape.line);
            self.shape(VectorPath::polyline(&outline, true), fill, stroke);
        }
    }

    /* ---------------------------- data labels ---------------------------- */

    /// The label of point `i` of `s` (`share`: its part of the whole),
    /// laid out; `None` when the point has none.
    fn note_label(
        &self,
        spec: &ChartSpec,
        s: &ChartSeries,
        i: usize,
        share: Option<f64>,
    ) -> Option<Label> {
        let l = &s.labels;
        let parts = l.at(i);
        if parts.is_empty() || self.notes.len() >= MAX_DATA_LABELS {
            return None;
        }
        let v = s.values.get(i).copied().flatten()?;
        let mut said: Vec<String> = Vec::new();
        if parts.series {
            said.push(s.name.clone());
        }
        if parts.category {
            let named = s.categories.get(i).filter(|c| !c.is_empty()).cloned();
            said.push(match x_value(s, i).filter(|_| !s.xs.is_empty()) {
                Some(x) => format_number("General", x),
                None => named.unwrap_or_else(|| (i + 1).to_string()),
            });
        }
        if parts.value {
            said.push(format_number(l.format.as_deref().unwrap_or(&s.format), v));
        }
        if parts.percent
            && let Some(share) = share
        {
            let own = l
                .format
                .as_deref()
                .filter(|f| !parts.value && f.contains('%'));
            said.push(format_number(own.unwrap_or("0%"), share));
        }
        said.retain(|t| !t.is_empty());
        let apart = l
            .separator
            .as_deref()
            .unwrap_or(", ")
            .replace('\n', "\u{2028}");
        let text = said.join(&apart);
        let font = l.font.over(&spec.font);
        (!text.trim().is_empty()).then(|| self.label(&text, &font, None, Side::Centre))
    }

    /// The data label of a point that reaches from `ends.0` to `ends.1`.
    fn note(
        &mut self,
        spec: &ChartSpec,
        s: &ChartSeries,
        i: usize,
        share: Option<f64>,
        ends: (Point, Point),
        auto: LabelPosition,
    ) {
        if let Some(label) = self.note_label(spec, s, i, share) {
            let at = match s.labels.position {
                LabelPosition::Auto => auto,
                other => other,
            };
            let radius = s.marker.size_pt.unwrap_or(MARKER) / 2.0;
            let gap = if ends.0 == ends.1 { radius } else { 0.0 } + NOTE_GAP;
            self.place_note(label, ends, at, gap * self.u);
        }
    }

    fn place_note(&mut self, label: Label, ends: (Point, Point), at: LabelPosition, gap: f32) {
        let (base, end) = ends;
        let (dx, dy) = (end.x - base.x, end.y - base.y);
        let length = dx.hypot(dy);
        /* The direction the point grows in: up when it has no length. */
        let grows = if length > 1e-3 {
            (dx / length, dy / length)
        } else {
            (0.0, -1.0)
        };
        let (from, (dx, dy), side) = match at {
            LabelPosition::Centre | LabelPosition::Auto => {
                let middle = Point {
                    x: (base.x + end.x) / 2.0,
                    y: (base.y + end.y) / 2.0,
                };
                (middle, grows, 0.0)
            }
            LabelPosition::OutsideEnd => (end, grows, 1.0),
            LabelPosition::InsideEnd => (end, grows, -1.0),
            LabelPosition::InsideBase => (base, grows, 1.0),
            LabelPosition::Above => (end, (0.0, -1.0), 1.0),
            LabelPosition::Below => (end, (0.0, 1.0), 1.0),
            LabelPosition::Left => (end, (-1.0, 0.0), 1.0),
            LabelPosition::Right => (end, (1.0, 0.0), 1.0),
        };
        let away = side * (gap + reach(&label, dx, dy));
        let x = from.x + dx * away - label.w / 2.0;
        let y = from.y + dy * away - label.h / 2.0;
        /* Inside the chart's own box. */
        let x = x.min(self.width - self.u - label.w).max(self.u);
        let y = y.min(self.height - self.u - label.h).max(self.u);
        self.notes.push((label, x, y));
    }

    /* -------------------------- pie, doughnut -------------------------- */

    /// A pie, or the rings of a doughnut (the first series innermost).
    /// `plot` has a series.
    fn round(&mut self, spec: &ChartSpec, plot: &ChartPlot, area: Rect) {
        let u = self.u;
        let (first_slice, hole, rings) = match plot.kind {
            PlotKind::Pie { first_slice } => (first_slice, 0.0, &plot.series[..1]),
            PlotKind::Doughnut { first_slice, hole } => (first_slice, hole, &plot.series[..]),
            _ => return,
        };
        let (cx, cy) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let mut radius = 0.475 * (area.w - 2.0 * PAD * u).min(area.h);
        let start = (first_slice as f32).to_radians() - FRAC_PI_2;
        if hole <= 0.0 {
            radius = self.radius_beside_labels(spec, &rings[0], area, radius, start);
        }
        let inner = radius * hole as f32 / 100.0;
        let ring = (radius - inner) / rings.len() as f32;
        if !(ring > 0.0 && ring.is_finite()) {
            return;
        }
        for (k, s) in rings.iter().enumerate() {
            let r0 = inner + k as f32 * ring;
            let r1 = r0 + ring;
            for part in slices(s, start) {
                let i = part.index;
                let shape = point_shape(plot, s, i);
                let fill = shape.fill.or(if by_point(plot) {
                    series_color(spec, i as u32)
                } else {
                    series_color(spec, s.idx)
                });
                let stroke = self.outline(&shape.line);
                self.shape(part.path(cx, cy, r0, r1), fill, stroke);
                let Some(label) = self.note_label(spec, s, i, Some(part.share)) else {
                    continue;
                };
                let at = match s.labels.position {
                    _ if hole > 0.0 => LabelPosition::Centre,
                    LabelPosition::Auto if part.holds(&label, r1, NOTE_GAP * u) => {
                        LabelPosition::InsideEnd
                    }
                    LabelPosition::Auto => LabelPosition::OutsideEnd,
                    other => other,
                };
                let ends = (part.point(cx, cy, r0), part.point(cx, cy, r1));
                self.place_note(label, ends, at, NOTE_GAP * u);
            }
        }
    }

    /// The radius a pie is left with when some of its labels stand around
    /// it.
    fn radius_beside_labels(
        &self,
        spec: &ChartSpec,
        s: &ChartSeries,
        area: Rect,
        radius: f32,
        start: f32,
    ) -> f32 {
        let gap = NOTE_GAP * self.u;
        let mut left = radius;
        for part in slices(s, start).into_iter().take(MAX_DATA_LABELS) {
            let Some(label) = self.note_label(spec, s, part.index, Some(part.share)) else {
                continue;
            };
            let outside = match s.labels.position {
                LabelPosition::OutsideEnd => true,
                LabelPosition::Auto => !part.holds(&label, radius, gap),
                _ => false,
            };
            if !outside {
                continue;
            }
            /* The label's far edge stays in the area in both directions. */
            let (dx, dy) = part.direction();
            let taken = 2.0 * reach(&label, dx, dy) + gap;
            for (half, d) in [(area.w / 2.0 - PAD * self.u, dx), (area.h / 2.0, dy)] {
                if d.abs() > 0.05 {
                    left = left.min(half / d.abs() - taken);
                }
            }
        }
        left.max(0.4 * radius)
    }

    /* ------------------------------- texts ------------------------------- */

    /// `text` laid out by the editor's own text layout, `limit` px wide at
    /// most (`None`: on one line).
    fn label(&self, text: &str, font: &ChartFont, limit: Option<f32>, side: Side) -> Label {
        let u = self.u;
        let px = (font.size_pt.unwrap_or(10.0) * u).max(0.5);
        let bold = font.bold.unwrap_or(false);
        let italic = font.italic.unwrap_or(false);
        let span = StyleSpan {
            start: 0,
            end: text.len() as u32,
            px_size: px,
            color: font.color.unwrap_or(BLACK),
            bold,
            italic,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: font.latin.clone(),
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        }
        .with_cs(layout::ComplexScriptAttrs {
            px_size: px,
            baseline_shift_px: 0.0,
            bold,
            italic,
            font_family: font.complex.clone(),
        });
        let ltr = ShapingDirection::Ltr;
        let mut block = played_metafile::one_line(text, span, self.fonts, ltr, limit, u);
        let w = block.lines.iter().map(|l| l.width).fold(0.0, f32::max);
        for l in &mut block.lines {
            l.origin.x = match side {
                Side::Start => 0.0,
                Side::Centre => (w - l.width) / 2.0,
                Side::End => w - l.width,
            };
        }
        block.size.width = w;
        Label {
            text: text.to_string(),
            w,
            h: block.size.height,
            block,
        }
    }

    /// Every `step`-th of `texts`, with its index.
    fn labels(
        &self,
        texts: &[String],
        step: usize,
        font: &ChartFont,
        limit: Option<f32>,
        side: Side,
    ) -> Vec<(usize, Label)> {
        texts
            .iter()
            .enumerate()
            .step_by(step.max(1))
            .map(|(i, t)| (i, self.label(t, font, limit, side)))
            .collect()
    }

    /// `text` on one line of at most `limit` px, its end left out where it
    /// is longer.
    fn cut(&self, text: &str, font: &ChartFont, limit: f32) -> Label {
        let whole = self.label(text, font, None, Side::Start);
        if whole.w <= limit {
            return whole;
        }
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let short = |n: usize| {
            let kept = text[..ends[n]].trim_end();
            self.label(&format!("{kept}\u{2026}"), font, None, Side::Start)
        };
        /* The longest beginning that fits. */
        let (mut fits, mut too_long) = (0, ends.len());
        while too_long - fits > 1 {
            let n = (fits + too_long) / 2;
            if short(n).w <= limit {
                fits = n;
            } else {
                too_long = n;
            }
        }
        short(fits)
    }

    fn text(&mut self, label: Label, x: f32, y: f32) {
        self.placed(label, Transform::translate(x, y));
    }

    fn placed(&mut self, label: Label, transform: Transform) {
        if label.text.trim().is_empty() {
            return;
        }
        self.items.push(DrawingItem::Text(DrawingText {
            blocks: vec![LayoutBlock::Paragraph(label.block)],
            texts: vec![label.text],
            transform,
        }));
    }

    /* ------------------------------- paths ------------------------------- */

    fn path(&mut self, item: PathItem) {
        if !item.path.is_empty() && item.is_finite() {
            self.items.push(DrawingItem::Path(Arc::new(item)));
        }
    }

    /// `path` filled and outlined; nothing when it is neither.
    fn shape(&mut self, path: VectorPath, fill: Option<[u8; 4]>, stroke: Option<VectorStroke>) {
        match (fill, stroke) {
            (Some(f), Some(s)) => self.path(PathItem::filled(path, f).with_stroke(s)),
            (Some(f), None) => self.path(PathItem::filled(path, f)),
            (None, Some(s)) => self.path(PathItem::stroked(path, s)),
            (None, None) => {}
        }
    }

    /// The stroke of `line`: `color` and `width` (points) where the file says
    /// nothing. A line is never thinner than what a screen can show.
    fn stroke(&self, line: &ChartLine, color: [u8; 4], width: f32) -> Option<VectorStroke> {
        let color = line.paint.or(color)?;
        let w = line.width_pt.unwrap_or(width) * self.u;
        let mut s = VectorStroke::solid(color, w.max(THIN * self.u));
        if let Some((on, off)) = line.dash {
            s.dash = vec![on * s.width, off * s.width];
        }
        Some(s)
    }

    /// The outline of a bar / slice: only what the file asks for.
    fn outline(&self, line: &ChartLine) -> Option<VectorStroke> {
        match line.paint {
            ChartPaint::Solid(c) => self.stroke(line, c, 0.75),
            _ => None,
        }
    }

    fn marker(&self, s: &ChartSeries, color: [u8; 4]) -> Option<Marker> {
        const AUTO: [MarkerSymbol; 9] = [
            MarkerSymbol::Diamond,
            MarkerSymbol::Square,
            MarkerSymbol::Triangle,
            MarkerSymbol::X,
            MarkerSymbol::Star,
            MarkerSymbol::Circle,
            MarkerSymbol::Plus,
            MarkerSymbol::Dot,
            MarkerSymbol::Dash,
        ];
        let symbol = match s.marker.symbol {
            MarkerSymbol::None => return None,
            MarkerSymbol::Auto => AUTO[s.idx as usize % AUTO.len()],
            other => other,
        };
        let open = matches!(
            symbol,
            MarkerSymbol::X | MarkerSymbol::Star | MarkerSymbol::Plus
        );
        Some(Marker {
            symbol,
            size: s.marker.size_pt.unwrap_or(MARKER) * self.u,
            fill: (!open).then(|| s.marker.shape.fill.or(color)).flatten(),
            line: if open {
                self.stroke(&s.marker.shape.line, color, 0.75)
            } else {
                self.outline(&s.marker.shape.line)
            },
        })
    }

    fn mark(&mut self, m: &Marker, at: Point) {
        let r = m.size / 2.0;
        let (x, y) = (at.x, at.y);
        let p = |dx: f32, dy: f32| Point {
            x: x + dx * r,
            y: y + dy * r,
        };
        let mut path = VectorPath::new();
        match m.symbol {
            MarkerSymbol::Circle | MarkerSymbol::Auto | MarkerSymbol::None => {
                path = VectorPath::ellipse(x, y, r, r);
            }
            MarkerSymbol::Square => path = VectorPath::rect(x - r, y - r, 2.0 * r, 2.0 * r),
            MarkerSymbol::Diamond => {
                path = VectorPath::polyline(
                    &[p(0.0, -1.0), p(1.0, 0.0), p(0.0, 1.0), p(-1.0, 0.0)],
                    true,
                );
            }
            MarkerSymbol::Triangle => {
                path = VectorPath::polyline(&[p(0.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)], true);
            }
            MarkerSymbol::Dash => {
                path = VectorPath::rect(x - r, y - 0.25 * r, 2.0 * r, 0.5 * r);
            }
            MarkerSymbol::Dot => path = VectorPath::rect(x - 0.5 * r, y - 0.25 * r, r, 0.5 * r),
            MarkerSymbol::X | MarkerSymbol::Star | MarkerSymbol::Plus => {
                if m.symbol != MarkerSymbol::Plus {
                    segment(&mut path, p(-1.0, -1.0), p(1.0, 1.0));
                    segment(&mut path, p(1.0, -1.0), p(-1.0, 1.0));
                }
                if m.symbol != MarkerSymbol::X {
                    segment(&mut path, p(0.0, -1.0), p(0.0, 1.0));
                }
                if m.symbol == MarkerSymbol::Plus {
                    segment(&mut path, p(-1.0, 0.0), p(1.0, 0.0));
                }
            }
        }
        self.shape(path, m.fill, m.line.clone());
    }
}

/// The part of a round chart one point takes.
struct Slice {
    index: usize,
    /// Its part of the whole, 0..1.
    share: f64,
    from: f32,
    sweep: f32,
}

/// The slices of `s`, the first one from angle `start`. A round chart shows
/// sizes: the sign of a value is ignored.
fn slices(s: &ChartSeries, start: f32) -> Vec<Slice> {
    let size = |v: &Option<f64>| v.unwrap_or(0.0).abs();
    let total: f64 = s.values.iter().map(size).sum();
    if !(total > 0.0 && total.is_finite()) {
        return Vec::new();
    }
    let mut from = start;
    let mut out = Vec::new();
    for (index, v) in s.values.iter().enumerate() {
        let share = size(v) / total;
        let sweep = share as f32 * TAU;
        if sweep > 0.0 {
            out.push(Slice {
                index,
                share,
                from,
                sweep,
            });
            from += sweep;
        }
    }
    out
}

impl Slice {
    fn is_whole(&self) -> bool {
        self.sweep >= TAU * 0.9999
    }

    /// Where the slice points, from the centre.
    fn direction(&self) -> (f32, f32) {
        let (sin, cos) = (self.from + self.sweep / 2.0).sin_cos();
        (cos, sin)
    }

    fn point(&self, cx: f32, cy: f32, r: f32) -> Point {
        let (dx, dy) = self.direction();
        Point {
            x: cx + r * dx,
            y: cy + r * dy,
        }
    }

    /// Between the radii `r0` (0: a slice of a pie) and `r1`.
    fn path(&self, cx: f32, cy: f32, r0: f32, r1: f32) -> VectorPath {
        let at = |r: f32, a: f32| (cx + r * a.cos(), cy + r * a.sin());
        let (from, to) = (self.from, self.from + self.sweep);
        let mut path = VectorPath::new();
        let (x, y) = at(r1, from);
        if r0 <= 0.0 && !self.is_whole() {
            path.move_to(cx, cy).line_to(x, y);
        } else {
            path.move_to(x, y);
        }
        path.arc_to(r1, r1, from, self.sweep);
        if r0 > 0.0 {
            /* Back along the hole: the other way round, so a whole ring
            stays open inside. */
            let (x, y) = at(r0, to);
            if self.is_whole() {
                path.close().move_to(x, y);
            } else {
                path.line_to(x, y);
            }
            path.arc_to(r0, r0, to, -self.sweep);
        }
        path.close();
        path
    }

    /// Does `label` fit into the slice, close to its edge at `r`?
    fn holds(&self, label: &Label, r: f32, gap: f32) -> bool {
        let (dx, dy) = self.direction();
        let deep = reach(label, dx, dy);
        let middle = r - gap - deep;
        let wide = 2.0 * middle * (self.sweep.min(std::f32::consts::PI) / 2.0).sin();
        middle > deep && wide >= 2.0 * reach(label, dy, dx)
    }
}

/// From the middle of `label` to its edge in direction (`dx`, `dy`).
fn reach(label: &Label, dx: f32, dy: f32) -> f32 {
    (dx.abs() * label.w + dy.abs() * label.h) / 2.0
}

/// The x value of point `i` of a scatter series.
fn x_value(s: &ChartSeries, i: usize) -> Option<f64> {
    if s.xs.is_empty() {
        return Some((i + 1) as f64);
    }
    s.xs.get(i).copied().flatten()
}

fn segment(path: &mut VectorPath, a: Point, b: Point) {
    path.move_to(a.x, a.y).line_to(b.x, b.y);
}

fn rounded(r: Rect, radius: f32) -> VectorPath {
    if radius <= 0.0 {
        return VectorPath::rect(r.x, r.y, r.w, r.h);
    }
    let mut p = VectorPath::new();
    p.move_to(r.x + radius, r.y)
        .line_to(r.right() - radius, r.y)
        .arc_to(radius, radius, -FRAC_PI_2, FRAC_PI_2)
        .line_to(r.right(), r.bottom() - radius)
        .arc_to(radius, radius, 0.0, FRAC_PI_2)
        .line_to(r.x + radius, r.bottom())
        .arc_to(radius, radius, FRAC_PI_2, FRAC_PI_2)
        .line_to(r.x, r.y + radius)
        .arc_to(radius, radius, 2.0 * FRAC_PI_2, FRAC_PI_2)
        .close();
    p
}

/// `run` as straight lines, or as the smooth curve through its points
/// (Catmull-Rom, the tangent at a point parallel to its neighbours).
fn curve(path: &mut VectorPath, run: &[Point], smooth: bool) {
    path.move_to(run[0].x, run[0].y);
    if !smooth || run.len() < 3 {
        for p in &run[1..] {
            path.line_to(p.x, p.y);
        }
        return;
    }
    for i in 0..run.len() - 1 {
        let (a, b) = (run[i], run[i + 1]);
        let before = if i == 0 { a } else { run[i - 1] };
        let after = run.get(i + 2).copied().unwrap_or(b);
        path.cubic_to(
            a.x + (b.x - before.x) / 6.0,
            a.y + (b.y - before.y) / 6.0,
            b.x - (after.x - a.x) / 6.0,
            b.y - (after.y - a.y) / 6.0,
            b.x,
            b.y,
        );
    }
}

/// Per series and category the span a bar covers (a line's point is its
/// end): from zero, or on top of the series before it; shares of the whole
/// for a 100 % plot. `None` = no value.
pub(super) fn stack(plot: &ChartPlot, count: usize) -> Vec<Vec<Option<(f64, f64)>>> {
    let value = |s: &ChartSeries, i: usize| s.values.get(i).copied().flatten();
    let mut up = vec![0.0f64; count];
    let mut down = vec![0.0f64; count];
    let whole: Vec<f64> = (0..count)
        .map(|i| {
            plot.series
                .iter()
                .filter_map(|s| value(s, i))
                .map(f64::abs)
                .sum()
        })
        .collect();
    plot.series
        .iter()
        .map(|s| {
            (0..count)
                .map(|i| {
                    /* An area has no gaps: a missing value is none. */
                    let mut v = match value(s, i) {
                        None if plot.kind == PlotKind::Area => 0.0,
                        v => v?,
                    };
                    if plot.grouping == ChartGrouping::Standard {
                        return Some((0.0, v));
                    }
                    if plot.grouping == ChartGrouping::Percent {
                        v = if whole[i] > 0.0 { v / whole[i] } else { 0.0 };
                    }
                    /* Bars stack away from zero on both sides; the points of
                    stacked lines simply add up. */
                    let base = if v < 0.0 && matches!(plot.kind, PlotKind::Bar { .. }) {
                        &mut down[i]
                    } else {
                        &mut up[i]
                    };
                    let from = *base;
                    *base += v;
                    Some((from, *base))
                })
                .collect()
        })
        .collect()
}

/// Does every point take a colour of its own (a pie, a single series that
/// varies its colours)?
fn by_point(plot: &ChartPlot) -> bool {
    plot.kind.is_round()
        || (plot.vary_colors && plot.series.len() == 1 && matches!(plot.kind, PlotKind::Bar { .. }))
}

/// The formatting of point `i`: its own over the series'.
fn point_shape(plot: &ChartPlot, s: &ChartSeries, i: usize) -> ChartShape {
    let own = s.points.iter().find(|(at, _)| *at as usize == i);
    let mut shape = own.map(|(_, p)| *p).unwrap_or_default();
    if shape.fill == ChartPaint::Auto && !by_point(plot) {
        shape.fill = s.shape.fill;
    }
    if shape.line == ChartLine::default() {
        shape.line = s.shape.line;
    }
    shape
}

/// Automatic colour `idx`: the six accents, then the shades Word's colour
/// variations give them (`cs:variation` of its default colour style).
fn series_color(spec: &ChartSpec, idx: u32) -> [u8; 4] {
    let accents = if spec.accents == [[0; 3]; 6] {
        engine::chart::DEFAULT_ACCENTS
    } else {
        spec.accents
    };
    let [r, g, b] = accents[(idx % 6) as usize];
    /* (luminance kept, white mixed in) */
    let (keep, add) = [
        (1.0, 0.0),
        (0.6, 0.0),
        (0.8, 0.2),
        (0.8, 0.0),
        (0.6, 0.4),
        (0.5, 0.0),
    ][((idx / 6) % 6) as usize];
    let c = |v: u8| {
        (f32::from(v) * keep + 255.0 * add)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [c(r), c(g), c(b), 255]
}
