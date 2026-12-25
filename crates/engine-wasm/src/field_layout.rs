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
use crate::live_fields::{FieldValues, LiveDoc, Wanted};
use std::hash::{Hash, Hasher};

/// The overlays the paginator evaluates for `para`: its live fields (a TOC's
/// ends never resolve per page, issue #81, and a locked field nowhere, issue
/// #1205), with the language their names are written in (issue #782).
pub(crate) fn layout_fields(
    para: &engine::Paragraph,
    sctx: StyleContext,
) -> Vec<layout::LayoutField> {
    para.self_updating_fields()
        .map(|(_, f)| layout_field(para, f, sctx))
        .collect()
}

/// The overlay of `field`, one of `para`'s.
pub(crate) fn layout_field(
    para: &engine::Paragraph,
    field: &engine::Field,
    sctx: StyleContext,
) -> layout::LayoutField {
    layout::LayoutField {
        byte_range: field.start..field.end,
        instruction: field.instruction.clone(),
        language: field_language(para, field, sctx),
        evaluated_text: None,
    }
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
    for (_, f) in para.self_updating_fields() {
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
    let mut live = para.self_updating_fields();
    pb.fields.iter().all(|lf| {
        live.next().is_some_and(|(_, f)| {
            f.start == lf.byte_range.start
                && f.end == lf.byte_range.end
                && f.instruction == lf.instruction
        })
    }) && live.next().is_none()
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
pub(crate) fn for_each_placed_paragraph(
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
                        let at = cell_path(path, (row, col), bi);
                        for_each_placed_paragraph(inner, source_block, &at, f);
                    }
                }
            }
        }
        _ => {}
    }
}

/// [`for_each_placed_paragraph`], to change the boxes.
pub(crate) fn for_each_placed_paragraph_mut(
    block: &mut LayoutBlock,
    source: &engine::Block,
    path: &EngineBlockPath,
    f: &mut impl FnMut(&EngineBlockPath, &engine::Paragraph, &mut ParagraphBox),
) {
    match (block, source) {
        (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => f(path, sp, pb),
        (LayoutBlock::Table(tb), engine::Block::Table(t)) => {
            for tr in &mut tb.rows {
                for i in 0..tr.cells.len() {
                    let (row, col) = tr.source_cell(i);
                    let Some(source_cell) = model_cell(t, row, col) else {
                        continue;
                    };
                    let cell = &mut tr.cells[i];
                    for (bi, inner) in (cell.content_offset..).zip(&mut cell.content) {
                        let Some(source_block) = source_cell.blocks.get(bi as usize) else {
                            continue;
                        };
                        let at = cell_path(path, (row, col), bi);
                        for_each_placed_paragraph_mut(inner, source_block, &at, f);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Block `inner` of the cell `(row, col)` of the table at `table`.
fn cell_path(table: &EngineBlockPath, (row, col): (u32, u32), inner: u32) -> EngineBlockPath {
    table
        .clone()
        .push(EnginePathStep::Cell { row, col })
        .push(EnginePathStep::Block(inner))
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

/// The blocks of the note that `entry`, all of it or a part, shows on its
/// page, one for one, and their paths in there. A notice below them that the
/// note goes on is none of its text.
pub(crate) fn note_blocks<'a>(
    entry: &layout::FootnoteEntry,
    doc: &'a DocumentTree,
) -> impl Iterator<Item = (EngineBlockPath, &'a engine::Block)> + use<'a> {
    let story = i32::try_from(entry.id).ok();
    let story = story.and_then(|id| doc.note_stories(entry.kind).get(&id));
    let blocks = story.map_or(&[][..], |story| story.body.as_slice());
    let notice = if entry.continues_on_next {
        crate::continuation_notice(doc).len()
    } else {
        0
    };
    let shown = entry.blocks.len().saturating_sub(notice);
    let paths = (0u32..).map(EngineBlockPath::top);
    let blocks = paths.zip(blocks).skip(entry.first_block_index as usize);
    blocks.take(shown)
}

/// [`for_each_field_paragraph`] over the notes on `page` (issue #1151).
pub(crate) fn for_each_note_field(
    page: &PageBox,
    doc: &DocumentTree,
    f: &mut impl FnMut(&engine::StoryRef, &EngineBlockPath, &engine::Paragraph, &ParagraphBox),
) {
    let bands = [&page.footnotes, &page.endnotes];
    for entry in bands.into_iter().flat_map(|band| &band.entries) {
        let root = engine::StoryRoot::Note(entry.kind, entry.id as i32);
        let story = engine::StoryRef::of(root);
        for (block, (path, source)) in entry.blocks.iter().zip(note_blocks(entry, doc)) {
            for_each_field_paragraph(block, source, &path, &mut |path, sp, pb| {
                f(&story, path, sp, pb);
            });
        }
    }
}

/// The page the text of the body is on, table cells included, as its number
/// shows there: what a table of contents or of figures and a `PAGEREF`
/// print. The spelling of the number is that of the section the text is in,
/// which says whether the chapter's stands in front of it too (issue #1194).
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
            let numbering = sections
                .get(section)
                .map_or_else(Default::default, |s| s.page_num);
            let mut label = numbering.format.render(page.page_number, language);
            if numbering.chapter.is_some() {
                label = page.decor.texts.numbered(&label);
            }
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
            fb.source.clone_from(&pb.source);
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

/// What laying a paragraph out again takes.
pub(crate) struct Relay<'a> {
    pub(crate) fonts: &'a FontStack,
    pub(crate) cfg: &'a RenderConfig,
    pub(crate) scale: f32,
    pub(crate) cache: &'a mut LayoutCache,
    /// What the pages were laid out with.
    pub(crate) live: &'a LiveDoc,
    /// The note the paragraphs are in; `None` in the body.
    pub(crate) note: Option<engine::NoteAnchor>,
    /// The values that need another layout ([`crate::live_fields`]).
    pub(crate) wanted: Vec<Wanted>,
}

/// Issue #126 — the body reshape for a placed table: every cell paragraph
/// ([`reshape_placed_paragraph`]). The table's own geometry does not move
/// here: its columns and row heights are the ones pagination placed.
pub(crate) fn reshape_table_fields(
    placed: &mut TableBox,
    source: &engine::Table,
    path: &EngineBlockPath,
    sctx: StyleContext,
    relay: &mut Relay<'_>,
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
        let asked = relay.wanted.len();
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
            for (bi, inner) in (cell.content_offset..).zip(&mut cell.content) {
                let at = cell_path(path, (ri, ci), bi);
                match (inner, source_cell.blocks.get(bi as usize)) {
                    (LayoutBlock::Paragraph(pb), Some(engine::Block::Paragraph(sp))) => {
                        let sctx = sctx.in_cell(layer);
                        let sp = sctx.cell_paragraph(sp);
                        reshape_placed_paragraph(pb, &sp, &at, sctx, relay);
                    }
                    (LayoutBlock::Table(tb), Some(engine::Block::Table(t))) => {
                        reshape_table_fields(tb, t, &at, sctx, relay);
                    }
                    _ => {}
                }
            }
        }
        /* A repeated header row is one paragraph with a value on every page:
        there is no text to lay the document out with. */
        if tr.header {
            relay.wanted.truncate(asked);
        }
    }
}

/// Issue #1151 — let the notes on `page` show the values their fields have
/// there, a page number the page the note stands on.
pub(crate) fn reshape_note_fields(page: &mut PageBox, sctx: StyleContext, relay: &mut Relay<'_>) {
    let live = relay.live;
    for band in [&mut page.footnotes, &mut page.endnotes] {
        for entry in &mut band.entries {
            let blocks = note_blocks(entry, &live.stored);
            relay.note = Some(engine::NoteAnchor {
                kind: entry.kind,
                id: entry.id,
            });
            let sctx = sctx.with_self_mark(&entry.marker);
            for (block, (path, source)) in entry.blocks.iter_mut().zip(blocks) {
                match (block, source) {
                    (LayoutBlock::Paragraph(pb), engine::Block::Paragraph(sp)) => {
                        let sp = crate::cell_breaks::in_story(sp);
                        reshape_placed_paragraph(pb, &sp, &path, sctx, relay);
                    }
                    (LayoutBlock::Table(tb), engine::Block::Table(t)) => {
                        reshape_table_fields(tb, t, &path, sctx, relay);
                    }
                    _ => {}
                }
            }
        }
    }
    relay.note = None;
}

/// The bytes of `source` whose fields `pb`, all of its box or the part of it
/// on one page, shows the value of.
pub(crate) fn shown_bytes(pb: &ParagraphBox, source: &engine::Paragraph) -> std::ops::Range<u32> {
    let from = pb.lines.first().map_or(0, |line| line.source_start);
    let ends = |line: &layout::LineBox| {
        let runs = line.runs.iter().map(|run| run.source_range.end);
        runs.max().unwrap_or(line.source_start)
    };
    let to = pb.lines.last().map_or(u32::MAX, ends);
    let text = source.text.trim_end_matches(engine::text_input::is_break);
    if to as usize >= text.len() {
        from..u32::MAX
    } else {
        from..to
    }
}

/// Whether `field`, an overlay of `pb`, stands in the part of the paragraph
/// `source` that `pb` shows.
pub(crate) fn stands_in(
    pb: &ParagraphBox,
    source: &engine::Paragraph,
    field: &layout::LayoutField,
) -> bool {
    shown_bytes(pb, source).contains(&field.byte_range.start)
}

/// Let `pb` show the values its fields have on its page. Where the paragraph
/// takes the lines it has, those with the values in them are swapped in; a
/// rewrap would desync every later block's origin, so a paragraph that takes
/// others, one cut by a page break (issue #1055) and one beside a float
/// (issue #140) go to [`Relay::wanted`].
pub(crate) fn reshape_placed_paragraph(
    pb: &mut ParagraphBox,
    source: &engine::Paragraph,
    path: &EngineBlockPath,
    sctx: StyleContext,
    relay: &mut Relay<'_>,
) {
    if !pb.fields.iter().any(|f| f.evaluated_text.is_some()) || !fields_match(pb, source) {
        return;
    }
    let (live, note) = (relay.live, relay.note);
    let laid = live.values(note, path);
    let shown = |i: usize| match laid.and_then(|values| values.get(&i)) {
        Some(value) => Some(value.as_str()),
        None => {
            let range = &pb.fields[i].byte_range;
            source.text.get(range.start as usize..range.end as usize)
        }
    };
    let here = shown_bytes(pb, source);
    let asked = pb.fields.iter().enumerate();
    let asked = asked.filter(|(_, f)| here.contains(&f.byte_range.start));
    let asked: Vec<(usize, &str)> = asked
        .filter_map(|(i, f)| Some((i, f.evaluated_text.as_deref()?)))
        .collect();
    if asked.iter().all(|&(i, value)| shown(i) == Some(value)) {
        return;
    }
    let width = pb.size.width.max(1.0);
    let mut lay_out = |p: &engine::Paragraph| {
        let (fonts, cfg) = (relay.fonts, relay.cfg);
        layout_paragraph_cached(p, fonts, cfg, relay.scale, width, sctx, relay.cache)
    };
    let beside_a_float = pb.lines.iter().any(|l| !l.segments.is_empty());
    let in_full = match laid {
        Some(values) => lay_out(&laid_with(source, values).0),
        None => lay_out(source),
    };
    let whole = in_full.lines.len() == pb.lines.len();
    if whole && !beside_a_float {
        let splices = resolved_splices(source, &pb.fields);
        let live = spliced(source, &splices);
        let mut fresh = lay_out(&live);
        let same_height = (fresh.text_height() - pb.text_height()).abs() < 0.5;
        if fresh.lines.len() == pb.lines.len() && same_height {
            to_source_offsets(&mut fresh.lines, source, &live.text, &splices);
            transplant_reshaped_paragraph(pb, fresh, source, sctx.theme, relay.scale);
            return;
        }
    }
    let wanted = asked.into_iter().map(|(field, value)| Wanted {
        note,
        path: path.clone(),
        field,
        value: value.to_owned(),
    });
    relay.wanted.extend(wanted);
}

/// The splices that put `values` into `source`.
fn splices_of<'a>(source: &engine::Paragraph, values: &'a FieldValues) -> Vec<Splice<'a>> {
    let live: Vec<&engine::Field> = source.self_updating_fields().map(|(_, f)| f).collect();
    let splice = |(&i, value): (&usize, &'a String)| {
        let field = live.get(i)?;
        let stored = source.text.get(field.start as usize..field.end as usize)?;
        let differs = !value.is_empty() && stored != value;
        differs.then_some((field.start, field.end, value.as_str()))
    };
    engine::fields::field_splice_order(values.iter().filter_map(splice).collect())
}

/// The paragraph that is laid out for `source` so that its fields show
/// `values`, and those of them it had not. It has the fields of `source`, one
/// for one, or it is `source`.
pub(crate) fn laid_with(
    source: &engine::Paragraph,
    values: &FieldValues,
) -> (engine::Paragraph, FieldValues) {
    let splices = splices_of(source, values);
    let live = spliced(source, &splices);
    let count = |p: &engine::Paragraph| p.fields.iter().filter(|f| f.is_local()).count();
    if count(&live) != count(source) {
        return (source.clone(), FieldValues::new());
    }
    let used = source.self_updating_fields().map(|(_, f)| f).enumerate();
    let used = used.filter_map(|(i, field)| {
        let value = values.get(&i)?;
        /* The last one stands first. */
        let splice = splices.binary_search_by(|s| field.start.cmp(&s.0)).ok()?;
        (splices[splice].2 == value).then(|| (i, value.clone()))
    });
    let used = used.collect();
    (live, used)
}

/// `source` as a page shows it on which its fields say `values`, the fields one
/// for one; `None`: as it is stored.
pub(crate) fn shown_with(
    source: &engine::Paragraph,
    values: &FieldValues,
) -> Option<engine::Paragraph> {
    if splices_of(source, values).is_empty() {
        return None;
    }
    let (shown, used) = laid_with(source, values);
    (!used.is_empty()).then_some(shown)
}

/// Let `pb`, laid out from [`laid_with`]`(source, values)`, address `source`.
pub(crate) fn address_stored(
    pb: &mut ParagraphBox,
    source: &engine::Paragraph,
    values: &FieldValues,
) {
    let splices = splices_of(source, values);
    let live = spliced(source, &splices);
    to_source_offsets(&mut pb.lines, source, &live.text, &splices);
    for (overlay, (_, field)) in pb.fields.iter_mut().zip(source.self_updating_fields()) {
        overlay.byte_range = field.start..field.end;
    }
}

/// Issue #1006 — the story of a text box with the values its fields have on
/// the page of the box. Nothing flows behind it, so they stand in its text
/// before it is laid out.
pub(crate) struct LiveStory<'a> {
    stored: &'a [engine::Block],
    /// [`Self::stored`] with [`Self::spliced`] in it, where there is any.
    laid: Vec<engine::Block>,
    spliced: HashMap<EngineBlockPath, FieldValues>,
    /// What every field says on the page, the stored text included: the
    /// update takes it from the box.
    values: HashMap<EngineBlockPath, FieldValues>,
}

impl<'a> LiveStory<'a> {
    /// `env` knows the page; `None` lays the story out as it is stored.
    pub(crate) fn of(
        stored: &'a [engine::Block],
        sctx: StyleContext,
        env: Option<&engine::FieldEnv>,
    ) -> Self {
        let mut out = Self {
            stored,
            laid: Vec::new(),
            spliced: HashMap::new(),
            values: HashMap::new(),
        };
        let mut stale: Vec<EngineBlockPath> = Vec::new();
        if let Some(env) = env {
            engine::for_each_paragraph_nested(stored, &mut |path, p| {
                let fields = layout_fields(p, sctx).into_iter().enumerate();
                let values = fields.filter_map(|(i, f)| Some((i, f.value(env)?)));
                let values: FieldValues = values.collect();
                if !splices_of(p, &values).is_empty() {
                    stale.push(path.clone());
                }
                if !values.is_empty() {
                    out.values.insert(path, values);
                }
            });
        }
        if stale.is_empty() {
            return out;
        }
        let story = engine::DocumentTree {
            blocks: stored.iter().cloned().collect(),
            ..Default::default()
        };
        let mut spliced = HashMap::new();
        let laid = story.with_paragraphs(&stale, |path, p| {
            if let Some(values) = out.values.get(path) {
                let (live, used) = laid_with(p, values);
                *p = live;
                spliced.insert(path.clone(), used);
            }
        });
        if let Some(laid) = laid {
            out.laid = laid.blocks.iter().cloned().collect();
            out.spliced = spliced;
        }
        out
    }

    /// What to lay out.
    pub(crate) fn blocks(&self) -> &[engine::Block] {
        if self.spliced.is_empty() {
            self.stored
        } else {
            &self.laid
        }
    }

    /// Let the boxes and the floats of [`Self::blocks`] address the stored
    /// text, and say what the fields say here.
    pub(crate) fn address_stored(
        &self,
        blocks: &mut [LayoutBlock],
        floats: &mut [layout::FloatBox],
    ) {
        if self.values.is_empty() {
            return;
        }
        let paths: Vec<EngineBlockPath> =
            (0..blocks.len() as u32).map(EngineBlockPath::top).collect();
        for float in floats {
            let host = float_host_path(&paths, float);
            let values = host.as_ref().and_then(|host| self.spliced.get(host));
            let host = host.and_then(|host| paragraph_in(self.stored, &host.steps));
            if let (Some(values), Some(host)) = (values, host) {
                float.at = stored_offset(host, values, float.at);
            }
        }
        for ((block, source), path) in blocks.iter_mut().zip(self.stored).zip(&paths) {
            for_each_placed_paragraph_mut(block, source, path, &mut |at, sp, pb| {
                if let Some(values) = self.spliced.get(at) {
                    address_stored(pb, sp, values);
                }
                for (&i, value) in self.values.get(at).into_iter().flatten() {
                    if let Some(field) = pb.fields.get_mut(i) {
                        field.evaluated_text = Some(value.clone());
                    }
                }
            });
        }
    }
}

/// [`for_each_field_paragraph`] over the story of the text box `float`,
/// anchored at `host` in `story`, and over the boxes inside it.
pub(crate) fn for_each_box_field(
    float: &layout::FloatBox,
    story: &engine::StoryRef,
    host: EngineBlockPath,
    f: &mut impl FnMut(&engine::StoryRef, &EngineBlockPath, &engine::Paragraph, &ParagraphBox),
) {
    let Some(frame) = float.text_box.as_deref() else {
        return;
    };
    let mut story = story.clone();
    story.boxes.push((host, float.at));
    let paths: Vec<EngineBlockPath> = (0..frame.blocks.len() as u32)
        .map(EngineBlockPath::top)
        .collect();
    let blocks = frame.blocks.iter().zip(&frame.source.story.body);
    for ((block, source), path) in blocks.zip(&paths) {
        for_each_field_paragraph(block, source, path, &mut |path, sp, pb| {
            f(&story, path, sp, pb);
        });
    }
    /* The layout caps how deep boxes stand in boxes. */
    for inner in &frame.floats {
        if let Some(host) = float_host_path(&paths, inner) {
            for_each_box_field(inner, &story, host, f);
        }
    }
}

/// The paragraph at `steps` in a story.
fn paragraph_in<'a>(
    blocks: &'a [engine::Block],
    steps: &[EnginePathStep],
) -> Option<&'a engine::Paragraph> {
    let (EnginePathStep::Block(b), inner) = steps.split_first()? else {
        return None;
    };
    match (blocks.get(*b as usize)?, inner.split_first()) {
        (engine::Block::Paragraph(p), None) => Some(p),
        (engine::Block::Table(t), Some((EnginePathStep::Cell { row, col }, inner))) => {
            paragraph_in(&model_cell(t, *row, *col)?.blocks, inner)
        }
        _ => None,
    }
}

/// Where the byte `laid` of [`laid_with`]`(source, values)` is in `source`.
pub(crate) fn stored_offset(source: &engine::Paragraph, values: &FieldValues, laid: u32) -> u32 {
    to_source_offset(source, &splices_of(source, values), laid)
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

/// Where the byte `laid` of `source` with every splice applied is in `source`
/// ([`to_source_offsets`]).
fn to_source_offset(source: &engine::Paragraph, splices: &[Splice<'_>], laid: u32) -> u32 {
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
    let map = |laid: u32| to_source_offset(source, splices, laid);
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
        for guide in line.runs.guides_mut() {
            guide.word = map(guide.word.start)..map(guide.word.end);
        }
    }
}
