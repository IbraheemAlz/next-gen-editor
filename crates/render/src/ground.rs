//! Issue #936 — what the letters of a run land on.
//!
//! Canvas2D writes glyph masks with `put_image_data`, which replaces every
//! pixel of a letter's box. That is right on bare paper, and on one colour
//! the painter knows ([`GlyphRun::bg_color`]). Anywhere else the run is
//! composited ([`GlyphRun::composite`]), or each letter stands in a box of
//! its own. The scene paints the fills, so it knows which of the three it is;
//! pictures, drawings and a coloured page are noticed by the back end
//! (`canvas2d_path::Painted`). Vello and the PDF composite everything and
//! read none of this.
//!
//! [`GlyphRun::bg_color`]: crate::scene::GlyphRun::bg_color
//! [`GlyphRun::composite`]: crate::scene::GlyphRun::composite

use kurbo::Rect;

/// How far a run may stand past the edge of a fill and still count as on it,
/// in px: the fill's own edge is a blend there.
const EDGE_PX: f64 = 1.0;

/// What lies under the text of one container, in canvas px. The default is
/// bare paper.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Ground<'a> {
    /// One colour all over the rectangle: the shading of a paragraph or a
    /// cell, the fill of a text box.
    fill: Option<(Rect, [u8; 4])>,
    /// The container lies on the page and has no fill: text, lines, other
    /// boxes may be under it.
    over: bool,
    /// Text boxes painted between that ground and the text.
    boxes: &'a [Rect],
}

impl<'a> Ground<'a> {
    /// The paper, with the behind-text boxes that lie on it.
    pub(crate) fn paper(boxes: &'a [Rect]) -> Self {
        Ground {
            boxes,
            ..Ground::default()
        }
    }

    /// `rgba` all over `rect`; whatever lies under a fill no longer matters.
    pub(crate) fn filled(rect: Rect, rgba: [u8; 4]) -> Self {
        Ground {
            fill: (rgba[3] == 0xff).then_some((rect, rgba)),
            over: rgba[3] != 0xff,
            boxes: &[],
        }
    }

    /// Something, nobody knows what.
    pub(crate) fn unknown() -> Self {
        Ground {
            over: true,
            ..Ground::default()
        }
    }

    pub(crate) fn with_boxes(self, boxes: &'a [Rect]) -> Self {
        Ground { boxes, ..self }
    }

    /// What a run that covers `run` lands on: the colour behind it, and
    /// whether it has to be composited. A run that leaves its fill (a word
    /// wider than its cell, a marker outside the paragraph's shading) stands
    /// on two grounds.
    pub(crate) fn under(&self, run: Rect) -> (Option<[u8; 4]>, bool) {
        if self.boxes.iter().any(|b| b.overlaps(run)) {
            return (None, true);
        }
        match self.fill {
            Some((rect, rgba)) if rect.inflate(EDGE_PX, EDGE_PX).contains_rect(run) => {
                (Some(rgba), false)
            }
            Some(_) => (None, true),
            None => (None, self.over),
        }
    }
}
