//! Issue #988 — the lines across a table cell (`<w:tl2br>`, `<w:tr2bl>`).
//!
//! One is a border line like any other, as long as the diagonal of the
//! cell's frame and drawn along it: [`CellDiagonal::pieces`] gives the
//! pieces of [`border_pieces`] in a system that begins at the line's left
//! end and is turned into it, so every line style works and both painters
//! draw the same. The frame cuts it off, which closes it into the corners.
//!
//! It says left and right of the page, in a right-to-left table too. A cell
//! merged over rows has one line through all of them, and one for each part
//! a page break cuts it into. Neither was measured in Word.

use crate::border_paint::{BorderEdge, BorderPiece, BorderSide, BorderUnits, border_pieces};
use crate::boxes::TableCellBox;
use engine::{BorderStroke, BorderStyle};

/// One line across a cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellDiagonal<'a> {
    stroke: &'a BorderStroke,
    /// The cell's frame `[x0, y0, x1, y1]`, where the line ends.
    pub clip: [f32; 4],
    /// Where the line begins, at the left side of the frame, and the unit
    /// vector it runs along (y downwards).
    pub origin: [f32; 2],
    pub axis: [f32; 2],
    length: f32,
}

impl CellDiagonal<'_> {
    /// The pieces of the line, along the x axis of its own system.
    pub fn pieces(&self, units: BorderUnits, emit: &mut dyn FnMut(BorderPiece)) {
        let edge = BorderEdge {
            stroke: self.stroke,
            side: BorderSide::Top,
            line: [0.0, 0.0, self.length, 0.0],
            meets: [None, None],
        };
        border_pieces(edge, units.turned(), emit);
    }
}

impl TableCellBox {
    /// The lines across the cell when its row begins at `row`.
    pub fn diagonals(&self, row: [f32; 2]) -> impl Iterator<Item = CellDiagonal<'_>> {
        let (at, size) = self.frame();
        let (x0, y0) = (row[0] + at.x, row[1] + at.y);
        let (x1, y1) = (x0 + size.width, y0 + size.height);
        let length = size.width.hypot(size.height);
        let (across, down) = (size.width / length, size.height / length);
        let lines = [
            (&self.borders.tl2br, [x0, y0], [across, down]),
            (&self.borders.tr2bl, [x0, y1], [across, -down]),
        ];
        lines.into_iter().filter_map(move |(stroke, origin, axis)| {
            let stroke = stroke.as_ref()?;
            let drawn = stroke.style != BorderStyle::None && length > 0.0 && length.is_finite();
            drawn.then_some(CellDiagonal {
                stroke,
                clip: [x0, y0, x1, y1],
                origin,
                axis,
                length,
            })
        })
    }
}
