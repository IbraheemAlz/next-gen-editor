//! Field overlays on laid-out paragraphs (issues #43 / #77 / #126 / #782):
//! where a [`ParagraphBox`] gets them, and how a laid-out block pairs with
//! the model paragraphs it renders.
//!
//! The paginator resolves PAGE / NUMPAGES / DATE … per page into
//! [`layout::LayoutField::evaluated_text`]; the F9 / save restamp reads
//! those values back and the post-pagination reshape paints them. Both
//! used to stop at top-level paragraphs, so a page number in a table cell
//! (the canonical header / footer layout is a table) painted and saved its
//! cached text for ever (issue #126).
//!
//! * [`layout_fields`] — the ONE builder of a paragraph box's overlays; the
//!   body loop, the band loop, the note / text-box loop and the table-cell
//!   loop all call it.
//! * [`fields_key`] / [`fields_match`] — the content-keyed table cache
//!   (issue #379) stores cell boxes WITH their overlays, so its key hashes
//!   them and its verified hit checks them.
//! * [`for_each_field_paragraph`] / [`splice_block_fields`] /
//!   [`reshape_table_fields`] — the walks over a laid-out block and the
//!   model block it renders, any table depth. A split table's fragments map
//!   back through `TableRowBox::source_cell` / `content_offset` (issue #91).
//!
//! A box painted with live values addresses the MODEL's text like every other
//! ([`to_source_offsets`]); what its glyphs read is `VisualRun::reads_as`
//! (issue #784).

use super::*;
use std::hash::{Hash, Hasher};

/// The overlays the paginator evaluates for `para`: every paragraph-local
/// field (a TOC's ends never resolve per page, issue #81), with the
/// language its names are written in (issue #782).
pub(crate) fn layout_fields(
    para: &engine::Paragraph,
    sctx: StyleContext,
) -> Vec<layout::LayoutField> {
    para.fields
        .iter()
        .filter(|f| f.is_local())
        .map(|f| layout::LayoutField {
            byte_range: f.start..f.end,
            instruction: f.instruction.clone(),
            language: field_language(para, f, sctx),
            evaluated_text: None,
        })
        .collect()
}

fn field_language(
    para: &engine::Paragraph,
    field: &engine::Field,
    sctx: StyleContext,
) -> engine::DateLanguage {
    sctx.cascade.field_language(
        sctx.run_defaults,
        sctx.theme.map(|t| &t.font_lang),
        para,
        field,
    )
}

/// A fingerprint of what [`layout_fields`] builds, for a cache key whose
/// cached box carries the overlays.
pub(crate) fn fields_key(para: &engine::Paragraph, sctx: StyleContext) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in para.fields.iter().filter(|f| f.is_local()) {
        (f.start, f.end).hash(&mut h);
        f.instruction.hash(&mut h);
        field_language(para, f, sctx).hash(&mut h);
    }
    h.finish()
}

/// Whether `pb` carries the overlays of `para`, one for one (the
/// verified-hit check of a cached cell box, and the guard of every walk
/// below: a pairing that is off by a block must not move a value into
/// another paragraph).
pub(crate) fn fields_match(pb: &ParagraphBox, para: &engine::Paragraph) -> bool {
    let mut local = para.fields.iter().filter(|f| f.is_local());
    pb.fields.iter().all(|lf| {
        local.next().is_some_and(|f| {
            f.start == lf.byte_range.start
                && f.end == lf.byte_range.end
                && f.instruction == lf.instruction
        })
    }) && local.next().is_none()
}

/// Whether any of `blocks` holds a field that needs the document's final
/// page total, in a table cell of any depth included.
pub(crate) fn needs_page_total<'a>(blocks: impl IntoIterator<Item = &'a engine::Block>) -> bool {
    let total = |p: &engine::Paragraph| p.fields.iter().any(|f| f.keyword() == "NUMPAGES");
    blocks.into_iter().any(|b| match b {
        engine::Block::Paragraph(p) => total(p),
        engine::Block::Table(t) => flatten_table_paragraphs(t).into_iter().any(total),
    })
}

/// Whether the paginator resolved any field inside `block`.
fn has_resolved(block: &LayoutBlock) -> bool {
    match block {
        LayoutBlock::Paragraph(p) => p.fields.iter().any(|f| f.evaluated_text.is_some()),
        LayoutBlock::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .flat_map(|c| &c.content)
            .any(has_resolved),
    }
}

/// The cell of `table` that a laid-out one shows ([`TableRowBox::source_cell`]).
///
/// [`TableRowBox::source_cell`]: layout::TableRowBox::source_cell
fn model_cell(table: &engine::Table, row: u32, col: u32) -> Option<&engine::TableCell> {
    table.rows.get(row as usize)?.cells.get(col as usize)
}

/// Visit every paragraph box inside `block`, with the model paragraph it
/// renders and that paragraph's path (`path` is `source`'s own). Recursion
/// follows the box tree, which the layout caps at
/// [`MAX_TABLE_LAYOUT_DEPTH`].
fn for_each_placed_paragraph(
    block: &LayoutBlock,
    source: &engine::Block,
    path: &EngineBlockPath,
    f: &mut impl FnMut(&EngineBlockPath, &engine::Paragraph, &ParagraphBox),
) {
    match (block, source) {
        (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => f(path, sp, pb),
        (LayoutBlock::Table(tb), engine::Block::Table(t)) => {
            for tr in &tb.rows {
                for (i, cell) in tr.cells.iter().enumerate() {
                    let (row, col) = tr.source_cell(i);
                    let Some(source_cell) = model_cell(t, row, col) else {
                        continue;
                    };
                    for (bi, inner) in (cell.content_offset..).zip(&cell.content) {
                        let Some(source_block) = source_cell.blocks.get(bi as usize) else {
                            continue;
                        };
                        let inner_path = path
                            .clone()
                            .push(EnginePathStep::Cell { row, col })
                            .push(EnginePathStep::Block(bi));
                        for_each_placed_paragraph(inner, source_block, &inner_path, f);
                    }
                }
            }
        }
        _ => {}
    }
}

/// [`for_each_placed_paragraph`] over the ones that carry fields.
pub(crate) fn for_each_field_paragraph(
    block: &LayoutBlock,
    source: &engine::Block,
    path: &EngineBlockPath,
    f: &mut impl FnMut(&EngineBlockPath, &engine::Paragraph, &ParagraphBox),
) {
    for_each_placed_paragraph(block, source, path, &mut |path, sp, pb| {
        if !pb.fields.is_empty() && fields_match(pb, sp) {
            f(path, sp, pb);
        }
    });
}

/// The page the text of the body is on, table cells included, as its number
/// shows there: what a table of contents or of figures and a `PAGEREF`
/// print. The spelling of the number is that of the section the text is in.
pub(crate) fn page_labels(
    doc: &DocumentTree,
    pages: &[PageBox],
    page_paths: &[Vec<EngineBlockPath>],
) -> engine::PageLabels {
    let language = doc.text_language();
    let sections = doc.effective_sections();
    let mut out = engine::PageLabels::default();
    for (page, paths) in pages.iter().zip(page_paths) {
        for (block, path) in page.blocks.iter().zip(paths) {
            let [EnginePathStep::Block(b)] = path.steps.as_slice() else {
                continue;
            };
            let Some(source) = doc.blocks.get(*b as usize) else {
                continue;
            };
            let section = sections.partition_point(|s| s.end_block <= *b);
            let format = sections
                .get(section)
                .map_or_else(Default::default, |s| s.page_num.format);
            let label = format.render(page.page_number, language);
            for_each_placed_paragraph(block, source, path, &mut |path, _, pb| {
                let from = pb.lines.first().map_or(0, |line| line.source_start);
                out.add(path, from, &label);
            });
        }
    }
    out
}

/// Splice every value the paginator resolved inside `block` into `source`,
/// a clone of the model block it renders. Returns whether `source` changed.
pub(crate) fn splice_block_fields(source: &mut engine::Block, block: &LayoutBlock) -> bool {
    match (block, source) {
        (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => {
            if pb.fields.is_empty() || !fields_match(pb, sp) {
                return false;
            }
            let splices = resolved_splices(sp, &pb.fields);
            if splices.is_empty() {
                return false;
            }
            *sp = spliced(sp, &splices);
            true
        }
        (LayoutBlock::Table(tb), engine::Block::Table(t)) => {
            let mut changed = false;
            for tr in &tb.rows {
                for (i, cell) in tr.cells.iter().enumerate() {
                    let (row, col) = tr.source_cell(i);
                    let row = t.rows.get_mut(row as usize);
                    let Some(source_cell) = row.and_then(|r| r.cells.get_mut(col as usize)) else {
                        continue;
                    };
                    for (inner, source_block) in cell.content.iter().zip(
                        source_cell
                            .blocks
                            .iter_mut()
                            .skip(cell.content_offset as usize),
                    ) {
                        changed |= splice_block_fields(source_block, inner);
                    }
                }
            }
            changed
        }
        _ => false,
    }
}

/// Issue #784 — `fresh`, a band's block laid out from the blocks
/// [`splice_block_fields`] made, in the offsets and with the overlays of
/// `placed`, the block it replaces. `source` is the part's own block.
pub(crate) fn band_block_to_source(
    fresh: &mut LayoutBlock,
    placed: &LayoutBlock,
    source: &engine::Block,
) {
    match (fresh, placed, source) {
        (LayoutBlock::Paragraph(fb), LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => {
            if pb.fields.is_empty() || !fields_match(pb, sp) {
                return;
            }
            let splices = resolved_splices(sp, &pb.fields);
            to_source_offsets(&mut fb.lines, sp, &spliced(sp, &splices).text, &splices);
            fb.fields.clone_from(&pb.fields);
        }
        (LayoutBlock::Table(ft), LayoutBlock::Table(pt), engine::Block::Table(t)) => {
            for (fr, pr) in ft.rows.iter_mut().zip(&pt.rows) {
                let Some(source_row) = t.rows.get(pr.source_row as usize) else {
                    continue;
                };
                for ((fc, pc), sc) in fr.cells.iter_mut().zip(&pr.cells).zip(&source_row.cells) {
                    let blocks = sc.blocks.iter().skip(pc.content_offset as usize);
                    for ((fb, pb), sb) in fc.content.iter_mut().zip(&pc.content).zip(blocks) {
                        band_block_to_source(fb, pb, sb);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Issue #126 — the body reshape for a placed table: every cell paragraph
/// whose resolved field text differs from its cached text is laid again
/// with the live text and swapped in where the swap is shape-stable
/// ([`reshape_placed_paragraph`]). The table's own geometry never moves:
/// its columns and row heights are the ones pagination placed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reshape_table_fields(
    placed: &mut TableBox,
    source: &engine::Table,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
    cache: &mut LayoutCache,
) {
    if !placed
        .rows
        .iter()
        .flat_map(|r| &r.cells)
        .flat_map(|c| &c.content)
        .any(has_resolved)
    {
        return;
    }
    /* Issue #356 — a cell paragraph is laid out (and decorated) as its
    table style formats it, exactly as `layout_cell_blocks` did. */
    let layers = (!sctx.table_styles.is_empty())
        .then(|| engine::resolve_table_layers(source, sctx.table_styles));
    for tr in &mut placed.rows {
        for i in 0..tr.cells.len() {
            let (ri, ci) = tr.source_cell(i);
            let Some(source_cell) = model_cell(source, ri, ci) else {
                continue;
            };
            let layer = layers
                .as_ref()
                .and_then(|l| l.layer(ri as usize, ci as usize));
            let cell = &mut tr.cells[i];
            let sctx = sctx.on(cell.shading);
            let first = cell.content_offset as usize;
            for (inner, source_block) in cell
                .content
                .iter_mut()
                .zip(source_cell.blocks.iter().skip(first))
            {
                match (inner, source_block) {
                    (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => {
                        let sctx = sctx.in_cell(layer);
                        let sp = sctx.cell_paragraph(sp);
                        reshape_placed_paragraph(pb, &sp, fonts, cfg, scale, sctx, cache);
                    }
                    (LayoutBlock::Table(tb), engine::Block::Table(t)) => {
                        reshape_table_fields(tb, t, fonts, cfg, scale, sctx, cache);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Swap a re-lay of `source` with its resolved field text into the box the
/// paginator placed — only when the swap is shape-stable (same line count
/// and height: a rewrap would desync every later block's origin). A
/// paragraph cut by a float keeps its cached text (issues #82 / #140), and
/// so does one whose every value already matches.
pub(crate) fn reshape_placed_paragraph(
    pb: &mut ParagraphBox,
    source: &engine::Paragraph,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
    cache: &mut LayoutCache,
) {
    if !pb.fields.iter().any(|f| f.evaluated_text.is_some())
        || pb.lines.iter().any(|l| !l.segments.is_empty())
        || !fields_match(pb, source)
    {
        return;
    }
    let splices = resolved_splices(source, &pb.fields);
    if splices.is_empty() {
        return;
    }
    let live = spliced(source, &splices);
    let mut fresh = layout_paragraph_cached(
        &live,
        fonts,
        cfg,
        scale,
        pb.size.width.max(1.0),
        sctx,
        cache,
    );
    if fresh.lines.len() == pb.lines.len() && (fresh.text_height() - pb.text_height()).abs() < 0.5 {
        to_source_offsets(&mut fresh.lines, source, &live.text, &splices);
        transplant_reshaped_paragraph(pb, fresh, source, scale);
    }
}

/// One resolved value to paint in place of a field's cached text:
/// `(start, end, value)`, a byte range of the SOURCE paragraph.
type Splice<'a> = (u32, u32, &'a str);

/// The values the paginator resolved for `source` that differ from what it
/// caches, in splice order (issue #697 — the ONE rule with the F9 / save
/// restamp: disjoint ranges, highest start first).
fn resolved_splices<'a>(
    source: &engine::Paragraph,
    fields: &'a [layout::LayoutField],
) -> Vec<Splice<'a>> {
    let mut out = engine::fields::field_splice_order(
        fields
            .iter()
            .filter_map(|f| {
                let value = f.evaluated_text.as_deref()?;
                Some((f.byte_range.start, f.byte_range.end, value))
            })
            .collect(),
    );
    out.retain(|&(s, e, v)| source.text.get(s as usize..e as usize) != Some(v));
    out
}

/// `source` with every splice applied (highest start first, so the ranges
/// before it stay valid).
fn spliced(source: &engine::Paragraph, splices: &[Splice<'_>]) -> engine::Paragraph {
    splices.iter().fold(source.clone(), |p, &(s, e, v)| {
        p.with_spliced_range(s, e, v)
    })
}

/// Address `lines`, laid out from the SPLICED text `live`, in `source`'s
/// offsets again. A box's `source_range` / clusters are what the caret,
/// hit-testing, selection rectangles, picture addresses and the PDF text map
/// read against the model: with a cached `9` painted as `10` every position
/// behind the field was one byte off (the End key stopped a character short),
/// and a date painted with a longer month name moved the caret by the
/// difference. A run that shows (part of) a value keeps the text it was laid
/// out from, for whoever reads the page (issue #784).
///
/// Text outside a field maps one to one. Inside a painted value, byte `k`
/// is byte `k` of the cached text while it has one; the rest of a longer
/// value joins its last character's cluster, so the field's end stays at
/// the value's painted end.
fn to_source_offsets(
    lines: &mut [layout::LineBox],
    source: &engine::Paragraph,
    live: &str,
    splices: &[Splice<'_>],
) {
    /* Where the values stand in `live`. */
    let mut shift: i64 = 0;
    let values: Vec<std::ops::Range<i64>> = splices
        .iter()
        .rev()
        .map(|&(s, e, v)| {
            let from = i64::from(s) + shift;
            shift += v.len() as i64 - i64::from(e - s);
            from..from + v.len() as i64
        })
        .collect();
    let map = |laid: u32| -> u32 {
        let mut shift: i64 = 0; /* laid - source, of the splices passed */
        for &(s, e, v) in splices.iter().rev() {
            let from = i64::from(s) + shift;
            let at = i64::from(laid) - from;
            if at <= 0 {
                break;
            }
            if at < v.len() as i64 {
                let last = (e - s).saturating_sub(1);
                return source.snap_offset(s + (at as u32).min(last));
            }
            shift += v.len() as i64 - i64::from(e - s);
        }
        u32::try_from(i64::from(laid) - shift).unwrap_or(0)
    };
    for line in lines {
        line.source_start = map(line.source_start);
        for run in &mut line.runs {
            let base = run.source_range.start;
            let (from, to) = (i64::from(base), i64::from(run.source_range.end));
            if run.reads_as.is_none()
                && values.iter().any(|v| v.start < to && from < v.end)
                && let Some(text) = live.get(base as usize..run.source_range.end as usize)
            {
                run.reads_as = Some(layout::ReadsAs::Live(std::sync::Arc::new(
                    layout::LiveText {
                        text: text.to_string(),
                        clusters: run.glyphs.iter().map(|g| g.cluster).collect(),
                    },
                )));
            }
            let start = map(base);
            for g in &mut run.glyphs {
                g.cluster = map(base + g.cluster).saturating_sub(start);
            }
            run.source_range = start..map(run.source_range.end).max(start);
        }
    }
}
