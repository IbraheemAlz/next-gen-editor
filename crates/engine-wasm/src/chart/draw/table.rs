//! Issue #948 — a chart's data table (`c:dTable`): the names of the
//! categories and the numbers of every series under the plot, each under its
//! category, the names of the series beside them.

use super::axes::widest;
use super::*;
use engine::chart::DataTable;

/// A cell's height, in heights of its line.
const ROW: f32 = 1.25;

/// What a table needs before the plot has a place.
pub(super) struct TableRoom {
    font: ChartFont,
    row_h: f32,
    key_w: f32,
    /// The names of the series, in the legend's order, as far as they have
    /// room.
    names: Vec<Label>,
    /// The width of their column.
    pub(super) side: f32,
}

impl TableRoom {
    /// Below the plot: the categories' row and one per series.
    pub(super) fn height(&self) -> f32 {
        self.row_h * (self.names.len() + 1) as f32
    }
}

impl Painter<'_> {
    pub(super) fn table_room(&self, spec: &ChartSpec, table: &DataTable, area: Rect) -> TableRoom {
        let u = self.u;
        let font = table.font.over(&spec.font);
        let row_h = ROW * self.label("0", &font, None, Side::Start).h;
        /* At most half of the room is numbers. */
        let rows = ((area.h / 2.0 / row_h.max(0.1)) as usize).saturating_sub(1);
        let limit = (0.3 * area.w).max(u);
        let names: Vec<Label> = legend_order(spec)
            .into_iter()
            .take(rows)
            .map(|(_, _, name)| self.cut(&name, &font, limit))
            .collect();
        let em = font.size_pt.unwrap_or(10.0) * u;
        let key_w = if table.keys { 2.2 * em } else { 0.0 };
        TableRoom {
            side: widest(&names) + key_w + 0.8 * em,
            font,
            row_h,
            key_w,
            names,
        }
    }

    /// The table under `plane`'s plot, its names left of it.
    pub(super) fn table(
        &mut self,
        spec: &ChartSpec,
        table: &DataTable,
        room: TableRoom,
        plane: &Plane,
        categories: &[String],
    ) {
        let u = self.u;
        let plot = plane.area();
        let (top, row_h) = (plot.bottom(), room.row_h);
        let left = plot.x - room.side;
        let count = categories.len().max(1);
        let column = plot.w / count as f32;
        let rows = room.names.len();
        if let Some(stroke) = self.stroke(&table.line, BLACK, THIN) {
            let mut path = VectorPath::new();
            let mut line = |x0: f32, y0: f32, x1: f32, y1: f32| {
                segment(&mut path, Point { x: x0, y: y0 }, Point { x: x1, y: y1 });
            };
            let y = |row: usize| top + row as f32 * row_h;
            for row in 0..=rows + 1 {
                let edge = row == 0 || row == rows + 1;
                if (edge && table.outline) || (!edge && table.rows) {
                    /* The names' column starts below the categories. */
                    let from = if row == 0 { plot.x } else { left };
                    line(from, y(row), plot.right(), y(row));
                }
            }
            if table.outline {
                line(left, y(1), left, y(rows + 1));
                if !table.rows {
                    line(left, y(1), plot.x, y(1));
                }
            }
            for i in 0..=count {
                let edge = i == 0 || i == count;
                if (edge && table.outline) || (!edge && table.columns && column > 2.0 * u) {
                    let x = plot.x + i as f32 * column;
                    line(x, y(0), x, y(rows + 1));
                }
            }
            self.path(PathItem::stroked(path, stroke));
        }
        /* Every cell in one size: as large as the widest one lets it be. */
        let series = legend_order(spec);
        let mut texts: Vec<Vec<String>> = vec![categories.to_vec()];
        for (_, s, _) in series.iter().take(rows) {
            let cell = |i: usize| match s.values.get(i).copied().flatten() {
                Some(v) => format_number(&s.format, v),
                None => String::new(),
            };
            texts.push((0..count).map(cell).collect());
        }
        let limit = (column - 2.0 * u).max(u);
        let mut font = room.font.clone();
        let numbers = texts[1..].iter().flatten();
        let longest = numbers.max_by_key(|t| t.chars().count());
        if let Some(t) = longest {
            let w = self.label(t, &font, None, Side::Start).w;
            if w > limit {
                let size = font.size_pt.unwrap_or(10.0) * (limit / w).max(0.5);
                font.size_pt = Some(size);
            }
        }
        for (r, row) in texts.iter().enumerate() {
            let middle = top + (r as f32 + 0.5) * row_h;
            for (i, text) in row.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                let label = self.cut(text, &font, limit);
                if label.w > limit {
                    continue;
                }
                let x = plane.point((i as f32 + 0.5) / count as f32, 0.0).x;
                let (w, h) = (label.w, label.h);
                self.text(label, x - w / 2.0, middle - h / 2.0);
            }
        }
        let em = room.font.size_pt.unwrap_or(10.0) * u;
        for (r, (name, (plot, s, _))) in room.names.into_iter().zip(series).enumerate() {
            let middle = top + (r as f32 + 1.5) * row_h;
            if table.keys {
                let key = self.series_key(spec, plot, s);
                self.legend_key(
                    &key,
                    left + 0.3 * em,
                    middle,
                    room.key_w - 0.4 * em,
                    0.55 * em,
                );
            }
            let h = name.h;
            self.text(name, left + 0.4 * em + room.key_w, middle - h / 2.0);
        }
    }
}
