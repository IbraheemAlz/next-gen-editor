//! Issue #602 — where a drawing of a header or footer is what a reader sees in
//! the body's part of the page.
//!
//! The click zones of a page end where its body begins and ends
//! ([`PageBox::body_top`]). A logo may reach further, beside the first lines of
//! the text, and a double-click on its lower half means the header. A place in
//! the body's part belongs to the band only where its drawing is what stands
//! there:
//!
//! - in front of its band's text. What lies behind that (a watermark, a
//!   letterhead) is the ground the page stands on, and so is a drawing around
//!   the whole text area;
//! - with something in it. An outline alone, a frame, is looked through;
//! - above and below whatever of the body crosses it: that lies over it
//!   ([`FloatLayer`]).

use crate::boxes::{FloatAnchorRef, FloatBox, FloatLayer, LayoutBlock, PageBox, Point, Size};
use crate::drawing::DrawingItem;

/// A place in the body's part of a page that belongs to a band, page-relative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandDrawing {
    /// Of the page's header; else of its footer.
    pub header: bool,
    pub origin: Point,
    pub size: Size,
}

impl PageBox {
    /// Where the drawings of the page's header and footer stand in the body's
    /// part of it. See the module docs. Empty for nearly every page.
    pub fn band_drawings(&self) -> Vec<BandDrawing> {
        let (top, bottom) = (self.body_top(), self.body_bottom());
        let mut out = Vec::new();
        for f in FloatLayer::BandFront.of(&self.floats) {
            if !is_filled(f) {
                continue;
            }
            let header = matches!(f.anchor, FloatAnchorRef::Header { .. });
            let (at, size) = f.painted_rect();
            let x = (at.x.max(0.0), (at.x + size.width).min(self.size.width));
            let y = (at.y.max(top), (at.y + size.height).min(bottom));
            let around_the_text = x.0 <= self.margins.left
                && x.1 >= self.size.width - self.margins.right
                && y == (top, bottom);
            /* Nearly every logo ends inside its band. */
            if x.0 >= x.1 || y.0 >= y.1 || around_the_text {
                continue;
            }
            let free = match self.body_across(x, y) {
                None => [y, (0.0, 0.0)],
                Some((from, to)) => [(y.0, from), (to, y.1)],
            };
            out.extend(
                free.into_iter()
                    .filter(|(from, to)| from < to)
                    .map(|(from, to)| BandDrawing {
                        header,
                        origin: Point { x: x.0, y: from },
                        size: Size {
                            width: x.1 - x.0,
                            height: to - from,
                        },
                    }),
            );
        }
        out
    }

    /// From the top of the first to the bottom of the last thing of the body or
    /// of a note that stands in `x` by `y`: a line as far as its text goes, a
    /// table, a drawing.
    fn body_across(&self, x: (f32, f32), y: (f32, f32)) -> Option<(f32, f32)> {
        let mut found: Option<(f32, f32)> = None;
        let mut meet = |at: Point, size: Size| {
            let bottom = at.y + size.height;
            let across = size.width > 0.0 && at.x < x.1 && at.x + size.width > x.0;
            if across && at.y < y.1 && bottom > y.0 {
                let (first, last) = found.unwrap_or((at.y, bottom));
                found = Some((first.min(at.y), last.max(bottom)));
            }
        };
        let left = self.margins.left;
        let top = self.margins.top;
        each_text(&self.blocks, Point { x: left, y: top }, &mut meet);
        for band in [&self.footnotes, &self.endnotes] {
            for note in &band.entries {
                let at = Point {
                    x: left + note.origin.x,
                    y: band.y + note.origin.y,
                };
                each_text(&note.blocks, at, &mut meet);
            }
        }
        for f in &self.floats {
            if f.layer() > FloatLayer::BandFront && f.paints() {
                let (at, size) = f.painted_rect();
                meet(at, size);
            }
        }
        found
    }
}

/// `true` when the object shows something inside its outline.
fn is_filled(f: &FloatBox) -> bool {
    f.text_box.is_some()
        || f.drawing.as_ref().is_none_or(|d| {
            d.items.iter().any(|item| match item {
                DrawingItem::Path(path) => path.fill.is_some(),
                DrawingItem::Image(_) | DrawingItem::Text(_) | DrawingItem::Rule(..) => true,
                DrawingItem::Clip(_)
                | DrawingItem::ClipPath(_)
                | DrawingItem::Unclip
                | DrawingItem::Shadow(_) => false,
            })
        })
}

/// The lines and tables of `blocks`, which stand at `at`.
fn each_text(blocks: &[LayoutBlock], at: Point, meet: &mut impl FnMut(Point, Size)) {
    for block in blocks {
        let origin = Point {
            x: at.x + block.origin().x,
            y: at.y + block.origin().y,
        };
        match block {
            LayoutBlock::Paragraph(p) => {
                for line in &p.lines {
                    let start = Point {
                        x: origin.x + line.origin.x,
                        y: origin.y + line.origin.y,
                    };
                    meet(
                        start,
                        Size {
                            width: line.width,
                            height: line.height,
                        },
                    );
                }
            }
            LayoutBlock::Table(t) => meet(origin, t.size),
        }
    }
}
