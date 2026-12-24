//! Issue #255 — text a table cell has no room for.
//!
//! A row of an exact height does not grow with its text; every painter cuts it
//! where the cell ends (`layout::TableRowBox::clips`). The lines behind the cut
//! are laid out all the same, at depths where the next row or paragraph stands,
//! so a click or an arrow key meant for those found the text nobody sees.
//!
//! No click, no Up / Down and no page step goes to a line that is cut away.
//! Left, Right and typing walk on through its text, which is the way to it, and
//! the caret stays in sight: it stands at the end of the last line that shows
//! ([`shown`]; not measured in Word for the web).

use super::*;

/// The cell that the first `cell` steps of their paths name cuts `lines`, all
/// that stand in it, at the depth `limit`; it is the `level`-th of the cells
/// around them ([`LineGeom::cells`]). A line with more than half of it behind
/// the cut is cut away, never the first one: every cell has a place for the
/// caret. All of it in the space the cell is laid out in: turned text (#1061)
/// is cut first and put on the page then, a cell in it that is turned too is
/// cut as the box it fills.
pub(super) fn cut(lines: &mut [LineGeom], cell: usize, level: usize, limit: f32) {
    let top = lines.iter().map(|l| l.top()).fold(f32::INFINITY, f32::min);
    for line in lines {
        let (from, to) = (line.top(), line.bottom());
        if from > top + 0.5 && (from + to) / 2.0 > limit {
            line.cut_by = Some(cell);
        }
        if line.turn.is_none() {
            line.band_bottom = line.band_bottom.min(limit).max(line.band_top);
        }
        for inner in line.cells.iter_mut().skip(level + 1) {
            inner.y1 = inner.y1.min(limit);
        }
    }
}

/// The line a caret on `line`, one of `geom`, is drawn on: `line`, or where
/// that is cut away the last one in front of it that its cell shows.
pub(super) fn shown<'a>(geom: &'a [LineGeom], line: &'a LineGeom) -> &'a LineGeom {
    let Some(cell) = line.cut_by.and_then(|steps| line.path.steps.get(..steps)) else {
        return line;
    };
    let at = geom.iter().position(|l| core::ptr::eq(l, line));
    let shows = |l: &&LineGeom| l.cut_by.is_none() && l.path.steps.starts_with(cell);
    let (before, behind) = geom.split_at(at.unwrap_or(0));
    let last = before.iter().rev().find(shows);
    last.or_else(|| behind.iter().find(shows)).unwrap_or(line)
}

/// The byte of `line`, the one [`caret_line`] gives for `pos`, that the caret
/// is drawn at.
pub(super) fn drawn_at(line: &LineGeom, pos: &BridgeLogicalPos) -> u32 {
    match line.path == pos.path {
        true => pos.offset.clamp(line.start_byte, line.end_byte),
        false => line.end_byte,
    }
}
