//! Issue #922 — the screen layout, made from the last one.
//!
//! A letter on page 400 changes one paragraph, but the layout used to walk
//! all of them. The flow is a chain: a page depends on what is in front of
//! it, and what is behind an edit comes out the same again as soon as the
//! flow stands where it stood before. So the last layout leaves a [`Point`]
//! behind every page, and the next one
//!
//! 1. starts at a point in front of the first block that changed and keeps
//!    the pages in front of it ([`Reuse::restore`]);
//! 2. lays out from there, passing one point it knows ([`Reuse::at_block`]):
//!    the flow must stand exactly where it stood, or nothing is reused;
//! 3. stops where, behind the last block that changed, it stands at a point
//!    of the last layout, and takes the pages behind it.
//!
//! What may differ besides the blocks is compared first ([`Inputs`]); a
//! layout that is not covered (field codes, `eachPage` notes, line numbers) is
//! made in full. Which blocks changed is read off their identity
//! (`engine::Vector`), so whoever changed them need not say. The page while an
//! IME composes is the layout of one more edited document.
//!
//! Issue #1337 — a note whose text changed is laid out anew where the flow
//! takes it from ([`Reuse::renew_notes`]), and a block that refers to it
//! counts as changed. A header or footer is put on the pages that show it
//! (`renewed_bands`).
//!
//! The rule that everything here keeps: the result is, box for box, the
//! layout made in full (`incremental_layout_tests`).

use super::*;
use block_paths::BlockPaths;
use changed_stories::{ChangedStories, in_a_band};
use kept_table::KeptTables;
use layout::FlowPoint;
use page_facts::PageFacts;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

#[path = "renewed_bands.rs"]
mod renewed_bands;

/// What the last screen layout left behind.
pub(super) struct LayoutMemory {
    inputs: Inputs,
    /// One per pass of the wrap loop, which always starts without cutouts.
    passes: Vec<Pass>,
    /// The notes laid out so far, by content width.
    note_tables: HashMap<u32, NoteTable>,
    kept_tables: KeptTables,
}

/// Everything a layout is made of besides the wrap plan and its depth.
struct Inputs {
    /// What is laid out ([`live_fields::LiveDoc::laid`]).
    doc: DocumentTree,
    live: live_fields::LiveDoc,
    sections: Vec<engine::Section>,
    bands: Vec<(engine::HeaderFooterRefs, engine::HeaderFooterRefs)>,
    markers: HashMap<engine::NoteAnchor, String>,
    /// The references to the notes, in their order.
    notes: Vec<engine::NoteReference>,
    /// Those that stand with the first of several references: the paginator
    /// asks this of the whole document (issue #319).
    notes_once: Arc<HashSet<engine::NoteAnchor>>,
    cfg: RenderConfig,
    scale: u32,
    fonts: u64,
    fields: engine::FieldEnv,
    active_empty_part: Option<(String, bool)>,
    /// What the fields ask of the pages.
    asked: page_texts::Asked,
}

/// One pass of the wrap loop.
#[derive(Default)]
struct Pass {
    plan: layout::WrapPlan,
    cull: Option<f32>,
    /// The pages as they came out, the last pass's with its text boxes laid
    /// out (`framed`). Those stand in the snapshot while it is valid.
    pages: Vec<PageBox>,
    paths: Vec<Vec<EngineBlockPath>>,
    facts: Vec<PageFacts>,
    framed: bool,
    total: usize,
    points: Vec<Point>,
    blank_sheets: Vec<usize>,
    /// The notes of the flow, of what lies below it, of each page behind it
    /// and of its text boxes.
    flow_notes: Vec<LayoutDegraded>,
    sink_notes: Vec<LayoutDegraded>,
    page_notes: Vec<(usize, LayoutDegraded)>,
    frame_notes: Vec<layout::LayoutDegradation>,
    end: End,
}

/// How a flow ended.
#[derive(Clone, Copy, Default)]
pub(super) struct End {
    pub(super) culled: bool,
    pub(super) open_from_page: Option<usize>,
    pub(super) processed: u32,
}

/// The flow at the top of a body block, the first one behind a finished page
/// that nothing changes any more.
#[derive(Clone)]
struct Point {
    section: usize,
    block: u32,
    flow: FlowPoint,
    /// The pages of the sections in front.
    emitted: usize,
    /// The height the cull counts for the finished pages.
    depth: f32,
    next_para_id: u32,
    endnotes_placed: Rc<HashSet<engine::NoteAnchor>>,
    /// Of the page being filled: where its blocks come from, and which may be
    /// laid out anew in a column of another width.
    paths: BlockPaths,
    reflow: Vec<(u32, LaidOut)>,
    number_in_front: u32,
    blank_sheets: usize,
    processed: u32,
    after_keep_next: bool,
    placed: Option<u32>,
    flow_notes: usize,
    sink_notes: usize,
}

/// The variables of [`Engine::build_pages_pass`] a point holds.
pub(super) struct Flow<'a, 'r> {
    pub(super) paginator: &'a mut Option<Paginator<'r>>,
    pub(super) block_paths: &'a mut BlockPaths,
    pub(super) emitted_pages: &'a mut Vec<PageBox>,
    /// Of the pages in front; those just laid out join them at the end
    /// ([`BlockPaths::follow`]).
    pub(super) emitted_paths: &'a mut Vec<Vec<EngineBlockPath>>,
    pub(super) number_in_front: &'a mut u32,
    pub(super) blank_sheets: &'a mut Vec<usize>,
    pub(super) next_para_id: &'a mut u32,
    pub(super) endnotes_placed: &'a mut HashSet<engine::NoteAnchor>,
    pub(super) processed_blocks: &'a mut u32,
    pub(super) after_keep_next: &'a mut bool,
    pub(super) placed: &'a mut Option<u32>,
    pub(super) degradations: &'a mut Vec<LayoutDegraded>,
    pub(super) reflow: &'r BodyColumnReflow<'r>,
}

/// What a layout does at the top of a block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Lay it out.
    On,
    /// The pages from here on are the last layout's.
    Join,
    /// The flow does not stand where it stood: nothing holds.
    Lost,
}

/// Which blocks of two documents are the same.
struct Change {
    /// The blocks in front of it are.
    first: u32,
    /// How many more the new document has.
    blocks: i64,
    /// A point is in front of the change up to this block: a paragraph's
    /// spacing looks for its neighbour, past what takes no part in the flow.
    reach_down: Option<u32>,
    /// And behind it from the one after this block, counted in the new
    /// document.
    reach_up: Option<u32>,
    /// So many sections in front begin at the same block with the same
    /// properties.
    head_sections: usize,
    /// So many at the end have the same properties and end at the same block.
    /// None when the notes come in another order: those at the end of the
    /// document are laid out behind the last section.
    tail_sections: usize,
}

/// The layout being made.
pub(super) struct Reuse {
    inputs: Inputs,
    /// The last one's passes, as far as they are not taken yet.
    old: Vec<Option<Pass>>,
    /// What to make it from; `None` makes it in full.
    change: Option<Change>,
    old_sections: usize,
    /// The document is the same: only the depth differs.
    unchanged: bool,
    note_tables: HashMap<u32, NoteTable>,
    /// Those of their notes whose text is another one now.
    stale_notes: Vec<engine::NoteAnchor>,
    /// The headers (`true`) and footers likewise, by relationship id, and the
    /// document in which they had the other text.
    stale_parts: Vec<(bool, String)>,
    was: Option<DocumentTree>,
    kept_tables: KeptTables,
    passes: Vec<Pass>,
    run: Run,
    lost: Option<Lost>,
    /// A float is held in its place ([`Self::held`]).
    held: bool,
}

/// Why a layout is made in full after all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    /// The flow did not stand where it stood: a rule is missing from
    /// [`Inputs`] or [`Point`].
    Mismatch(Option<u32>),
    /// The number of pages changed, and every page may show it.
    PageTotal,
    /// See [`Reuse::held`].
    Held,
}

/// The pass being made.
#[derive(Default)]
struct Run {
    /// The last layout's pass of the same number. What is kept in front is
    /// taken from it, and `points` begin with the one to pass.
    old: Option<Pass>,
    new: Pass,
    start: Option<Point>,
    /// The flow is to pass the first of the old points, behind so many pages.
    expects: bool,
    checked: usize,
    /// So many pages are the last layout's, of so many.
    kept: usize,
    old_total: usize,
    kept_facts: Vec<PageFacts>,
    /// From this page on they are again.
    joined: Option<usize>,
    /// The point it joined.
    at: usize,
    /// Pages that got another border.
    changed: Vec<usize>,
    /// Issue #1317 — pages of the last layout that say something else of the
    /// pages around them.
    retitled: Vec<usize>,
    /// The finished pages when the last point was made.
    seen: usize,
    endnotes: Rc<HashSet<engine::NoteAnchor>>,
}

/// One screen layout.
pub(super) struct Laid {
    pub(super) pages: Vec<PageBox>,
    pub(super) paths: Vec<Vec<EngineBlockPath>>,
    pub(super) facts: Vec<PageFacts>,
    pub(super) info: LazyLayoutInfo,
}

#[cfg(test)]
thread_local! {
    /// See [`FullLayouts`].
    static FULL_LAYOUTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// See [`tally`].
    static TALLY: std::cell::Cell<Tally> = const { std::cell::Cell::new(Tally::ZERO) };
}

/// Test-only: how the layouts of this thread came out.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Tally {
    pub(super) layouts: usize,
    /// Those that kept pages in front, took pages from behind.
    pub(super) kept: usize,
    pub(super) joined: usize,
    pub(super) pages: usize,
    pub(super) fresh_pages: usize,
    pub(super) lost: usize,
    pub(super) other_total: usize,
    /// Those that put a header or footer on the pages of the last one, and how
    /// many of them were read on one.
    pub(super) bands: usize,
    pub(super) shaped_bands: usize,
}

#[cfg(test)]
impl Tally {
    const ZERO: Self = Self {
        layouts: 0,
        kept: 0,
        joined: 0,
        pages: 0,
        fresh_pages: 0,
        lost: 0,
        other_total: 0,
        bands: 0,
        shaped_bands: 0,
    };

    fn count(f: impl FnOnce(&mut Self)) {
        TALLY.with(|t| {
            let mut tally = t.get();
            f(&mut tally);
            t.set(tally);
        });
    }
}

/// Test-only: while alive, no layout of this thread is made from the last.
#[cfg(test)]
pub(super) struct FullLayouts;

#[cfg(test)]
impl FullLayouts {
    pub(super) fn on() -> Self {
        FULL_LAYOUTS.with(|f| f.set(true));
        Self
    }
}

#[cfg(test)]
impl Drop for FullLayouts {
    fn drop(&mut self) {
        FULL_LAYOUTS.with(|f| f.set(false));
    }
}

/// Test-only: see [`Tally`].
#[cfg(test)]
pub(super) fn tally() -> Tally {
    TALLY.with(std::cell::Cell::get)
}

fn shift(v: u32, by: i64) -> u32 {
    (i64::from(v) + by).max(0) as u32
}

fn shift_path(path: &mut EngineBlockPath, by: i64) {
    if by != 0
        && let Some(engine::PathStep::Block(i)) = path.steps.first_mut()
    {
        *i = shift(*i, by);
    }
}

/// Whether two documents lay the same blocks out alike: everything the layout
/// reads beside the blocks, the sections and the other stories
/// ([`ChangedStories`]). Exhaustive, so a new field of the tree is classified
/// here.
pub(super) fn same_rules(a: &DocumentTree, b: &DocumentTree) -> bool {
    fn same_part<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
    let DocumentTree {
        blocks: _,
        body_section: _,
        headers: _,
        footers: _,
        footnote_stories: _,
        endnote_stories: _,
        media,
        footnote_props,
        endnote_props,
        settings,
        styles,
        table_styles,
        style_defaults,
        style_run_defaults,
        numbering,
        theme,
        charts,
        line_number_style,
        default_char_style,
        char_styles,
        hidden_shown,
        /* Nothing of it is on a page. */
        notes_dirty: _,
        comment_defs: _,
        comment_ranges: _,
        deleted_comments: _,
        decided_revision_ids: _,
        styles_dirty: _,
        hf_dirty: _,
        hf_copied_from: _,
        settings_dirty: _,
        document_root_attrs: _,
        part_root_attrs: _,
        document_envelope: _,
        source_package: _,
    } = a;
    media.same(&b.media)
        && styles.same(&b.styles)
        && table_styles.same(&b.table_styles)
        && char_styles.same(&b.char_styles)
        && (Arc::ptr_eq(numbering, &b.numbering) || *numbering == b.numbering)
        && same_part(theme, &b.theme)
        && same_part(charts, &b.charts)
        && *footnote_props == b.footnote_props
        && *endnote_props == b.endnote_props
        && same_settings(settings, &b.settings)
        && *style_defaults == b.style_defaults
        && *style_run_defaults == b.style_run_defaults
        && *line_number_style == b.line_number_style
        && *default_char_style == b.default_char_style
        /* Issue #910 — which only says something where text is hidden: that
        is read when the view was turned, never for a key. */
        && (*hidden_shown == b.hidden_shown || !a.hides_text() && !b.hides_text())
}

/// Whether two documents' settings lay a page out alike: all but the data
/// behind the content controls, which changes with every letter typed into a
/// bound one (issue #1190).
fn same_settings(a: &engine::DocumentSettings, b: &engine::DocumentSettings) -> bool {
    if a.bound.same(&b.bound) {
        return a == b;
    }
    let mut b = b.clone();
    b.bound = a.bound.clone();
    *a == b
}

/// Whether two sections, wherever they stand, lay a page out alike.
fn same_section(a: &engine::Section, b: &engine::Section) -> bool {
    let mut b = b.clone();
    b.start_block = a.start_block;
    b.end_block = a.end_block;
    *a == b
}

impl Inputs {
    /// Whether everything but the blocks and the sections is the same.
    fn same_beside_blocks(&self, other: &Self) -> bool {
        let Self {
            doc,
            /* Its blocks are compared as those of `doc`. */
            live: _,
            sections: _,
            bands: _,
            markers,
            notes: _,
            notes_once,
            cfg,
            scale,
            fonts,
            /* Compared in `same_fields`. */
            fields: _,
            active_empty_part,
            /* Fields in a block or in one of the parts compared below. */
            asked: _,
        } = self;
        *scale == other.scale
            && *fonts == other.fonts
            && *cfg == other.cfg
            && self.same_fields(other)
            && *active_empty_part == other.active_empty_part
            && *markers == other.markers
            && *notes_once == other.notes_once
            && same_rules(doc, &other.doc)
    }

    /// Whether the fields are told the same in both. Every save moves a time of
    /// the file (issue #1068): that counts only where a field shows one.
    fn same_fields(&self, other: &Self) -> bool {
        self.fields == other.fields
            || (self.fields.same_but_for_the_file(&other.fields) && !self.doc.shows_file_times())
    }

    /// The height of the tallest page.
    fn tallest(&self) -> f32 {
        let heights = self.sections.iter().map(|s| s.page_geometry().height);
        heights.fold(0.0, f32::max) * f32::from_bits(self.scale)
    }

    /// The notes, headers and footers whose text differs from `old`'s, `None`
    /// when a note stands with a header or footer and one of the two changed:
    /// it takes its room from the text of every page.
    fn stories_changed_since(&self, old: &Self) -> Option<ChangedStories> {
        let changed = ChangedStories::between(&old.doc, &self.doc)?;
        let asked_for = old.notes.iter().chain(&self.notes);
        let mut banded = asked_for.filter(|r| in_a_band(r));
        let gives_way =
            banded.any(|r| !changed.parts.is_empty() || changed.notes.contains(&r.anchor));
        (!gives_way).then_some(changed)
    }

    /// The blocks at which the flow takes in what `notes` say: a footnote
    /// with the line that refers to it, an endnote behind the last block of
    /// its section or of the document.
    fn blocks_with_notes<'a>(
        &'a self,
        notes: &'a [engine::NoteAnchor],
    ) -> impl Iterator<Item = u32> + 'a {
        let last = (self.doc.blocks.len() as u32).saturating_sub(1);
        let asked_for = self.notes.iter().filter(|r| notes.contains(&r.anchor));
        asked_for.map(move |r| match r.anchor.kind {
            engine::NoteKind::Footnote => r.top_block,
            engine::NoteKind::Endnote => {
                let mut sections = self.sections.iter();
                let section = sections.find(|s| r.top_block < s.end_block);
                let at_its_end = section.filter(|s| {
                    let props = self.doc.resolved_note_props(r.anchor.kind, Some(s));
                    props.position == engine::NotePosition::SectEnd
                });
                at_its_end.map_or(last, |s| s.end_block.saturating_sub(1))
            }
        })
    }

    /// Whether block `i` of the document ends a neighbour's search
    /// ([`paragraph_gap::is_neighbour`]). Issue #185 — a table beside the text
    /// is laid out by what is around it.
    fn holds(&self, i: u32, sctx: StyleContext) -> bool {
        self.doc
            .blocks
            .get(i as usize)
            .is_some_and(|b| paragraph_gap::is_neighbour(b, sctx) && !floating_table::is_beside(b))
    }

    /// What of `old` is the same in `self`, where the text of `notes` differs.
    fn change_from(&self, old: &Self, notes: &[engine::NoteAnchor]) -> Change {
        let (a, b) = (&old.doc.blocks, &self.doc.blocks);
        let (len_a, len_b) = (a.len(), b.len());
        let (mut first, back) = a.common_ends(b);
        /* Blocks that are the same and refer to a changed note. */
        let mut others: Vec<(usize, usize)> = Vec::new();
        for (inputs, len) in [(old, len_a), (self, len_b)] {
            let with_notes = inputs.blocks_with_notes(notes);
            others.extend(with_notes.map(|block| (block as usize, len)));
        }
        for (block, _) in &others {
            first = first.min(*block);
        }
        let mut tail = back.min(len_a - first).min(len_b - first);
        for (block, len) in others {
            tail = tail.min(len.saturating_sub(block + 1));
        }
        let behind = len_b - tail;
        let sctx = StyleContext::of(&self.doc);
        let (first, behind, blocks) = (first as u32, behind as u32, len_b as i64 - len_a as i64);

        let head_sections = old
            .sections
            .iter()
            .zip(&self.sections)
            .take_while(|(a, b)| a.start_block == b.start_block && same_section(a, b))
            .count();
        let anchors = |inputs: &Self| inputs.notes.iter().map(|r| r.anchor).collect::<Vec<_>>();
        let same_notes = anchors(old) == anchors(self);
        let tail_sections = old
            .sections
            .iter()
            .zip(&old.bands)
            .rev()
            .zip(self.sections.iter().zip(&self.bands).rev())
            .take_while(|((a, bands_a), (b, bands_b))| {
                shift(a.end_block, blocks) == b.end_block
                    && bands_a == bands_b
                    && same_section(a, b)
            })
            .take_while(|_| same_notes)
            .count();
        Change {
            first,
            blocks,
            reach_down: (0..first).rev().find(|&i| self.holds(i, sctx)),
            reach_up: (behind..len_b as u32).find(|&i| self.holds(i, sctx)),
            head_sections,
            tail_sections,
        }
    }
}

impl Point {
    /// The point in a document that has so many more blocks and paragraphs in
    /// front of it.
    fn move_by(&mut self, blocks: i64, ids: i64, sections: i64) {
        self.section = (self.section as i64 + sections).max(0) as usize;
        self.block = shift(self.block, blocks);
        self.next_para_id = shift(self.next_para_id, ids);
        self.processed = shift(self.processed, blocks);
        self.placed = self.placed.map(|p| shift(p, blocks));
        self.flow.renumber(ids);
        self.paths.move_by(blocks, ids);
        for (id, laid_out) in &mut self.reflow {
            *id = shift(*id, ids);
            laid_out.block = shift(laid_out.block, blocks);
        }
    }

    /// Whether the flow stands at the same place: what is laid out from here
    /// on comes out the same.
    fn is_where(&self, other: &Self) -> bool {
        let Self {
            section,
            block,
            flow,
            emitted,
            depth,
            next_para_id,
            endnotes_placed,
            paths,
            reflow,
            number_in_front,
            blank_sheets,
            processed,
            after_keep_next,
            placed,
            /* What was said about the pages in front. */
            flow_notes: _,
            sink_notes: _,
        } = self;
        *section == other.section
            && *block == other.block
            && *emitted == other.emitted
            && depth.to_bits() == other.depth.to_bits()
            && *next_para_id == other.next_para_id
            && *number_in_front == other.number_in_front
            && *blank_sheets == other.blank_sheets
            && *processed == other.processed
            && *after_keep_next == other.after_keep_next
            && *placed == other.placed
            && *paths == other.paths
            && *reflow == other.reflow
            && *endnotes_placed == other.endnotes_placed
            && flow.is_where(&other.flow)
    }

    /// How many pages are in front of it.
    fn finished(&self) -> usize {
        self.emitted + self.flow.finished()
    }
}

/// How far one layout of a document goes.
pub(super) struct Band<'a> {
    pub(super) pages: &'a [PageBox],
    pub(super) open_from_page: Option<usize>,
    /// How many blocks of the document are not laid out.
    pub(super) blocks_behind: u32,
}

impl<'a> Band<'a> {
    pub(super) fn of(pages: &'a [PageBox], info: &LazyLayoutInfo) -> Self {
        Self {
            pages,
            open_from_page: info.open_from_page,
            blocks_behind: info.remaining_blocks,
        }
    }

    /// Issue #87 — what is wrong between two layouts of the same document: the
    /// deeper one has the pages of the other. Which of them is the deeper one, the
    /// blocks say and not the pages. A layout goes a little further than the window
    /// shows, so behind a zoom in the next one stops sooner, often on the very page
    /// the last one ended on.
    pub(super) fn mismatch(&self, next: &Self) -> Option<layout::FastPathMismatch> {
        if self.blocks_behind >= next.blocks_behind {
            return layout::verify_prefix_open(self.pages, next.pages, self.open_from_page).err();
        }
        /* The rest of a note can have a page of its own where the text stops. */
        if next.pages.len() > self.pages.len() {
            return None;
        }
        let open = [self.open_from_page, next.open_from_page];
        let open = open.into_iter().flatten().min();
        layout::verify_prefix_open(next.pages, self.pages, open).err()
    }
}

/// The first paragraph the two plans say something else about.
fn plans_differ_from(a: &layout::WrapPlan, b: &layout::WrapPlan) -> u32 {
    let (mut a, mut b) = (a.iter(), b.iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => return u32::MAX,
            (Some((id, _)), None) | (None, Some((id, _))) => return *id,
            (Some(x), Some(y)) if x == y => {}
            (Some((x, _)), Some((y, _))) => return *x.min(y),
        }
    }
}

impl Reuse {
    fn new(inputs: Inputs, last: Option<LayoutMemory>) -> Self {
        let kept_tables = KeptTables::default().next_layout(&inputs.doc);
        let mut reuse = Self {
            inputs,
            old: Vec::new(),
            change: None,
            old_sections: 0,
            unchanged: false,
            note_tables: HashMap::new(),
            stale_notes: Vec::new(),
            stale_parts: Vec::new(),
            was: None,
            kept_tables,
            passes: Vec::new(),
            run: Run::default(),
            lost: None,
            held: false,
        };
        if let Some(last) = last
            && reuse.inputs.same_beside_blocks(&last.inputs)
            && let Some(changed) = reuse.inputs.stories_changed_since(&last.inputs)
        {
            let change = reuse.inputs.change_from(&last.inputs, &changed.notes);
            reuse.unchanged = change.blocks == 0
                && change.first as usize == reuse.inputs.doc.blocks.len()
                && last.inputs.sections == reuse.inputs.sections;
            reuse.old_sections = last.inputs.sections.len();
            reuse.change = Some(change);
            reuse.note_tables = last.note_tables;
            reuse.stale_notes = changed.notes;
            reuse.stale_parts = changed.parts;
            reuse.was = Some(last.inputs.doc);
            reuse.kept_tables = last.kept_tables.next_layout(&reuse.inputs.doc);
            reuse.old = last.passes.into_iter().map(Some).collect();
        }
        reuse
    }

    /// The same layout, made in full.
    fn afresh(self) -> Self {
        Self::new(self.inputs, None)
    }

    /// Issue #1071 — the long tables of the last layout.
    pub(super) fn kept_tables(&mut self) -> &mut KeptTables {
        &mut self.kept_tables
    }

    pub(super) fn is_lost(&self) -> bool {
        self.lost.is_some()
    }

    /// A float does not come to rest and is held in its place
    /// ([`layout::WrapConvergence`]), so these pages are not what the flow
    /// made of them: this layout is not made from the last one, nor the next
    /// one from this. Whether it is lost now.
    pub(super) fn held(&mut self) -> bool {
        self.held = true;
        if self.change.is_some() {
            self.lost = Some(Lost::Held);
        }
        self.is_lost()
    }

    /// Issue #1337 — lay the notes whose text changed out (`lay`, at a width),
    /// in the tables and for every point that takes notes from them.
    pub(super) fn renew_notes(
        &mut self,
        mut lay: impl FnMut(engine::NoteAnchor, f32) -> Option<layout::NoteBody>,
    ) {
        let stale = std::mem::take(&mut self.stale_notes);
        if stale.is_empty() {
            return;
        }
        let passes = self.old.iter_mut().flatten();
        let mut points: Vec<&mut Point> = passes.flat_map(|pass| &mut pass.points).collect();
        let none = Arc::default();
        for (width, (bodies, _)) in &mut self.note_tables {
            /* The points let go of the table first: it is changed, not
            copied with all its notes. */
            let table = Arc::as_ptr(bodies);
            let mut held: Vec<&mut Arc<_>> = points
                .iter_mut()
                .flat_map(|p| p.flow.note_tables_mut())
                .filter(|notes| std::ptr::eq(Arc::as_ptr(notes), table))
                .collect();
            for notes in &mut held {
                **notes = Arc::clone(&none);
            }
            let known = Arc::make_mut(bodies);
            for anchor in &stale {
                if let Some(body) = known.get_mut(anchor)
                    && let Some(now) = lay(*anchor, f32::from_bits(*width))
                {
                    *body = now;
                }
            }
            for notes in held {
                *notes = Arc::clone(bodies);
            }
        }
    }

    /// Open a pass against `plan` that goes `cull` deep. The notes laid out
    /// before are handed over.
    pub(super) fn begin(
        &mut self,
        plan: &layout::WrapPlan,
        cull: Option<f32>,
    ) -> HashMap<u32, NoteTable> {
        let mut run = Run {
            new: Pass {
                plan: plan.clone(),
                cull,
                ..Pass::default()
            },
            ..Run::default()
        };
        let old = self.old.get_mut(self.passes.len()).and_then(Option::take);
        let old = old.filter(|old| old.pages.len() == old.total && old.paths.len() == old.total);
        if let (Some(change), Some(mut old)) = (&self.change, old) {
            let differs = plans_differ_from(&old.plan, plan);
            /* The last flow came by it under a budget no deeper, or the one
            in front of it cannot have stopped this one either. */
            let reached = |p: &Point| match (cull, old.cull) {
                (Some(budget), Some(then)) if then <= budget => true,
                (Some(budget), _) => p.depth + self.inputs.tallest() < budget,
                (None, _) => true,
            };
            let known = old
                .points
                .iter()
                .take_while(|p| {
                    p.section < change.head_sections
                        && change.reach_down.is_some_and(|j| p.block <= j)
                        && p.next_para_id <= differs
                        && reached(p)
                })
                .count();
            run.old_total = old.total;
            run.expects = known > 0;
            /* One point is passed again before the change. */
            if let Some(start) = known.checked_sub(2) {
                let rest = old.points.split_off(start + 1);
                run.start = old.points.last().cloned();
                run.new.points = std::mem::replace(&mut old.points, rest);
            }
            let next = old.points.first().filter(|_| run.expects);
            run.checked = next.map_or(0, Point::finished);
            run.old = Some(old);
        }
        self.run = run;
        std::mem::take(&mut self.note_tables)
    }

    /// The section's pages are kept: nothing of it is laid out.
    pub(super) fn skips(&self, section: usize) -> bool {
        let start = self.run.start.as_ref();
        start.is_some_and(|p| section < p.section)
    }

    /// Stand where the pass starts, once its section is opened. The block it
    /// goes on with.
    pub(super) fn restore(&mut self, section: usize, flow: &mut Flow<'_, '_>) -> Option<u32> {
        let run = &mut self.run;
        let p = run.start.take_if(|p| p.section == section)?;
        let old = run.old.as_mut()?;
        let kept = p.finished();
        let mut pages = std::mem::take(&mut old.pages);
        old.pages = pages.split_off(kept);
        let own = pages.split_off(p.emitted);
        let mut paths = std::mem::take(&mut old.paths);
        old.paths = paths.split_off(kept);
        if old.facts.len() == run.old_total {
            run.kept_facts = std::mem::take(&mut old.facts);
            old.facts = run.kept_facts.split_off(kept);
        }

        for (id, laid_out) in p.reflow {
            flow.reflow.register(id, laid_out);
        }
        /* The place may be older than the last save (`same_fields`). */
        let paginator = Paginator::resumed(&p.flow, own, Some(flow.reflow));
        *flow.paginator = Some(paginator.with_field_env(self.inputs.fields.clone()));
        *flow.block_paths = p.paths;
        *flow.emitted_pages = pages;
        *flow.emitted_paths = paths;
        *flow.number_in_front = p.number_in_front;
        *flow.blank_sheets = old.blank_sheets[..p.blank_sheets].to_vec();
        *flow.next_para_id = p.next_para_id;
        *flow.endnotes_placed = (*p.endnotes_placed).clone();
        *flow.processed_blocks = p.processed;
        *flow.after_keep_next = p.after_keep_next;
        *flow.placed = p.placed;
        *flow.degradations = old.flow_notes[..p.flow_notes].to_vec();
        LAYOUT_NOTES.with(|n| *n.borrow_mut() = old.sink_notes[..p.sink_notes].to_vec());

        run.kept = kept;
        run.seen = kept;
        run.endnotes = p.endnotes_placed;
        let notes = old.page_notes.iter().filter(|(page, _)| *page < kept);
        run.new.page_notes = notes.cloned().collect();
        Some(p.block)
    }

    /// The flow is at the top of `block` of `section`; a drop cap `waits` for
    /// its paragraph or not. `depth` is the height the cull counts for the
    /// finished pages.
    pub(super) fn at_block(
        &mut self,
        section: usize,
        block: u32,
        waits: bool,
        flow: &mut Flow<'_, '_>,
        depth: impl Fn(&[PageBox], &Paginator<'_>) -> f32,
    ) -> Step {
        let run = &mut self.run;
        let Some(pag) = flow.paginator.as_mut() else {
            return Step::On;
        };
        let finished = flow.emitted_pages.len() + pag.page_count_emitted();
        let is_point = finished != run.seen && !waits && pag.pages_are_final();
        let old_points = run.old.as_ref().map_or(&[][..], |old| &old.points);
        let due = run.expects && old_points.first().is_some_and(|p| p.block <= block);
        if !is_point {
            if due {
                self.lost = Some(Lost::Mismatch(Some(finished as u32)));
                return Step::Lost;
            }
            return Step::On;
        }
        run.seen = finished;
        if run.endnotes.len() != flow.endnotes_placed.len() {
            run.endnotes = Rc::new(flow.endnotes_placed.clone());
        }
        flow.degradations
            .extend(pag.take_notes().into_iter().map(bridge_degradation));
        let state = pag.flow_point();
        let reflow = {
            let known = flow.reflow.blocks.borrow();
            let ids = state.blocks().iter().filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.source_paragraph_id),
                LayoutBlock::Table(_) => None,
            });
            ids.filter_map(|id| Some((id, known.get(&id)?.clone())))
                .collect()
        };
        let now = Point {
            section,
            block,
            emitted: flow.emitted_pages.len(),
            depth: depth(flow.emitted_pages, pag),
            next_para_id: *flow.next_para_id,
            endnotes_placed: Rc::clone(&run.endnotes),
            paths: flow
                .block_paths
                .of_blocks(state.blocks(), state.tables_beside()),
            reflow,
            number_in_front: *flow.number_in_front,
            blank_sheets: flow.blank_sheets.len(),
            processed: *flow.processed_blocks,
            after_keep_next: *flow.after_keep_next,
            placed: *flow.placed,
            flow_notes: flow.degradations.len(),
            sink_notes: LAYOUT_NOTES.with(|n| n.borrow().len()),
            flow: state,
        };
        if due {
            if !old_points.first().is_some_and(|then| then.is_where(&now)) {
                self.lost = Some(Lost::Mismatch(Some(finished as u32)));
                return Step::Lost;
            }
            run.expects = false;
        } else if let Some(q) = self.meets(&now, flow.blank_sheets) {
            self.run.joined = Some(finished);
            self.run.at = q;
            return Step::Join;
        }
        self.run.new.points.push(now);
        Step::On
    }

    /// The point of the last layout the flow stands at, when everything
    /// behind it is the same.
    fn meets(&self, now: &Point, blank_sheets: &[usize]) -> Option<usize> {
        let run = &self.run;
        let (change, old) = (self.change.as_ref()?, run.old.as_ref()?);
        if change.reach_up.is_none_or(|j| now.block <= j) {
            return None;
        }
        let block = shift(now.block, -change.blocks);
        let q = old.points.binary_search_by_key(&block, |p| p.block).ok()?;
        let then = &old.points[q];
        if then.finished() != now.finished()
            || self.old_sections - then.section > change.tail_sections
        {
            return None;
        }
        /* The last flow must have ended where this one would. */
        if run.new.cull.map(f32::to_bits) != old.cull.map(f32::to_bits) {
            let gap = render::scene::PAGE_GAP_PT * f32::from_bits(self.inputs.scale);
            let behind = old.pages.iter().skip(now.finished() - run.kept);
            let whole = now.depth + gap + behind.map(|p| p.size.height + gap).sum::<f32>();
            let whole = whole + self.inputs.tallest();
            if old.end.culled || run.new.cull.is_some_and(|budget| whole >= budget) {
                return None;
            }
        }
        let ids = i64::from(now.next_para_id) - i64::from(then.next_para_id);
        let mut moved = then.clone();
        moved.move_by(change.blocks, ids, self.more_sections());
        let cuts = |plan: &layout::WrapPlan, from: u32, by: i64| -> Vec<_> {
            let cuts = plan.range(from..);
            cuts.map(|(id, cuts)| (shift(*id, by), cuts.clone()))
                .collect()
        };
        (moved.is_where(now)
            && old.blank_sheets[..then.blank_sheets] == *blank_sheets
            && cuts(&old.plan, then.next_para_id, ids) == cuts(&run.new.plan, now.next_para_id, 0))
        .then_some(q)
    }

    /// How many more sections the new document has.
    fn more_sections(&self) -> i64 {
        self.inputs.sections.len() as i64 - self.old_sections as i64
    }

    /// Append the pages of the last layout the flow joined, and say how that
    /// one ended: culled or not, and from which page on it is open. `None`
    /// when the flow went to its own end.
    pub(super) fn join(&mut self, flow: &mut Flow<'_, '_>) -> Option<(bool, Option<usize>)> {
        let sections = self.more_sections();
        let blocks = self.change.as_ref()?.blocks;
        let run = &mut self.run;
        let (at, q) = (run.joined?, run.at);
        let old = run.old.as_mut()?;
        let mut pages = flow.paginator.take()?.into_finished();
        let (id, flow_notes, sink_notes, blank_sheets) = {
            let p = &old.points[q];
            (p.next_para_id, p.flow_notes, p.sink_notes, p.blank_sheets)
        };
        let ids = i64::from(*flow.next_para_id) - i64::from(id);

        flow.emitted_pages.append(&mut pages);
        flow.block_paths
            .follow(flow.emitted_pages, flow.emitted_paths);
        let mut tail = old.pages.split_off(at - run.kept);
        let mut tail_paths = old.paths.split_off(at - run.kept);
        if ids != 0 {
            for block in tail.iter_mut().flat_map(|p| &mut p.blocks) {
                layout::renumber_paragraphs(block, ids);
            }
        }
        if blocks != 0 {
            for path in tail_paths.iter_mut().flatten() {
                shift_path(path, blocks);
            }
        }
        flow.emitted_pages.append(&mut tail);
        flow.emitted_paths.append(&mut tail_paths);
        flow.blank_sheets
            .extend_from_slice(&old.blank_sheets[blank_sheets..]);
        *flow.processed_blocks = shift(old.end.processed, blocks);

        /* What the last layout said from here on, behind what this one did. */
        let more_flow = flow.degradations.len() as i64 - flow_notes as i64;
        flow.degradations
            .extend_from_slice(&old.flow_notes[flow_notes..]);
        let more_sink = LAYOUT_NOTES.with(|n| {
            let mut n = n.borrow_mut();
            let more = n.len() as i64 - sink_notes as i64;
            n.extend_from_slice(&old.sink_notes[sink_notes..]);
            more
        });
        let notes = old.page_notes.iter().filter(|(page, _)| *page >= at);
        run.new.page_notes.extend(notes.cloned());

        for mut p in old.points.drain(q..) {
            p.move_by(blocks, ids, sections);
            p.flow_notes = (p.flow_notes as i64 + more_flow) as usize;
            p.sink_notes = (p.sink_notes as i64 + more_sink) as usize;
            run.new.points.push(p);
        }
        Some((old.end.culled, old.end.open_from_page))
    }

    /// The pages of the pass that are laid out anew, of `total`: only they go
    /// through what comes behind the flow.
    pub(super) fn fresh(&self, total: usize) -> Range<usize> {
        self.run.kept..self.run.joined.unwrap_or(total)
    }

    /// The numbers the text gives the notes, and those several places ask for:
    /// read once for the layout, not by each of its passes.
    pub(super) fn notes(&self) -> (NoteNumbers, Arc<HashSet<engine::NoteAnchor>>) {
        let numbers = NoteNumbers::in_order_of_the_text(self.inputs.markers.clone());
        (numbers, Arc::clone(&self.inputs.notes_once))
    }

    /// What the fields of the document ask of its pages.
    pub(super) fn asked(&self) -> page_texts::Asked {
        self.inputs.asked.clone()
    }

    /// Issue #1317 — the finished `pages` are to say `texts` of the pages
    /// around them: which of the last layout's say something else so far. Where
    /// that may move their text, they are laid out again.
    pub(super) fn retitle(
        &mut self,
        asked: &page_texts::Asked,
        pages: &[PageBox],
        texts: &[engine::PageTexts],
    ) {
        let fresh = self.fresh(pages.len());
        let said = pages.iter().map(|page| &page.decor.texts).zip(texts);
        let old = said.enumerate().filter(|(page, _)| !fresh.contains(page));
        let mut other = Vec::new();
        for (page, (then, now)) in old.filter(|(_, (then, now))| then != now) {
            if asked.moves_text(then, now) {
                self.lost = Some(Lost::PageTotal);
            }
            other.push(page);
        }
        self.run.retitled = other;
    }

    /// The pages [`Self::retitle`] found.
    pub(super) fn retitled(&self) -> Vec<usize> {
        self.run.retitled.clone()
    }

    /// Whether what is behind the flow can be done for the fresh pages alone.
    pub(super) fn settle(&mut self, total: usize) -> bool {
        let reused = self.fresh(total) != (0..total);
        if reused && self.inputs.asked.total && total != self.run.old_total {
            self.lost = Some(Lost::PageTotal);
        }
        !self.is_lost()
    }

    /// Close the pass of `total` pages. `changed` ones do not look as they did
    /// in the last layout. Of the notes on single pages it has those of the
    /// fresh ones; the others join them.
    pub(super) fn end(
        &mut self,
        total: usize,
        end: End,
        blank_sheets: Vec<usize>,
        changed: Vec<usize>,
        notes: &mut PassNotes,
        note_tables: HashMap<u32, NoteTable>,
    ) {
        self.run.changed = changed;
        let mut pass = std::mem::take(&mut self.run.new);
        notes.pages.append(&mut pass.page_notes);
        engine::sort::by_key(&mut notes.pages, |(page, _)| *page);
        pass.page_notes = notes.pages.clone();
        pass.flow_notes = notes.flow.clone();
        pass.sink_notes = notes.sink.clone();
        pass.blank_sheets = blank_sheets;
        pass.total = total;
        pass.end = end;
        self.note_tables = note_tables;
        self.passes.push(pass);
    }

    /// The pass was not the last one: its pages stay for the next layout.
    pub(super) fn keep(&mut self, pages: Vec<PageBox>, paths: Vec<Vec<EngineBlockPath>>) {
        if let Some(pass) = self.passes.last_mut() {
            pass.pages = pages;
            pass.paths = paths;
        }
    }

    /// The pages of the last pass whose text boxes are not laid out, or say
    /// something else now.
    pub(super) fn unframed(&self, total: usize) -> Vec<usize> {
        if self.run.old.as_ref().is_some_and(|old| old.framed) {
            let other = self.run.retitled.iter().copied();
            self.fresh(total).chain(other).collect()
        } else {
            (0..total).collect()
        }
    }

    /// The notes of the text boxes of all pages, `fresh` those of the pages
    /// just laid out.
    pub(super) fn frame_notes(
        &mut self,
        total: usize,
        mut fresh: Vec<layout::LayoutDegradation>,
    ) -> Vec<layout::LayoutDegradation> {
        let unframed = self.unframed(total);
        if let Some(old) = &self.run.old {
            let kept = old.frame_notes.iter();
            fresh.extend(kept.filter(|n| !unframed.contains(&(n.page as usize))));
            engine::sort::by_key(&mut fresh, |n| n.page);
        }
        if let Some(pass) = self.passes.last_mut() {
            pass.framed = true;
            pass.frame_notes = fresh.clone();
        }
        fresh
    }

    /// Check what the last layout knew of the fresh pages, and give every page
    /// its facts. A page that came out the same keeps its name, so nobody
    /// paints it again.
    fn finish(mut self, mut built: Built) -> Result<(Laid, Option<LayoutMemory>), Box<Self>> {
        let (pages, paths) = (&built.0, &built.2);
        let total = pages.len();
        let fresh = self.fresh(total);
        let run = std::mem::take(&mut self.run);
        let old = run.old.unwrap_or_default();
        let differs = || {
            let known = run.checked.saturating_sub(run.kept);
            let mut pairs = pages[fresh.clone()].iter().zip(&old.pages).take(known);
            let page = pairs.position(|(now, then)| now != then && !same_but_titled(now, then))?;
            Some(Some((run.kept + page) as u32))
        };
        let shorter = || {
            if !self.unchanged || !old.end.culled || old.pages.len() > total - run.kept {
                return None;
            }
            let open = |page: Option<usize>| page.map(|p| p.saturating_sub(run.kept));
            let then = Band {
                pages: &old.pages,
                open_from_page: open(old.end.open_from_page),
                blocks_behind: (self.inputs.doc.blocks.len() as u32)
                    .saturating_sub(old.end.processed),
            };
            let now = Band {
                pages: &pages[run.kept..],
                open_from_page: open(built.3.open_from_page),
                blocks_behind: built.3.remaining_blocks,
            };
            let wrong = then.mismatch(&now)?;
            Some(fast_path_mismatch_page(wrong).map(|p| p + run.kept as u32))
        };
        /* What reused nothing is the layout made in full. */
        let reused = fresh != (0..total);
        if let Some(page) = reused.then(|| differs().or_else(shorter)).flatten() {
            self.lost = Some(Lost::Mismatch(page));
            return Err(Box::new(self));
        }
        let blocks = self.change.as_ref().map_or(0, |c| c.blocks);
        let known = run.kept_facts.len() == run.kept
            && (old.facts.len() == run.old_total - run.kept || run.old_total == 0);
        let facts = if known {
            let mut then = old.facts;
            let tail = then.split_off(then.len().min(fresh.len()));
            let tail = if run.joined.is_some() {
                tail
            } else {
                Vec::new()
            };
            let mut facts = run.kept_facts;
            page_facts::extend(&mut facts, pages, paths, fresh.clone());
            let named = facts[fresh.clone()].iter_mut().zip(&pages[fresh.clone()]);
            for ((now, page), (then, old)) in named.zip(then.iter().zip(&old.pages)) {
                if same_page(page, old) {
                    now.stamp = then.stamp;
                }
            }
            page_facts::append(&mut facts, tail, pages, paths, blocks);
            let other = run.changed.iter().chain(&run.retitled);
            for page in other.filter(|i| !fresh.contains(i)) {
                facts[*page].rename();
            }
            facts
        } else {
            page_facts::facts_of(pages, paths)
        };
        #[cfg(test)]
        Tally::count(|t| {
            t.layouts += 1;
            t.kept += usize::from(run.kept > 0);
            t.joined += usize::from(run.joined.is_some());
            t.pages += total;
            t.fresh_pages += fresh.len();
        });
        let memory = (!self.held).then_some(LayoutMemory {
            inputs: self.inputs,
            passes: self.passes,
            note_tables: self.note_tables,
            kept_tables: self.kept_tables,
        });
        let laid = Laid {
            pages: std::mem::take(&mut built.0),
            paths: std::mem::take(&mut built.2),
            facts,
            info: built.3,
        };
        Ok((laid, memory))
    }
}

/// What a pass has to say about its flow, about what lies below the flow, and
/// about the pages behind it.
pub(super) struct PassNotes {
    pub(super) flow: Vec<LayoutDegraded>,
    pub(super) sink: Vec<LayoutDegraded>,
    pub(super) pages: Vec<(usize, LayoutDegraded)>,
}

impl PassNotes {
    pub(super) fn all(self) -> Vec<LayoutDegraded> {
        let pages = self.pages.into_iter().map(|(_, note)| note);
        self.flow
            .into_iter()
            .chain(self.sink)
            .chain(pages)
            .collect()
    }
}

/// Whether two pages differ in nothing but what they say of the pages around
/// them: one in front of all headings shows the title of the first.
fn same_but_titled(a: &PageBox, b: &PageBox) -> bool {
    let untitled = |page: &PageBox| {
        let mut page = page.clone();
        page.decor.texts = engine::PageTexts::default();
        (page.header, page.footer) = (None, None);
        page
    };
    a.decor.texts != b.decor.texts && untitled(a) == untitled(b)
}

/// Whether two pages show the same. A text box is equal to another by what it
/// is made of, and a page whatever bars it shows beside changed lines; its
/// story and the bars are compared here.
pub(super) fn same_page(a: &PageBox, b: &PageBox) -> bool {
    fn same_stories(a: &[layout::FloatBox], b: &[layout::FloatBox]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| match (&a.text_box, &b.text_box) {
                    (Some(a), Some(b)) => {
                        a.blocks == b.blocks && same_stories(&a.floats, &b.floats)
                    }
                    (a, b) => a.is_none() == b.is_none(),
                })
    }
    a == b && same_stories(&a.floats, &b.floats) && a.same_change_bars(b)
}

/// What [`Engine::build_pages_with`] answers.
pub(super) type Built = (
    Vec<PageBox>,
    FontStack,
    Vec<Vec<EngineBlockPath>>,
    LazyLayoutInfo,
);

impl LayoutMemory {
    /// The pages that stood in the snapshot.
    pub(super) fn take_back(&mut self, snapshot: LayoutSnapshot) {
        if let Some(pass) = self.passes.last_mut() {
            pass.pages = snapshot.pages;
            pass.paths = snapshot.page_paths;
            pass.facts = snapshot.facts;
        }
    }
}

impl Engine {
    /// The snapshot holds no more. Its pages may still be what the next
    /// layout is made from.
    pub(super) fn retire_layout_snapshot(&self) {
        let snapshot = self.layout_snapshot.take();
        if let (Some(memory), Some(snapshot)) = (self.layout_memory.borrow_mut().as_mut(), snapshot)
        {
            memory.take_back(snapshot);
        }
    }

    /// The screen layout made from the last one, `None` when it is one that
    /// is always made in full.
    pub(super) fn lay_out_from_last(
        &self,
        scale: f32,
        with_composition: bool,
        target_y: Option<f32>,
    ) -> Result<Option<Laid>, Box<Event>> {
        let live = || {
            let doc = self.layout_doc(with_composition);
            self.live_fields.borrow().over(doc)
        };
        let live = (!self.field_code_view).then(live);
        let Some(inputs) = live.and_then(|live| self.layout_inputs(scale, live)) else {
            self.layout_memory.take();
            return Ok(None);
        };
        self.retire_layout_snapshot();
        let last = self.layout_memory.take();
        #[cfg(test)]
        let last = last.filter(|_| !FULL_LAYOUTS.with(std::cell::Cell::get));
        let mut reuse = self.reuse(inputs, last);
        let (mut target_y, mut lost) = (target_y, None);
        let mut round = 0;
        loop {
            let live = reuse.inputs.live.clone();
            let built = self.build_pages_with(
                &live,
                scale,
                target_y,
                FieldMode::Resolved,
                BandScope::Editing,
                Some(&mut reuse),
            )?;
            if !reuse.is_lost() {
                match reuse.finish(built) {
                    Ok((mut laid, mut memory)) => {
                        /* Issue #1055 — once more, with the values these
                        pages ask for; only their paragraphs changed. */
                        let settled = self.settle_live_fields(&live, &mut laid.info, round);
                        let next = settled.and_then(|live| self.layout_inputs(scale, live));
                        if let Some(inputs) = next {
                            if let Some(pass) = memory.as_mut().and_then(|m| m.passes.last_mut()) {
                                pass.pages = laid.pages;
                                pass.paths = laid.paths;
                                pass.facts = laid.facts;
                            }
                            reuse = self.reuse(inputs, memory);
                            round += 1;
                            continue;
                        }
                        self.live_fields.borrow_mut().keep(&live);
                        laid.info.degradations.extend(lost);
                        *self.layout_memory.borrow_mut() = memory;
                        return Ok(Some(laid));
                    }
                    Err(again) => reuse = *again,
                }
            }
            #[cfg(test)]
            Tally::count(|t| match reuse.lost {
                Some(Lost::Mismatch(_)) => t.lost += 1,
                _ => t.other_total += 1,
            });
            if let Some(Lost::Mismatch(page)) = reuse.lost {
                lost = Some(LayoutDegraded {
                    reason: LayoutDegradeReason::FastPathMismatch,
                    page,
                });
                /* To the end, so that the next one has not to be made from
                what was wrong. */
                target_y = None;
            }
            reuse = reuse.afresh();
        }
    }

    /// What the screen layout of `live` is made of, `None` for one the module
    /// does not cover.
    fn layout_inputs(&self, scale: f32, live: live_fields::LiveDoc) -> Option<Inputs> {
        let cfg = self.layout_cfg.clone()?;
        if !self.fonts.contains_key(&cfg.font_id) {
            return None;
        }
        let doc = live.laid.clone();
        let sections = doc.effective_sections();
        if sections.iter().any(|s| s.line_numbering.is_some()) || NumberedByPage::of(&doc).is_some()
        {
            return None;
        }
        let asked = {
            let last = self.layout_memory.borrow();
            let last = last.as_ref().map(|memory| &memory.inputs);
            let last = last.filter(|last| same_rules(&last.doc, &doc));
            let last = last.map(|last| (&last.doc, &last.asked));
            page_texts::Asked::of(&doc, &sections, last)
        };
        let notes = note_numbers::read_notes(&doc);
        Some(Inputs {
            bands: engine::resolve_hf_inheritance(&sections),
            markers: notes.markers,
            notes: notes.references,
            notes_once: Arc::new(notes.asked_again),
            scale: scale.to_bits(),
            fonts: self.font_stack(&cfg.font_id).fingerprint(),
            fields: self.field_env(),
            active_empty_part: self.active_empty_part(),
            doc,
            live,
            sections,
            cfg,
            asked,
        })
    }
}
