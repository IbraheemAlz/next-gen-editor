//! Issue #1061 — the lines of turned text (`<w:textDirection>`) in the caret
//! geometry. Such a [`LineGeom`] has its coordinates in the space its cell is
//! laid out in ([`layout::TableCellBox::content_transform`]), where its letters
//! run along x like those of every other line, and [`LineTurn`] says how that
//! space lies on the page. So the one rule for a click, a word, a selection
//! holds for it, between two questions this file answers: where a point of the
//! page is on the line ([`LineGeom::local`]), and where a rectangle of the line
//! is on the page ([`LineGeom::on_page`]). [`LineGeom::cells`] are of the page.
//!
//! The arrow keys are the page's: in text that runs up, Up goes along the
//! line, Right to the next one. What Word does was not measured.

use super::*;
use layout::Transform;

/// How the space of a line lies on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineTurn {
    pub map: Transform,
    /// Which of the line's cells turns it, the innermost one that does.
    pub level: usize,
}

fn point(map: Transform, x: f32, y: f32) -> (f32, f32) {
    let to = map.apply(Point { x, y });
    (to.x, to.y)
}

impl LineGeom {
    /// The point `(x, y)` of the page in the line's own space.
    pub(crate) fn local(&self, x: f32, y: f32) -> (f32, f32) {
        match self.turn {
            None => (x, y),
            Some(turn) => point(turn.map.inverse(), x, y),
        }
    }

    /// `r`, a rectangle of the line's own space, on the page.
    pub(crate) fn on_page(&self, r: BridgeRect) -> BridgeRect {
        let Some(turn) = self.turn else {
            return r;
        };
        let [x0, y0, x1, y1] = turn.map.map_rect([r.x, r.y, r.x + r.w, r.y + r.h]);
        BridgeRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// What of the page a click on the line hits: `[x0, y0, x1, y1]`.
    fn hit_box(&self) -> [f32; 4] {
        let own = [
            self.hit_left,
            self.band_top,
            self.hit_left + self.hit_width,
            self.band_bottom,
        ];
        self.turn.map_or(own, |t| t.map.map_rect(own))
    }

    /// How deep on the page the line begins; turned text begins where its
    /// cell does.
    pub(crate) fn top(&self) -> f32 {
        match self.turn {
            None => self.y_top,
            Some(_) => self.hit_box()[1],
        }
    }

    pub(crate) fn bottom(&self) -> f32 {
        match self.turn {
            None => self.y_top + self.height,
            Some(_) => self.hit_box()[3],
        }
    }

    /// Its reach across the page, the cell it stands in and not its letters.
    pub(crate) fn across(&self) -> (f32, f32) {
        match self.turn {
            None => (self.hit_left, self.hit_left + self.hit_width),
            Some(_) => {
                let [x0, _, x1, _] = self.hit_box();
                (x0, x1)
            }
        }
    }

    /// How far the point `(x, y)` of the page is from the line, the way
    /// [`nearest_line`] compares: by the band, by the reach, by the line
    /// itself. `inside`: the point is in the cell that turns the line, whose
    /// lines are told apart in their own space.
    pub(crate) fn distance(&self, (x, y): (f32, f32), inside: bool) -> [f32; 3] {
        if self.turn.is_some() && !inside {
            let [x0, y0, x1, y1] = self.hit_box();
            return [interval_dist(y, y0, y1), interval_dist(x, x0, x1), 0.0];
        }
        let (x, y) = self.local(x, y);
        [
            band_y_dist(self, y),
            line_x_dist(self, x),
            line_y_dist(self, y),
        ]
    }

    /// Where along the line a caret arrives that comes from above or from
    /// below at `x` of the page.
    pub(crate) fn landing_x(&self, x: f32, from_above: bool) -> f32 {
        match self.turn {
            None => x,
            Some(_) => {
                let y = if from_above {
                    self.top()
                } else {
                    self.bottom()
                };
                self.local(x, y).0
            }
        }
    }

    /// Where a caret at `x` of this line's space is across the page.
    pub(crate) fn page_x(&self, x: f32) -> f32 {
        self.turn.map_or(x, |t| point(t.map, x, self.baseline).0)
    }

    /// Whether a step between the lines of `other` and this one stays in one
    /// space.
    pub(crate) fn shares_space_with(&self, other: &LineGeom) -> bool {
        self.turn == other.turn
    }

    fn turning_cell(&self) -> Option<&[BridgePathStep]> {
        let level = self.turn?.level;
        cell_step_index(self, level).map(|i| &self.path.steps[..=i])
    }
}

/// The lines collected in the space of a turned cell (`lines`, their inner
/// cells too) put on the page: `inside` maps the one onto the other, `level` is
/// the cell's place among [`LineGeom::cells`].
pub(crate) fn turn_lines(lines: &mut [LineGeom], inside: Transform, level: usize) {
    for line in lines {
        /* No page step goes by the cells inside turned text. */
        line.blanks.retain(|b| b.level <= level);
        for cell in line.cells.iter_mut().skip(level + 1) {
            let [x0, y0, x1, y1] = inside.map_rect([cell.x0, cell.y0, cell.x1, cell.y1]);
            *cell = HitRect { x0, y0, x1, y1 };
        }
        line.turn = Some(match line.turn {
            None => LineTurn { map: inside, level },
            Some(inner) => LineTurn {
                map: inner.map.then(inside),
                level: inner.level,
            },
        });
    }
}

/// The line beside `cur`, a line of turned text, in ITS space: the next one of
/// its cell above it (`back`) or below, else what a click just outside that
/// edge of the cell meets, at the caret's place `along` the line. `None` where
/// nothing else stands there.
pub(crate) fn line_beside<'a>(
    geom: &'a [LineGeom],
    cur: &LineGeom,
    along: f32,
    back: bool,
) -> Option<&'a LineGeom> {
    let cell = cur.turning_cell()?;
    let beyond = |l: &&LineGeom| match back {
        true => l.y_top + 0.5 < cur.y_top,
        false => l.y_top > cur.y_top + 0.5,
    };
    let next = geom
        .iter()
        .filter(|l| l.shares_space_with(cur) && l.path.steps.starts_with(cell))
        /* Issue #255 — no key goes to a line its cell has no room for. */
        .filter(|l| l.cut_by.is_none() && beyond(l))
        .min_by(|a, b| {
            let off = |l: &LineGeom| (l.y_top - cur.y_top).abs();
            off(a)
                .total_cmp(&off(b))
                .then_with(|| line_x_dist(a, along).total_cmp(&line_x_dist(b, along)))
        });
    if next.is_some() {
        return next;
    }
    let turn = cur.turn?;
    let edge = *cur.cells.get(turn.level)?;
    let (x, y) = point(turn.map, along, cur.baseline);
    /* Beside the cell, not past its corner: a line begins on the very edge of
    it, and the lower one is the next row's ([`HitRect::contains`]). */
    let x = x.min(edge.x1 - 0.5).max(edge.x0);
    let y = y.min(edge.y1 - 0.5).max(edge.y0);
    let [a, b, c, d, ..] = turn.map.0;
    let step = if back { -1.0 } else { 1.0 };
    /* The lines follow each other along the space's y axis: `(c, d)`. */
    let (dx, dy) = (c * step, d * step);
    debug_assert!(a * d - b * c > 0.0);
    let (x, y) = if dx.abs() > dy.abs() {
        (
            if dx > 0.0 {
                edge.x1 + 1.0
            } else {
                edge.x0 - 1.0
            },
            y,
        )
    } else {
        (
            x,
            if dy > 0.0 {
                edge.y1 + 1.0
            } else {
                edge.y0 - 1.0
            },
        )
    };
    nearest_line(geom, x, y).filter(|l| !l.path.steps.starts_with(cell))
}

/// The arrow `direction` in the space of a line that lies on the page as `turn`
/// says.
pub(crate) fn turned_arrow(turn: LineTurn, direction: MoveDirection) -> MoveDirection {
    let (x, y) = match direction {
        MoveDirection::Left => (-1.0, 0.0),
        MoveDirection::Right => (1.0, 0.0),
        MoveDirection::Up => (0.0, -1.0),
        MoveDirection::Down => (0.0, 1.0),
        other => return other,
    };
    let [a, b, c, d, ..] = turn.map.0;
    let (along, across) = (a * x + b * y, c * x + d * y);
    match along.abs() > across.abs() {
        true if along > 0.0 => MoveDirection::Right,
        true => MoveDirection::Left,
        false if across > 0.0 => MoveDirection::Down,
        false => MoveDirection::Up,
    }
}

impl Engine {
    /// `direction` as the caret's line reads it ([`turned_arrow`]).
    pub(crate) fn arrow_in_line(
        &self,
        caret: &BridgeLogicalPos,
        direction: MoveDirection,
    ) -> MoveDirection {
        let arrow = matches!(
            direction,
            MoveDirection::Left | MoveDirection::Right | MoveDirection::Up | MoveDirection::Down
        );
        let in_cell = |s: &BridgePathStep| matches!(s, BridgePathStep::Cell { .. });
        if !arrow || !caret.path.steps.iter().any(in_cell) {
            return direction;
        }
        let turn = self.geometry_at_caret(caret).ok().and_then(|geom| {
            caret_line(&geom, caret, self.caret_line_hint).and_then(|line| line.turn)
        });
        turn.map_or(direction, |turn| turned_arrow(turn, direction))
    }
}

#[cfg(test)]
#[path = "turned_lines_tests.rs"]
mod tests;
