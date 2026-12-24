//! Issue #875 / #644 — a table's lines: the room they take in the layout
//! and how they cross. Read off Word's own print rendering (compatibility
//! mode 15).
//!
//! # Room
//!
//! * A row begins with its TOP border, at its full thickness: the cells'
//!   top margin and text come below it. A bottom border has no room of its
//!   own — it is the top border of the next row — except where nothing
//!   follows: under the last row of the table, or of the part of it above a
//!   page break. [`TableRowBox::border_below`] is that room and
//!   [`close_last_row`] adds it. A page break also puts a row under another
//!   one (a repeated header row) or under none: `TableRowBox::stand_under`
//!   gives it the room of the line drawn there.
//! * A vertical line is centred on its grid line and makes no column wider;
//!   the text beside it starts at the cell margin or at the line's edge,
//!   whichever is further in ([`cell_inset`]).
//! * What stands outside the grid is half of the outermost lines:
//!   [`crate::place_table`] measures the table's place from there.
//! * A page break closes the part above it with the table's bottom border
//!   and opens the one below it with its top border (issue #923); an edge
//!   that is the cell's own stays.
//! * Cells that stand apart (`<w:tblCellSpacing>`, issue #877) share no
//!   line. Each has a box inside its place in the grid with four lines of
//!   its own, inside the box at their full thickness; the table's outer
//!   borders are a frame around them, centred on the outer grid lines at
//!   the sides.
//!
//! The room at the top and the insets are part of the cells' `padding_*`,
//! so whatever reads a cell's content origin — paint, PDF, caret and hit
//! geometry, floats, the row splitter — needs to know nothing of borders.
//! All of it is measured in [`BorderUnits::layout`], so page breaks do not
//! depend on the zoom.
//!
//! # Lines
//!
//! [`table_border_pieces`] paints the whole grid at once, because the lines
//! cross: both cells beside a line name a stroke and one of them is drawn,
//! once (`outranks`). A horizontal line owns every junction and runs from the
//! outer edge of the first vertical line to the outer edge of the last one;
//! the vertical lines fill the space between. Of a compound border, the
//! line nearest to a cell closes a rectangle around that cell, the first
//! and the last one of the perimeter close a rectangle around the table,
//! the middle one of three runs through as one connected grid — and so do
//! the gaps between them.

use crate::border_paint::{BorderPiece, BorderUnits, Profile, border_thickness, box_pieces};
use crate::boxes::{Point, TableBox, TableCellBox, TableRowBox};
use crate::table_merge::merge_start;
use engine::{BorderStroke, CellBorders, VMergeRole};
use std::cmp::Ordering;

/// The room `edge` takes across itself, in layout units at `scale` units
/// per point: nothing for no border and for `none`.
pub fn border_room(edge: &Option<BorderStroke>, scale: f32) -> f32 {
    edge.as_ref().map_or(0.0, |s| {
        border_thickness(s, BorderUnits::layout(scale)) as f32
    })
}

/// How far from its grid line a cell's text starts: its margin there, or
/// the half of the `line` that stands inside the cell when that is more.
pub fn cell_inset(margin: f32, line: f32) -> f32 {
    margin.max(line / 2.0)
}

/// Whether `new` is drawn on a line for which an earlier cell (in reading
/// order) names `old`: the thicker one, then the darker one, then the
/// earlier one (the last two as in ECMA-376 §17.4.66). Compared without the
/// painter's minimum width, which makes unequal thin lines equal on the
/// screen but not in the PDF.
fn outranks(new: &BorderStroke, old: &BorderStroke) -> bool {
    let thick = |s| border_thickness(s, BorderUnits::layout(1.0));
    let light = |s: &BorderStroke| {
        let [r, g, b, _] = s.color.unwrap_or([0, 0, 0, 255]).map(u32::from);
        r + b + 2 * g
    };
    match thick(new).total_cmp(&thick(old)) {
        Ordering::Equal => light(new) < light(old),
        o => o == Ordering::Greater,
    }
}

/// Make room for `more` below the content of `c`.
pub(crate) fn grow_below(c: &mut TableCellBox, more: f32, spaced: bool) {
    c.size.height += more;
    c.padding_bottom += more;
    if spaced {
        c.gap.bottom += more;
    }
}

impl TableRowBox {
    /// How much of the row's height the line below it takes: nothing unless
    /// the row closes a table (part).
    pub fn closing(&self) -> f32 {
        if self.closed {
            self.border_closing
        } else {
            0.0
        }
    }

    /// The room the row still needs when nothing follows it.
    pub(crate) fn closing_room(&self) -> f32 {
        self.border_closing - self.closing()
    }

    /// Give the row the room of the line that closes a table part.
    pub(crate) fn close(&mut self) {
        let room = self.closing_room();
        self.closed = true;
        if room > 0.0 {
            self.size.height += room;
            for c in &mut self.cells {
                grow_below(c, room, self.spaced);
            }
        }
    }

    /// A page break put nothing above the row: the table's `outer` top
    /// border opens the part there (issue #923).
    pub(crate) fn open(&mut self, outer: &CellBorders) {
        self.swap_lines(TOP, &outer.top);
        self.set_line_above(self.border_opening);
    }

    /// A page break put the row under `above`, a repeated header row.
    pub(crate) fn stand_under(&mut self, above: &TableRowBox, scale: f32) {
        let line = if self.spaced {
            0.0
        } else {
            self.cells
                .iter()
                .filter(|c| !matches!(c.v_merge, VMergeRole::Continue))
                .map(|c| border_room(&c.borders.top, scale))
                .fold(above.border_below, f32::max)
        };
        self.set_line_above(line);
    }

    /// Give the row the room of the line that is drawn above it, not of the
    /// one it was laid out with. An `exact` height holds its border, so only
    /// the text moves, unless `vAlign` put it that much lower already.
    fn set_line_above(&mut self, line: f32) {
        let more = line - self.border_above;
        self.border_above = line;
        if more == 0.0 {
            return;
        }
        let holds = self.exact_height && !self.spaced;
        let grows = if holds { 0.0 } else { more };
        self.size.height += grows;
        for c in &mut self.cells {
            c.size.height += grows;
            c.padding_top += more;
            if self.spaced {
                c.gap.top += more;
                continue;
            }
            let lead = c
                .content
                .first()
                .map_or(0.0, |b| b.origin().y - b.flow_spacing().0);
            if self.exact_height && lead > 0.0 {
                for b in &mut c.content {
                    let Point { x, y } = b.origin();
                    let y = y - more.min(lead);
                    b.set_origin(Point { x, y });
                }
            }
        }
    }

    /// Issue #923 — the cells whose edge `side` is a line of the table show
    /// `outer` there. Cells that stand apart never do.
    fn swap_lines(&mut self, side: usize, outer: &Option<BorderStroke>) {
        if self.spaced {
            return;
        }
        for c in &mut self.cells {
            swap_line(c, side, outer);
        }
    }
}

/// The sides of [`TableCellBox::table_lines`].
const TOP: usize = 0;
const BOTTOM: usize = 1;

fn swap_line(c: &mut TableCellBox, side: usize, outer: &Option<BorderStroke>) {
    if c.table_lines[side] {
        let edge = if side == TOP {
            &mut c.borders.top
        } else {
            &mut c.borders.bottom
        };
        edge.clone_from(outer);
    }
}

/// Nothing follows the last of `rows` on its page: the table's `outer`
/// bottom border closes it there (issue #923), and it takes the room of that
/// line, like every merged cell that ends in it.
pub fn close_last_row(rows: &mut [TableRowBox], outer: &CellBorders) {
    let Some((last, above)) = rows.split_last_mut() else {
        return;
    };
    let room = last.closing_room();
    last.swap_lines(BOTTOM, &outer.bottom);
    last.close();
    let spaced = last.spaced;
    for c in &last.cells {
        if !matches!(c.v_merge, VMergeRole::Continue) {
            continue;
        }
        if let Some((r, i)) = merge_start(above, c.grid_col) {
            let a = &mut above[r].cells[i];
            if !spaced {
                swap_line(a, BOTTOM, &outer.bottom);
            }
            if room > 0.0 {
                grow_below(a, room, spaced);
            }
        }
    }
}

/// Two positions closer than this (layout units) are one grid line.
const SAME_LINE: f32 = 0.05;

/// The lines of one table, on its grid: `xs` / `ys` are where the vertical
/// lines are centred and where the horizontal strips begin.
struct Grid<'a> {
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// Stroke of the horizontal segment `[boundary][interval]`.
    across: Vec<Option<(&'a BorderStroke, Profile)>>,
    /// Stroke of the vertical segment `[row][line]`.
    down: Vec<Option<(&'a BorderStroke, Profile)>>,
    /// Is there a cell in `[row][interval]`?
    cells: Vec<bool>,
}

type Arm<'a, 'g> = Option<&'g (&'a BorderStroke, Profile)>;

/// Which lines of a stroke of `n` lines: those of the cells on its first
/// side, of its last side, or the one in the middle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    First,
    Middle,
    Last,
}

fn place(k: usize, n: usize) -> Place {
    if 2 * k + 1 == n {
        Place::Middle
    } else if 2 * k < n {
        Place::First
    } else {
        Place::Last
    }
}

/// Where a line ends (`far` = false: begins) on the stroke `cross` it runs
/// into, from the top / left side of that stroke. `n` is the number of
/// lines beside it, `ring` says it belongs to a cell (else to the outer
/// rectangle or the grid in the middle).
fn corner(cross: &Profile, n: usize, at: Place, ring: bool, far: bool) -> f64 {
    let last = cross.count() - 1;
    let k = if at == Place::Middle {
        if n >= 3 && last == 2 {
            1
        } else if far {
            last
        } else {
            0
        }
    } else if ring == far {
        /* A line that ends here belongs to the cell before `cross`, so it
        closes on the line nearest to that cell: the first one. */
        0
    } else {
        last
    };
    let (from, to) = cross.line(k);
    if far { to } else { from }
}

impl<'a> Grid<'a> {
    fn new(t: &'a TableBox, units: BorderUnits) -> Option<Grid<'a>> {
        let mut xs: Vec<f32> = t
            .rows
            .iter()
            .flat_map(|r| {
                r.cells.iter().flat_map(|c| {
                    [
                        r.origin.x + c.origin.x,
                        r.origin.x + c.origin.x + c.size.width,
                    ]
                })
            })
            .filter(|x| x.is_finite())
            .collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|b, a| *b - *a < SAME_LINE);
        let mut ys: Vec<f32> = t.rows.iter().map(|r| r.origin.y).collect();
        let last = t.rows.last()?;
        ys.push(last.origin.y + last.size.height - last.closing());
        if xs.len() < 2 {
            return None;
        }
        let (rows, lines) = (t.rows.len(), xs.len());
        let mut g = Grid {
            across: vec![None; (rows + 1) * (lines - 1)],
            down: vec![None; rows * lines],
            cells: vec![false; rows * (lines - 1)],
            xs,
            ys,
        };
        let put = |slot: &mut Option<(&'a BorderStroke, Profile)>,
                   edge: &'a Option<BorderStroke>| {
            if let Some(s) = edge
                && let Some(p) = Profile::new(s, units)
                && slot.as_ref().is_none_or(|(old, _)| outranks(s, old))
            {
                *slot = Some((s, p));
            }
        };
        for (r, row) in t.rows.iter().enumerate() {
            for c in &row.cells {
                if matches!(c.v_merge, VMergeRole::Continue) {
                    continue;
                }
                let x0 = row.origin.x + c.origin.x;
                let (Some(i0), Some(i1)) = (g.line_at(x0), g.line_at(x0 + c.size.width)) else {
                    continue;
                };
                let bottom = row.origin.y + c.size.height;
                let mut end = r + 1;
                while end < rows && t.rows[end].origin.y + SAME_LINE < bottom {
                    end += 1;
                }
                for i in i0..i1 {
                    put(&mut g.across[r * (lines - 1) + i], &c.borders.top);
                    put(&mut g.across[end * (lines - 1) + i], &c.borders.bottom);
                }
                for q in r..end {
                    put(&mut g.down[q * lines + i0], &c.borders.left);
                    put(&mut g.down[q * lines + i1], &c.borders.right);
                    for i in i0..i1 {
                        g.cells[q * (lines - 1) + i] = true;
                    }
                }
            }
        }
        Some(g)
    }

    fn rows(&self) -> usize {
        self.ys.len() - 1
    }

    /// The grid line at `x`.
    fn line_at(&self, x: f32) -> Option<usize> {
        let i = self.xs.partition_point(|&v| v < x - SAME_LINE);
        (i < self.xs.len() && (self.xs[i] - x).abs() <= SAME_LINE).then_some(i)
    }

    /// The horizontal segment right (`i`) of line `i` on boundary `b`.
    fn h(&self, b: usize, i: Option<usize>) -> Arm<'a, '_> {
        let w = self.xs.len() - 1;
        i.filter(|&i| i < w)
            .and_then(|i| self.across[b * w + i].as_ref())
    }

    /// The vertical segment on line `i` in row `r`.
    fn v(&self, r: Option<usize>, i: usize) -> Arm<'a, '_> {
        r.filter(|&r| r < self.rows())
            .and_then(|r| self.down[r * self.xs.len() + i].as_ref())
    }

    fn cell(&self, r: Option<usize>, i: Option<usize>) -> bool {
        let w = self.xs.len() - 1;
        match (r, i) {
            (Some(r), Some(i)) => r < self.rows() && i < w && self.cells[r * w + i],
            _ => false,
        }
    }

    /// The horizontal lines of boundary `b`.
    fn paint_across(&self, b: usize, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let above = b.checked_sub(1);
        let width = self.xs.len() - 1;
        let mut i = 0;
        while i < width {
            let Some((stroke, p)) = self.h(b, Some(i)) else {
                i += 1;
                continue;
            };
            let mut end = i + 1;
            while end < width && self.h(b, Some(end)).is_some_and(|(s, _)| s == stroke) {
                end += 1;
            }
            let n = p.count();
            for k in 0..n {
                let at = place(k, n);
                /* The row this line runs along, and the vertical line in
                it that the corner is made with. */
                let row = if at == Place::First { above } else { Some(b) };
                let cross = |x: usize| {
                    let (up, down) = (self.v(above, x), self.v(Some(b), x));
                    match at {
                        Place::First => up.or(down),
                        Place::Last => down.or(up),
                        Place::Middle => match (up, down) {
                            (Some(u), Some(d)) => Some(if u.1.total > d.1.total { u } else { d }),
                            _ => up.or(down),
                        },
                    }
                    .map(|(_, c)| c)
                };
                let side = |x: usize, interval: usize, far: bool| {
                    let ring = at != Place::Middle && self.cell(row, Some(interval));
                    f64::from(self.xs[x])
                        + cross(x).map_or(0.0, |c| corner(c, n, at, ring, far) - c.total / 2.0)
                };
                let mut from = side(i, i, false);
                for x in i + 1..end {
                    /* Inside the run: the lines of the two cells beside a
                    compound vertical line stop on either side of it. */
                    let parted = at != Place::Middle
                        && self.cell(row, Some(x - 1))
                        && self.cell(row, Some(x))
                        && self.v(row, x).is_some_and(|(_, c)| c.count() > 1);
                    if parted {
                        let to = side(x, x - 1, true);
                        p.emit_line(k, true, f64::from(self.ys[b]), (from, to), units, emit);
                        from = side(x, x, false);
                    }
                }
                let to = side(end, end - 1, true);
                p.emit_line(k, true, f64::from(self.ys[b]), (from, to), units, emit);
            }
            i = end;
        }
    }

    /// The vertical lines on grid line `i`.
    fn paint_down(&self, i: usize, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let before = i.checked_sub(1);
        let mut r = 0;
        while r < self.rows() {
            let Some((stroke, p)) = self.v(Some(r), i) else {
                r += 1;
                continue;
            };
            let mut end = r + 1;
            while end < self.rows() && self.v(Some(end), i).is_some_and(|(s, _)| s == stroke) {
                end += 1;
            }
            let n = p.count();
            for k in 0..n {
                let at = place(k, n);
                let column = if at == Place::First { before } else { Some(i) };
                let cross = |b: usize| {
                    let (left, right) = (self.h(b, before), self.h(b, Some(i)));
                    match at {
                        Place::First => left.or(right),
                        Place::Last => right.or(left),
                        Place::Middle => match (left, right) {
                            (Some(l), Some(r)) => Some(if l.1.total > r.1.total { l } else { r }),
                            _ => left.or(right),
                        },
                    }
                    .map(|(_, c)| c)
                };
                /* A horizontal line owns the junction: a line that is not
                part of a rectangle or of the grid stops at its edge. */
                let side = |b: usize, row: usize, far: bool| {
                    let y = f64::from(self.ys[b]);
                    let ring = at != Place::Middle && self.cell(Some(row), column);
                    match cross(b) {
                        None => y,
                        Some(c) => {
                            let meets = match at {
                                Place::Middle => n >= 3 && c.count() == 3,
                                _ => c.count() > 1,
                            };
                            if meets {
                                y + corner(c, n, at, ring, far)
                            } else if far {
                                y
                            } else {
                                y + c.total
                            }
                        }
                    }
                };
                let x = f64::from(self.xs[i]) - p.total / 2.0;
                let mut from = side(r, r, false);
                for b in r + 1..end {
                    let through = match at {
                        Place::Middle => cross(b).is_none_or(|c| n >= 3 && c.count() == 3),
                        /* The outer rectangle, or beside a merged cell. */
                        _ => {
                            !self.cell(Some(b - 1), column)
                                || !self.cell(Some(b), column)
                                || self.h(b, column).is_none()
                        }
                    };
                    if !through {
                        p.emit_line(k, false, x, (from, side(b, b - 1, true)), units, emit);
                        from = side(b, b, false);
                    }
                }
                let to = side(end, end - 1, true);
                p.emit_line(k, false, x, (from, to), units, emit);
            }
            r = end;
        }
    }
}

/// The pieces of a table whose cells stand apart: the frame, then the box
/// of every cell.
fn spaced_border_pieces(
    t: &TableBox,
    [x, y]: [f32; 2],
    units: BorderUnits,
    emit: &mut dyn FnMut(BorderPiece),
) {
    let half = |edge: &Option<BorderStroke>| border_room(edge, units.per_pt as f32) / 2.0;
    let outer = &t.outer_borders;
    let frame = [
        x,
        y + half(&outer.top),
        x + t.size.width,
        y + t.size.height - half(&outer.bottom),
    ];
    box_pieces(frame, outer, units, emit);
    for r in &t.rows {
        for c in &r.cells {
            if matches!(c.v_merge, VMergeRole::Continue) {
                continue;
            }
            let (at, size) = c.frame();
            let (x0, y0) = (x + r.origin.x + at.x, y + r.origin.y + at.y);
            let b = &c.borders;
            let lines = [
                x0 + half(&b.left),
                y0 + half(&b.top),
                x0 + size.width - half(&b.right),
                y0 + size.height - half(&b.bottom),
            ];
            box_pieces(lines, b, units, emit);
        }
    }
}

/// Paint every line of `t`, whose top-left corner is at `[x, y]`: the
/// vertical ones, then the horizontal ones over them.
pub fn table_border_pieces(
    t: &TableBox,
    [x, y]: [f32; 2],
    units: BorderUnits,
    emit: &mut dyn FnMut(BorderPiece),
) {
    if t.rows.first().is_some_and(|r| r.spaced) {
        return spaced_border_pieces(t, [x, y], units, emit);
    }
    let Some(mut grid) = Grid::new(t, units) else {
        return;
    };
    for v in &mut grid.xs {
        *v += x;
    }
    for v in &mut grid.ys {
        *v += y;
    }
    for i in 0..grid.xs.len() {
        grid.paint_down(i, units, emit);
    }
    for b in 0..grid.ys.len() {
        grid.paint_across(b, units, emit);
    }
}

#[cfg(test)]
#[path = "table_border_tests.rs"]
mod tests;
