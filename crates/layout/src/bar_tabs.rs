//! Issue #880 — the vertical line of a `bar` tab stop.
//!
//! A bar is no stop (`layout::tabs` never sees one): it is a thin black line
//! at its position over the whole height of the paragraph, the space before
//! and after it included, so neighbours with the same bar show one unbroken
//! line. The text runs over it and nothing moves. (Measured on the page Word
//! prints.)
//!
//! The positions ride on [`ParagraphBox::bars`](crate::ParagraphBox), from
//! the leading margin; [`crate::paragraph_decor`] lowers them beside the
//! borders, so the display list and the PDF draw the same lines.

use crate::border_paint::{BorderSide, BorderUnits, border_thickness};
use crate::boxes::LayoutBlock;
use crate::para_border::DecorEdge;
use engine::{BorderStroke, BorderStyle};
use text_pipeline::ShapingDirection;

/// Half a point, black.
const STROKE: BorderStroke = BorderStroke {
    style: BorderStyle::Single,
    size_eighth_pt: 4,
    color: None,
    space_pt: None,
    shadow: false,
    frame: false,
};

/// The lines of `blocks[i]`'s bars, in the space the blocks' origins live in;
/// arguments as for [`crate::paragraph_decor`]. One that does not fit inside
/// `clip` is not drawn.
pub(crate) fn bar_lines(
    blocks: &[LayoutBlock],
    i: usize,
    units: BorderUnits,
    clip: Option<(f32, f32)>,
) -> Vec<DecorEdge> {
    let Some(LayoutBlock::Paragraph(p)) = blocks.get(i) else {
        return Vec::new();
    };
    if p.bars.is_empty() {
        return Vec::new();
    }
    let width = border_thickness(&STROKE, units) as f32;
    let (left, right) = (p.origin.x, p.origin.x + p.size.width);
    /* `border_pieces` runs a line half its width past each end. */
    let y0 = p.origin.y - p.flow.space_before.min(room_above(blocks, i)) + width / 2.0;
    let y1 = p.origin.y + p.size.height + p.flow.space_after - width / 2.0;
    if y1 <= y0 {
        return Vec::new();
    }
    p.bars
        .iter()
        .map(|at| match p.direction {
            ShapingDirection::Ltr => left + at,
            ShapingDirection::Rtl => right - at - width,
        })
        .filter(|x| clip.is_none_or(|(from, to)| *x >= from - EPS_PX && x + width <= to + EPS_PX))
        .map(|x| {
            let centre = x + width / 2.0;
            DecorEdge {
                stroke: STROKE,
                side: BorderSide::Left,
                line: [centre, y0, centre, y1],
                meets: [None, None],
            }
        })
        .collect()
}

const EPS_PX: f32 = 0.01;

/// How far above `blocks[i]` the block over it ends (the top of the
/// container without one). A paragraph that opens a page or a column does so
/// without its space-before, so its bar must not reach up there.
fn room_above(blocks: &[LayoutBlock], i: usize) -> f32 {
    let spans = |b: &LayoutBlock| (b.origin().x, b.origin().x + b.size().width);
    let (from, to) = spans(&blocks[i]);
    let top = blocks[i].origin().y;
    let floor = blocks[..i]
        .iter()
        .rev()
        .filter(|b| {
            let (l, r) = spans(b);
            l < to && from < r
        })
        .map(|b| b.origin().y + b.size().height)
        .find(|bottom| *bottom <= top + EPS_PX)
        .unwrap_or(0.0);
    (top - floor).max(0.0)
}
