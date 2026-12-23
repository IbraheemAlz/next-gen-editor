//! THE reading of a paragraph's space-before / space-after (issues #623,
//! #826, #816, #818): every flow - the body loop, note and text-box
//! stories, header / footer bands, table cells and the table cache - asks
//! [`gaps_px`], and hands the answer to the one stacking rule
//! ([`layout::GapRule`]: between two paragraphs the larger gap wins).
//!
//! What it folds, in order:
//!
//! 1. the paragraph's cascaded `<w:spacing>`, an automatic gap
//!    (`w:beforeAutospacing` / `w:afterAutospacing`) read as Word's 14 pt
//!    ([`engine::ParaProperties::gaps_twips`]);
//! 2. an automatic gap at the top or the bottom of a table cell is none (an
//!    HTML paragraph does not push the edge of its cell away);
//! 3. `<w:contextualSpacing/>` (§17.3.1.9): the paragraph drops its OWN gap
//!    towards a neighbour of the same style. The neighbour's gap stays
//!    unless it asks for the same.

use super::{StyleContext, twips_to_layout_px};
use engine::Block;

/// Where a block stands among the blocks of its flow.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    /// The flow's blocks by index.
    at: &'a dyn Fn(usize) -> Option<&'a Block>,
    index: usize,
    /// The flow is a table cell's.
    cell: bool,
}

impl<'a> Place<'a> {
    /// Block `index` of the body or of a note / text-box / header / footer
    /// story.
    pub(crate) fn in_story(at: &'a dyn Fn(usize) -> Option<&'a Block>, index: usize) -> Self {
        Self {
            at,
            index,
            cell: false,
        }
    }

    /// Block `index` of a table cell.
    pub(crate) fn in_cell(at: &'a dyn Fn(usize) -> Option<&'a Block>, index: usize) -> Self {
        Self {
            at,
            index,
            cell: true,
        }
    }

    /// A paragraph of a table past the nesting cap, laid out flattened: it
    /// is weighed as it stands.
    pub(crate) fn alone() -> Self {
        Self {
            at: &|_| None,
            index: 0,
            cell: false,
        }
    }

    fn above(&self) -> Option<&'a Block> {
        (0..self.index)
            .rev()
            .map_while(|i| (self.at)(i))
            .find(|b| in_flow(b))
    }

    fn below(&self) -> Option<&'a Block> {
        (self.index + 1..)
            .map_while(|i| (self.at)(i))
            .find(|b| in_flow(b))
    }
}

/// A drop-cap frame (issue #328) hangs into the paragraph it opens: the
/// paragraphs around it are each other's neighbours.
fn in_flow(b: &Block) -> bool {
    !matches!(b, Block::Paragraph(p)
        if engine::page_decor::drop_cap_from_bag(&p.props.grab_bag).is_some())
}

/// `para`'s own gaps in layout px, `(before, after)`, at `place`. A cell
/// passes the paragraph as it lays out ([`StyleContext::cell_paragraph`]):
/// its table style's spacing (Word's "Table Grid": after = 0) decides, not
/// the model's `props`.
pub(crate) fn gaps_px(
    para: &engine::Paragraph,
    place: Place<'_>,
    scale: f32,
    sctx: StyleContext,
) -> (f32, f32) {
    let props = &para.props;
    let engine::Spacing {
        before_twips,
        after_twips,
    } = props.gaps_twips(sctx.fixed_auto_spacing());
    let contextual = props.contextual_spacing == Some(true);
    let (auto_before, auto_after) = (
        place.cell && props.auto_spacing.before_on(),
        place.cell && props.auto_spacing.after_on(),
    );
    let px = |twips| twips_to_layout_px(twips, scale);
    if !(contextual || auto_before || auto_after) {
        return (px(before_twips), px(after_twips));
    }
    let dropped = |at_cell_edge: bool, neighbour: Option<&Block>| match neighbour {
        None => at_cell_edge,
        Some(Block::Paragraph(q)) => {
            contextual
                && sctx
                    .cascade
                    .same_style(para.style_id.as_deref(), q.style_id.as_deref())
        }
        Some(Block::Table(_)) => false,
    };
    let own = |drop: bool, twips| if drop { 0.0 } else { px(twips) };
    (
        own(dropped(auto_before, place.above()), before_twips),
        own(dropped(auto_after, place.below()), after_twips),
    )
}

/// [`gaps_px`] of block `index` of a story (not a cell); a table has none of
/// its own.
pub(crate) fn story_gaps_px(
    blocks: &[Block],
    index: usize,
    scale: f32,
    sctx: StyleContext,
) -> (f32, f32) {
    match &blocks[index] {
        Block::Paragraph(p) => gaps_px(p, Place::in_story(&|i| blocks.get(i), index), scale, sctx),
        Block::Table(_) => (0.0, 0.0),
    }
}
