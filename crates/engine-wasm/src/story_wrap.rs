//! Issue #138 — in a header or footer, a table cell and a text box, text runs
//! around the objects of its own story, as the body's does around those of its
//! page. [`settle`] is the body's loop (`layout::WrapConvergence`) over the
//! story as a page of its own (`layout::story_wrap`).
//!
//! A story without such an object never comes here: it is laid out once, its
//! paragraphs out of the cache. What a cell's text is cut by depends on
//! nothing but the cell and its width, so its table is kept like any other
//! (`table_cache`, `kept_table`).
//!
//! An object that finds no place (it and its text push each other) is held
//! here as in the body and reported; in a band and a cell it is then painted
//! where its paragraph puts it.

use super::*;
use layout::{PageBox, WrapConvergence, WrapPlan, WrapVerdict};

/// Whether an object anchored in `blocks` (`deep`: or in a table among them)
/// keeps text away.
pub(crate) fn holds_objects(blocks: &[engine::Block], deep: bool) -> bool {
    blocks.iter().any(|b| match b {
        engine::Block::Paragraph(p) => p.inline_objects.iter().any(|io| {
            let anchor = io.anchor.as_ref();
            anchor.is_some_and(|a| a.wrap != engine::WrapKind::None && !a.hidden)
        }),
        engine::Block::Table(t) => {
            let mut cells = t.rows.iter().flat_map(|r| &r.cells);
            deep && cells.any(|c| holds_objects(&c.blocks, deep))
        }
    })
}

/// Lay a story out until its text and the objects in it agree. `first` is the
/// story without cuts, `lay` lays it out against a plan keyed by the index of
/// its blocks, `page_of` makes a page of them with the objects that count.
pub(crate) fn settle(
    first: Vec<LayoutBlock>,
    slab_h: f32,
    page_of: &dyn Fn(Vec<LayoutBlock>) -> PageBox,
    lay: &mut dyn FnMut(&WrapPlan) -> Vec<LayoutBlock>,
    notes: &mut Vec<layout::LayoutDegradation>,
) -> PageBox {
    let own_ids: Vec<Option<u32>> = first
        .iter()
        .map(|b| b.as_paragraph().map(|p| p.source_paragraph_id))
        .collect();
    let build = |mut blocks: Vec<LayoutBlock>| {
        for (i, block) in blocks.iter_mut().enumerate() {
            if let LayoutBlock::Paragraph(p) = block {
                p.source_paragraph_id = i as u32;
            }
        }
        page_of(blocks)
    };
    let mut page = build(first);
    let mut floats = page.floats.iter();
    if floats.any(|f| f.wrap.cuts_text() && !f.hidden) {
        let mut plan = WrapPlan::new();
        let mut conv = WrapConvergence::new(slab_h);
        while let WrapVerdict::Continue(next) = conv.observe(std::slice::from_mut(&mut page), &plan)
        {
            plan = next;
            page = build(lay(&plan));
        }
        notes.extend(conv.take_notes());
    }
    for (block, id) in page.blocks.iter_mut().zip(own_ids) {
        if let (LayoutBlock::Paragraph(p), Some(id)) = (block, id) {
            p.source_paragraph_id = id;
        }
    }
    page
}

/// [`settle`] for a story whose layout is asked for without a page.
pub(crate) fn settle_blocks(
    first: Vec<LayoutBlock>,
    slab_h: f32,
    page_of: &dyn Fn(Vec<LayoutBlock>) -> PageBox,
    lay: &mut dyn FnMut(&WrapPlan) -> Vec<LayoutBlock>,
) -> Vec<LayoutBlock> {
    let mut notes = Vec::new();
    let page = settle(first, slab_h, page_of, lay, &mut notes);
    for note in notes {
        note_layout_degradation(bridge_reason(note.reason));
    }
    page.blocks
}

/// The content of an upright cell with objects in it.
pub(crate) fn lay_out_cell(
    tl: &mut TableLayout<'_, '_>,
    blocks: &[engine::Block],
    width: f32,
    depth: u32,
    layer: Option<&engine::TableCellLayer>,
) -> Vec<LayoutBlock> {
    let scale = tl.scale;
    let slab_h = tl.cfg.line_height * scale;
    let first = layout_cell_blocks(tl, blocks, width, depth, layer, &WrapPlan::new());
    let page_of = |blocks| layout::cell_frame_page(blocks, cell_text_width(width), scale);
    let mut lay = |plan: &WrapPlan| layout_cell_blocks(tl, blocks, width, depth, layer, plan);
    let mut out = settle_blocks(first, slab_h, &page_of, &mut lay);
    /* In another width the objects stand elsewhere: no line of the cell only
    moves (`layout::ParagraphBox::stands_in`). */
    for block in &mut out {
        if let LayoutBlock::Paragraph(p) = block {
            p.flow.fits_from = None;
        }
    }
    out
}

/// A paragraph of a story beside `cuts`: out of the cache where none of them
/// meets a line of it.
pub(crate) fn paragraph_beside(
    para: &engine::Paragraph,
    tl: &mut TableLayout<'_, '_>,
    width: f32,
    sctx: StyleContext,
    cuts: Option<&Vec<layout::WrapCutout>>,
) -> ParagraphBox {
    let (fonts, cfg, scale) = (tl.fonts, tl.cfg, tl.scale);
    let whole = layout_paragraph_cached(para, fonts, cfg, scale, width, sctx, tl.cache);
    match cuts {
        Some(cuts) if cuts_meet(cuts, &whole, para, fonts, cfg, scale, sctx) => {
            layout_paragraph_wrapped_uncached(para, fonts, cfg, scale, width, sctx, cuts)
        }
        _ => whole,
    }
}

#[cfg(test)]
#[path = "merged_picture_cut_tests.rs"]
mod merged_picture_cut_tests;
#[cfg(test)]
#[path = "story_wrap_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "letterhead_wrap_tests.rs"]
mod letterhead_wrap_tests;
