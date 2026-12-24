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
    ChartShape, ChartSpec, LegendPosition, MarkerSymbol, PlotKind, TickLabels, TickMark,
    format_number,
};
use layout::{
    DrawingBox, DrawingItem, DrawingText, PathItem, Point, Transform, VectorPath, VectorStroke,
};
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::hash::{Hash, Hasher};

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
    /// The chart's own width.
    width: f32,
}

/// The two directions of a plot: categories along one, values along the
/// other.
struct Plane {
    area: Rect,
    horizontal: bool,
    /// The categories run against the axis' direction.
    flip_categories: bool,
    flip_values: bool,
    scale: Scale,
}

impl Plane {
    /// The point `along` (0..1) the category axis at value `v`.
    fn at(&self, along: f32, v: f64) -> Point {
        self.point(along, self.scale.at(v))
    }

    /// The point `along` the category axis and `up` the value axis.
    fn point(&self, along: f32, up: f32) -> Point {
        let along = if self.flip_categories {
            1.0 - along
        } else {
            along
        };
        let up = if self.flip_values { 1.0 - up } else { up };
        let a = &self.area;
        if self.horizontal {
            Point {
                x: a.x + up * a.w,
                y: a.bottom() - along * a.h,
            }
        } else {
            Point {
                x: a.x + along * a.w,
                y: a.bottom() - up * a.h,
            }
        }
    }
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
        if !spec.is_drawn() || points > MAX_DRAWN_POINTS {
            self.named_frame(spec, whole);
            return;
        }
        let mut area = Rect {
            x: 0.0,
            y: PAD * u,
            w: whole.w,
            h: whole.h - 2.0 * PAD * u,
        };
        let overlaid = self.title(spec, whole, &mut area);
        let legend = self.legend(spec, whole, &mut area);
        match spec.plots[0].kind {
            PlotKind::Pie { .. } => self.pie(spec, area),
            _ => self.axes_plot(spec, area),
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

    /// What the legend lists: the points of a pie, else the series.
    fn legend_entries(&mut self, spec: &ChartSpec, font: &ChartFont) -> Vec<Entry> {
        let hidden = |i: usize| {
            spec.legend
                .as_ref()
                .is_some_and(|l| l.hidden.contains(&(i as u32)))
        };
        let mut out = Vec::new();
        let plot = &spec.plots[0];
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
        let mut i = 0usize;
        for plot in &spec.plots {
            for s in &plot.series {
                let at = i;
                i += 1;
                if hidden(at) || out.len() >= MAX_LEGEND_ENTRIES {
                    continue;
                }
                let color = series_color(spec, s.idx);
                let key = match plot.kind {
                    PlotKind::Line => Key {
                        fill: None,
                        line: self.stroke(&s.shape.line, color, SERIES_LINE),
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
    fn legend(&mut self, spec: &ChartSpec, whole: Rect, area: &mut Rect) -> Vec<(Label, f32, f32)> {
        let u = self.u;
        let Some(legend) = &spec.legend else {
            return Vec::new();
        };
        let font = legend.font.over(&spec.font);
        let entries = self.legend_entries(spec, &font);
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

    fn axes_plot(&mut self, spec: &ChartSpec, area: Rect) {
        let u = self.u;
        let (cat, val) = (&spec.category_axis, &spec.value_axis);
        let horizontal = matches!(
            spec.plots[0].kind,
            PlotKind::Bar {
                horizontal: true,
                ..
            }
        );
        let count = spec
            .series()
            .map(|s| s.values.len().max(s.categories.len()))
            .max()
            .unwrap_or(0)
            .max(1);
        let percent = spec
            .plots
            .iter()
            .any(|p| p.grouping == ChartGrouping::Percent);
        let format = val
            .format
            .clone()
            .filter(|f| !(percent && f.eq_ignore_ascii_case("general")))
            .or_else(|| (!percent).then(|| spec.series().next().map(|s| s.format.clone()))?)
            .unwrap_or_else(|| "0%".into());
        let cat_font = cat.font.over(&spec.font);
        let val_font = val.font.over(&spec.font);
        let line_h = self.label("0", &val_font, None, Side::Start).h;

        let mut area = area;
        self.axis_titles(spec, horizontal, &mut area);

        /* The labels of the axis at the bottom take their room first, then
        the plot is as high as it can be, then the labels on the left. */
        let show = |a: &ChartAxis| !a.deleted && a.labels != TickLabels::None;
        let data = value_range(spec);
        let fixed = Fixed {
            min: val.min,
            max: val.max,
            step: val.major_unit,
        };
        let categories = category_texts(spec, count);
        let label_ticks = |p: &mut Self, s: &Scale| -> Vec<Label> {
            if !show(val) {
                return Vec::new();
            }
            s.ticks()
                .into_iter()
                .map(|t| p.label(&format_number(&format, t), &val_font, None, Side::Start))
                .collect()
        };
        let right = PLOT_SIDE * u;
        let plot: Rect;
        let scale: Scale;
        let value_labels: Vec<Label>;
        let category_labels: Vec<(usize, Label)>;
        if horizontal {
            /* Values along the bottom, categories on the left. */
            let below = if show(val) {
                line_h + CATEGORY_LABEL_GAP * u
            } else {
                PAD * u
            };
            let h = (area.h - below).max(u);
            let pitch = h / count as f32;
            let step = label_step(line_h, 0.0, pitch, cat.label_skip);
            category_labels = if show(cat) {
                let limit = (area.w * 0.4).max(u);
                let all = self.labels(&categories, step, &cat_font, Some(limit), Side::End);
                /* Names broken over two lines need the room of two. */
                let tallest = all.iter().map(|(_, l)| l.h).fold(line_h, f32::max);
                let wider = label_step(tallest, 0.0, pitch, cat.label_skip);
                if wider > step {
                    self.labels(&categories, wider, &cat_font, Some(limit), Side::End)
                } else {
                    all
                }
            } else {
                Vec::new()
            };
            let left = side_room(&category_labels, u);
            let w = (area.w - left - right).max(u);
            /* The step depends on how wide the labels are, which depend on
            the step: two rounds settle it. */
            let mut s = value_scale(data, fixed, 10);
            let mut labels = label_ticks(self, &s);
            for _ in 0..2 {
                let widest = widest(&labels);
                let most = (w / (widest + 0.9 * line_h)).clamp(1.0, 10.0) as usize;
                s = value_scale(data, fixed, most);
                labels = label_ticks(self, &s);
            }
            let half = labels.last().map_or(0.0, |l| l.w / 2.0);
            plot = Rect {
                x: area.x + left,
                y: area.y,
                w: (w - half).max(u),
                h,
            };
            scale = s;
            value_labels = labels;
        } else {
            /* Two rounds: the labels below need the plot's width, which
            needs the labels on the left, which need its height. */
            let below = if show(cat) {
                line_h + CATEGORY_LABEL_GAP * u
            } else {
                PAD * u
            };
            let most = |h: f32| (h / (1.15 * line_h)).clamp(1.0, 10.0) as usize;
            let mut h = (area.h - below).max(u);
            let mut s = value_scale(data, fixed, most(h));
            let mut left_labels = label_ticks(self, &s);
            let left = side_room(&left_labels, u);
            let w = (area.w - left - right).max(u);
            let pitch = w / count as f32;
            let labels = if show(cat) {
                self.wrapped_labels(&categories, pitch, &cat_font, cat.label_skip, 0.35 * area.h)
            } else {
                Vec::new()
            };
            let tallest = labels.iter().map(|(_, l)| l.h).fold(0.0, f32::max);
            if tallest > line_h * 1.01 {
                h = (area.h - tallest - CATEGORY_LABEL_GAP * u).max(u);
                s = value_scale(data, fixed, most(h));
                left_labels = label_ticks(self, &s);
            }
            plot = Rect {
                x: area.x + left,
                y: area.y,
                w,
                h,
            };
            category_labels = labels;
            scale = s;
            value_labels = left_labels;
        }

        /* The value axis stands where the categories start: on the right
        when they run from right to left. */
        let plane = Plane {
            area: plot,
            horizontal,
            flip_categories: cat.reversed,
            flip_values: val.reversed,
            scale,
        };
        self.shape(
            VectorPath::rect(plot.x, plot.y, plot.w, plot.h),
            match spec.plot_area.fill {
                ChartPaint::Solid(c) => Some(c),
                _ => None,
            },
            match spec.plot_area.line.paint {
                ChartPaint::Solid(c) => self.stroke(&spec.plot_area.line, c, THIN),
                _ => None,
            },
        );
        self.gridlines(&plane, cat, val, count);
        for p in &spec.plots {
            match p.kind {
                PlotKind::Bar { gap, overlap, .. } => {
                    self.bars(spec, p, &plane, count, gap, overlap);
                }
                _ => self.lines(spec, p, &plane, count, cat.on_ticks),
            }
        }
        self.axis_lines(&plane, cat, val, count);
        self.value_labels(&plane, val, value_labels);
        self.category_labels(&plane, cat, category_labels, count);
    }

    /// The titles of the axes, each in a strip taken from `area`.
    fn axis_titles(&mut self, spec: &ChartSpec, horizontal: bool, area: &mut Rect) {
        let u = self.u;
        for (axis, below) in [
            (&spec.category_axis, !horizontal),
            (&spec.value_axis, horizontal),
        ] {
            let Some(t) = axis.title.as_ref().filter(|_| !axis.deleted) else {
                continue;
            };
            let text = if t.text.is_empty() {
                "Axis Title"
            } else {
                t.text.as_str()
            };
            let font = t.font.over(&spec.font);
            let along = if below { area.w } else { area.h };
            let label = self.label(text, &font, Some(along.max(u)), Side::Centre);
            let taken = label.h + 4.0 * u;
            if below {
                if area.h < 2.0 * taken {
                    continue;
                }
                area.h -= taken;
                let x = area.x + (area.w - label.w) / 2.0;
                let y = area.bottom() + 4.0 * u;
                self.text(label, x, y);
            } else {
                if area.w < 2.0 * taken {
                    continue;
                }
                /* Read from the bottom up. */
                let x = area.x + PAD * u;
                let y = area.y + (area.h + label.w) / 2.0;
                area.x += taken;
                area.w -= taken;
                self.placed(
                    label,
                    Transform::rotate(-FRAC_PI_2).then(Transform::translate(x, y)),
                );
            }
        }
    }

    fn gridlines(&mut self, plane: &Plane, cat: &ChartAxis, val: &ChartAxis, count: usize) {
        if let Some(line) = &val.gridlines
            && let Some(stroke) = self.stroke(line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            for t in plane.scale.ticks() {
                segment(&mut path, plane.at(0.0, t), plane.at(1.0, t));
            }
            self.path(PathItem::stroked(path, stroke));
        }
        if let Some(line) = &cat.gridlines
            && let Some(stroke) = self.stroke(line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            for i in 0..=count {
                let along = i as f32 / count as f32;
                segment(&mut path, plane.point(along, 0.0), plane.point(along, 1.0));
            }
            self.path(PathItem::stroked(path, stroke));
        }
    }

    /// Both axis lines with their tick marks.
    fn axis_lines(&mut self, plane: &Plane, cat: &ChartAxis, val: &ChartAxis, count: usize) {
        let tick = TICK * self.u;
        if !val.deleted
            && let Some(stroke) = self.stroke(&val.line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            segment(&mut path, plane.point(0.0, 0.0), plane.point(0.0, 1.0));
            /* Outwards = away from the plot. */
            let out = if plane.flip_categories { 1.0 } else { -1.0 };
            for t in plane.scale.ticks() {
                let p = plane.at(0.0, t);
                tick_mark(&mut path, p, !plane.horizontal, out * tick, val.ticks);
            }
            self.path(PathItem::stroked(path, stroke));
        }
        if !cat.deleted
            && let Some(stroke) = self.stroke(&cat.line, BLACK, THIN)
        {
            let zero = plane.scale.at(0.0);
            let mut path = VectorPath::new();
            segment(&mut path, plane.point(0.0, zero), plane.point(1.0, zero));
            let out = if plane.flip_values { 1.0 } else { -1.0 };
            let ticks = if cat.on_ticks { count - 1 } else { count };
            /* Ticks closer than two points are one grey band. */
            let length = if plane.horizontal {
                plane.area.h
            } else {
                plane.area.w
            };
            let every = ((2.0 * self.u * ticks as f32 / length.max(1.0)).ceil() as usize).max(1);
            for i in (0..=ticks).step_by(every) {
                let p = plane.point(i as f32 / ticks.max(1) as f32, zero);
                tick_mark(&mut path, p, plane.horizontal, out * tick, cat.ticks);
            }
            self.path(PathItem::stroked(path, stroke));
        }
    }

    fn value_labels(&mut self, plane: &Plane, val: &ChartAxis, labels: Vec<Label>) {
        let u = self.u;
        let far = (val.labels == TickLabels::High) != plane.flip_categories;
        for (t, label) in plane.scale.ticks().into_iter().zip(labels) {
            let p = plane.at(0.0, t);
            let a = plane.area;
            let (x, y) = if plane.horizontal {
                let y = if far {
                    a.y - CATEGORY_LABEL_GAP * u - label.h
                } else {
                    a.bottom() + CATEGORY_LABEL_GAP * u
                };
                (p.x - label.w / 2.0, y)
            } else {
                let x = if far {
                    a.right() + VALUE_LABEL_GAP * u
                } else {
                    a.x - VALUE_LABEL_GAP * u - label.w
                };
                (x, p.y - label.h / 2.0)
            };
            self.text(label, x, y);
        }
    }

    fn category_labels(
        &mut self,
        plane: &Plane,
        cat: &ChartAxis,
        labels: Vec<(usize, Label)>,
        count: usize,
    ) {
        let u = self.u;
        let a = plane.area;
        let far = (cat.labels == TickLabels::High) != plane.flip_values;
        let on_axis = cat.labels == TickLabels::NextToAxis;
        /* The label painted last, for the ones moved back into the frame. */
        let mut last: Option<(f32, f32)> = None;
        for (i, label) in labels {
            let along = category_middle(i, count, cat.on_ticks);
            /* Next to the axis: at the zero line, unless that would leave
            the plot. */
            let p = plane.point(along, if on_axis { plane.scale.at(0.0) } else { 0.0 });
            let (x, y) = if plane.horizontal {
                let x = if far {
                    p.x.max(a.right()) + VALUE_LABEL_GAP * u
                } else {
                    p.x - VALUE_LABEL_GAP * u - label.w
                };
                (x, p.y - label.h / 2.0)
            } else {
                let y = if far {
                    p.y.min(a.y) - CATEGORY_LABEL_GAP * u - label.h
                } else {
                    p.y + CATEGORY_LABEL_GAP * u
                };
                let x = (p.x - label.w / 2.0).min(self.width - u - label.w).max(u);
                if last.is_some_and(|(from, to)| x < to && from < x + label.w) {
                    continue;
                }
                last = Some((x, x + label.w));
                (x, y)
            };
            self.text(label, x, y);
        }
    }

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
        let n = if stacked { 1 } else { plot.series.len() };
        let (gap, overlap) = (gap as f32 / 100.0, overlap as f32 / 100.0);
        /* One bar's width, as a share of the axis. */
        let bar = 1.0 / count as f32 / (n as f32 - (n - 1) as f32 * overlap + gap).max(0.01);
        let stacks = stack(plot, count);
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
                let (p, q) = (plane.at(along, from), plane.at(along + bar, to));
                let (x, y) = (p.x.min(q.x), p.y.min(q.y));
                let (w, h) = ((p.x - q.x).abs(), (p.y - q.y).abs());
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

    fn lines(
        &mut self,
        spec: &ChartSpec,
        plot: &ChartPlot,
        plane: &Plane,
        count: usize,
        on_ticks: bool,
    ) {
        let stacks = stack(plot, count);
        for (k, s) in plot.series.iter().enumerate() {
            let color = series_color(spec, s.idx);
            /* Runs of points joined by a line. */
            let mut runs: Vec<Vec<Point>> = vec![Vec::new()];
            for (i, span) in stacks[k].iter().enumerate() {
                let along = category_middle(i, count, on_ticks);
                match (span, spec.blanks) {
                    (Some((_, v)), _) => {
                        let p = plane.at(along, *v);
                        runs.last_mut().expect("one run").push(p);
                    }
                    (None, BlanksAs::Zero) => {
                        let p = plane.at(along, 0.0);
                        runs.last_mut().expect("one run").push(p);
                    }
                    (None, BlanksAs::Span) => {}
                    (None, BlanksAs::Gap) => runs.push(Vec::new()),
                }
            }
            if let Some(mut stroke) = self.stroke(&s.shape.line, color, SERIES_LINE) {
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
    }

    /* -------------------------------- pie -------------------------------- */

    fn pie(&mut self, spec: &ChartSpec, area: Rect) {
        let u = self.u;
        let plot = &spec.plots[0];
        let PlotKind::Pie { first_slice } = plot.kind else {
            return;
        };
        let s = &plot.series[0];
        /* A pie shows sizes: the sign of a value is ignored. */
        let sizes: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).abs()).collect();
        let total: f64 = sizes.iter().sum();
        let radius = 0.475 * (area.w - 2.0 * PAD * u).min(area.h);
        if !(total > 0.0 && total.is_finite() && radius > 0.0) {
            return;
        }
        let (cx, cy) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let mut angle = (first_slice as f32).to_radians() - FRAC_PI_2;
        for (i, v) in sizes.iter().enumerate() {
            let sweep = (v / total) as f32 * TAU;
            if sweep <= 0.0 {
                continue;
            }
            let shape = point_shape(plot, s, i);
            let mut path = VectorPath::new();
            if sweep >= TAU * 0.9999 {
                path = VectorPath::ellipse(cx, cy, radius, radius);
            } else {
                path.move_to(cx, cy)
                    .line_to(cx + radius * angle.cos(), cy + radius * angle.sin())
                    .arc_to(radius, radius, angle, sweep)
                    .close();
            }
            angle += sweep;
            let fill = shape.fill.or(if by_point(plot) {
                series_color(spec, i as u32)
            } else {
                series_color(spec, s.idx)
            });
            let stroke = self.outline(&shape.line);
            self.shape(path, fill, stroke);
        }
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
        }
        .with_cs(ComplexScriptAttrs {
            px_size: px,
            baseline_shift_px: 0.0,
            bold,
            italic,
            font_family: font.complex.clone(),
            whole_span: false,
        });
        let mut block = layout_paragraph(ParagraphConfig {
            text,
            fonts: self.fonts,
            inline_objects: &[],
            spans: std::slice::from_ref(&span),
            base_direction: ShapingDirection::Ltr,
            max_width: limit.unwrap_or(1.0e6),
            line_height: 1.2 * px,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: px,
            tab_stops_px: &[],
            font_line: Some(layout::FontLinePitch {
                multiple: 1.0,
                at_least: 0.0,
                empty: (0.95 * px, 0.25 * px),
            }),
            hyphenation: None,
        });
        block.source_paragraph_id = 0;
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

    /// The labels under a plot with `pitch` px per category: on one line
    /// when they all fit, broken between words when that makes them fit,
    /// else every n-th one. Never overlapping.
    fn wrapped_labels(
        &self,
        texts: &[String],
        pitch: f32,
        font: &ChartFont,
        asked: Option<u32>,
        highest: f32,
    ) -> Vec<(usize, Label)> {
        let gap = 0.4 * font.size_pt.unwrap_or(10.0) * self.u;
        /* More labels than pixels: only those that can show are laid out. */
        let coarse = label_step(gap, gap, pitch, asked);
        let single = self.labels(texts, coarse, font, None, Side::Centre);
        let widest_one = widest_of(&single);
        let step = label_step(widest_one, gap, pitch, asked);
        if step <= coarse {
            return single;
        }
        if asked.is_none() && coarse == 1 {
            let limit = pitch - gap;
            let wrapped = self.labels(texts, 1, font, Some(limit.max(1.0)), Side::Centre);
            let whole_words = texts.iter().all(|t| {
                t.split_whitespace()
                    .all(|w| self.label(w, font, None, Side::Start).w <= limit)
            });
            let tallest = wrapped.iter().map(|(_, l)| l.h).fold(0.0, f32::max);
            if whole_words && tallest <= highest {
                return wrapped;
            }
        }
        self.labels(texts, step, font, None, Side::Centre)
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

fn segment(path: &mut VectorPath, a: Point, b: Point) {
    path.move_to(a.x, a.y).line_to(b.x, b.y);
}

/// The tick mark at `p` of a value (`across` = it runs horizontally) or
/// category axis; `out` px points away from the plot.
fn tick_mark(path: &mut VectorPath, p: Point, across: bool, out: f32, kind: TickMark) {
    let (from, to) = match kind {
        TickMark::None => return,
        TickMark::Out => (0.0, out),
        TickMark::In => (-out, 0.0),
        TickMark::Cross => (-out, out),
    };
    /* The y axis points down: "out" of an axis at the bottom is +y. */
    if across {
        segment(
            path,
            Point {
                x: p.x + from,
                y: p.y,
            },
            Point {
                x: p.x + to,
                y: p.y,
            },
        );
    } else {
        segment(
            path,
            Point {
                x: p.x,
                y: p.y - from,
            },
            Point {
                x: p.x,
                y: p.y - to,
            },
        );
    }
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

/// Where category `i` of `count` stands along its axis.
fn category_middle(i: usize, count: usize, on_ticks: bool) -> f32 {
    if on_ticks {
        i as f32 / (count.max(2) - 1) as f32
    } else {
        (i as f32 + 0.5) / count as f32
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
                    let mut v = value(s, i)?;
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

/// The lowest and highest value the value axis has to show.
fn value_range(spec: &ChartSpec) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for p in &spec.plots {
        let count = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        let stacked = p.grouping != ChartGrouping::Standard;
        for (from, to) in stack(p, count).into_iter().flatten().flatten() {
            let (lo, hi) = range.unwrap_or((to, to));
            range = Some((lo.min(to), hi.max(to)));
            if stacked {
                let (lo, hi) = range.unwrap_or((from, from));
                range = Some((lo.min(from), hi.max(from)));
            }
        }
        /* A 100 % axis ends at 100 %. */
        if p.grouping == ChartGrouping::Percent {
            range = range.map(|(lo, _)| (lo.min(0.0), 1.0 / 1.05));
        }
    }
    range.filter(|(lo, hi)| (hi - lo).is_finite())
}

fn category_texts(spec: &ChartSpec, count: usize) -> Vec<String> {
    let named = spec
        .series()
        .map(|s| &s.categories)
        .find(|c| c.iter().any(|t| !t.is_empty()));
    (0..count)
        .map(|i| match named {
            Some(c) => c.get(i).cloned().unwrap_or_default(),
            /* No categories: Word counts them. */
            None => (i + 1).to_string(),
        })
        .collect()
}

fn widest(labels: &[Label]) -> f32 {
    labels.iter().map(|l| l.w).fold(0.0, f32::max)
}

fn widest_of(labels: &[(usize, Label)]) -> f32 {
    labels.iter().map(|(_, l)| l.w).fold(0.0, f32::max)
}

/// The room left of a plot for the labels beside it.
trait Widths {
    fn widest(&self) -> Option<f32>;
}

impl Widths for Vec<Label> {
    fn widest(&self) -> Option<f32> {
        (!self.is_empty()).then(|| widest(self))
    }
}

impl Widths for Vec<(usize, Label)> {
    fn widest(&self) -> Option<f32> {
        (!self.is_empty()).then(|| widest_of(self))
    }
}

fn side_room(labels: &impl Widths, u: f32) -> f32 {
    match labels.widest() {
        Some(w) => (PAD + VALUE_LABEL_GAP) * u + w,
        None => PLOT_SIDE * u,
    }
}

/// Does every point take a colour of its own (a pie, a single series that
/// varies its colours)?
fn by_point(plot: &ChartPlot) -> bool {
    matches!(plot.kind, PlotKind::Pie { .. })
        || (plot.vary_colors && plot.series.len() == 1 && !matches!(plot.kind, PlotKind::Line))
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
