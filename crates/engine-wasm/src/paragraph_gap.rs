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
//! 2. an automatic gap needs something above it (issues #842 / #879,
//!    measured on Word's own page): none at the top of its flow - a table
//!    cell, a note, a text box, a header / footer; the top of a page is the
//!    paginator's part ([`automatic_before`]). Under the LAST paragraph it
//!    counts, but for a table cell's. And none towards the next item of the
//!    SAME list (an HTML `<li>` has no margin).
//!    `<w:doNotUseHTMLParagraphAutoSpacing/>` switches automatic gaps off:
//!    the numbers beside the switches count, like any other;
//! 3. `<w:contextualSpacing/>` (§17.3.1.9): the paragraph drops its OWN gap
//!    towards a neighbour of the same style. The neighbour's gap stays
//!    unless it asks for the same.

use super::{StyleContext, twips_to_layout_px};
use engine::{Block, Paragraph};

/// Where a block stands among the blocks of its flow.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    /// The flow's blocks by index; `None` for a paragraph weighed as it
    /// stands ([`Self::alone`]).
    at: Option<&'a dyn Fn(usize) -> Option<&'a Block>>,
    index: usize,
    /// The flow is a table cell.
    cell: bool,
}

impl<'a> Place<'a> {
    /// Block `index` of its flow: the body, a note, a text box, a header or
    /// footer.
    pub(crate) fn in_flow(at: &'a dyn Fn(usize) -> Option<&'a Block>, index: usize) -> Self {
        Self {
            at: Some(at),
            index,
            cell: false,
        }
    }

    /// Block `index` of a table cell.
    pub(crate) fn in_cell(at: &'a dyn Fn(usize) -> Option<&'a Block>, index: usize) -> Self {
        Self {
            cell: true,
            ..Self::in_flow(at, index)
        }
    }

    /// Whether it is the last block of its flow.
    pub(crate) fn is_last(&self) -> bool {
        self.at.is_none_or(|at| at(self.index + 1).is_none())
    }

    /// A paragraph of a table past the nesting cap, laid out flattened: its
    /// own gaps, whatever is around it.
    pub(crate) fn alone() -> Self {
        Self {
            at: None,
            index: 0,
            cell: true,
        }
    }
}

/// A drop-cap frame (issue #328) hangs into the paragraph it opens: the
/// paragraphs around it are each other's neighbours.
fn in_flow(b: &Block) -> bool {
    !matches!(b, Block::Paragraph(p)
        if engine::page_decor::drop_cap_from_bag(&p.props.grab_bag).is_some())
}

/// The block a gap points at: the nearest one in the flow on that side. A
/// hidden paragraph (issue #857) takes no room, so it is nobody's neighbour.
fn neighbour<'a>(
    at: &dyn Fn(usize) -> Option<&'a Block>,
    mut indices: impl Iterator<Item = usize>,
    sctx: StyleContext,
) -> Option<&'a Block> {
    indices
        .by_ref()
        .map_while(at)
        .find(|b| is_neighbour(b, sctx))
}

/// Whether the search for a neighbour ends at `b`: it takes part in the flow
/// and shows.
pub(crate) fn is_neighbour(b: &Block, sctx: StyleContext) -> bool {
    in_flow(b) && !matches!(b, Block::Paragraph(p) if sctx.hidden.paragraph(p))
}

/// Both are items of one list, at whatever levels.
fn same_list(a: &Paragraph, b: &Paragraph) -> bool {
    a.list_item
        .zip(b.list_item)
        .is_some_and(|(a, b)| a.num_id == b.num_id)
}

/// Which of `para`'s gaps are automatic, `[before, after]`.
fn automatic(para: &Paragraph, sctx: StyleContext) -> [bool; 2] {
    let auto = para.props.auto_spacing;
    [auto.before_on(), auto.after_on()].map(|on| on && !sctx.no_html_auto_spacing())
}

/// Whether `para`'s space-before is automatic, so none where the paragraph
/// opens a page or a column ([`layout::ParaFlow::auto_before`]).
pub(crate) fn automatic_before(para: &Paragraph, sctx: StyleContext) -> bool {
    automatic(para, sctx)[0]
}

/// `para`'s own gaps in layout px, `(before, after)`, at `place`. A cell
/// passes the paragraph as it lays out ([`StyleContext::cell_paragraph`]):
/// its table style's spacing (Word's "Table Grid": after = 0) decides, not
/// the model's `props`.
pub(crate) fn gaps_px(
    para: &Paragraph,
    place: Place<'_>,
    scale: f32,
    sctx: StyleContext,
) -> (f32, f32) {
    let twips = para.props.gaps_twips(sctx.no_html_auto_spacing());
    let own = [twips.before_twips, twips.after_twips].map(|t| twips_to_layout_px(t, scale));
    let automatic = automatic(para, sctx);
    let contextual = para.props.contextual_spacing == Some(true);
    let Some(at) = place.at else {
        return own.into();
    };
    if !contextual && automatic == [false; 2] {
        return own.into();
    }
    /* Whether the paragraph drops its own gap towards `neighbour`. */
    let drops = |automatic: bool, neighbour: Option<&Block>, none_at_edge: bool| match neighbour {
        None => automatic && none_at_edge,
        Some(Block::Paragraph(q)) => {
            (automatic && same_list(para, q))
                || (contextual
                    && sctx
                        .cascade
                        .same_style(para.style_id.as_deref(), q.style_id.as_deref()))
        }
        Some(Block::Table(_)) => false,
    };
    let above = neighbour(at, (0..place.index).rev(), sctx);
    let below = neighbour(at, place.index + 1.., sctx);
    let above = drops(automatic[0], above, true);
    let below = drops(automatic[1], below, place.cell);
    (
        if above { 0.0 } else { own[0] },
        if below { 0.0 } else { own[1] },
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
        Block::Paragraph(p) => gaps_px(p, Place::in_flow(&|i| blocks.get(i), index), scale, sctx),
        Block::Table(_) => (0.0, 0.0),
    }
}
