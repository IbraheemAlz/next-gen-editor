//! Issue #379 — the table layout cache that survives between paints.
//!
//! Issue #318's [`TableLayout`] memo is keyed by the ADDRESS of a subtree
//! in the tree being laid out, so it is exact for one layout call and
//! dropped afterwards: every repaint re-laid every table from scratch —
//! with the #62 autofit multi-pass (and its uncached per-segment
//! min-content shaping) the dominant repaint cost of a table-heavy
//! document, even when the edit was nowhere near a table.
//!
//! This cache is keyed by CONTENT instead: a fingerprint of everything
//! the table layout reads (grid, the table / row / cell properties it
//! consumes, every paragraph's [`paragraph_layout_key`] — the paragraph
//! LRU's own complete key — and, past the nesting cap, the flattened
//! paragraph sequence), plus the available width, the nesting depth,
//! the scale and the render config. Two tables with equal keys lay out
//! to the same box, so an entry survives repaints, undo / redo and
//! structurally shared document revisions, and identical tables share
//! one entry.
//!
//! Every hit is still a prediction (issue #87 doctrine): before it is
//! used, [`cached_table_tree_is_consistent`] checks the box against the
//! table it is about to stand in for — row / cell structure, spans,
//! vertical merges, column count, width, per-cell padding resolved from
//! the model, every cell paragraph box against its paragraph at the
//! cell's content width, nested tables recursively. A failing hit is
//! dropped and re-laid from scratch with a
//! [`LayoutDegradeReason::TableCacheMismatch`] note — distinct from the
//! paragraph tier's `CacheMismatch`, so telemetry tells the two caches
//! apart.
//!
//! The degradation notes a layout emitted (other than cache mismatches)
//! are stored with its entry and replayed on every hit, and the
//! `NestingCapped` flag of a hit is re-derived from the content key, so
//! a cached paint reports exactly what a fresh one would.
//!
//! Memory is bounded twice: by an estimated-bytes budget over the cached
//! boxes (least recently used evicted first) and by an entry cap; a
//! single box larger than an eighth of the budget is not cached at all.
//! The cache is cleared with the paragraph LRU (font set changes, new
//! documents, recovery — [`LayoutCache::clear`]).

use super::*;
use crate::paragraph_cache::{PARAGRAPH_CACHE_MAX_ENTRIES, ParagraphCache, paragraph_box_bytes};
use crate::shown_rows::layout_table_box_uncached;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

/// Estimated bytes of cached table boxes kept across paints.
const TABLE_CACHE_BUDGET_BYTES: usize = 32 << 20;
/// A box estimated larger than this is laid out every paint, uncached
/// (it would evict most of the cache to make room for itself).
const TABLE_CACHE_MAX_ENTRY_BYTES: usize = TABLE_CACHE_BUDGET_BYTES / 8;
/// Estimated bytes of the header and footer paragraphs kept, beside those of
/// the body.
const BAND_CACHE_BUDGET_BYTES: usize = 32 << 20;
/// Entry cap of the box cache, on top of the byte budget.
const TABLE_CACHE_MAX_BOXES: usize = 4096;
/// Entry cap of the intrinsic-width cache (a few dozen bytes each).
const TABLE_CACHE_MAX_INTRINSIC: usize = 16384;

/// Issue #379 — every layout cache that outlives one paint: the paragraph
/// LRU (issues #13 / #51) and the content-keyed table cache.
///
/// Derefs to the paragraph LRU so the paragraph pipeline (and its tests)
/// keep addressing it directly; [`LayoutCache::clear`] clears both. That is
/// for what no key holds (the faces and which one a script takes) and for
/// what nobody will ask for again (another document, another scale). An edit
/// never clears (issue #1319): what it changed has another key, and an old
/// picture on the page is a field missing from a key.
pub(crate) struct LayoutCache {
    pub(crate) paragraphs: ParagraphCache,
    /// Issue #1383 — the paragraphs of headers and footers, one for each page
    /// where a page number is in them. They have a room of their own: a large
    /// emblem beside the number must not push the text of the body out.
    pub(crate) bands: ParagraphCache,
    pub(crate) tables: TableCache,
    /// Issue #236 — the note numbers the last pages showed: the first guess of
    /// the next layout, which checks it, so [`Self::clear`] may leave it.
    pub(crate) note_numbers: Option<crate::note_numbers::ShownNumbers>,
}

impl LayoutCache {
    pub(crate) fn new() -> Self {
        Self {
            paragraphs: ParagraphCache::new(),
            bands: ParagraphCache::with_limits(
                BAND_CACHE_BUDGET_BYTES,
                PARAGRAPH_CACHE_MAX_ENTRIES,
            ),
            tables: TableCache::new(),
            note_numbers: None,
        }
    }

    /// Drop every cached paragraph and table layout (the hit / miss
    /// counters keep running).
    pub(crate) fn clear(&mut self) {
        self.paragraphs.clear();
        self.bands.clear();
        self.tables.clear();
    }

    /// Issue #500 (item 3) — both caches' size and hit / miss counters, for
    /// `EngineStats`. Not `stats()`: that name already reaches the
    /// paragraph cache through `Deref`.
    pub(crate) fn observed(&self) -> LayoutCacheObserved {
        let (body, bands) = (self.paragraphs.stats(), self.bands.stats());
        let table = self.tables.stats();
        LayoutCacheObserved {
            paragraph_bytes: (self.paragraphs.bytes() + self.bands.bytes()) as u64,
            paragraph_entries: (self.paragraphs.len() + self.bands.len()) as u64,
            paragraph_hits: body.hits + bands.hits,
            paragraph_misses: body.misses + bands.misses,
            table_bytes: self.tables.bytes as u64,
            table_entries: self.tables.boxes.len() as u64,
            table_hits: table.hits,
            table_misses: table.misses,
        }
    }
}

/// Issue #500 (item 3) — what [`LayoutCache::observed`] reports: the
/// estimated bytes and entry count of each cache plus its lookup counters
/// since the engine was created (the table figures are the content-keyed
/// BOX cache's; the intrinsic-width memo is not counted).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LayoutCacheObserved {
    pub(crate) paragraph_bytes: u64,
    pub(crate) paragraph_entries: u64,
    pub(crate) paragraph_hits: u64,
    pub(crate) paragraph_misses: u64,
    pub(crate) table_bytes: u64,
    pub(crate) table_entries: u64,
    pub(crate) table_hits: u64,
    pub(crate) table_misses: u64,
}

/// Hit / miss counts of the table BOX cache since creation: a hit is a
/// stored box that passed the verified-hit check and was served; a miss
/// is everything else (absent, or stale and dropped with a
/// `TableCacheMismatch` note).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TableCacheStats {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
}

impl std::ops::Deref for LayoutCache {
    type Target = ParagraphCache;
    fn deref(&self) -> &Self::Target {
        &self.paragraphs
    }
}

impl std::ops::DerefMut for LayoutCache {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.paragraphs
    }
}

/// One cached table layout.
struct CachedTableBox {
    table: TableBox,
    /// The degradation notes the layout emitted (cache mismatches
    /// excluded), replayed on every hit.
    notes: Vec<LayoutDegradeReason>,
    /// [`table_box_bytes`] of `table`.
    bytes: usize,
}

/// One cached `(min_content, max_content)` measure of a cell's blocks.
#[derive(Clone)]
struct CachedIntrinsic {
    widths: (f32, f32),
    notes: Vec<LayoutDegradeReason>,
}

/// Issue #379 — content-keyed table boxes and cell intrinsic widths.
pub(crate) struct TableCache {
    boxes: LruCache<u64, CachedTableBox>,
    intrinsic: LruCache<u64, CachedIntrinsic>,
    /// Sum of the cached boxes' estimated bytes.
    bytes: usize,
    stats: TableCacheStats,
}

impl TableCache {
    fn new() -> Self {
        Self {
            boxes: LruCache::unbounded(),
            intrinsic: LruCache::new(
                NonZeroUsize::new(TABLE_CACHE_MAX_INTRINSIC).expect("non-zero intrinsic cap"),
            ),
            bytes: 0,
            stats: TableCacheStats::default(),
        }
    }

    /// Box-cache hit / miss counts since creation (they survive
    /// [`TableCache::clear`]).
    pub(crate) fn stats(&self) -> TableCacheStats {
        self.stats
    }

    fn clear(&mut self) {
        self.boxes.clear();
        self.intrinsic.clear();
        self.bytes = 0;
    }

    fn remove_box(&mut self, key: u64) {
        if let Some(old) = self.boxes.pop(&key) {
            self.bytes -= old.bytes;
        }
    }

    fn put_box(&mut self, key: u64, table: TableBox, notes: Vec<LayoutDegradeReason>) {
        let bytes = table_box_bytes(&table);
        if bytes > TABLE_CACHE_MAX_ENTRY_BYTES {
            return;
        }
        if let Some(old) = self.boxes.put(
            key,
            CachedTableBox {
                table,
                notes,
                bytes,
            },
        ) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        /* Bounded: every pass removes one entry, and the entry just put
        is the most recent, so it is the last to go. */
        while self.bytes > TABLE_CACHE_BUDGET_BYTES || self.boxes.len() > TABLE_CACHE_MAX_BOXES {
            match self.boxes.pop_lru() {
                Some((_, old)) => self.bytes -= old.bytes,
                None => break,
            }
        }
    }

    /// Number of cached table boxes (tests / profiling).
    #[cfg(test)]
    pub(crate) fn box_count(&self) -> usize {
        self.boxes.len()
    }

    /// Estimated bytes held by the cached boxes (tests / profiling).
    #[cfg(test)]
    pub(crate) fn box_bytes(&self) -> usize {
        self.bytes
    }

    /// Test hook: overwrite every cached box with `poison(box)` — a stale
    /// or colliding entry, for the verified-hit tests.
    #[cfg(test)]
    pub(crate) fn poison_boxes(&mut self, poison: impl Fn(&mut TableBox)) {
        for (_, entry) in self.boxes.iter_mut() {
            poison(&mut entry.table);
        }
    }
}

/// Streams `Debug` output into a hasher — a fingerprint of a small model
/// struct that covers every field, including ones added later.
struct HashWrite<'h, H: Hasher>(&'h mut H);

impl<H: Hasher> std::fmt::Write for HashWrite<'_, H> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

fn hash_debug<T: std::fmt::Debug, H: Hasher>(value: &T, h: &mut H) {
    /* Writing into a hasher cannot fail. */
    let _ = write!(HashWrite(h), "{value:?}");
}

/// Content fingerprint of one paragraph: the paragraph LRU's own key
/// (complete by construction — it must see every layout input) at a
/// placeholder width; the width a cell paragraph is laid out at follows
/// from the enclosing table's structure, which the table key covers.
fn paragraph_content_key(
    tl: &TableLayout<'_, '_>,
    para: &engine::Paragraph,
    place: Place<'_>,
) -> u64 {
    shown_paragraph_key(tl, tl.sctx, para, place)
}

/// [`layered_paragraph_key`] with the heights its text boxes have by their
/// text (issue #163).
fn shown_paragraph_key(
    tl: &TableLayout<'_, '_>,
    sctx: StyleContext,
    para: &engine::Paragraph,
    place: Place<'_>,
) -> u64 {
    let key = layered_paragraph_key(tl.cfg, tl.scale, sctx, para, place);
    text_box_fit::keyed(key, para, tl.fonts, tl.cfg, tl.scale, sctx)
}

/// [`paragraph_content_key`] under the style context `sctx` (issue #356:
/// a styled cell's context, `StyleContext::in_cell`, and the paragraph as
/// that cell lays it out, `StyleContext::cell_paragraph`).
pub(crate) fn layered_paragraph_key(
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
    para: &engine::Paragraph,
    place: Place<'_>,
) -> u64 {
    /* Issue #455 — the cached cell box carries the paragraph's
    post-layout decorations (`<w:pBdr>`, `<w:shd>`, the tracked-mark
    pilcrow), which the paragraph LRU key leaves out as paint-only: the
    table key must see them or an edit to one would serve a stale box. */
    let mut h = std::collections::hash_map::DefaultHasher::new();
    paragraph_layout_key(para, cfg, scale, 0.0, sctx).hash(&mut h);
    paragraph_decor::decor_key(para).hash(&mut h);
    /* Issue #623 — the cell stacks the paragraph with its spacing, which
    sits AROUND the paragraph box: no input of the paragraph LRU's key,
    but one of the table's (row heights, every origin below it). Issue
    #818 — the gaps themselves are hashed: they also depend on the
    neighbours' styles (`<w:contextualSpacing/>`). A hidden paragraph (issue
    #857) takes no room and has none, except the last one of a cell, which is
    the cell's one line when nothing in it shows. Asking for all of them
    would read every hidden paragraph around each: thousands times
    thousands. */
    if place.is_last() || !sctx.hidden.paragraph(para) {
        let (before, after) = paragraph_gap::gaps_px(para, place, scale, sctx);
        (before.to_bits(), after.to_bits()).hash(&mut h);
    }
    /* Issues #879 / #1450 — a cut row keeps two lines together where widow
    control is on, and all lines of a paragraph that says so. */
    (sctx.widow_control(para), para.props.keep_lines_on()).hash(&mut h);
    /* Issue #126 — the cell box carries the field overlays the paginator
    evaluates per page as well: another field code over the same cached
    text is another box. */
    field_layout::fields_key(para, sctx).hash(&mut h);
    h.finish()
}

/// Issue #379 — content fingerprint of `table` laid out at nesting
/// `depth`, and whether a table inside it sits at or past the nesting
/// cap (so its layout is `NestingCapped`). Covers every input
/// [`layout_table_box_uncached`] and the autofit passes read: the grid,
/// the table / row / cell properties they consume, and every cell's
/// blocks ([`cell_blocks_key`]). Memoized per subtree address for the
/// call; recursion stops at the nesting cap (past it the flattened
/// paragraphs are hashed iteratively), so it is bounded like the layout.
pub(crate) fn table_content_key(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    depth: u32,
) -> (u64, bool) {
    let memo = (node_addr(table), depth, tl.sctx.ground);
    if let Some(&hit) = tl.content_keys.get(&memo) {
        return hit;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut capped = false;
    /* Inputs every table level reads directly (cell paragraphs carry the
    render config through their own keys; an empty cell does not). The
    layout scale is `tl.scale` — the config's paint-side scale / zoom are
    not layout inputs. */
    let RenderConfig {
        font_id,
        base_direction,
        px_size,
        line_height,
        alignment: cfg_alignment,
        scale: _,
        base_scale: _,
        zoom: _,
    } = tl.cfg;
    tl.scale.to_bits().hash(&mut h);
    /* Issue #826 — how the cells stack neighbouring paragraphs is the
    document's (`<w:doNotUseHTMLParagraphAutoSpacing/>`), and this cache
    outlives a document. */
    (tl.sctx.gap_rule() as u8).hash(&mut h);
    /* Issue #1019 — what shows through a cell without shading. */
    automatic_text_color(tl.sctx.ground).hash(&mut h);
    /* Issue #910 — which rows and paragraphs take room. */
    tl.sctx.hidden.is_shown().hash(&mut h);
    /* Issue #1060 — the colours of the theme: of fills and lines. */
    tl.sctx.theme_key.hash(&mut h);
    /* Issue #183 — so is what its tables stand by. */
    table_rooms::stands_by_text(&tl.sctx).hash(&mut h);
    font_id.hash(&mut h);
    matches!(base_direction, ShapingDirection::Rtl).hash(&mut h);
    px_size.to_bits().hash(&mut h);
    line_height.to_bits().hash(&mut h);
    tp_align_disc(*cfg_alignment).hash(&mut h);
    /* Exhaustive destructuring, no `..`: a field added to any table
    model struct is a compile error HERE until it is hashed or shown
    layout-inert — a key blind to a layout input would serve stale boxes
    that the verified-hit check (structural, not a re-layout) can miss.
    Layout-inert today: the verbatim grab bags and source markup, and the
    writer's dirty flag (the preferred widths `tblW` / `tcW` decide an
    autofit table's columns since #864). Issue #356 — the table-style resolver
    (`engine::resolve_table_format`) reads the style id (hashed as the
    folded style it names, below), `<w:tblLook>`, the band sizes and the
    row / cell structure, header flags and own borders / shading hashed
    here; its output is a pure function of those. */
    let engine::Table {
        grid,
        props,
        rows,
        dirty: _,
        source_xml: _,
        body_xml: _,
        source_markup: _,
    } = table;
    let engine::TableProperties {
        width,
        alignment,
        indent_twips,
        indent_stated,
        borders,
        cell_margins,
        table_style_id,
        layout,
        autofit_stated,
        bidi_visual,
        bidi_visual_off,
        grab_bag: _,
        look,
        row_band_size,
        col_band_size,
        /* Issue #185 — where the table stands is read behind this cache. */
        position: _,
        cell_spacing,
        /* Issue #660 — a bar stands beside what changed. */
        change,
    } = props;
    change.is_some().hash(&mut h);
    /* Issue #356 — the style the id resolves to (folded `basedOn`
    chain, the default table style when it names none): a change to the
    style table must never serve a box laid out under the old one. */
    hash_debug(
        &engine::fold_table_style(tl.sctx.table_styles, table_style_id.as_deref()),
        &mut h,
    );
    /* Issue #356 — the paragraph / run layer of each cell: its
    paragraphs are hashed AS THEY LAY OUT under it (below), not only as
    the model holds them — whether a style or direct level sets a field
    the layer also sets decides what the cell paints, and the model's
    `props` cannot tell. */
    let styled = (!tl.sctx.table_styles.is_empty())
        .then(|| engine::resolve_table_layers(table, tl.sctx.table_styles));
    look.hash(&mut h);
    hash_debug(width, &mut h);
    row_band_size.hash(&mut h);
    col_band_size.hash(&mut h);
    hash_debug(cell_spacing, &mut h);
    grid.hash(&mut h);
    matches!(layout, engine::TableLayout::Fixed).hash(&mut h);
    autofit_stated.hash(&mut h);
    hash_debug(cell_margins, &mut h);
    hash_debug(borders, &mut h);
    hash_debug(alignment, &mut h);
    (indent_twips, indent_stated).hash(&mut h);
    /* Issue #786 — with the folded style above: the effective direction. */
    bidi_visual.hash(&mut h);
    bidi_visual_off.hash(&mut h);
    rows.len().hash(&mut h);
    for (ri, row) in rows.iter().enumerate() {
        let engine::TableRow {
            props:
                engine::RowProperties {
                    height,
                    cant_split,
                    cant_split_off,
                    header,
                    header_off,
                    grab_bag: _,
                    revisions,
                    grid_before,
                    grid_after,
                    width_before,
                    width_after,
                    cell_spacing,
                    change,
                    exceptions,
                    alignment,
                },
            cells,
            source_markup: _,
        } = row;
        change.is_some().hash(&mut h);
        hash_debug(height, &mut h);
        (grid_before, grid_after).hash(&mut h);
        hash_debug(width_before, &mut h);
        hash_debug(width_after, &mut h);
        hash_debug(cell_spacing, &mut h);
        hash_debug(exceptions, &mut h);
        hash_debug(alignment, &mut h);
        /* Tracked row insertions / deletions (#365) draw nothing today;
        hashed anyway (almost always empty) so a future tracked-row
        rendering cannot be served a stale box. */
        hash_debug(revisions, &mut h);
        (header, header_off).hash(&mut h);
        (cant_split, cant_split_off).hash(&mut h);
        keeps_with_next(row).hash(&mut h);
        cells.len().hash(&mut h);
        for (ci, cell) in cells.iter().enumerate() {
            let engine::TableCell {
                props:
                    engine::CellProperties {
                        grid_span,
                        v_merge,
                        width: cell_width,
                        borders,
                        shading,
                        shading_pattern,
                        v_align,
                        v_align_top,
                        text,
                        cell_margins,
                        grab_bag: _,
                        change,
                    },
                blocks,
                source_markup: _,
            } = cell;
            change.is_some().hash(&mut h);
            grid_span.hash(&mut h);
            hash_debug(v_merge, &mut h);
            hash_debug(cell_width, &mut h);
            hash_debug(borders, &mut h);
            (shading, shading_pattern).hash(&mut h);
            hash_debug(v_align, &mut h);
            v_align_top.hash(&mut h);
            text.hash(&mut h);
            hash_debug(cell_margins, &mut h);
            let (key, inner_capped) = cell_blocks_key(tl, blocks, depth + 1);
            key.hash(&mut h);
            capped |= inner_capped;
            if let Some(layer) = styled.as_ref().and_then(|f| f.layer(ri, ci)) {
                layer_key(tl, blocks, layer).hash(&mut h);
            }
        }
    }
    let out = (h.finish(), capped);
    tl.content_keys.insert(memo, out);
    out
}

/// Issue #356 — the key of a styled cell's own paragraphs as they lay out
/// under its `layer` (`layout_cell_blocks`; a nested table resolves its own
/// style, a flattened one none).
fn layer_key(
    tl: &TableLayout<'_, '_>,
    blocks: &[engine::Block],
    layer: &engine::TableCellLayer,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let sctx = tl.sctx.in_cell(Some(layer));
    let at = |i: usize| blocks.get(i);
    for (i, b) in blocks.iter().enumerate() {
        if let engine::Block::Paragraph(p) = b {
            let laid = sctx.cell_paragraph(p);
            let place = Place::in_cell(&at, i);
            shown_paragraph_key(tl, sctx, &laid, place).hash(&mut h);
        }
    }
    h.finish()
}

/// Issue #379 — content fingerprint of one cell's `blocks`, where a
/// table among them sits at nesting `depth`; a table at or past
/// [`MAX_TABLE_LAYOUT_DEPTH`] is hashed as the paragraphs it flattens to
/// (exactly what the layout consumes of it) and marks the result capped.
pub(crate) fn cell_blocks_key(
    tl: &mut TableLayout<'_, '_>,
    blocks: &[engine::Block],
    depth: u32,
) -> (u64, bool) {
    let memo = (
        blocks.as_ptr() as usize,
        blocks.len(),
        depth,
        tl.sctx.ground,
    );
    if let Some(&hit) = tl.cell_keys.get(&memo) {
        return hit;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut capped = false;
    blocks.len().hash(&mut h);
    let at = |i: usize| blocks.get(i);
    for (i, block) in blocks.iter().enumerate() {
        match block {
            engine::Block::Paragraph(p) => {
                0u8.hash(&mut h);
                paragraph_content_key(tl, p, Place::in_cell(&at, i)).hash(&mut h);
            }
            engine::Block::Table(t) if depth >= MAX_TABLE_LAYOUT_DEPTH => {
                capped = true;
                1u8.hash(&mut h);
                let flat = flatten_table_paragraphs(t);
                flat.len().hash(&mut h);
                for p in flat {
                    paragraph_content_key(tl, p, Place::alone()).hash(&mut h);
                }
            }
            engine::Block::Table(t) => {
                2u8.hash(&mut h);
                let (key, inner_capped) = table_content_key(tl, t, depth);
                key.hash(&mut h);
                capped |= inner_capped;
            }
        }
    }
    let out = (h.finish(), capped);
    tl.cell_keys.insert(memo, out);
    out
}

/// Box-cache key: the table's content at a width and depth.
fn box_key(content: u64, available_width_px: f32, depth: u32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b"table-box".hash(&mut h);
    content.hash(&mut h);
    available_width_px.to_bits().hash(&mut h);
    depth.hash(&mut h);
    h.finish()
}

/// Intrinsic-cache key: a cell's blocks at a depth, and the key of its
/// table-style layer (width-independent).
fn intrinsic_key(content: u64, depth: u32, layer: Option<u64>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b"cell-intrinsic".hash(&mut h);
    content.hash(&mut h);
    depth.hash(&mut h);
    layer.hash(&mut h);
    h.finish()
}

/// Run `f` and return, with its result, the degradation notes it
/// emitted that a cache hit must replay (everything but cache
/// mismatches, which describe the cache, not the content).
pub(crate) fn with_captured_notes<R>(f: impl FnOnce() -> R) -> (R, Vec<LayoutDegradeReason>) {
    let start = LAYOUT_NOTES.with(|n| n.borrow().len());
    let out = f();
    let notes = LAYOUT_NOTES.with(|n| {
        n.borrow()
            .get(start..)
            .unwrap_or(&[])
            .iter()
            .map(|d| d.reason)
            .filter(|r| {
                !matches!(
                    r,
                    LayoutDegradeReason::CacheMismatch | LayoutDegradeReason::TableCacheMismatch
                )
            })
            .collect()
    });
    (out, notes)
}

#[cfg(test)]
thread_local! {
    /// Issue #379 — box-cache hits that passed verification and were
    /// served, so tests can tell a cached paint from a fresh one.
    pub(crate) static TABLE_CACHE_HITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Issue #379 — profiling switch: while set, the content-keyed cache
    /// is neither consulted nor filled (no keys hashed either) — exactly
    /// the pre-#379 per-call behaviour, for before / after timings.
    pub(crate) static TABLE_CACHE_BYPASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Issue #379 — `table` (nesting `depth`) at `available_width_px`
/// through the content-keyed cache: a verified hit is served (its notes
/// replayed, its nesting-cap flag re-derived), a failing hit is dropped
/// with a `TableCacheMismatch` note, and a miss is laid out fresh and
/// stored.
pub(crate) fn layout_table_box_persistent(
    tl: &mut TableLayout<'_, '_>,
    table: &engine::Table,
    available_width_px: f32,
    depth: u32,
) -> TableBox {
    #[cfg(test)]
    if TABLE_CACHE_BYPASS.with(std::cell::Cell::get) {
        return layout_table_box_uncached(tl, table, available_width_px, depth);
    }
    let (content, capped) = table_content_key(tl, table, depth);
    let key = box_key(content, available_width_px, depth);
    if let Some(hit) = tl.cache.tables.boxes.get(&key) {
        if cached_table_tree_is_consistent(
            &hit.table,
            table,
            available_width_px,
            depth,
            tl.scale,
            tl.sctx,
        ) {
            #[cfg(test)]
            TABLE_CACHE_HITS.with(|n| n.set(n.get() + 1));
            let (laid, notes) = (hit.table.clone(), hit.notes.clone());
            tl.cache.tables.stats.hits += 1;
            for reason in notes {
                note_layout_degradation(reason);
            }
            tl.nesting_capped |= capped;
            return laid;
        }
        tl.cache.tables.remove_box(key);
        note_layout_degradation(LayoutDegradeReason::TableCacheMismatch);
    }
    /* Issue #500 — absent or stale (just dropped): laid out fresh. */
    tl.cache.tables.stats.misses += 1;
    let (laid, notes) =
        with_captured_notes(|| layout_table_box_uncached(tl, table, available_width_px, depth));
    tl.cache.tables.put_box(key, laid.clone(), notes);
    laid
}

/// Issue #379 — a cell's `(min_content, max_content)` through the
/// content-keyed cache (width-independent; `depth` is the level a table
/// among `blocks` sits at, `layer` what the cell's table style adds). A hit
/// must be a finite, ordered pair.
pub(crate) fn measure_unbreakable_width_persistent(
    tl: &mut TableLayout<'_, '_>,
    blocks: &[engine::Block],
    depth: u32,
    layer: Option<&engine::TableCellLayer>,
) -> (f32, f32) {
    #[cfg(test)]
    if TABLE_CACHE_BYPASS.with(std::cell::Cell::get) {
        return measure_unbreakable_width_uncached(tl, blocks, depth, layer);
    }
    let (content, capped) = cell_blocks_key(tl, blocks, depth);
    let key = intrinsic_key(content, depth, layer.map(|l| layer_key(tl, blocks, l)));
    if let Some(hit) = tl.cache.tables.intrinsic.get(&key).cloned() {
        let (lo, hi) = hit.widths;
        if lo.is_finite() && hi.is_finite() && lo >= 0.0 && hi >= 0.0 {
            for reason in hit.notes {
                note_layout_degradation(reason);
            }
            tl.nesting_capped |= capped;
            return hit.widths;
        }
        tl.cache.tables.intrinsic.pop(&key);
        note_layout_degradation(LayoutDegradeReason::TableCacheMismatch);
    }
    let (widths, notes) =
        with_captured_notes(|| measure_unbreakable_width_uncached(tl, blocks, depth, layer));
    tl.cache
        .tables
        .intrinsic
        .put(key, CachedIntrinsic { widths, notes });
    widths
}

/// Issue #379 / #87 — post-conditions a content-keyed `TableBox` must
/// satisfy for the table (nesting `depth`, laid out at
/// `available_width_px`) it is about to stand in for: the row / cell
/// structure of [`cached_table_is_consistent`]; per row the header /
/// can't-split / exact-height flags its model row implies; one column
/// per autofit / grid column and the width they sum to; per cell the
/// padding resolved from the model (`bidiVisual` swaps the start / end
/// edges), an unsplit content offset, and content consistent with the
/// cell's blocks at the cell's content width ([`cell_content_is_consistent`]).
/// O(boxes + lines + runs) — a fraction of the layout a hit saves.
pub(crate) fn cached_table_tree_is_consistent(
    cached: &TableBox,
    table: &engine::Table,
    available_width_px: f32,
    depth: u32,
    scale: f32,
    sctx: StyleContext,
) -> bool {
    /* Issue #915 — the layout left out the rows that take no room. */
    let shown = sctx.hidden.shown_table(table);
    if !cached_table_is_consistent(cached, table, shown.as_ref()) {
        return false;
    }
    let table = shown.as_ref().map_or(table, |(seen, _)| seen);
    /* Issue #356 — the cells' paragraphs were laid out (and stamped)
    with their table-style layer: checked against the same view. */
    let styled = StyledTable::new(table, &sctx, depth, scale);
    let rtl = table.props.is_bidi_visual(sctx.table_styles);
    if cached.columns.len() != table.laid_out_columns()
        || cached.size.width.to_bits()
            != table_width_of(&cached.columns, styled.rooms.inside(available_width_px)).to_bits()
    {
        return false;
    }
    for (ri, (row_box, row)) in cached.rows.iter().zip(&table.rows).enumerate() {
        let props = styled.format.row(ri);
        let exact = matches!(props.height, Some(engine::RowHeight::Exact { twips }) if twips > 0);
        let at_least = match props.height {
            Some(engine::RowHeight::AtLeast { twips }) => twips_to_layout_px(twips, scale),
            _ => 0.0,
        };
        if row_box.header != props.header
            || row_box.cant_split != stays_whole(&props)
            || row_box.keep_next != keeps_with_next(row)
            || row_box.exact_height != exact
            || row_box.at_least.to_bits() != at_least.to_bits()
            || row_box.border_below.to_bits() != styled.rooms.below(ri).to_bits()
            || [row_box.border_opening, row_box.border_closing] != styled.rooms.part(ri)
            || row_box.spaced != styled.format.is_spaced()
        {
            return false;
        }
        for (ci, (cell_box, cell)) in row_box.cells.iter().zip(&row.cells).enumerate() {
            /* Issue #875 — margins and the borders' room; a cell that ends
            the table has the bottom border's on top. */
            let pad = styled.rooms.padding(&styled.format, (ri, ci), scale);
            let (visual_left, visual_right) = if rtl {
                (pad.end, pad.start)
            } else {
                (pad.start, pad.end)
            };
            if cell_box.content_offset != 0
                || cell_box.padding_top.to_bits() != pad.top.to_bits()
                || cell_box.padding_bottom < pad.bottom
                || cell_box.padding_left.to_bits() != visual_left.to_bits()
                || cell_box.padding_right.to_bits() != visual_right.to_bits()
            {
                return false;
            }
            /* The width the layout offered the cell's blocks — the same
            arithmetic, in the same order, as `layout_table_box_uncached`. */
            let content_width = (cell_box.size.width - pad.start - pad.end).max(0.0);
            /* Text that is turned (#1061) runs along the cell's height; beside
            a table it keeps the length that one asked for, also in a row that
            is higher (`cell_flow::fill_turned_cells`). */
            let content_width = cell_box.turn.map_or(content_width, |turn| {
                let mut blocks = cell_box.content.iter();
                let asked = blocks.find_map(LayoutBlock::as_paragraph);
                let holds_a_table = cell.blocks.iter().any(|b| b.as_table().is_some());
                asked
                    .filter(|_| holds_a_table)
                    .map_or(turn.length, |text| text.size.width)
            });
            let layer = styled.format.layer(ri, ci);
            if !cell_content_is_consistent(
                &cell_box.content,
                &cell.blocks,
                content_width,
                depth + 1,
                scale,
                sctx,
                layer,
            ) {
                return false;
            }
        }
    }
    true
}

/// Issue #379 — a cached cell's content against the cell's `blocks`
/// laid out at `content_width` (`depth` = the level a table among them
/// sits at): one paragraph box per paragraph
/// ([`cached_paragraph_is_consistent`] at the width the layout gave it),
/// a table past the cap as one box per flattened paragraph, a nested
/// table as a recursively consistent table box — and nothing else.
/// Issue #356 — a paragraph is checked as `layout_cell_blocks` laid it
/// out: under the cell's table-style `layer` (none for the paragraphs a
/// table past the cap flattens to).
/// Issue #623 — including the spacing it was stacked with.
/// Issue #857 — a hidden paragraph's box has no line.
#[allow(clippy::too_many_arguments)]
fn cell_content_is_consistent(
    content: &[LayoutBlock],
    blocks: &[engine::Block],
    content_width: f32,
    depth: u32,
    scale: f32,
    sctx: StyleContext,
    layer: Option<&engine::TableCellLayer>,
) -> bool {
    let paragraph_width = content_width.max(1.0);
    let mut boxes = content.iter();
    let collapsed = sctx.in_cell(layer).hidden.collapsed(blocks);
    let paragraph_ok = |p: &engine::Paragraph,
                        place: Place<'_>,
                        layer: Option<&engine::TableCellLayer>,
                        gone: bool,
                        b: Option<&LayoutBlock>| {
        let Some(LayoutBlock::Paragraph(pb)) = b else {
            return false;
        };
        if gone {
            return pb.is_collapsed() && pb.size.width.to_bits() == paragraph_width.to_bits();
        }
        let sctx = sctx.in_cell(layer);
        let p = sctx.cell_paragraph(p);
        cached_paragraph_is_consistent(pb, &p, paragraph_width)
            && paragraph_decor::decor_matches(pb, &p, sctx.theme, scale)
            && field_layout::fields_match(pb, &p)
            && (pb.flow.space_before, pb.flow.space_after)
                == paragraph_gap::gaps_px(&p, place, scale, sctx)
            && pb.flow.widow_control == sctx.widow_control(&p)
            && pb.flow.keep_lines == p.props.keep_lines_on()
    };
    let at = |i: usize| blocks.get(i);
    for (i, block) in blocks.iter().enumerate() {
        match block {
            engine::Block::Paragraph(p) => {
                let gone = collapsed.get(i) == Some(&true);
                if !paragraph_ok(p, Place::in_cell(&at, i), layer, gone, boxes.next()) {
                    return false;
                }
            }
            engine::Block::Table(t) if depth >= MAX_TABLE_LAYOUT_DEPTH => {
                for p in flatten_table_paragraphs(t) {
                    let gone = sctx.hidden.paragraph(p);
                    if !paragraph_ok(p, Place::alone(), None, gone, boxes.next()) {
                        return false;
                    }
                }
            }
            engine::Block::Table(t) => match boxes.next() {
                Some(LayoutBlock::Table(tb))
                    if cached_table_tree_is_consistent(
                        tb,
                        t,
                        content_width,
                        depth,
                        scale,
                        sctx,
                    ) => {}
                _ => return false,
            },
        }
    }
    boxes.next().is_none()
}

/// Estimated heap + inline bytes of a laid-out table (glyphs, runs,
/// lines, paragraph / cell / row boxes, nested tables) — the budget's
/// unit. Bounded recursion: laid-out tables nest at most
/// `MAX_TABLE_LAYOUT_DEPTH` deep.
pub(crate) fn table_box_bytes(table: &TableBox) -> usize {
    use std::mem::size_of;
    let bytes = size_of::<TableBox>() + table.columns.len() * size_of::<f32>();
    bytes + table.rows.iter().map(row_box_bytes).sum::<usize>()
}

/// The same of one row.
pub(crate) fn row_box_bytes(row: &TableRowBox) -> usize {
    use std::mem::size_of;
    let mut bytes = size_of::<TableRowBox>();
    for cell in &row.cells {
        bytes += size_of::<TableCellBox>();
        for block in &cell.content {
            bytes += match block {
                LayoutBlock::Paragraph(p) => paragraph_box_bytes(p),
                LayoutBlock::Table(t) => table_box_bytes(t),
            };
        }
    }
    bytes
}
