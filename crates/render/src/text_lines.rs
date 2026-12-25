//! Issue #1213: the leaders of tabs and the dots under hidden text as filled
//! rectangles. (What is drawn at letters, under them and through them, is
//! `layout::letter_paint`.)
//!
//! The letters stand on whole pixels of a screen, so these lines do too: as
//! thick in one line of text as in the next, and as far from its letters.
//! Whether there are whole pixels to stand on is known by the
//! [`BorderUnits`]; turned text has none, and there every number is taken as
//! it is. (The PDF has a painter of its own.)

use crate::scene::{DisplayCmd, Paint};
use kurbo::Rect;
use layout::letter_paint::{LINE_EM, UNDER_EM};
use layout::{BorderUnits, TabFill, TabLeaderKind, pattern_tile_bound};
use peniko::Color;

/// How far under the letters' foot the dots under hidden text begin that has an
/// underline of its own: below that, a double one too.
const UNDER_LINE_EM: f64 = 0.3;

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

    /// Issue #910 — the dots under hidden text of `px` that the screen shows, as
    /// wide as a line under text is thick and as far apart. They count from
    /// `origin`, where the first of the hidden runs beside each other began.
    /// `underlined`: the text has a line of its own, and both can be seen.
    pub(crate) fn under_hidden(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        (x0, x1): (f64, f64),
        origin: f64,
        underlined: bool,
        px: f64,
    ) {
        let down = if underlined { UNDER_LINE_EM } else { UNDER_EM };
        let dot = self.units.thick(px * LINE_EM);
        let top = self.units.at(self.foot + px * down);
        if ![x0, x1, origin, top, dot].iter().all(|v| v.is_finite()) {
            return;
        }
        let (x0, x1) = self.units.span(x0, x1);
        let (origin, pitch) = (self.units.at(origin), (dot * 2.0).max(2.0));
        let mut x = origin + ((x0 - origin) / pitch).floor().max(0.0) * pitch;
        /* Issue #422: too many of them are one line. */
        let Some(bound) = pattern_tile_bound(x, x1, pitch) else {
            return self.fill(cmds, (x0, x1), top, dot);
        };
        for _ in 0..bound {
            if x >= x1 {
                break;
            }
            self.fill(cmds, (x.max(x0), (x + dot).min(x1)), top, dot);
            x += pitch;
        }
    }

    /// Issue #81: the leader of a tab that takes `x0..x1` in text of `px`.
    /// Dots and hyphens count from the left edge of the page, so that those of
    /// one entry of a contents list stand under those of the one before, as in
    /// Word; a little room keeps them off the letters beside them. They stand as
    /// far apart as the font sets them (#1488), to the next whole pixel.
    pub(crate) fn leader(
        &self,
        cmds: &mut Vec<DisplayCmd>,
        fill: TabFill,
        (x0, x1): (f64, f64),
        px: f64,
    ) {
        use TabLeaderKind as K;
        let px = px.max(1.0);
        let apart = |em: f64| fill.pitch(px).unwrap_or(px * em);
        let pad = px * 0.15;
        if !(x0.is_finite() && x1.is_finite()) {
            return;
        }
        let (lo, hi) = self.units.span(x0 + pad, x1 - pad);
        let dot = self.units.thick(px * 0.08);
        let at = |down: f64| self.units.at(self.foot + down);
        let (piece, pitch, top) = match fill.kind {
            K::Dot => (dot, apart(0.33), self.foot - dot),
            K::MiddleDot => (dot, apart(0.33), at(px * -0.3)),
            K::Hyphen => (self.units.length(px * 0.25), apart(0.4), at(px * -0.28)),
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
