//! Issue #1077 — where the text goes on behind a "Text Wrapping" break
//! (`<w:br w:clear>`): below the floating objects beside the line it ends.
//!
//! Measured in Word for the web (24 December 2026, `nge-49`): the next line
//! starts exactly at the lower edge of the object on the side the break
//! names, of the deeper one for `all`, and stays beside what stands on the
//! other side. Without an object there it is an ordinary line break.
//!
//! Not measured, from ECMA-376 §17.18.3: a break in a line that no object
//! cuts is an ordinary one; behind `all` comes the next line that nothing
//! cuts, so an object that starts a little lower counts too; and in a line
//! that an object in the middle cuts in two, `left` leads from the first part
//! to the second.

use crate::boxes::LineSegment;
use crate::wrap::WrapCutout;
use engine::BreakClear;

/// The line a clearing break ended: which sides it clears and the part of the
/// line the text stood in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cleared {
    pub clear: BreakClear,
    pub part: LineSegment,
}

impl Cleared {
    /// Where the next line starts, whose top is `y` by itself and which is
    /// about `height` high. `rtl`: the paragraph's lines begin at the right.
    pub(crate) fn next_line(self, cuts: &[WrapCutout], rtl: bool, mut y: f32, height: f32) -> f32 {
        let LineSegment { x0, x1 } = self.part;
        let counts = |c: &&WrapCutout| match (self.clear, rtl) {
            (BreakClear::All, _) => true,
            (BreakClear::Leading, false) | (BreakClear::Trailing, true) => c.x0 <= x0,
            (BreakClear::Leading, true) | (BreakClear::Trailing, false) => c.x1 >= x1,
        };
        /* Every round goes to the edge of another object. */
        while let Some(edge) = cuts
            .iter()
            .filter(|c| counts(c) && c.intersects_band(y, y + height))
            .map(|c| c.y1)
            .max_by(f32::total_cmp)
            && edge > y
        {
            y = edge;
        }
        y
    }
}

#[cfg(test)]
#[path = "clear_break_tests.rs"]
mod tests;
