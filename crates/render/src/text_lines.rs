//! Issue #1213: the leaders of tabs as filled rectangles. (What is drawn at
//! letters, under them and through them, is `layout::letter_paint`.)
//!
//! The letters stand on whole pixels of a screen, so these lines do too: as
//! thick in one line of text as in the next, and as far from its letters.
//! Whether there are whole pixels to stand on is known by the
//! [`BorderUnits`]; turned text has none, and there every number is taken as
//! it is. (The PDF has a painter of its own.)

use crate::scene::{DisplayCmd, Paint};
use kurbo::Rect;
use layout::letter_paint::UNDER_EM;
use layout::{BorderUnits, TabLeaderKind, pattern_tile_bound};
use peniko::Color;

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
