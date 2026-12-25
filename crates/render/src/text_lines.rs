//! Issue #1213: the lines that belong to a text (under it, through it, the
//! leaders of its tabs) as filled rectangles.
//!
//! The letters stand on whole pixels of a screen, so these lines do too: as
//! thick under one line of text as under the next, and as far from its
//! letters. Whether there are whole pixels to stand on is known by the
//! [`BorderUnits`]; turned text has none, and there every number is taken as
//! it is. (The PDF has a painter of its own.)

use crate::scene::{DisplayCmd, Paint};
use engine::UnderlineStyle;
use kurbo::Rect;
use layout::{BorderUnits, TabLeaderKind, pattern_tile_bound};
use peniko::Color;

/// How thick a line under or through text is, in parts of the text's size.
const LINE_EM: f64 = 0.06;
/// How far under the letters' foot an underline begins.
pub(crate) const UNDER_EM: f64 = 0.1;
/// And the dots under hidden text that has an underline of its own: below it,
/// a double one too.
const UNDER_LINE_EM: f64 = 0.3;
/// How high over their foot the middle of a strike-through lies (half of a
/// small letter).
pub(crate) const THROUGH_EM: f64 = 0.25;

/// The lines of one run: where its letters stand, and their colour.
#[derive(Clone, Copy)]
pub(crate) struct TextLines<'a> {
    pub(crate) units: BorderUnits<'a>,
    /// [`BorderUnits::row`] of the letters' baseline.
    pub(crate) foot: f64,
    pub(crate) color: Color,
}

impl TextLines<'_> {
    fn fill(&self, cmds: &mut Vec<DisplayCmd>, x: (f64, f64), top: f64, height: f64) {
        if x.1 > x.0 {
            cmds.push(DisplayCmd::FillRect {
                rect: Rect::new(x.0, top, x.1, top + height),
                paint: Paint::solid(self.color),
            });
        }
    }

    /// The line through text of `px`, its middle `down` from the letters'
    /// foot.
    pub(crate) fn through(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        (x0, x1): (f64, f64),
        down: f64,
        px: f64,
    ) {
        let thick = self.units.thick(px * LINE_EM);
        let top = self.units.at(self.foot + down - thick / 2.0);
        self.fill(cmds, self.units.span(x0, x1), top, thick);
    }

    /// The line under text of `px`, `down` from the letters' foot.
    ///
    /// Everything is a multiple of its thickness `t`, so that it weighs as
    /// much as the letters: a double line leaves `t` free between its two,
    /// dots are `t` wide and `t` apart, dashes `4 t` and `4 t`. A wave is a
    /// row of short pieces, `t` higher and `t` lower in turn. The pattern
    /// counts from `origin`, where the first of the runs with this line began.
    ///
    /// Issue #422: a pattern has at most [`layout::MAX_PATTERN_TILES`]
    /// pieces. A span that needs more (a run stretched by a giant in-line
    /// picture) is one solid line, one without an end is none.
    pub(crate) fn under(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        style: UnderlineStyle,
        (x0, x1): (f64, f64),
        origin: f64,
        down: f64,
        px: f64,
    ) {
        let thick = self.units.thick(px * LINE_EM);
        let top = self.units.at(self.foot + down);
        if ![x0, x1, origin, top, thick].iter().all(|v| v.is_finite()) {
            return;
        }
        let (x0, x1) = self.units.span(x0, x1);
        /* A piece, from one to the next, and how far up and down in turn. */
        let (piece, pitch, sway) = match style {
            UnderlineStyle::None => return,
            UnderlineStyle::Single => return self.fill(cmds, (x0, x1), top, thick),
            UnderlineStyle::Double => {
                self.fill(cmds, (x0, x1), top, thick);
                return self.fill(cmds, (x0, x1), top + thick * 2.0, thick);
            }
            UnderlineStyle::Dotted => (thick, (thick * 2.0).max(2.0), 0.0),
            UnderlineStyle::Dashed => {
                let dash = (thick * 4.0).max(3.0);
                (dash, dash * 2.0, 0.0)
            }
            UnderlineStyle::Wavy => {
                let half = (thick * 2.0).max(2.0);
                (half, half, thick)
            }
        };
        /* The pieces before this run. */
        let origin = self.units.at(origin);
        let before = ((x0 - origin) / pitch).floor().max(0.0);
        let mut x = origin + before * pitch;
        let Some(bound) = pattern_tile_bound(x, x1, pitch) else {
            return self.fill(cmds, (x0, x1), top, thick);
        };
        let mut up = before % 2.0 == 0.0;
        for _ in 0..bound {
            if x >= x1 {
                break;
            }
            let sway = if up { -sway } else { sway };
            self.fill(cmds, (x.max(x0), (x + piece).min(x1)), top + sway, thick);
            up = !up;
            x += pitch;
        }
    }

    /// Issue #910 — the dots under hidden text that the screen shows, counted
    /// from `origin` as in [`Self::under`]. `underlined`: the text has a line of
    /// its own, and both can be seen.
    pub(crate) fn under_hidden(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        x: (f64, f64),
        origin: f64,
        underlined: bool,
        px: f64,
    ) {
        let down = if underlined { UNDER_LINE_EM } else { UNDER_EM };
        self.under(cmds, UnderlineStyle::Dotted, x, origin, px * down, px);
    }

    /// Issue #81: the leader of a tab that takes `x0..x1` in text of `px`.
    /// Dots and hyphens count from the left edge of the page, so that those of
    /// one entry of a contents list stand under those of the one before, as in
    /// Word; a little room keeps them off the letters beside them.
    pub(crate) fn leader(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        kind: TabLeaderKind,
        (x0, x1): (f64, f64),
        px: f64,
    ) {
        use TabLeaderKind as K;
        let px = px.max(1.0);
        let pad = px * 0.15;
        if !(x0.is_finite() && x1.is_finite()) {
            return;
        }
        let (lo, hi) = self.units.span(x0 + pad, x1 - pad);
        let dot = self.units.thick(px * 0.08);
        let at = |down: f64| self.units.at(self.foot + down);
        let (piece, pitch, top) = match kind {
            K::Dot => (dot, px * 0.33, self.foot - dot),
            K::MiddleDot => (dot, px * 0.33, at(px * -0.3)),
            K::Hyphen => (self.units.length(px * 0.25), px * 0.4, at(px * -0.28)),
            K::Underscore => return self.fill(cmds, (lo, hi), at(px * UNDER_EM), dot),
            K::Heavy => return self.fill(cmds, (lo, hi), at(px * UNDER_EM), dot * 2.0),
        };
        let mut pitch = self.units.length(pitch);
        if self.units.whole {
            pitch = pitch.max(piece + 1.0);
        }
        let mut x = (lo / pitch).ceil() * pitch;
        /* Issue #422: too many of them are one line, as under text. */
        let Some(bound) = pattern_tile_bound(x, hi, pitch) else {
            return self.fill(cmds, (lo, hi), top, dot);
        };
        for _ in 0..bound {
            if x + piece > hi {
                break;
            }
            self.fill(cmds, (x, x + piece), top, dot);
            x += pitch;
        }
    }
}
