//! Issue #1061 — a cell whose text is turned (`<w:textDirection>`), and a line
//! pressed into the width of its cell (`<w:tcFitText/>`).
//!
//! The content of a turned cell is laid out in a space of its own: `x` runs
//! along the letters, `y` from line to line. [`TableCellBox::content_transform`]
//! maps it onto the page. Whoever walks the content of cells asks it, or the
//! box's other methods here, and never adds a padding to an origin by hand; for
//! an upright cell they answer what that sum is.

use engine::TextTurn;

use crate::boxes::{LayoutBlock, LineBox, Point, TableCellBox, TableRowBox, stacked_height};
use crate::vector::Transform;

/// How the content of a turned cell lies in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellTurn {
    pub way: TextTurn,
    /// How long its lines may be: the height between the cell's margins.
    pub length: f32,
}

impl TableCellBox {
    /// The width between the cell's margins.
    pub fn inner_width(&self) -> f32 {
        (self.size.width - self.padding_left - self.padding_right).max(0.0)
    }

    /// The height its content takes between its margins; a turned cell's is
    /// the length its lines were given.
    pub fn content_height(&self) -> f32 {
        self.turn.map_or_else(
            || crate::cell_content_height(&self.content, self.inner_width()),
            |t| t.length,
        )
    }

    /// Maps the space `content` is laid out in onto the space of the row.
    pub fn content_transform(&self) -> Transform {
        let x = self.origin.x + self.padding_left;
        let y = self.origin.y + self.padding_top;
        match self.turn {
            None => Transform::translate(x, y),
            Some(CellTurn {
                way: TextTurn::Up,
                length,
            }) => Transform([0.0, -1.0, 1.0, 0.0, x, y + length]),
            Some(CellTurn {
                way: TextTurn::Down,
                ..
            }) => Transform([0.0, 1.0, -1.0, 0.0, x + self.inner_width(), y]),
        }
    }

    /// `[x0, y0, x1, y1]` of the cell's place in the grid (`whole`) or of its
    /// own box ([`Self::frame`]) in the space of its content.
    pub fn edges_in_content(&self, whole: bool) -> [f32; 4] {
        let (at, size) = match whole {
            true => (self.origin, self.size),
            false => self.frame(),
        };
        self.content_transform().inverse().map_rect([
            at.x,
            at.y,
            at.x + size.width,
            at.y + size.height,
        ])
    }

    /// Whether a line of it ends below, or is stacked past, the cell's box.
    fn overflows(&self) -> bool {
        stacked_height(&self.content) > self.content_limit() + 0.5
    }

    /// How far its lines reach along the letters.
    pub(crate) fn longest_reach(&self) -> f32 {
        let mut reach = 0.0_f32;
        for block in &self.content {
            reach = reach.max(match block {
                LayoutBlock::Paragraph(p) => p
                    .lines
                    .iter()
                    .map(|l| p.origin.x + l.origin.x + l.width)
                    .fold(0.0, f32::max),
                LayoutBlock::Table(t) => t.origin.x + t.size.width,
            });
        }
        reach
    }

    /// A page break leaves `room` for the content of this turned cell: whether
    /// it stands above the break. Its lines are not cut, so all of it does or
    /// nothing.
    pub(crate) fn turned_fits(&self, room: f32) -> bool {
        self.longest_reach() <= room
    }

    /// The turned cell with `room` for its lines, which keep their places
    /// from where they begin.
    pub(crate) fn shorten(&mut self, room: f32) {
        if let Some(turn) = &mut self.turn {
            turn.length = turn.length.min(room.max(0.0));
        }
    }
}

impl TableRowBox {
    /// Whether the content of `cell`, one of the row's, is cut at its box
    /// ([`TableCellBox::content_limit`]): a row of an exact height does not
    /// grow with it, nor does a merged cell whose last row has one (issue
    /// #1053), and no cell grows wider for its turned lines.
    pub fn clips(&self, cell: &TableCellBox) -> bool {
        let merged = cell.v_merge == engine::VMergeRole::Restart;
        self.exact_height || (merged || cell.turn.is_some()) && cell.overflows()
    }
}

/// `<w:tcFitText/>`: make `line` exactly `width` wide, from `x` on. A longer
/// one is condensed: its letters get narrower, all alike. A shorter one gets
/// room between its letters, or wider ones where they join. A line of nothing
/// but room, or with an object in it, is left alone.
pub fn fit_line(line: &mut LineBox, x: f32, width: f32) {
    let natural: f32 = line
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| g.x_advance)
        .sum();
    let objects = line.runs.iter().any(|r| {
        r.math.is_some()
            || r.glyphs
                .iter()
                .any(|g| g.inline_picture.is_some() || g.float.is_some())
    });
    if objects || natural <= 0.0 || width <= 0.0 || !natural.is_finite() {
        return;
    }
    let joined = line
        .runs
        .iter()
        .any(|r| r.direction == text_pipeline::ShapingDirection::Rtl);
    let mut clusters = 0usize;
    for run in &line.runs {
        let mut before = None;
        for g in &run.glyphs {
            clusters += usize::from(before.replace(g.cluster) != Some(g.cluster));
        }
    }
    if width < natural || joined || clusters < 2 {
        let factor = width / natural;
        for run in &mut line.runs {
            run.attrs.fx.x_scale *= factor;
            for g in &mut run.glyphs {
                g.x_advance *= factor;
                g.x_offset *= factor;
            }
        }
    } else {
        let more = (width - natural) / (clusters - 1) as f32;
        let mut seen = 0usize;
        for run in &mut line.runs {
            for i in 0..run.glyphs.len() {
                let next = run.glyphs.get(i + 1).map(|g| g.cluster);
                if next != Some(run.glyphs[i].cluster) {
                    seen += 1;
                    if seen < clusters {
                        run.glyphs[i].x_advance += more;
                    }
                }
            }
        }
    }
    line.width = width;
    line.origin = Point {
        x,
        y: line.origin.y,
    };
}
