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
use engine::{BorderLine, BorderStroke, CellBorders, VMergeRole};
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
        self.beside += grows;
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
            if self.exact_height && lead > 0.0 && c.turn.is_none() {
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

/// Between which heights a line inside `cell` of row `r` is seen, the table's
/// top standing at `y`: the lines above and below the cell are painted over
/// what it holds, and they cover whole units where the room they have in the
/// layout is not rounded. The box around a cell's first paragraph lost its top
/// line there.
pub fn seen_in_cell(
    t: &TableBox,
    r: usize,
    cell: &TableCellBox,
    y: f32,
    units: BorderUnits,
) -> [f64; 2] {
    let mut seen = [f64::NEG_INFINITY, f64::INFINITY];
    let (Some(row), None) = (t.rows.get(r), &cell.turn) else {
        return seen;
    };
    let room = |edge: &Option<BorderStroke>| border_room(edge, units.per_pt as f32);
    let painted = |edge: &Option<BorderStroke>| {
        let width = edge.as_ref().map(|s| border_thickness(s, units));
        width.filter(|w| *w > 0.0)
    };
    let edges = &cell.borders;
    if row.spaced {
        /* Lines of its own, inside its box. */
        let (at, size) = cell.frame();
        let top = y + row.origin.y + at.y;
        if let Some(w) = painted(&edges.top) {
            seen[0] = units.start(f64::from(top + room(&edges.top) / 2.0), w) + w;
        }
        if let Some(w) = painted(&edges.bottom) {
            let centre = top + size.height - room(&edges.bottom) / 2.0;
            seen[1] = units.start(f64::from(centre), w);
        }
        return seen;
    }
    /* The thickest line above the row, of which it has the room: one that its
    own cells name, else one of the cells above. */
    let line = row.border_above;
    if line > 0.0 {
        let thickest = |c: &&TableCellBox| room(&c.borders.top) + SAME_LINE > line;
        let own = row.cells.iter().find(thickest);
        let width = own.and_then(|c| painted(&c.borders.top));
        let width = width.unwrap_or_else(|| units.thick(f64::from(line)));
        seen[0] = units.at(f64::from(y + row.origin.y)) + width;
    }
    let bottom = row.origin.y + cell.size.height;
    let next = t.rows[r + 1..]
        .iter()
        .find(|n| n.origin.y + SAME_LINE > bottom);
    let (line, at) = match next {
        Some(n) => (n.border_above, n.origin.y),
        None => t.rows.last().map_or((0.0, bottom), |l| {
            (l.closing(), l.origin.y + l.size.height - l.closing())
        }),
    };
    if line > 0.0 {
        seen[1] = units.at(f64::from(y + at));
    }
    seen
}

/// Two positions closer than this (layout units) are one grid line.
const SAME_LINE: f32 = 0.05;

/// The strokes a table draws, with what they cover across their line. Each
/// is kept once, or as often as it comes back after [`Strokes::RECENT`]
/// others.
struct Strokes<'a>(Vec<(&'a BorderStroke, Profile)>);

impl<'a> Strokes<'a> {
    const RECENT: usize = 16;

    /// The place of `edge` in the list; `None` when it draws nothing.
    fn index(&mut self, edge: &'a Option<BorderStroke>, units: BorderUnits) -> Option<u32> {
        let s = edge.as_ref()?;
        let known = self.0.iter().rev().take(Self::RECENT);
        let at = match known.into_iter().position(|(old, _)| *old == s) {
            Some(back) => self.0.len() - 1 - back,
            None => {
                self.0.push((s, Profile::new(s, units)?));
                self.0.len() - 1
            }
        };
        u32::try_from(at).ok()
    }

    fn at(&self, i: u32) -> &(&'a BorderStroke, Profile) {
        &self.0[i as usize]
    }

    fn same(&self, a: u32, b: u32) -> bool {
        a == b || self.at(a).0 == self.at(b).0
    }

    /// Is `new` drawn where an earlier cell names `old`?
    fn outranks(&self, new: u32, old: u32) -> bool {
        new != old && outranks(self.at(new).0, self.at(old).0)
    }
}

/// A horizontal line over the grid intervals `from..to`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    from: u32,
    to: u32,
    stroke: u32,
}

/// The lines of one table, on its grid: `xs` / `ys` are where the vertical
/// lines are centred and where the horizontal strips begin. Only what is
/// there is kept (issue #1020): a row of a thousand cells above ten thousand
/// rows of one cell has eleven thousand lines, not ten million places for
/// one.
struct Grid<'a> {
    xs: Vec<f32>,
    ys: Vec<f32>,
    strokes: Strokes<'a>,
    /// The horizontal lines on each boundary, from left to right.
    across: Vec<Vec<Span>>,
    /// The vertical lines in each row, `(grid line, stroke)` from left to
    /// right.
    down: Vec<Vec<(u32, u32)>>,
    /// The intervals `from..to` with a cell in each row, from left to right.
    cells: Vec<Vec<(u32, u32)>>,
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

/// One line on every stretch of a boundary: of the `named` ones, in reading
/// order, the one that outranks the others there.
fn settle(named: Vec<Span>, strokes: &Strokes<'_>) -> Vec<Span> {
    if named.windows(2).all(|w| w[0].to <= w[1].from) {
        return named;
    }
    let mut cuts: Vec<u32> = named.iter().flat_map(|s| [s.from, s.to]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut order: Vec<usize> = (0..named.len()).collect();
    engine::sort::by_key(&mut order, |&i| named[i].from);
    let mut coming = order.into_iter().peekable();
    /* What covers the stretch, in reading order. */
    let mut here: Vec<usize> = Vec::new();
    let mut out: Vec<Span> = Vec::new();
    for w in cuts.windows(2) {
        let (from, to) = (w[0], w[1]);
        here.retain(|&i| named[i].to > from);
        while let Some(i) = coming.next_if(|&i| named[i].from == from) {
            here.insert(here.partition_point(|&j| j < i), i);
        }
        let best = here
            .iter()
            .map(|&i| named[i].stroke)
            .reduce(|old, new| if strokes.outranks(new, old) { new } else { old });
        let Some(stroke) = best else { continue };
        match out.last_mut() {
            Some(last) if last.to == from && last.stroke == stroke => last.to = to,
            _ => out.push(Span { from, to, stroke }),
        }
    }
    out
}

impl<'a> Grid<'a> {
    fn new(t: &'a TableBox, units: BorderUnits) -> Option<Grid<'a>> {
        let mut strokes = Strokes(Vec::new());
        /* The lines the cells name, in reading order: of the horizontal ones
        those above the boundary come first. */
        let rows = t.rows.len();
        let mut across: Vec<Vec<Span>> = vec![Vec::new(); rows + 1];
        let mut down: Vec<Vec<(u32, u32)>> = vec![Vec::new(); rows];
        let mut cells: Vec<Vec<(u32, u32)>> = vec![Vec::new(); rows];
        let shown = |r: &'a TableRowBox| {
            r.cells
                .iter()
                .filter(|c| !matches!(c.v_merge, VMergeRole::Continue))
        };
        let lined = |c: &TableCellBox| {
            let b = &c.borders;
            [&b.top, &b.left, &b.bottom, &b.right]
                .into_iter()
                .flatten()
                .any(|s| s.style.line() != BorderLine::None)
        };
        if !t.rows.iter().any(|r| shown(r).any(lined)) {
            return None;
        }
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
        engine::sort::by(&mut xs, f32::total_cmp);
        xs.dedup_by(|b, a| *b - *a < SAME_LINE);
        let mut ys: Vec<f32> = t.rows.iter().map(|r| r.origin.y).collect();
        let last = t.rows.last()?;
        ys.push(last.origin.y + last.size.height - last.closing());
        /* The grid line at `x`. */
        let line_at = |x: f32| {
            let i = xs.partition_point(|&v| v < x - SAME_LINE);
            let hit = xs.get(i).is_some_and(|v| (v - x).abs() <= SAME_LINE);
            u32::try_from(i).ok().filter(|_| hit)
        };
        for (r, row) in t.rows.iter().enumerate() {
            for c in shown(row) {
                let x0 = row.origin.x + c.origin.x;
                let (Some(from), Some(to)) = (line_at(x0), line_at(x0 + c.size.width)) else {
                    continue;
                };
                let bottom = row.origin.y + c.size.height;
                let mut end = r + 1;
                while end < rows && t.rows[end].origin.y + SAME_LINE < bottom {
                    end += 1;
                }
                if from < to {
                    for (b, edge) in [(r, &c.borders.top), (end, &c.borders.bottom)] {
                        if let Some(stroke) = strokes.index(edge, units) {
                            across[b].push(Span { from, to, stroke });
                        }
                    }
                }
                let sides = [(from, &c.borders.left), (to, &c.borders.right)]
                    .map(|(at, edge)| Some((at, strokes.index(edge, units)?)));
                for q in r..end {
                    down[q].extend(sides.into_iter().flatten());
                    if from < to {
                        cells[q].push((from, to));
                    }
                }
            }
        }
        for line in &mut across {
            *line = settle(std::mem::take(line), &strokes);
        }
        for row in &mut down {
            engine::sort::by_key(row, |(at, _)| *at);
            row.dedup_by(|(b, new), (a, old)| {
                if a == b && strokes.outranks(*new, *old) {
                    *old = *new;
                }
                a == b
            });
        }
        for row in &mut cells {
            row.sort_unstable();
            row.dedup_by(|b, a| {
                let touches = b.0 <= a.1;
                if touches {
                    a.1 = a.1.max(b.1);
                }
                touches
            });
        }
        Some(Grid {
            xs,
            ys,
            strokes,
            across,
            down,
            cells,
        })
    }

    fn rows(&self) -> usize {
        self.down.len()
    }

    /// The horizontal segment right (`i`) of line `i` on boundary `b`.
    fn h(&self, b: usize, i: Option<usize>) -> Arm<'a, '_> {
        let (line, i) = (&self.across[b], i? as u32);
        let s = line.get(line.partition_point(|s| s.to <= i))?;
        (s.from <= i).then(|| self.strokes.at(s.stroke))
    }

    /// The vertical segment on line `i` in row `r`.
    fn v(&self, r: Option<usize>, i: usize) -> Arm<'a, '_> {
        let row = self.down.get(r?)?;
        let k = row.binary_search_by_key(&(i as u32), |(at, _)| *at).ok()?;
        Some(self.strokes.at(row[k].1))
    }

    fn cell(&self, r: Option<usize>, i: Option<usize>) -> bool {
        let (Some(row), Some(i)) = (r.and_then(|r| self.cells.get(r)), i) else {
            return false;
        };
        let i = i as u32;
        row.get(row.partition_point(|c| c.1 <= i))
            .is_some_and(|c| c.0 <= i)
    }

    /// The horizontal lines of boundary `b`.
    fn paint_across(&self, b: usize, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let above = b.checked_sub(1);
        let top = units.at(f64::from(self.ys[b]));
        let line = &self.across[b];
        let mut at_span = 0;
        while let Some(first) = line.get(at_span) {
            let (_, p) = self.strokes.at(first.stroke);
            let mut end = first.to;
            at_span += 1;
            while let Some(s) = line
                .get(at_span)
                .filter(|s| s.from == end && self.strokes.same(first.stroke, s.stroke))
            {
                end = s.to;
                at_span += 1;
            }
            let (i, end) = (first.from as usize, end as usize);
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
                    let line = f64::from(self.xs[x]);
                    match cross(x) {
                        None => units.at(line),
                        Some(c) => units.start(line, c.total) + corner(c, n, at, ring, far),
                    }
                };
                let mut from = side(i, i, false);
                /* Inside the run: the lines of the two cells beside a
                compound vertical line stop on either side of it. */
                let lines = row.and_then(|r| self.down.get(r)).map_or(&[][..], |v| {
                    let after = v.partition_point(|(x, _)| *x as usize <= i);
                    &v[after..v.partition_point(|(x, _)| (*x as usize) < end)]
                });
                for &(x, stroke) in lines {
                    let x = x as usize;
                    let parted = at != Place::Middle
                        && self.cell(row, Some(x - 1))
                        && self.cell(row, Some(x))
                        && self.strokes.at(stroke).1.count() > 1;
                    if parted {
                        let to = side(x, x - 1, true);
                        p.emit_line(k, true, top, (from, to), units, emit);
                        from = side(x, x, false);
                    }
                }
                let to = side(end, end - 1, true);
                p.emit_line(k, true, top, (from, to), units, emit);
            }
        }
    }

    /// The vertical lines, one grid line after the other.
    fn paint_down(&self, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let mut all: Vec<(u32, usize, u32)> = (0..self.rows())
            .flat_map(|r| self.down[r].iter().map(move |&(x, stroke)| (x, r, stroke)))
            .collect();
        all.sort_unstable();
        let runs = all.chunk_by(|&(x, r, a), &(next_x, next_r, b)| {
            next_x == x && next_r == r + 1 && self.strokes.same(a, b)
        });
        for run in runs {
            let ((i, r, stroke), end) = (run[0], run[0].1 + run.len());
            let i = i as usize;
            let before = i.checked_sub(1);
            let (_, p) = self.strokes.at(stroke);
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
                    let y = units.at(f64::from(self.ys[b]));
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
                let x = units.start(f64::from(self.xs[i]), p.total);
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
    grid.paint_down(units, emit);
    for b in 0..grid.ys.len() {
        grid.paint_across(b, units, emit);
    }
}

#[cfg(test)]
#[path = "table_border_tests.rs"]
mod tests;
