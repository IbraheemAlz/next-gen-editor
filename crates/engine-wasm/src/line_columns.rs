//! Epic #555 row 40 — the columns of a page, as the caret's vertical keys
//! meet them.
//!
//! Text in newspaper columns runs down one column and on at the top of the
//! next. Lines of two columns stand at the same height, so a search by height
//! alone walked from one column into the other. Up and Down follow the text:
//! the caret's own column first, the next one only at its end (not measured in
//! Word for the web). A page step looks in the column under the caret.

use super::*;
use core::cmp::Ordering;
use layout::PageColumn;
use std::collections::BTreeMap;

/// The column a laid-out line stands in. A header, a note and a text box are
/// one column each: the default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct LineColumn {
    /// The page, and [`PageColumn::order`] on it: compared, the order the
    /// text runs in.
    pub(super) order: (usize, (usize, usize)),
    /// Its left and right edges, absolute.
    pub(super) left: f32,
    pub(super) right: f32,
    /// [`PageColumn::inset`].
    inset: f32,
}

impl LineColumn {
    pub(super) fn new(page: usize, column: PageColumn, content_x: f32) -> Self {
        Self {
            order: (page, column.order),
            left: content_x + column.band.x,
            right: content_x + column.band.right(),
            inset: column.inset,
        }
    }

    pub(super) fn page(&self) -> usize {
        self.order.0
    }

    /// `x` of the column `from`, as far from the leading edge in this one.
    pub(super) fn carry(&self, x: f32, from: &Self) -> f32 {
        x + self.inset - from.inset
    }

    /// `x` from the leading edge of the first column of its section: a table
    /// cut between two columns has its cells at the same places of both.
    pub(super) fn edge_x(&self, x: f32) -> f32 {
        x - self.inset
    }

    fn dist(&self, x: f32) -> f32 {
        (self.left - x).max(x - self.right).max(0.0)
    }
}

/// Which lines stand in the column under `x`, of each part of a page the
/// nearest one.
pub(super) fn in_column_at(geom: &[LineGeom], x: f32) -> Vec<bool> {
    let part = |c: &LineColumn| (c.order.0, c.order.1.0);
    let mut nearest: BTreeMap<(usize, usize), LineColumn> = BTreeMap::new();
    for line in geom {
        let c = line.column;
        nearest
            .entry(part(&c))
            .and_modify(|best| {
                if (c.dist(x), c.order) < (best.dist(x), best.order) {
                    *best = c;
                }
            })
            .or_insert(c);
    }
    let here =
        |l: &LineGeom| nearest.get(&part(&l.column)).map(|c| c.order) == Some(l.column.order);
    geom.iter().map(here).collect()
}

/// The last line of the text behind the column `here` (`down`), or the first
/// one in front of it: where a page step goes when its own column has no line
/// left. `None` in the last (first) column. No key goes to a line that is cut
/// away (`cut_lines`, here and in [`next_line`]).
pub(super) fn end_of_flow<'a>(
    geom: &'a [LineGeom],
    here: &LineColumn,
    down: bool,
) -> Option<&'a LineGeom> {
    let by = |a: &&LineGeom, b: &&LineGeom| {
        let depth = a.top().partial_cmp(&b.top()).unwrap_or(Ordering::Equal);
        a.column.order.cmp(&b.column.order).then(depth)
    };
    let shown = geom.iter().filter(|l| l.cut_by.is_none());
    match down {
        true => shown.filter(|l| l.column.order > here.order).max_by(by),
        false => shown.filter(|l| l.column.order < here.order).min_by(by),
    }
}

/// Epic #555 (cursor memo §4) — the line an Up (`going_up`) / Down press
/// lands on from `cur` at the sticky x `ideal`: among the lines the probe can
/// reach ([`reachable_at_x`]) the next one above / below in the caret's own
/// column (by `y`, NOT by `geom` order — a table interleaves its cells in
/// document order, so cell(0,1) follows cell(0,0) although it sits beside
/// it), else the first (last) line of the column the text goes on in, at the
/// same distance from its leading edge; same-height candidates (a band cut by
/// a float) by distance to that x. Falls back to the unrestricted scan when
/// the caret's own line is not reachable at `ideal` (the reachability model
/// does not describe this layout).
pub(super) fn next_line<'a>(
    geom: &'a [LineGeom],
    cur: &LineGeom,
    ideal: f32,
    going_up: bool,
) -> Option<&'a LineGeom> {
    let here = cur.column;
    let x_in = |l: &LineGeom| l.column.carry(ideal, &here);
    let reachable = reachable_at_x(geom, x_in);
    let cur_reachable = geom
        .iter()
        .zip(&reachable)
        .any(|(l, r)| *r && std::ptr::eq(l, cur));
    /* Smaller is nearer, in this column and in the ones to come. */
    let depth = |l: &LineGeom| if going_up { -l.top() } else { l.top() };
    let beyond = |l: &LineGeom| {
        let ahead = match l.column.order.cmp(&here.order) {
            Ordering::Equal => depth(l) > depth(cur) + 0.5,
            Ordering::Less => going_up,
            Ordering::Greater => !going_up,
        };
        ahead && l.cut_by.is_none()
    };
    let nearer = |a: &LineGeom, b: &LineGeom| {
        let columns = match going_up {
            true => b.column.order.cmp(&a.column.order),
            false => a.column.order.cmp(&b.column.order),
        };
        columns.is_lt()
            || columns.is_eq()
                && if (depth(a) - depth(b)).abs() < 0.5 {
                    x_distance_to_line(a, x_in(a)) < x_distance_to_line(b, x_in(b))
                } else {
                    depth(a) < depth(b) - 0.5
                }
    };
    let mut best: Option<&LineGeom> = None;
    for (line, ok) in geom.iter().zip(&reachable) {
        if (cur_reachable && !*ok) || !beyond(line) {
            continue;
        }
        if best.is_none_or(|b| nearer(line, b)) {
            best = Some(line);
        }
    }
    best
}

/// [`next_line`], and the way out of a table when nothing is found from
/// inside one of its cells ([`table_exit_line`]). Issue #1061 — from a line of
/// turned text the step, and `ideal`, are of its own space
/// ([`turned_lines::line_beside`]).
pub(super) fn vertical_target<'a>(
    geom: &'a [LineGeom],
    cur: &LineGeom,
    ideal: f32,
    going_up: bool,
) -> Option<&'a LineGeom> {
    if cur.turn.is_some() {
        return turned_lines::line_beside(geom, cur, ideal, going_up);
    }
    next_line(geom, cur, ideal, going_up).or_else(|| table_exit_line(geom, cur, going_up))
}
