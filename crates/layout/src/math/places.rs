//! Issue #898 — the places of a set formula: where a caret stands in it, which
//! place a click means, and what a selected part covers.
//!
//! The setter notes for every row of the formula (a line, an argument) where
//! its items begin, in the count of the editor (`engine::math_edit::MathPos`):
//! a character each, an object. A row is named by its node.

use super::MathBox;
use engine::math::{MathFormula, MathKind};

/// A caret in a set formula: `x` from the left edge of the box, the baseline
/// `y` down from the formula's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathPlace {
    pub x: f32,
    pub y: f32,
    pub ascent: f32,
    pub descent: f32,
}

/// The items of a row, or of the part of it between two alignment marks.
#[derive(Debug, Clone, PartialEq)]
pub struct MathRow {
    /// The node of the line or the argument.
    pub node: u32,
    y: f32,
    ascent: f32,
    descent: f32,
    px_size: f32,
    /// Where items begin, in their order; the last one is the row's end.
    stops: Vec<(u32, f32)>,
}

impl MathRow {
    pub(super) fn new(node: usize, px_size: f32) -> Self {
        Self {
            node: node as u32,
            y: 0.0,
            ascent: 0.75 * px_size,
            descent: 0.25 * px_size,
            px_size,
            stops: Vec::new(),
        }
    }

    pub(super) fn stop(&mut self, item: u32, x: f32) {
        self.stops.push((item, x));
    }

    pub(super) fn reach(&mut self, ascent: f32, descent: f32) {
        self.ascent = self.ascent.max(ascent);
        self.descent = self.descent.max(descent);
    }

    pub(super) fn shift(&mut self, x: f32, y: f32) {
        self.y += y;
        for stop in &mut self.stops {
            stop.1 += x;
        }
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.stops.capacity() * std::mem::size_of::<(u32, f32)>()
    }

    fn span(&self) -> (f32, f32) {
        self.stops
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &(_, x)| (a.min(x), b.max(x)))
    }

    /// How far (`x`, `y`) is from it.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (left, right) = self.span();
        let beside = (left - x).max(x - right).max(0.0);
        let (top, bottom) = (self.y - self.ascent, self.y + self.descent);
        let away = (top - y).max(y - bottom).max(0.0);
        beside + away
    }
}

impl MathBox {
    fn parts(&self, node: usize) -> impl Iterator<Item = &MathRow> {
        self.rows.iter().filter(move |r| r.node as usize == node)
    }

    /// The caret in front of item `item` of the row at `node`.
    pub fn place(&self, node: usize, item: u32) -> Option<MathPlace> {
        let (row, x) = self
            .parts(node)
            .flat_map(|r| r.stops.iter().map(move |s| (r, s)))
            .filter(|(_, (i, _))| *i <= item)
            .max_by_key(|(_, (i, _))| *i)
            .map(|(row, (_, x))| (row, *x))?;
        Some(MathPlace {
            x,
            y: row.y,
            ascent: 0.75 * row.px_size,
            descent: 0.25 * row.px_size,
        })
    }

    /// What the items `items` of the row at `node` cover: left, top, width
    /// and height, from the box's left edge and its baseline.
    pub fn covered(&self, node: usize, items: std::ops::Range<u32>) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        for row in self.parts(node) {
            let inside = |x: &&(u32, f32)| (items.start..=items.end).contains(&x.0);
            let (left, right) = row
                .stops
                .iter()
                .filter(inside)
                .fold((f32::MAX, f32::MIN), |(a, b), &(_, x)| (a.min(x), b.max(x)));
            if left < right {
                let height = row.ascent + row.descent;
                out.push([left, row.y - row.ascent, right - left, height]);
            }
        }
        out
    }

    /// The nearest item of the row at `node` to `x`.
    pub fn nearest_in(&self, node: usize, x: f32) -> Option<u32> {
        self.parts(node)
            .flat_map(|r| &r.stops)
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|s| s.0)
    }

    /// The place a click at (`x`, `y`) means: a row and an item. A click on an
    /// object goes into the nearest of its arguments, one on its edge (a
    /// bracket, the sign of a root) stays beside it.
    pub fn place_at(&self, formula: &MathFormula, x: f32, y: f32) -> Option<(usize, u32)> {
        let nearest = |nodes: &mut dyn Iterator<Item = usize>| -> Option<usize> {
            let mut best: Option<(f32, usize)> = None;
            for node in nodes {
                for row in self.parts(node) {
                    let away = row.distance(x, y);
                    if best.is_none_or(|(b, _)| away < b) {
                        best = Some((away, node));
                    }
                }
            }
            best.map(|b| b.1)
        };
        let mut row = nearest(&mut formula.lines())?;
        loop {
            let item = self.nearest_in(row, x)?;
            /* The object under the point: the item it lies in. */
            let under = self
                .parts(row)
                .flat_map(|r| r.stops.windows(2))
                .find(|w| w[0].1 <= x && x < w[1].1)
                .map(|w| w[0].0);
            let Some(object) = under.and_then(|u| object_at(formula, row, u)) else {
                return Some((row, item));
            };
            let mut slots = slots_of(formula, object).into_iter();
            let Some(slot) = nearest(&mut slots) else {
                return Some((row, item));
            };
            let edges = slots_of(formula, object)
                .into_iter()
                .flat_map(|s| self.parts(s))
                .map(MathRow::span)
                .fold((f32::MAX, f32::MIN), |(a, b), (l, r)| (a.min(l), b.max(r)));
            let slack = 0.15 * self.parts(slot).next().map_or(0.0, |r| r.px_size);
            if x < edges.0 - slack || x > edges.1 + slack {
                return Some((row, item));
            }
            row = slot;
        }
    }
}

/// The object that is item `item` of the row at `row`.
fn object_at(formula: &MathFormula, row: usize, item: u32) -> Option<usize> {
    let mut next = 0;
    for child in formula.children(row) {
        let MathKind::Run(run) = &formula.node(child).kind else {
            if next == item {
                return Some(child);
            }
            next += 1;
            continue;
        };
        next += run.text.chars().count().max(1) as u32;
        if next > item {
            return None;
        }
    }
    None
}

/// The arguments of an object; a matrix has them in its rows.
fn slots_of(formula: &MathFormula, object: usize) -> Vec<usize> {
    formula
        .children(object)
        .flat_map(|c| match formula.node(c).kind {
            MathKind::MatrixRow => formula.children(c).collect(),
            _ => vec![c],
        })
        .collect()
}
