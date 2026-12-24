//! Epic #555 row 40 — the columns of a page, as the caret's vertical keys
//! meet them.
//!
//! Text in newspaper columns runs down one column and on at the top of the
//! next. Lines of two columns stand at the same height, so a search by height
//! alone walked from one column into the other. Up and Down follow the text
//! (`vertical_walk`); a page step looks in the column under the caret.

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
    /// [`PageColumn::inset`], counted from the left edge of the page: the
    /// margins of a page can be the mirrored ones of the page in front.
    inset: f32,
    /// Issue #185 — of a line in a table beside the text.
    pub(super) beside: Option<BesideText>,
}

/// A table beside the text: which block of its page it is, and its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BesideText {
    block: usize,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl BesideText {
    /// `(x, y)` is where the text of the page begins.
    pub(super) fn of(page: &PageBox, block: usize, (x, y): (f32, f32)) -> Option<Self> {
        let here = page.decor.beside.iter().any(|t| t.block == block);
        let table = page.blocks.get(block).filter(|_| here)?;
        let (left, top) = (x + table.origin().x, y + table.origin().y);
        Some(Self {
            block,
            left,
            right: left + table.size().width,
            top,
            bottom: top + table.size().height,
        })
    }

    fn is_under(&self, x: f32) -> bool {
        x >= self.left && x < self.right
    }
}

/// The tables beside the text among the lines a vertical key looks at.
pub(super) struct TablesBeside(Vec<(usize, BesideText)>);

impl TablesBeside {
    pub(super) fn of(geom: &[LineGeom]) -> Self {
        let mut all: Vec<_> = geom
            .iter()
            .filter_map(|l| Some((l.column.page(), l.column.beside?)))
            .collect();
        all.dedup();
        Self(all)
    }

    /// Whether `line` is text at the side of one of them that is under `x`:
    /// the way goes through that table, not through this text.
    pub(super) fn part_from(&self, line: &LineGeom, x: f32) -> bool {
        let (top, bottom) = (line.top(), line.top() + line.height);
        line.column.beside.is_none()
            && self.0.iter().any(|(page, t)| {
                *page == line.column.page() && t.is_under(x) && top < t.bottom && t.top < bottom
            })
    }
}

impl LineColumn {
    pub(super) fn new(page: usize, column: PageColumn, content_x: f32) -> Self {
        Self {
            order: (page, column.order),
            left: content_x + column.band.x,
            right: content_x + column.band.right(),
            inset: content_x + column.inset,
            beside: None,
        }
    }

    /// Issue #185 — whether Up and Down go from a line of `from` to one of
    /// this column at `x`: out of the text into a table beside it only where
    /// `x` is over that table.
    pub(super) fn opens_at(&self, x: f32, from: &Self) -> bool {
        let same = (self.order.0, self.beside) == (from.order.0, from.beside);
        same || self.lies_under(x)
    }

    /// Whether a step at `x` can come down here: everywhere but in a table
    /// beside the text that is somewhere else.
    pub(super) fn lies_under(&self, x: f32) -> bool {
        self.beside.is_none_or(|t| t.is_under(x))
    }

    pub(super) fn page(&self) -> usize {
        self.order.0
    }

    /// The part of the page it is one column of.
    fn part(&self) -> (usize, usize) {
        (self.order.0, self.order.1.0)
    }

    /// `x` of the column `from`, as far from the leading edge in this one: a
    /// table cut between two columns or two pages has its cells at the same
    /// places of both.
    pub(super) fn carry(&self, x: f32, from: &Self) -> f32 {
        x + self.inset - from.inset
    }

    fn dist(&self, x: f32) -> f32 {
        (self.left - x).max(x - self.right).max(0.0)
    }
}

/// The columns under an x, of each part of a page the nearest one.
pub(super) struct ColumnsUnder {
    x: f32,
    nearest: BTreeMap<(usize, usize), LineColumn>,
}

impl ColumnsUnder {
    pub(super) fn new(x: f32, geom: &[LineGeom]) -> Self {
        let mut nearest: BTreeMap<(usize, usize), LineColumn> = BTreeMap::new();
        for line in geom {
            let c = line.column;
            nearest
                .entry(c.part())
                .and_modify(|best| {
                    if (c.dist(x), c.order) < (best.dist(x), best.order) {
                        *best = c;
                    }
                })
                .or_insert(c);
        }
        Self { x, nearest }
    }

    fn beside(&self, line: &LineGeom) -> LineColumn {
        let column = self.nearest.get(&line.column.part());
        column.copied().unwrap_or(line.column)
    }

    /// Whether `line` stands in one of them.
    pub(super) fn hold(&self, line: &LineGeom) -> bool {
        self.beside(line).order == line.column.order
    }

    /// The x, as far into the column of `line`.
    pub(super) fn x_in(&self, line: &LineGeom) -> f32 {
        line.column.carry(self.x, &self.beside(line))
    }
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
