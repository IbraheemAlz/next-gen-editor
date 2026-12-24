//! Issues #859 / #948 — a plot over its axes: one pair of them, or a second
//! one on the other side for values of another size. Every pair has a scale,
//! labels and a [`Plane`] of its own; they share the plot area.

use super::*;
use engine::chart::AxisCrossing;

/// What stands along the category axis: categories at even distances, or
/// the x values of a scatter chart.
#[derive(Clone, Copy)]
pub(super) enum Along {
    Categories { count: usize, on_ticks: bool },
    Values(Scale),
}

impl Along {
    /// Where label `i` stands.
    pub(super) fn label(&self, i: usize) -> f32 {
        match self {
            Along::Categories { count, on_ticks } => category_middle(i, *count, *on_ticks),
            Along::Values(s) => s.at(s.min + i as f64 * s.step),
        }
    }

    /// Where a point at `x` stands, if the axis reaches there; the first
    /// category is 1.
    pub(super) fn value(&self, x: f64) -> Option<f32> {
        match self {
            Along::Categories { count, on_ticks } => {
                let at = if *on_ticks {
                    (x - 1.0) / (*count.max(&2) - 1) as f64
                } else {
                    (x - 0.5) / *count as f64
                };
                (0.0..=1.0).contains(&at).then_some(at as f32)
            }
            Along::Values(s) => (s.min <= x && x <= s.max).then(|| s.at(x)),
        }
    }

    /// Where the tick marks and grid lines stand.
    fn ticks(&self) -> Vec<f32> {
        match self {
            Along::Categories { count, on_ticks } => {
                let n = if *on_ticks {
                    count.saturating_sub(1)
                } else {
                    *count
                }
                .max(1);
                (0..=n).map(|i| i as f32 / n as f32).collect()
            }
            Along::Values(s) => s.ticks().into_iter().map(|t| s.at(t)).collect(),
        }
    }

    /// Where the value axis stands that crosses at `at`.
    fn crossing(&self, at: AxisCrossing) -> f32 {
        match (at, self) {
            (AxisCrossing::Max, _) => 1.0,
            (AxisCrossing::Min, _) => 0.0,
            (AxisCrossing::Zero, Along::Categories { .. }) => 0.0,
            (AxisCrossing::Zero, Along::Values(s)) => s.at(0.0),
            (AxisCrossing::At(v), Along::Values(s)) => s.at(v),
            /* In front of that category. */
            (AxisCrossing::At(n), Along::Categories { count, on_ticks }) => {
                let last = if *on_ticks { count.max(&2) - 1 } else { *count };
                ((n - 1.0) / last as f64).clamp(0.0, 1.0) as f32
            }
        }
    }
}

/// The labels under a plot, turned by `turn` degrees clockwise.
#[derive(Default)]
struct Row {
    labels: Vec<(usize, Label)>,
    turn: f32,
}

impl Row {
    fn height(&self) -> f32 {
        let (sin, cos) = self.turn.abs().to_radians().sin_cos();
        let tall = |l: &Label| l.w * sin + l.h * cos;
        self.labels.iter().map(|(_, l)| tall(l)).fold(0.0, f32::max)
    }
}

/// The two directions of a plot: categories along one, values along the
/// other.
pub(super) struct Plane {
    area: Rect,
    horizontal: bool,
    pub(super) along: Along,
    /// The categories run against the axis' direction.
    flip_categories: bool,
    flip_values: bool,
    pub(super) scale: Scale,
    /// Where the category axis stands, up the value axis: the foot of
    /// whatever is not stacked.
    pub(super) base: f32,
    /// Where the value axis stands, along the category axis.
    crossing: f32,
}

impl Plane {
    /// The point `along` (0..1) the category axis at value `v`.
    pub(super) fn at(&self, along: f32, v: f64) -> Point {
        self.point(along, self.scale.at(v))
    }

    /// The point `along` the category axis and `up` the value axis.
    pub(super) fn point(&self, along: f32, up: f32) -> Point {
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

/// A pair of axes before its plot has a place.
struct Pair<'a> {
    cat: &'a ChartAxis,
    val: &'a ChartAxis,
    plots: Vec<&'a ChartPlot>,
    /// `false`: a second pair whose category axis is hidden. Its series
    /// stand over the categories of the first pair, as in Excel.
    own_categories: bool,
    flip_categories: bool,
    /// Where the value axis stands on the category axis.
    val_crosses: AxisCrossing,
    hides_categories: bool,
    cat_font: ChartFont,
    val_font: ChartFont,
    /// The number format of the value axis.
    format: String,
    /// The height of one of its labels.
    line_h: f32,
    data: Option<(f64, f64)>,
}

fn shows(a: &ChartAxis) -> bool {
    !a.deleted && a.labels != TickLabels::None
}

/// Do the labels of `axis`, which stands at `crosses`, stand at the end of
/// the other axis?
fn at_end(axis: &ChartAxis, crosses: AxisCrossing) -> bool {
    match axis.labels {
        TickLabels::High => true,
        TickLabels::NextToAxis => crosses == AxisCrossing::Max,
        _ => false,
    }
}

fn limits(a: &ChartAxis) -> Fixed {
    Fixed {
        min: a.min,
        max: a.max,
        step: a.major_unit,
    }
}

impl Pair<'_> {
    fn shows_categories(&self) -> bool {
        self.own_categories && !self.hides_categories && shows(self.cat)
    }

    /// The value labels are right of a standing plot, above a lying one.
    fn values_far(&self) -> bool {
        at_end(self.val, self.val_crosses) != self.flip_categories
    }

    /// The category labels are above a standing plot, right of a lying one.
    fn categories_far(&self) -> bool {
        at_end(self.cat, self.cat.crosses) != self.val.reversed
    }

    fn is_scatter(&self) -> bool {
        let scatter = |p: &&&ChartPlot| matches!(p.kind, PlotKind::Scatter { .. });
        self.plots.iter().find(scatter).is_some()
    }
}

/// The room a pair's labels leave: its scale, and the labels themselves.
struct Measured {
    along: Along,
    scale: Scale,
    values: Vec<Label>,
    row: Row,
}

impl Painter<'_> {
    pub(super) fn axes_plot(&mut self, spec: &ChartSpec, kind: PlotKind, area: Rect) {
        let horizontal = matches!(
            kind,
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
        let pairs = self.pairs(spec);
        let mut area = area;
        self.axis_titles(spec, &pairs, horizontal, &mut area);
        let (plot, measured) = if horizontal {
            self.lying_plot(spec, &pairs, area, count)
        } else {
            self.standing_plot(spec, &pairs, area, count)
        };
        /* A value axis stands where the categories start: on the right
        when they run from right to left. */
        let planes: Vec<Plane> = pairs
            .iter()
            .zip(&measured)
            .map(|(p, m)| Plane {
                area: plot,
                horizontal,
                along: m.along,
                flip_categories: p.flip_categories,
                flip_values: p.val.reversed,
                scale: m.scale,
                base: match p.cat.crosses {
                    AxisCrossing::Zero => m.scale.at(0.0),
                    AxisCrossing::Min => 0.0,
                    AxisCrossing::Max => 1.0,
                    AxisCrossing::At(v) => m.scale.at(v),
                },
                crossing: m.along.crossing(p.val_crosses),
            })
            .collect();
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
        for (p, plane) in pairs.iter().zip(&planes) {
            self.gridlines(plane, p);
        }
        for p in &spec.plots {
            let Some(plane) = planes.get(usize::from(p.second)).or(planes.first()) else {
                continue;
            };
            match p.kind {
                PlotKind::Bar { gap, overlap, .. } => {
                    self.bars(spec, p, plane, count, gap, overlap);
                }
                PlotKind::Area => self.areas(spec, p, plane, count),
                PlotKind::Scatter { lines } => self.scatter(spec, p, plane, lines),
                _ => self.lines(spec, p, plane, count),
            }
        }
        for ((p, plane), m) in pairs.iter().zip(&planes).zip(measured) {
            self.axis_lines(plane, p);
            self.value_labels(plane, p, m.values);
            self.category_labels(plane, p, m.row);
        }
    }

    /// The pairs of axes the plots of `spec` stand over, the first one first.
    fn pairs<'a>(&self, spec: &'a ChartSpec) -> Vec<Pair<'a>> {
        let mut out = vec![self.pair(spec, &spec.category_axis, &spec.value_axis, false)];
        if let Some(axes) = &spec.second_axes {
            let mut second = self.pair(spec, &axes.category, &axes.value, true);
            if !second.plots.is_empty() {
                let first = &out[0];
                /* Two axes never lie on each other: the second gives way. */
                if shows(first.val)
                    && shows(second.val)
                    && second.val.labels == TickLabels::NextToAxis
                    && first.values_far() == second.values_far()
                {
                    second.val_crosses = match second.val_crosses {
                        AxisCrossing::Max => AxisCrossing::Min,
                        _ => AxisCrossing::Max,
                    };
                }
                second.hides_categories =
                    shows(first.cat) && first.categories_far() == second.categories_far();
                out.push(second);
            }
        }
        out
    }

    fn pair<'a>(
        &self,
        spec: &'a ChartSpec,
        cat: &'a ChartAxis,
        val: &'a ChartAxis,
        second: bool,
    ) -> Pair<'a> {
        let plots: Vec<&ChartPlot> = spec
            .plots
            .iter()
            .filter(|p| p.second == second && !p.series.is_empty())
            .collect();
        let percent = plots.iter().any(|p| p.grouping == ChartGrouping::Percent);
        let first = plots.iter().flat_map(|p| &p.series).next();
        let format = val
            .format
            .clone()
            .filter(|f| !(percent && f.eq_ignore_ascii_case("general")))
            .or_else(|| (!percent).then(|| first.map(|s| s.format.clone()))?)
            .unwrap_or_else(|| if percent { "0%" } else { "General" }.into());
        let own_categories = !second || !cat.deleted;
        let val_font = val.font.over(&spec.font);
        Pair {
            cat,
            val,
            own_categories,
            flip_categories: if own_categories {
                cat.reversed
            } else {
                spec.category_axis.reversed
            },
            val_crosses: val.crosses,
            hides_categories: false,
            cat_font: cat.font.over(&spec.font),
            format,
            line_h: self.label("0", &val_font, None, Side::Start).h,
            val_font,
            data: value_range(&plots),
            plots,
        }
    }

    /// The labels of the value axis of `p` at the ticks of `scale`.
    fn tick_labels(&self, p: &Pair, scale: &Scale) -> Vec<Label> {
        if !shows(p.val) {
            return Vec::new();
        }
        let text = |t| format_number(&p.format, t);
        let ticks = scale.ticks().into_iter();
        ticks
            .map(|t| self.label(&text(t), &p.val_font, None, Side::Start))
            .collect()
    }

    /// What is written under the categories of `p`.
    fn category_texts(&self, spec: &ChartSpec, p: &Pair, count: usize) -> Vec<String> {
        let own = p.plots.iter().flat_map(|p| &p.series);
        let named = own
            .chain(spec.series())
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

    /// Bars always stand between two tick marks.
    fn on_ticks(spec: &ChartSpec, p: &Pair) -> bool {
        p.cat.on_ticks && !spec.plots.iter().any(ChartPlot::is_bars)
    }

    /// Values along the bottom, categories on the left. The labels of the
    /// values take their room first, then the plot is as high as it can be,
    /// then the names beside it.
    fn lying_plot(
        &self,
        spec: &ChartSpec,
        pairs: &[Pair],
        area: Rect,
        count: usize,
    ) -> (Rect, Vec<Measured>) {
        let u = self.u;
        let line_h = pairs.iter().map(|p| p.line_h).fold(0.0, f32::max);
        let strip = |far: bool, least: f32| {
            let mut there = pairs.iter().filter(|p| p.values_far() == far);
            match there.any(|p| shows(p.val)) {
                true => line_h + CATEGORY_LABEL_GAP * u,
                false => least,
            }
        };
        let (above, below) = (strip(true, 0.0), strip(false, PAD * u));
        let h = (area.h - above - below).max(u);
        let pitch = h / count as f32;
        let rows: Vec<Vec<(usize, Label)>> = pairs
            .iter()
            .map(|p| {
                if !p.shows_categories() {
                    return Vec::new();
                }
                let categories = self.category_texts(spec, p, count);
                let (font, skip) = (&p.cat_font, p.cat.label_skip);
                let limit = Some((area.w * 0.4).max(u));
                let step = label_step(line_h, 0.0, pitch, skip);
                let all = self.labels(&categories, step, font, limit, Side::End);
                /* Names broken over two lines need the room of two. */
                let tallest = all.iter().map(|(_, l)| l.h).fold(line_h, f32::max);
                let wider = label_step(tallest, 0.0, pitch, skip);
                if wider > step {
                    self.labels(&categories, wider, font, limit, Side::End)
                } else {
                    all
                }
            })
            .collect();
        let side = |far: bool| {
            let there = pairs.iter().zip(&rows);
            there
                .filter(|(p, _)| p.categories_far() == far)
                .map(|(_, r)| side_room(r, u))
                .fold(PLOT_SIDE * u, f32::max)
        };
        let (left, right) = (side(false), side(true));
        let w = (area.w - left - right).max(u);
        let mut half = 0f32;
        let measured = pairs
            .iter()
            .zip(rows)
            .map(|(p, labels)| {
                let (scale, values) = fitted_scale(p.data, limits(p.val), w, 0.9 * line_h, |s| {
                    self.tick_labels(p, s)
                });
                half = half.max(values.last().map_or(0.0, |l| l.w / 2.0));
                Measured {
                    along: Along::Categories {
                        count,
                        on_ticks: Self::on_ticks(spec, p),
                    },
                    scale,
                    values,
                    row: Row { labels, turn: 0.0 },
                }
            })
            .collect();
        /* The last value's label is centred on the end of the plot. */
        let shift = if pairs[0].val.reversed { half } else { 0.0 };
        let plot = Rect {
            x: area.x + left + shift,
            y: area.y + above,
            w: (w - half).max(u),
            h,
        };
        (plot, measured)
    }

    /// Categories along the bottom, values on the left. Two rounds: the
    /// labels below need the plot's width, which needs the labels beside it,
    /// which need its height.
    fn standing_plot(
        &self,
        spec: &ChartSpec,
        pairs: &[Pair],
        area: Rect,
        count: usize,
    ) -> (Rect, Vec<Measured>) {
        let u = self.u;
        let line_h = pairs.iter().map(|p| p.line_h).fold(0.0, f32::max);
        /* The room above and below the plot for labels so high. */
        let strips = |tall: &[f32]| {
            let strip = |far: bool, least: f32| {
                let there = pairs.iter().zip(tall);
                there
                    .filter(|(p, _)| p.shows_categories() && p.categories_far() == far)
                    .map(|(_, t)| t + CATEGORY_LABEL_GAP * u)
                    .reduce(f32::max)
                    .unwrap_or(least)
            };
            (strip(true, 0.0), strip(false, PAD * u))
        };
        let values = |h: f32| -> Vec<(Scale, Vec<Label>)> {
            let of = |p: &Pair| {
                let most = (h / (1.15 * p.line_h)).clamp(1.0, 10.0) as usize;
                let s = value_scale(p.data, limits(p.val), most);
                (s, self.tick_labels(p, &s))
            };
            pairs.iter().map(of).collect()
        };
        let mut tall = vec![line_h; pairs.len()];
        let (mut above, below) = strips(&tall);
        let mut h = (area.h - above - below).max(u);
        let mut scales = values(h);
        let side = |far: bool| {
            let there = pairs.iter().zip(&scales);
            there
                .filter(|(p, _)| p.values_far() == far)
                .map(|(_, (_, l))| side_room(l, u))
                .fold(PLOT_SIDE * u, f32::max)
        };
        let (left, right) = (side(false), side(true));
        let w = (area.w - left - right).max(u);
        let mut under: Vec<(Along, Row)> = Vec::new();
        for p in pairs {
            let (along, texts) = match under.first() {
                Some((first, _)) if !p.own_categories => (*first, Vec::new()),
                _ if p.is_scatter() => self.x_axis(p, w, line_h),
                _ => (
                    Along::Categories {
                        count,
                        on_ticks: Self::on_ticks(spec, p),
                    },
                    self.category_texts(spec, p, count),
                ),
            };
            let row = if p.shows_categories() {
                let place = |i: usize| {
                    let at = along.label(i);
                    area.x + left + w * if p.flip_categories { 1.0 - at } else { at }
                };
                let pitch = match along {
                    Along::Categories { count, .. } => w / count as f32,
                    Along::Values(_) => w / (texts.len().max(2) - 1) as f32,
                };
                self.category_row(&texts, pitch, place, p.cat, &p.cat_font, area.h)
            } else {
                Row::default()
            };
            under.push((along, row));
        }
        if under.iter().any(|(_, r)| r.height() > line_h * 1.01) {
            for (t, (_, r)) in tall.iter_mut().zip(&under) {
                *t = t.max(r.height());
            }
            let below;
            (above, below) = strips(&tall);
            h = (area.h - above - below).max(u);
            scales = values(h);
        }
        let plot = Rect {
            x: area.x + left,
            y: area.y + above,
            w,
            h,
        };
        let measured = under.into_iter().zip(scales);
        let measured = measured.map(|((along, row), (scale, values))| Measured {
            along,
            scale,
            values,
            row,
        });
        (plot, measured.collect())
    }

    /// The x axis of a scatter chart `w` px wide, and its labels.
    fn x_axis(&self, p: &Pair, w: f32, line_h: f32) -> (Along, Vec<String>) {
        let format = p.cat.format.as_deref().unwrap_or("General");
        let texts = |s: &Scale| -> Vec<String> {
            let ticks = s.ticks().into_iter();
            ticks.map(|t| format_number(format, t)).collect()
        };
        let (x, _) = fitted_scale(x_range(&p.plots), limits(p.cat), w, 0.9 * line_h, |s| {
            let label = |t: &String| self.label(t, &p.cat_font, None, Side::Start);
            texts(s).iter().map(label).collect()
        });
        (Along::Values(x), texts(&x))
    }

    /// The titles of the axes, each in a strip taken from `area` on the side
    /// of its axis.
    fn axis_titles(&mut self, spec: &ChartSpec, pairs: &[Pair], horizontal: bool, area: &mut Rect) {
        let u = self.u;
        for p in pairs {
            for (axis, lies, far) in [
                (p.cat, !horizontal, p.categories_far()),
                (p.val, horizontal, p.values_far()),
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
                let along = if lies { area.w } else { area.h };
                let label = self.label(text, &font, Some(along.max(u)), Side::Centre);
                let taken = label.h + 4.0 * u;
                if lies {
                    if area.h < 2.0 * taken {
                        continue;
                    }
                    let y = if far { area.y } else { area.bottom() - label.h };
                    if far {
                        area.y += taken;
                    }
                    area.h -= taken;
                    let x = area.x + (area.w - label.w) / 2.0;
                    self.text(label, x, y);
                } else {
                    if area.w < 2.0 * taken {
                        continue;
                    }
                    /* Read from the bottom up. */
                    let x = if far {
                        area.right() - PAD * u - label.h
                    } else {
                        area.x + PAD * u
                    };
                    let y = area.y + (area.h + label.w) / 2.0;
                    if !far {
                        area.x += taken;
                    }
                    area.w -= taken;
                    self.placed(
                        label,
                        Transform::rotate(-FRAC_PI_2).then(Transform::translate(x, y)),
                    );
                }
            }
        }
    }

    fn gridlines(&mut self, plane: &Plane, p: &Pair) {
        if let Some(line) = &p.val.gridlines
            && let Some(stroke) = self.stroke(line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            for t in plane.scale.ticks() {
                segment(&mut path, plane.at(0.0, t), plane.at(1.0, t));
            }
            self.path(PathItem::stroked(path, stroke));
        }
        if let Some(line) = p.cat.gridlines.as_ref().filter(|_| p.own_categories)
            && let Some(stroke) = self.stroke(line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            for along in plane.along.ticks() {
                segment(&mut path, plane.point(along, 0.0), plane.point(along, 1.0));
            }
            self.path(PathItem::stroked(path, stroke));
        }
    }

    /// Both axis lines with their tick marks.
    fn axis_lines(&mut self, plane: &Plane, p: &Pair) {
        let tick = TICK * self.u;
        /* Tick marks point away from the plot. */
        let out = |end: bool, flip: bool| if end != flip { tick } else { -tick };
        if !p.val.deleted
            && let Some(stroke) = self.stroke(&p.val.line, BLACK, THIN)
        {
            let mut path = VectorPath::new();
            let at = plane.crossing;
            segment(&mut path, plane.point(at, 0.0), plane.point(at, 1.0));
            let out = out(p.val_crosses == AxisCrossing::Max, plane.flip_categories);
            for t in plane.scale.ticks() {
                let from = plane.at(at, t);
                tick_mark(&mut path, from, !plane.horizontal, out, p.val.ticks);
            }
            self.path(PathItem::stroked(path, stroke));
        }
        if !p.cat.deleted
            && !p.hides_categories
            && let Some(stroke) = self.stroke(&p.cat.line, BLACK, THIN)
        {
            let base = plane.base;
            let mut path = VectorPath::new();
            segment(&mut path, plane.point(0.0, base), plane.point(1.0, base));
            let out = out(p.cat.crosses == AxisCrossing::Max, plane.flip_values);
            let ticks = plane.along.ticks();
            /* Ticks closer than two points are one grey band. */
            let length = if plane.horizontal {
                plane.area.h
            } else {
                plane.area.w
            };
            let every = 2.0 * self.u * ticks.len() as f32 / length.max(1.0);
            for along in ticks.into_iter().step_by((every.ceil() as usize).max(1)) {
                let from = plane.point(along, base);
                tick_mark(&mut path, from, plane.horizontal, out, p.cat.ticks);
            }
            self.path(PathItem::stroked(path, stroke));
        }
    }

    fn value_labels(&mut self, plane: &Plane, p: &Pair, labels: Vec<Label>) {
        let u = self.u;
        let far = p.values_far();
        /* Next to the axis, wherever it crosses; else at the plot's edge. */
        let beside = match p.val.labels {
            TickLabels::NextToAxis => plane.crossing,
            TickLabels::High => 1.0,
            _ => 0.0,
        };
        for (t, label) in plane.scale.ticks().into_iter().zip(labels) {
            let p = plane.at(beside, t);
            let (x, y) = if plane.horizontal {
                let y = if far {
                    p.y - CATEGORY_LABEL_GAP * u - label.h
                } else {
                    p.y + CATEGORY_LABEL_GAP * u
                };
                (p.x - label.w / 2.0, y)
            } else {
                let x = if far {
                    p.x + VALUE_LABEL_GAP * u
                } else {
                    p.x - VALUE_LABEL_GAP * u - label.w
                };
                (x, p.y - label.h / 2.0)
            };
            self.text(label, x, y);
        }
    }

    fn category_labels(&mut self, plane: &Plane, p: &Pair, row: Row) {
        let u = self.u;
        let a = plane.area;
        let far = p.categories_far();
        /* Next to the axis: at the zero line, unless that would leave the
        plot. */
        let up = match p.cat.labels {
            TickLabels::NextToAxis => plane.base,
            TickLabels::High => 1.0,
            _ => 0.0,
        };
        /* The label painted last, for the ones moved back into the frame. */
        let mut last: Option<(f32, f32)> = None;
        let turn = row.turn.to_radians();
        for (i, label) in row.labels {
            let p = plane.point(plane.along.label(i), up);
            let (x, y) = if plane.horizontal {
                let x = if far {
                    p.x.max(a.right()) + VALUE_LABEL_GAP * u
                } else {
                    p.x - VALUE_LABEL_GAP * u - label.w
                };
                (x, p.y - label.h / 2.0)
            } else {
                if turn != 0.0 {
                    /* The end that is nearest hangs at its tick. */
                    let ends = (turn < 0.0) != far;
                    let hung = if ends { -label.w } else { 0.0 };
                    let away = CATEGORY_LABEL_GAP * u + label.h / 2.0 * turn.cos();
                    let down = if far { p.y.min(a.y) - away } else { p.y + away };
                    let t = Transform::translate(hung, -label.h / 2.0)
                        .then(Transform::rotate(turn))
                        .then(Transform::translate(p.x, down));
                    self.placed(label, t);
                    continue;
                }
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

    /// The labels under a plot with `pitch` px per category, label `i`
    /// under `place(i)`: on one line when they fit, broken between words when
    /// that makes them fit, else turned by 45 and then 90 degrees; every n-th
    /// one when even those would touch. Never overlapping.
    fn category_row(
        &self,
        texts: &[String],
        pitch: f32,
        place: impl Fn(usize) -> f32,
        cat: &ChartAxis,
        font: &ChartFont,
        height: f32,
    ) -> Row {
        let gap = 0.4 * font.size_pt.unwrap_or(10.0) * self.u;
        let asked = cat.label_skip;
        let flat = |labels| Row { labels, turn: 0.0 };
        /* More labels than pixels: only those that can show are laid out. */
        let coarse = label_step(gap, gap, pitch, asked);
        let single = self.labels(texts, coarse, font, None, Side::Centre);
        let widest = widest_of(&single);
        let line_h = single.first().map_or(0.0, |(_, l)| l.h);
        if cat.label_turn.is_none_or(|t| t == 0.0) {
            if widest + gap <= pitch * coarse as f32 {
                return flat(single);
            }
            if coarse == 1 {
                let limit = pitch - gap;
                let wrapped = self.labels(texts, 1, font, Some(limit.max(1.0)), Side::Centre);
                let whole_words = texts.iter().all(|t| {
                    t.split_whitespace()
                        .all(|w| self.label(w, font, None, Side::Start).w <= limit)
                });
                let tallest = wrapped.iter().map(|(_, l)| l.h).fold(0.0, f32::max);
                if whole_words && tallest <= 0.35 * height {
                    return flat(wrapped);
                }
            }
            if cat.label_turn.is_some() {
                let step = label_step(widest, gap, pitch, asked);
                return flat(self.labels(texts, step, font, None, Side::Centre));
            }
        }
        let turned = |turn: f32| {
            let across = pitch * turn.to_radians().sin().abs().max(0.2);
            (turn, label_step(line_h, 0.0, across, asked).max(coarse))
        };
        let (turn, step) = match cat.label_turn {
            Some(t) => turned(t),
            None => Some(turned(-45.0))
                .filter(|(_, step)| *step == coarse && line_h <= pitch * coarse as f32 * 0.7)
                .unwrap_or_else(|| turned(-90.0)),
        };
        let (sin, cos) = turn.abs().to_radians().sin_cos();
        let labels = (0..texts.len())
            .step_by(step)
            .map(|i| {
                /* As long as the room below and beside its tick. */
                let beside = if turn < 0.0 {
                    place(i)
                } else {
                    self.width - place(i)
                };
                let below = (0.5 * height - line_h * cos).max(line_h) / sin.max(1e-3);
                let limit = below.min((beside - self.u) / cos.max(1e-3)).max(line_h);
                (i, self.cut(&texts[i], font, limit))
            })
            .collect();
        Row { labels, turn }
    }
}

/// The lowest and highest x value of a scatter chart.
fn x_range(plots: &[&ChartPlot]) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for s in plots.iter().flat_map(|p| &p.series) {
        for x in (0..s.values.len()).filter_map(|i| x_value(s, i)) {
            let (lo, hi) = range.unwrap_or((x, x));
            range = Some((lo.min(x), hi.max(x)));
        }
    }
    range.filter(|(lo, hi)| (hi - lo).is_finite())
}

/// The scale of an axis `w` px long whose labels stand side by side, `gap`
/// apart. The step depends on how wide the labels are, which depend on the
/// step: two rounds settle it.
fn fitted_scale(
    data: Option<(f64, f64)>,
    fixed: Fixed,
    w: f32,
    gap: f32,
    labels: impl Fn(&Scale) -> Vec<Label>,
) -> (Scale, Vec<Label>) {
    let mut scale = value_scale(data, fixed, 10);
    let mut out = labels(&scale);
    for _ in 0..2 {
        let most = (w / (widest(&out) + gap)).clamp(1.0, 10.0) as usize;
        scale = value_scale(data, fixed, most);
        out = labels(&scale);
    }
    (scale, out)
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

/// Where category `i` of `count` stands along its axis.
fn category_middle(i: usize, count: usize, on_ticks: bool) -> f32 {
    if on_ticks {
        i as f32 / (count.max(2) - 1) as f32
    } else {
        (i as f32 + 0.5) / count as f32
    }
}

/// The lowest and highest value the value axis has to show.
fn value_range(plots: &[&ChartPlot]) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for p in plots {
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
