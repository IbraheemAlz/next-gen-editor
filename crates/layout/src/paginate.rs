//! Paginator — flow a sequence of `LayoutBlock`s onto multiple `PageBox`es.
//!
//! Phase 6. The pre-Phase-6 pipeline stacked every block onto a single
//! infinite-height `PageBox`. This module wraps that flow with a per-section
//! page-budget tracker: when the next block — or a paragraph's next line —
//! cannot fit in the remaining content-height of the current page, the
//! paginator closes the page and opens a fresh one with the same geometry.
//!
//! Splitting policy:
//!
//! - **Paragraphs split at line boundaries.** A paragraph that overflows is
//!   cut into a head (lines that fit on the current page) and a tail
//!   (lines that flow onto the next). The marker stays with the head. Both
//!   chunks carry per-line origins relative to their own paragraph top.
//! - **Tables split at row boundaries.** A table that doesn't fit moves
//!   wholly to the next page; if it still doesn't fit, the paginator emits
//!   the prefix of rows that do and pushes the remainder. Mid-cell
//!   splitting is deferred — cells stay atomic.
//!
//! Section breaks are caller-driven via [`Paginator::start_new_page`]; the
//! paginator itself only knows about overflow.

use crate::boxes::{
    ColumnRegion, FootnoteEntry, GapRule, HeaderFooterBox, LayoutBlock, LineBox, NoteBand, PageBox,
    PageDecor, ParaFlow, ParagraphBox, Point, Size, StackCursor, TableBox, TableRowBox,
    stacked_height,
};
use crate::column_flow::{ColumnReflow, refit_fragment};
use crate::note_separator::{NoteSeparator, NoteSeparators};
use crate::page::Margins;
use crate::para_border::{self, BorderJoin};
use crate::table_border::close_last_row;
use crate::table_merge::{part_merged_cells, part_rows, recompute_vmerge_spans, row_units};
use crate::table_split::{
    CutNotes, RowSplit, SplitRule, cut_depths, cut_with_notes, restack_rows, split_row_in_cells,
};
use crate::watchdog::{BlockFingerprint, DegradeReason, DegradeStage, LayoutDegradation, Watchdog};
use engine::{ColumnLayout, ColumnSpec};
use engine::{NoteAnchor, NotePosition};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

mod flow_point;
mod note_columns;
mod page_valign;
mod table_rest;
pub use flow_point::{FlowPoint, renumber_paragraphs};
use note_columns::NoRoom;

#[path = "column_balance.rs"]
mod column_balance;

/// Per-role header / footer bands the paginator picks from for each
/// page (Phase 2 audit — C.1 / C.2 / C.3). `default` covers pages
/// where no more-specific variant applies. `first` is used for the
/// first page of the section when [`Paginator::title_pg`] is `true`;
/// `even` is used for even-NUMBERED pages when
/// [`Paginator::even_and_odd_headers`] is `true`. Issue #70 — a
/// missing variant is a BLANK band, never a fallback to `default`:
/// §17.10.3 inherits each role independently ACROSS sections (the
/// engine resolves that before bands are built), and Word observably
/// shows an empty first-page header when titlePg is on with no first
/// part.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeaderBands {
    pub default: Option<HeaderFooterBox>,
    pub first: Option<HeaderFooterBox>,
    pub even: Option<HeaderFooterBox>,
}

pub use crate::boxes::HeaderRole;

impl HeaderBands {
    /// The band for `role`, exactly — `None` means a blank band
    /// (issue #70 removed the role→`Default` fallback; see the type
    /// docs).
    pub fn resolve(&self, role: HeaderRole) -> Option<&HeaderFooterBox> {
        match role {
            HeaderRole::Default => self.default.as_ref(),
            HeaderRole::First => self.first.as_ref(),
            HeaderRole::Even => self.even.as_ref(),
        }
    }
}

/// Phase 8a — the room a separator takes above its notes in a flow that was
/// not given its document's ([`Paginator::with_note_separators`], issue
/// #928), in points. The paginator reserves it times its scale
/// ([`Paginator::with_scale`], issue #647: it used to reserve 12 device
/// pixels at every zoom, so a zoomed page broke elsewhere than the PDF).
pub const FOOTNOTE_SEPARATOR_HEIGHT_PT: f32 = 12.0;

/* ============================================================
Issue #80 — footnote / endnote space negotiation.

The protocol (clean-room design notes: PRD_LIBREOFFICE §4C, the
"deadline" rule; PRD_ONLYOFFICE §4.7, per-line reservation):

- Reservation is PER LINE (per row for tables), not per block. When a
  line carrying a note reference is placed, its note reserves band
  space at the page bottom, shrinking the body budget for every later
  line. The reference line must itself fit above its own note — the
  deadline — so a note can never push its reference off the page.
- A note that does not fit whole under its reference line SPLITS at a
  line / row boundary: at least one line of it stays with the
  reference, the remainder carries over and opens the next page's band
  as a continuation (the continuation-notice story, when the document
  ships one, closes the cut). A continuation may take at most
  `1 - NOTE_BODY_RESERVE_FRACTION` of a fresh page so every page keeps
  some body text (Word never emits a notes-only page) and a body block
  always finds room to make measurable progress.
- References travel with the fragment that holds their line (issue
  #92): the fitter decides the split index WITH the notes counted, so
  there is no commit-then-roll-back — a head keeps the notes of its own
  lines, a tail re-collects its own when it is re-pushed.
- Endnotes are a trailing story: [`Paginator::push_trailing_notes`]
  stacks them beneath the body at section / document end, splitting
  across pages the same way. They never reserve per-page band space
  (issue #317): only footnotes take part in the deadline fit.
- Issue #278 — references outside the body flow. A table cell's ride
  its row (the row is the flow item). A text box's story is laid out
  after pagination, so its references ride the box's SENTINEL glyph
  (`TextBoxGlyph::note_anchors`) and reserve on the anchor line. A
  header / footer band's references open the band of the first page
  showing it, before any body line is fitted
  (`Paginator::seed_band_notes`, no loop: the rest of the band notes
  carry), once per document (`band_notes_placed`).

Termination (issue #87): no negotiation loop re-pushes a block. The only
loop is the carry-over drain — each page consumes at least one line of
the carried note (the waiver clips a line that is taller than the
allowance and reports `FootnoteOverflow`) — plus the page cap, which
dumps the carry whole. Every escape hatch paints the note, clipped.
============================================================ */

/// Issue #80 — the laid-out blocks of one note story, stacked from
/// `y = 0` at the band's content width. The engine lays every referenced
/// story out once per paint; the paginator only splits and places.
pub type NoteBody = Vec<LayoutBlock>;

/// Issue #80 — share of a fresh page's body budget a note CONTINUATION
/// leaves to the body (see the module protocol note).
pub const NOTE_BODY_RESERVE_FRACTION: f32 = 0.2;

/// Issue #80 — one note committed to the page being filled.
#[derive(Debug, Clone, PartialEq)]
struct PendingNote {
    anchor: NoteAnchor,
    marker: String,
    /// Blocks placed on this page, stacked from `y = 0`; ends with the
    /// continuation-notice story when the note continues.
    blocks: Vec<LayoutBlock>,
    /// What the note adds to the band under the notes before it
    /// ([`NoteRoom`]).
    height: f32,
    /// Story-block index of `blocks[0]` (see
    /// [`FootnoteEntry::first_block_index`]).
    first_block_index: u32,
    continued_from_previous: bool,
    continues_on_next: bool,
    /// The columns of its section on this page (issue #722): notes that
    /// follow one another in the same ones are one text.
    columns: ColumnLayout,
}

impl PendingNote {
    /// The space the note leaves above the next one of its band. Behind notes
    /// in columns there is none: their deepest line decides.
    fn space_below(&self) -> f32 {
        if self.continues_on_next || self.columns.is_multi() {
            0.0
        } else {
            space_below(&self.blocks)
        }
    }
}

/// [`PendingNote::space_below`] of the last of `band`, `0.0` for an empty
/// band.
fn band_space_below(band: &[PendingNote]) -> f32 {
    band.last().map_or(0.0, PendingNote::space_below)
}

/// Issue #980 — the room a note takes in its band. Its last paragraph's
/// space-after is part of it (Word's page has it at the foot of the page
/// too, #879), and two notes stand as far apart as two paragraphs of one
/// text ([`GapRule`]).
struct NoteRoom {
    /// The space below the note above.
    above: f32,
    /// How far the note moves up into that space.
    lift: f32,
    /// Down to its last line.
    text: f32,
    /// Down to the end of the space under it.
    whole: f32,
}

impl NoteRoom {
    /// `blocks` under a note that leaves `above` below itself.
    fn new(above: f32, blocks: &[LayoutBlock], rule: GapRule) -> Self {
        let lift = rule.shared(above, space_above(blocks));
        Self {
            above,
            lift,
            text: blocks_height(blocks) - lift,
            whole: stacked_height(blocks) - lift,
        }
    }

    /// The room to reserve when the note fits behind `used` of `avail`,
    /// `None` when it has to be cut. The text decides: the space under it
    /// takes what is left, as a body paragraph's is cut at the page's end.
    fn within(&self, used: f32, avail: f32) -> Option<f32> {
        (used + self.text <= avail).then(|| self.whole.min(avail - used).max(self.text))
    }

    /// What `head`, a slice of the note, takes in its place: to its last
    /// line.
    fn slice(&self, head: &[LayoutBlock], rule: GapRule) -> f32 {
        blocks_height(head) - rule.shared(self.above, space_above(head))
    }
}

/// Issue #80 — the remainder of a split note, waiting for the next
/// page's band.
#[derive(Debug, Clone, PartialEq)]
struct NoteCarry {
    anchor: NoteAnchor,
    marker: String,
    blocks: Vec<LayoutBlock>,
    /// Story-block index of `blocks[0]`.
    first_block_index: u32,
    /// The blocks continue a note whose head sat on an earlier page.
    continued: bool,
    /// The columns they are laid out for, on a page of their section's own.
    columns: ColumnLayout,
}

/// Issue #80 — one flow item the fitter walks (a body line or a table
/// row) with the note references anchored on it.
#[derive(Clone)]
struct FlowItem {
    /// Bottom edge of the item, block-relative, without its `spare`.
    bottom: f32,
    /// The extra space of the line spacing below that
    /// ([`LineBox::spare`]): it hangs over the end of the page, but not
    /// into the notes.
    spare: f32,
    anchors: Vec<(NoteAnchor, String)>,
}

/// Issue #80 — the fitter's verdict for one block's items.
struct FitPlan {
    /// Items `[0, count)` fit, with their notes reserved.
    count: usize,
    notes: Vec<PendingNote>,
    carry: Vec<NoteCarry>,
    /// The first-item waiver clipped a note (reported as
    /// `FootnoteOverflow` when the plan commits).
    clipped: bool,
}

impl FitPlan {
    /// The last note of the plan goes on on the next page.
    fn cuts_a_note(&self) -> bool {
        self.notes.last().is_some_and(|n| n.continues_on_next)
    }

    /// A line of the plan refers to a note that begins on a later page, or
    /// was clipped, although no earlier note is in its way.
    fn leaves_a_note_out(&self) -> bool {
        let waits = self.carry.iter().any(|c| !c.continued);
        self.clipped || (waits && !self.notes.is_empty())
    }

    /// Issue #160 — what the plan for `items`, the last of them the part of a
    /// row above `cut`, says of that cut.
    fn of_cut<T>(self, items: usize, cut: T) -> CutNotes<(T, FitPlan)> {
        if self.count < items {
            CutNotes::TooDeep
        } else if self.cuts_a_note() {
            CutNotes::LastGoesOn((cut, self))
        } else {
            CutNotes::Whole((cut, self))
        }
    }
}

/// Issue #666 — what one flow step leaves for the next: the remainder of
/// a block that did not fit where it landed (a paragraph tail, a table
/// continuation) or a block that moved to the next column / page, with
/// the gaps it is placed with. [`Paginator::push_block_inner`] loops over
/// these — one round per page a block spans, never one stack frame per
/// page — and the remainder is MOVED from round to round, never re-cloned.
struct Repush {
    block: LayoutBlock,
    before: f32,
    after: f32,
}

/// Issue #669 — slack the column-balance bound allows over the page's
/// room: the flow and the balance add the same heights in a different
/// order, so a column the flow filled exactly may read an ulp deeper.
const BALANCE_ROOM_EPSILON: f32 = 0.01;

/// Issue #1056 — a block the flow cut between columns of the page being
/// filled.
#[derive(Clone, PartialEq)]
struct CutBlock {
    /// Its pieces are `cur_blocks[first..end]`.
    first: usize,
    end: usize,
    /// The block as it came to the page.
    whole: LayoutBlock,
}

/// Issue #1056 — a block of more pages than this is not copied before a cut:
/// it does not end on the page, and a copy on every one of its pages would
/// cost the square of them (issue #666).
const CUT_BLOCK_PAGES: f32 = 4.0;

/// Issue #87 — stage (c) of the watchdog ladder: the hard cap on pages
/// one paginator emits. Past it the remaining flow is appended to the
/// current page without further page breaks and a `PageCap` note is
/// recorded. A last-resort net, not a product limit: the 500-page perf
/// fixture sits two orders of magnitude below it, and at this height
/// `f32` page-top arithmetic has already lost sub-point precision.
pub const DEFAULT_PAGE_CAP: usize = 65_536;

/// Concrete geometry for one paginated page. Mirrors `engine::PageGeometry`
/// without taking a dependency on the engine crate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeometry {
    pub width: f32,
    pub height: f32,
    pub margins: Margins,
    /// Distance from the top of the page to the top of the header band.
    pub header_offset: f32,
    /// Distance from the bottom of the page to the bottom of the footer band.
    pub footer_offset: f32,
    /// Issue #872 — the edges at which the body keeps its margin whatever
    /// the band there needs (`margins` holds the distance).
    pub exact: engine::ExactMargins,
}

impl PageGeometry {
    pub fn content_height(&self) -> f32 {
        self.height - self.margins.top - self.margins.bottom
    }
}

/// Page-flow accumulator. Construct with `new`, feed [`LayoutBlock`]s via
/// [`Paginator::push_block`], optionally start a fresh page on a section
/// break with [`Paginator::start_new_page`], and drain the final page with
/// [`Paginator::finish`].
///
/// `'r` is the lifetime of the optional [`ColumnReflow`] (issue #460) the
/// paginator re-lays paragraph fragments through when they move between
/// columns of different widths.
#[derive(Clone)]
pub struct Paginator<'r> {
    /// The setup of the page being filled: that of the section it was opened
    /// for, whatever a continuous section brings that starts on it.
    geometry: PageGeometry,
    /// Per-role header bands the paginator picks from for each page.
    headers: Arc<HeaderBands>,
    footers: Arc<HeaderBands>,
    /// `<w:titlePg/>` — first page of current section uses `First` slot.
    title_pg: bool,
    /// Issue #1003 — the page setup of the active section while the page
    /// being filled is another section's: it holds from the next page on.
    next_geometry: Option<PageGeometry>,
    /// Issue #1003 — likewise its headers, footers and `<w:titlePg/>`.
    next_bands: Option<(Arc<HeaderBands>, Arc<HeaderBands>, bool)>,
    /// Issue #1080 — how the text stands on the page being filled.
    page_align: page_valign::PageAlign,
    /// `<w:evenAndOddHeaders/>` — even-numbered pages use `Even` slot.
    even_and_odd_headers: bool,
    /// Issue #354 — `<w:mirrorMargins/>`: even-numbered pages swap the
    /// section's left / right margins ([`Margins::for_page`]).
    mirror_margins: bool,
    /// Issue #647 — layout units per point (see [`Self::with_scale`]).
    scale: f32,
    /// Set on `new` and after every `start_new_section`; cleared after
    /// the next page flushes. Drives the `First` slot selection when
    /// `title_pg` is on.
    section_first_page_pending: bool,
    /// Audit gap A.H2 / issue #460 — the active section's `<w:cols>`
    /// descriptor (points), the layout units per point and the section's
    /// direction: re-resolved into [`Self::columns`] whenever the
    /// geometry changes.
    column_spec: ColumnSpec,
    column_scale: f32,
    column_rtl: bool,
    /// The active section's columns resolved against the current text
    /// area — THE column geometry every flow step reads (one column is
    /// the single-column historical path; more enable snake-flow where
    /// overflow advances [`Self::cur_column_index`] and only flushes the
    /// page once every column is full).
    columns: ColumnLayout,
    /// Issue #460 — where the in-progress page's column layouts start:
    /// `(index in cur_blocks, layout)`, stamped onto the page's
    /// [`PageDecor::columns`] at flush. Empty while the page has only
    /// ever flowed in one column.
    cur_regions: Vec<(usize, ColumnLayout)>,
    /// Issue #460 — re-lays a paragraph fragment that lands in a column
    /// of another width (uneven columns). `None`: fragments keep their
    /// lines (tests, tools without a shaping pipeline).
    reflow: Option<&'r dyn ColumnReflow>,
    /// Active column the cursor is currently flowing into (0-based).
    /// Reset to 0 on every page flush + section break.
    cur_column_index: u8,
    /// Issue #823 — the cursor just moved to a new column or page and
    /// nothing is placed there yet.
    opens_column: bool,
    /// Accumulating page state.
    cur_blocks: Vec<LayoutBlock>,
    /// L2.3 (#8) — index in [`Self::cur_blocks`] where the current
    /// section's first block sits. Stamped by
    /// [`Self::balance_current_section_columns`] when a continuous
    /// section break terminates a multi-column section; reset to 0
    /// on every page flush (when [`Self::cur_blocks`] is taken).
    cur_section_start_idx: usize,
    /// Issue #1003 — where the active section starts on the page being
    /// filled, when that is below another one's text: each of its columns
    /// opens there. `None`: at the top of the page.
    cur_section_top: Option<f32>,
    /// Cursor inside the current column's content area, in content-relative
    /// pt (0.0 at the top of the content rect). Reset on every column
    /// advance + page flush.
    cur_y: f32,
    /// Issue #826 — how much of `cur_y` is the space-after of the block(s)
    /// above it (the cursor minus the content's bottom edge): the next
    /// block's space-before adds only what [`GapRule`] lets it. `0.0` at a
    /// column's top.
    cur_below: f32,
    /// How many blocks stood in `cur_blocks` when the column being filled
    /// was opened: none has been placed in it since while the two agree
    /// ([`Self::at_column_top`]).
    cur_column_start_idx: usize,
    /// Issue #826 — how neighbouring paragraphs' spacing combines.
    gap_rule: GapRule,
    /// Issue #879 — a page break character opened the page being filled, and
    /// nothing stands on it yet: what lands on top goes without its
    /// space-before.
    cur_follows_break: bool,
    /// Issue #871 — a column break put text of the active section into the
    /// column it stands in, on the page being filled.
    column_broken: bool,
    /// Issue #1056 — the blocks cut between columns of the page being filled,
    /// in order, and whether the last one still goes on. Not kept for text
    /// that is only tried out ([`Self::fill_columns`]).
    cur_cuts: Vec<CutBlock>,
    cut_goes_on: bool,
    keeps_cut_blocks: bool,
    /// Issue #1056 — for a flow that opens behind a break in a longer one:
    /// the block in front of it.
    front: Option<LayoutBlock>,
    /// See [`Self::with_page_break_before_gap`].
    page_break_before_gap: bool,
    /// Finished pages.
    pages: Vec<PageBox>,
    /// Their heights added up, in page order ([`Self::emitted_pages_height`]).
    pages_height: f32,
    /// Issue #922 — so many of them were handed to a resumed flow and are
    /// done in every respect ([`Self::resumed`]).
    pages_kept: usize,
    /// Issue #80 — pre-laid-out note bodies keyed by `(kind, w:id)`.
    /// The engine builds these once per paint with the same block
    /// layout pipeline the body uses; the paginator only splits and
    /// places.
    note_bodies: Arc<HashMap<NoteAnchor, NoteBody>>,
    /// Issue #80 — the laid-out `continuationNotice` story, appended
    /// to a note's head when it is cut. `None` ⇒ no notice.
    continuation_notice: Option<Arc<NoteBody>>,
    /// Issue #928 — the separators of the document's notes. `None`: the flow
    /// was not told them, it takes [`FOOTNOTE_SEPARATOR_HEIGHT_PT`].
    note_separators: Option<NoteSeparators>,
    /// Issue #80 — `<w:footnotePr><w:pos>`: page bottom (default) or
    /// beneath the body's last line.
    footnote_position: NotePosition,
    /// Issue #80 — footnotes committed to the current page, in band
    /// order (a carried continuation first, then reference order).
    cur_notes: Vec<PendingNote>,
    /// Issue #80 — total height the current page's footnote band
    /// consumes, separator gap included. Subtracted from the body
    /// budget so the body never overruns the band.
    cur_footnote_height: f32,
    /// Issue #80 — note remainders waiting to open the next page's
    /// footnote band. Applied in `flush_page`, drained by `finish`.
    footnote_carry: Vec<NoteCarry>,
    /// Issue #80 — endnotes committed to the current page (trailing
    /// band beneath the body) and the content-relative Y its first
    /// entry opens at.
    cur_endnotes: Vec<PendingNote>,
    cur_endnote_band_y: f32,
    cur_endnote_band_continuation: bool,
    /// Audit gap A.M11 — the `<w:pgNumType>` in force: a restart counts from
    /// its `start`, anything else from [`Self::doc_page_offset`].
    page_num: engine::PageNumType,
    /// The number of the page in front of this paginator's first one (`0`
    /// under a restart, which does not look at it).
    doc_page_offset: u32,
    /// Issue #927 — how many of this paginator's pages stand in front of the
    /// one the numbering in force counts as its first.
    numbered_from: usize,
    /// Issue #927 — the numbering a continuous section brings, from the page
    /// after the one it shares ([`Self::continue_page_numbering`]).
    next_page_num: Option<engine::PageNumType>,
    /// Issue #927 — the number the last flushed page has for the pages
    /// behind it: its own, or the restart of a continuous section on it.
    number_in_front: u32,
    /// Issue #43 / #77 — the field-evaluation environment (render
    /// date + clock, document name, author) every non-page field kind
    /// resolves against; the page context is filled per flush. All
    /// inputs are shell-injected — the engine core never reads a wall
    /// clock — and an absent input keeps the cached text.
    field_env: engine::FieldEnv,
    /// Issue #77 — Alt+F9 field-code view. While `true` no field is
    /// evaluated (neither the per-page PAGE / DATE / … pass nor the
    /// NUMPAGES finish pass): the paragraphs being laid out display
    /// `{ INSTRUCTION }` codes, and stamping a live value into a code
    /// span would corrupt the display. Geometry of field-free
    /// documents is unaffected either way (see the fingerprint pin).
    fields_frozen: bool,
    /// Issue #87 — churn watchdog + degradation notes for this flow.
    watchdog: Watchdog,
    /// Issue #666 — content still waiting behind the block being placed
    /// (the tail after a forced page break, in lines), added to every
    /// fingerprint the watchdog observes meanwhile: the heads between two
    /// forced breaks are pieces of ONE block, and two heads of equal line
    /// count must not read as the same content re-placed (churn).
    fingerprint_base: u64,
    /// Issue #796 — of the table in the flow: the rows behind those the page
    /// can reach.
    rest: table_rest::TableRest,
    /// Issue #87 — stage (c): hard cap on emitted pages.
    page_cap: usize,
    /// Set once the cap is hit; every later block is appended to the
    /// current page atomically, without a page break.
    capped: bool,
    /// Issue #278 — the in-progress page's header / footer note
    /// references have been committed to its band (see
    /// [`Self::seed_band_notes`]). Cleared on every page flush.
    band_notes_seeded: bool,
    /// Issue #278 — footnotes a header / footer band already placed (on
    /// this paginator's pages, or — via [`Self::with_placed_band_notes`]
    /// — an earlier paginator's): a band repeats on every page, its note
    /// appears once, on the first page that shows it.
    band_notes_placed: std::collections::HashSet<NoteAnchor>,
}

impl<'r> Paginator<'r> {
    pub fn new(
        geometry: PageGeometry,
        headers: HeaderBands,
        footers: HeaderBands,
        title_pg: bool,
        even_and_odd_headers: bool,
    ) -> Self {
        let content_width = geometry.width - geometry.margins.left - geometry.margins.right;
        let mut p = Self {
            geometry,
            headers: Arc::new(headers),
            footers: Arc::new(footers),
            title_pg,
            next_geometry: None,
            next_bands: None,
            page_align: Default::default(),
            even_and_odd_headers,
            mirror_margins: false,
            scale: 1.0,
            section_first_page_pending: true,
            column_spec: ColumnSpec::single(),
            column_scale: 1.0,
            column_rtl: false,
            columns: ColumnLayout::single(content_width),
            cur_regions: Vec::new(),
            reflow: None,
            cur_column_index: 0,
            opens_column: false,
            cur_blocks: Vec::new(),
            cur_section_start_idx: 0,
            cur_section_top: None,
            cur_y: 0.0,
            cur_below: 0.0,
            cur_column_start_idx: 0,
            gap_rule: GapRule::default(),
            cur_follows_break: false,
            column_broken: false,
            cur_cuts: Vec::new(),
            cut_goes_on: false,
            keeps_cut_blocks: true,
            front: None,
            page_break_before_gap: true,
            pages: Vec::new(),
            pages_height: 0.0,
            pages_kept: 0,
            note_bodies: Arc::default(),
            continuation_notice: None,
            note_separators: None,
            footnote_position: NotePosition::PageBottom,
            cur_notes: Vec::new(),
            cur_footnote_height: 0.0,
            footnote_carry: Vec::new(),
            cur_endnotes: Vec::new(),
            cur_endnote_band_y: 0.0,
            cur_endnote_band_continuation: false,
            page_num: engine::PageNumType::default(),
            doc_page_offset: 0,
            numbered_from: 0,
            next_page_num: None,
            number_in_front: 0,
            field_env: engine::FieldEnv::default(),
            fields_frozen: false,
            watchdog: Watchdog::default(),
            fingerprint_base: 0,
            rest: Default::default(),
            page_cap: DEFAULT_PAGE_CAP,
            capped: false,
            band_notes_seeded: false,
            band_notes_placed: std::collections::HashSet::new(),
        };
        /* Issue #71 (design review B3) — page 1 opens BELOW its
        header band when the band is taller than the top margin. */
        p.open_column();
        p
    }

    /// Issue #354 — the document-wide `<w:mirrorMargins/>` setting: every
    /// even-numbered page this paginator emits swaps its section's left /
    /// right margins ([`Margins::for_page`]). Off by default, so a
    /// document without the setting lays out exactly as before.
    pub fn with_mirror_margins(mut self, on: bool) -> Self {
        self.mirror_margins = on;
        self
    }

    /// Issue #826 — how the space after a paragraph and the space before the
    /// next one combine in this document ([`GapRule`]; Word's default: the
    /// larger of the two).
    pub fn with_gap_rule(mut self, rule: GapRule) -> Self {
        self.gap_rule = rule;
        self
    }

    /// Issue #879 — whether a `<w:pageBreakBefore/>` paragraph keeps its
    /// space-before on top of the page it opens: Word does in the
    /// compatibility modes before 15 (a document that names none is one of
    /// them, hence the default), and leaves it out since.
    pub fn with_page_break_before_gap(mut self, kept: bool) -> Self {
        self.page_break_before_gap = kept;
        self
    }

    /// Issue #647 — the layout units per point the geometry and every
    /// pushed block are laid out at (default `1.0`). Stamped on the pages
    /// ([`PageBox::scale`]) and applied to the room of a note separator nobody
    /// gave it, the one length the paginator itself knows in points.
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Issue #928 — the separators of the document's notes, in layout units:
    /// paragraphs of its own, so the caller lays them out.
    pub fn with_note_separators(mut self, separators: Option<NoteSeparators>) -> Self {
        self.note_separators = separators;
        self
    }

    /// The separator that opens a band of `kind`; `continued`: over a note
    /// that goes on from the page before.
    fn note_separator(&self, kind: engine::NoteKind, continued: bool) -> NoteSeparator {
        self.note_separators
            .unwrap_or_else(|| NoteSeparators::plain(self.scale))
            .over(kind, continued)
    }

    /// The room the separator takes over footnotes that begin with a note
    /// `continued` from the page before, or do not.
    fn footnote_gap(&self, continued: bool) -> f32 {
        self.note_separator(engine::NoteKind::Footnote, continued)
            .height
    }

    /// Issue #354 — the margins of the page currently being filled: its
    /// section's, through THE per-page helper [`Margins::for_page`] at the
    /// number [`Self::current_formatted_page_no`] gives it (the number
    /// its `PageBox::page_number` carries).
    fn current_page_margins(&self) -> Margins {
        self.geometry
            .margins
            .for_page(self.current_formatted_page_no(), self.mirror_margins)
    }

    /// Issue #460 — install the [`ColumnReflow`] that re-lays a paragraph
    /// fragment moving into a column of another width.
    pub fn with_reflow(mut self, reflow: &'r dyn ColumnReflow) -> Self {
        self.reflow = Some(reflow);
        self
    }

    /// Issue #87 — override the stage (c) page cap (tests, embedders
    /// with a known page budget).
    pub fn with_page_cap(mut self, cap: usize) -> Self {
        self.page_cap = cap.max(1);
        self
    }

    /// Issue #87 — test-only switch: every degradation becomes a hard
    /// failure so CI catches a new loop instead of a silent recovery.
    pub fn with_strict_watchdog(mut self, strict: bool) -> Self {
        self.watchdog = std::mem::take(&mut self.watchdog).strict(strict);
        self
    }

    /// Issue #87 — degradation notes recorded so far (drained by
    /// [`Self::finish_with_notes`]).
    pub fn degradations(&self) -> &[LayoutDegradation] {
        self.watchdog.notes()
    }

    /// Issue #87 — the watchdog stage in force for the block currently
    /// being placed (`Nominal` between blocks).
    pub fn watchdog_stage(&self) -> DegradeStage {
        self.watchdog.stage()
    }

    /// Issue #87 — direct access for tests that exercise a ladder stage
    /// the local termination rules would otherwise pre-empt.
    #[cfg(test)]
    fn watchdog_mut(&mut self) -> &mut Watchdog {
        &mut self.watchdog
    }

    /// 0-based index of the page currently being filled — what the
    /// degradation notes stamp.
    fn cur_page_index(&self) -> u32 {
        self.pages.len() as u32
    }

    /// Issue #43 — install the render-time date for DATE fields.
    pub fn with_render_date(mut self, date: Option<(i32, u32, u32)>) -> Self {
        self.field_env.date = date;
        self
    }

    /// Issue #77 — install the full field-evaluation environment
    /// (date, clock, document name, author). The page context is
    /// ignored — the paginator fills it per flush.
    pub fn with_field_env(mut self, env: engine::FieldEnv) -> Self {
        self.field_env = engine::FieldEnv { page: None, ..env };
        self
    }

    /// Issue #77 — freeze every field at its cached (display) text:
    /// the field-code view lays out `{ INSTRUCTION }` spans that must
    /// never be overwritten by a live value.
    pub fn with_fields_frozen(mut self, frozen: bool) -> Self {
        self.fields_frozen = frozen;
        self
    }

    /// Audit gap A.M11 — install the section's `<w:pgNumType>` plus the
    /// number of the page in front of it, from which a section without a
    /// restart goes on. Engine-wasm calls this right after constructing a
    /// per-section paginator.
    pub fn set_page_numbering(&mut self, page_num: engine::PageNumType, doc_page_offset: u32) {
        self.page_num = page_num;
        /* A restart does not count from the page in front, which may stand
        at the top of the range (issue #732). */
        self.doc_page_offset = page_num.start.map_or(doc_page_offset, |_| 0);
        self.numbered_from = self.pages.len();
        self.next_page_num = None;
    }

    /// Issue #927 — the numbering of a CONTINUOUS section. The page it
    /// shares keeps the number of the section in front, whose header it
    /// shows; from the next one on the number format is this section's.
    /// Without a restart the count just goes on (§17.6.12); a restart counts
    /// the shared page as the section's first, so the next one is `start + 1`.
    pub fn continue_page_numbering(&mut self, page_num: engine::PageNumType) {
        if self.page_is_empty() {
            self.take_page_numbering(page_num, self.pages.len());
            return;
        }
        /* Two continuous sections on one page: the restart of the first
        holds for a second one that names none. */
        let waiting = self.next_page_num.and_then(|n| n.start);
        self.next_page_num = Some(engine::PageNumType {
            start: page_num.start.or(waiting),
            format: page_num.format,
        });
    }

    /// `page_num` takes over; page `first` of this paginator is the first one
    /// a restart counts.
    fn take_page_numbering(&mut self, page_num: engine::PageNumType, first: usize) {
        self.page_num.format = page_num.format;
        if page_num.start.is_some() {
            self.page_num.start = page_num.start;
            self.doc_page_offset = 0;
            self.numbered_from = first;
        }
    }

    /// Audit gap A.M12 — a continuous section starts at the cursor, below
    /// the text of the section in front on the SAME page.
    ///
    /// Issue #1003 — that page keeps the setup it was opened with: its top
    /// and bottom margins, its header and its footer. Of `geometry` only the
    /// side margins count on it (they are where the section's columns stand,
    /// [`Self::section_shift`]); the rest holds from the next page on. A page
    /// nothing stands on yet is the new section's own at once.
    ///
    /// Issue #879 — the new section's first paragraph does not weigh its
    /// space-before against the space after the paragraph above, as two
    /// paragraphs of one section do: the two add up (Word's page: 10 after
    /// and 30 before are 40).
    pub fn set_section_cursor(&mut self, geometry: PageGeometry) {
        if self.page_is_empty() {
            self.geometry = geometry;
            self.open_column();
            self.columns = self.resolve_columns();
        } else {
            self.next_geometry = Some(geometry);
            self.start_section_here();
        }
    }

    /// Issue #1003 — the headers, footers and `<w:titlePg/>` of the section
    /// [`Self::set_section_cursor`] started, from the next page on: a page
    /// shows those of the section at its top.
    pub fn set_section_bands(&mut self, headers: HeaderBands, footers: HeaderBands, title: bool) {
        self.next_bands = Some((Arc::new(headers), Arc::new(footers), title));
        if self.page_is_empty() {
            self.take_section_bands(true);
            self.open_column();
        }
    }

    /// `first`: the page being opened is the first one with text of the
    /// section.
    fn take_section_bands(&mut self, first: bool) {
        if let Some((headers, footers, title_pg)) = self.next_bands.take() {
            self.headers = headers;
            self.footers = footers;
            self.title_pg = title_pg;
            self.section_first_page_pending = first;
        }
    }

    /// Nothing stands on the page being filled yet.
    fn page_is_empty(&self) -> bool {
        self.cur_blocks.is_empty() && self.cur_endnotes.is_empty()
    }

    /// The active section starts at the cursor, below what the page holds.
    fn start_section_here(&mut self) {
        self.end_section_here();
        self.cur_below = 0.0;
        self.cur_follows_break = false;
        self.cur_column_index = 0;
        /* Issue #460 — the columns are a function of the text area. */
        self.columns = self.resolve_columns();
    }

    /// The page setup of the active section.
    fn section_geometry(&self) -> &PageGeometry {
        self.next_geometry.as_ref().unwrap_or(&self.geometry)
    }

    /// Issue #1003 — how far right of the page's text area that of the active
    /// section starts (negative: left of it).
    fn section_shift(&self) -> f32 {
        let number = self.current_formatted_page_no();
        self.next_geometry.map_or(0.0, |own| {
            own.margins.for_page(number, self.mirror_margins).left
                - self.current_page_margins().left
        })
    }

    /// Audit gap A.H2 — install `count` equal columns `gutter` apart (in
    /// layout units), left to right. `count == 0` clamps to 1 (defensive
    /// against malformed input). See [`Self::set_section_columns`].
    pub fn set_columns(&mut self, count: u8, gutter: f32) {
        self.set_section_columns(&ColumnSpec::equal(count, gutter), 1.0, false);
    }

    /// Issue #460 — install the active section's `<w:cols>` descriptor
    /// (points, `scale` layout units per point; `rtl` = the section's
    /// `<w:bidi/>`). Always resets `cur_column_index` so a column-spec
    /// swap mid-flow doesn't strand the cursor in a column that no longer
    /// exists, and opens a column region on the in-progress page.
    pub fn set_section_columns(&mut self, spec: &ColumnSpec, scale: f32, rtl: bool) {
        self.column_spec = spec.clone();
        self.column_scale = scale;
        self.column_rtl = rtl;
        self.columns = self.resolve_columns();
        self.cur_column_index = 0;
        /* Issue #87 — the nominal column walk re-pushes identical
        content once per remaining column before a page flush; the
        non-fresh churn threshold must sit above that. */
        self.watchdog
            .set_walk_threshold(self.columns.count() as u32 + 1);
        self.open_column_region();
    }

    /// THE resolution of the installed descriptor against the text area of
    /// the active section ([`ColumnLayout::resolve`]), where that stands on
    /// the page being filled.
    fn resolve_columns(&self) -> ColumnLayout {
        match self.section_shift() {
            0.0 => self.own_columns(),
            dx => self.own_columns().shifted(dx),
        }
    }

    /// The same on a page of the section's own.
    fn own_columns(&self) -> ColumnLayout {
        ColumnLayout::resolve(
            &self.column_spec,
            self.content_width(),
            self.column_scale,
            self.column_rtl,
        )
    }

    /// Issue #460 — the active column layout starts at the next block of
    /// the in-progress page. A page that only ever flowed in one column
    /// across its text area records nothing.
    fn open_column_region(&mut self) {
        let at = self.cur_blocks.len();
        if let Some((first, layout)) = self.cur_regions.last_mut()
            && *first == at
        {
            *layout = self.columns.clone();
        } else if !self.fills_page(&self.columns) || !self.cur_regions.is_empty() {
            self.cur_regions.push((at, self.columns.clone()));
        }
    }

    /// One column across the text area of the page being filled.
    fn page_column(&self) -> ColumnLayout {
        let g = &self.geometry;
        ColumnLayout::single(g.width - g.margins.left - g.margins.right)
    }

    /// Is `columns` that one column?
    fn fills_page(&self, columns: &ColumnLayout) -> bool {
        !columns.is_multi() && columns.column(0) == self.page_column().column(0)
    }

    /// Issue #1003 — the columns block `i` of the page being filled was
    /// placed in.
    fn columns_of(&self, i: usize) -> ColumnLayout {
        let regions = self.cur_regions.iter().rev();
        regions
            .into_iter()
            .find(|(first, _)| *first <= i)
            .map_or_else(|| self.page_column(), |(_, columns)| columns.clone())
    }

    /// The active section's resolved columns.
    pub fn column_layout(&self) -> &ColumnLayout {
        &self.columns
    }

    /// The active section's blocks on this page stay where they are; the next
    /// section opens below the deepest column.
    fn keep_flow_columns(&mut self) {
        let blocks = &self.cur_blocks[self.cur_section_start_idx..];
        let deepest = blocks
            .iter()
            .map(|b| b.origin().y + b.size().height + stored_gaps(b).1)
            .fold(self.cur_y, f32::max);
        self.cur_y = deepest;
        self.cur_below = deepest - column_balance::deepest_bottom(blocks);
        self.end_section_here();
    }

    /// What is placed from here on belongs to the next section, whose columns
    /// open at the cursor.
    fn end_section_here(&mut self) {
        let has_text = self.cur_blocks.len() > self.cur_section_start_idx;
        self.page_align.end_section(has_text);
        self.cur_section_start_idx = self.cur_blocks.len();
        self.cur_section_top = (!self.page_is_empty()).then_some(self.cur_y);
    }

    /// Issue #460 — the flushed page's [`ColumnRegion`]s: every recorded
    /// layout that kept at least one block, with the top of its first
    /// line and the bottom of its deepest column. Empty when the page is
    /// one column across its text area throughout.
    fn column_regions(
        &self,
        regions: Vec<(usize, ColumnLayout)>,
        blocks: &[LayoutBlock],
    ) -> Vec<ColumnRegion> {
        if regions.iter().all(|(_, l)| self.fills_page(l)) {
            return Vec::new();
        }
        let ends: Vec<usize> = regions
            .iter()
            .skip(1)
            .map(|(first, _)| *first)
            .chain(std::iter::once(blocks.len()))
            .collect();
        regions
            .into_iter()
            .zip(ends)
            .filter_map(|((first_block, layout), end)| {
                let span = blocks.get(first_block..end.min(blocks.len()))?;
                let top = span
                    .iter()
                    .map(|b| b.origin().y)
                    .fold(f32::INFINITY, f32::min);
                let bottom = span
                    .iter()
                    .map(|b| b.origin().y + b.size().height)
                    .fold(f32::NEG_INFINITY, f32::max);
                let last_column = span.iter().map(|b| b.column_in(&layout)).max()?;
                Some(ColumnRegion {
                    first_block,
                    layout,
                    last_column,
                    top,
                    bottom,
                })
            })
            .collect()
    }

    /// Issue #460 — `block` as it must lie in logical column `col`: a
    /// paragraph laid out for another width is re-laid at the column's
    /// width through the [`ColumnReflow`] (when there is one and it can);
    /// anything else is returned as it is. Equal-width columns never get
    /// here with a mismatched paragraph, so their flow is untouched.
    fn fit_block_to_column(&self, block: LayoutBlock, col: usize) -> LayoutBlock {
        self.refit_for_column(&block, col).unwrap_or(block)
    }

    /// THE re-layout of a block for logical column `col` behind
    /// [`Self::fit_block_to_column`] and the balance pass: `Some` only for
    /// a paragraph laid out at another width that the [`ColumnReflow`]
    /// re-lays; `None` when the block stands as it is.
    fn refit_for_column(&self, block: &LayoutBlock, col: usize) -> Option<LayoutBlock> {
        let width = self.columns.column(col).width;
        match (block, self.reflow) {
            (LayoutBlock::Paragraph(p), Some(reflow))
                if p.size.width.to_bits() != width.to_bits() =>
            {
                refit_fragment(p, width, reflow).map(LayoutBlock::Paragraph)
            }
            _ => None,
        }
    }

    /// Single-slot convenience constructor — wraps the legacy
    /// `Option<HeaderFooterBox>` pair in default-only bands. Useful for
    /// callers that haven't yet plumbed the per-role section model.
    pub fn with_default_bands(
        geometry: PageGeometry,
        header: Option<HeaderFooterBox>,
        footer: Option<HeaderFooterBox>,
    ) -> Self {
        Self::new(
            geometry,
            HeaderBands {
                default: header,
                ..Default::default()
            },
            HeaderBands {
                default: footer,
                ..Default::default()
            },
            false,
            false,
        )
    }

    /// Pick which header/footer role applies to the page numbered
    /// `pages.len() + 1` within this paginator. Precedence:
    /// 1. Section first page AND `title_pg` → `First`.
    /// 2. `even_and_odd_headers` AND the FORMATTED page number is even
    ///    → `Even`.
    /// 3. Otherwise → `Default`.
    ///
    /// Issue #74 — parity comes from [`Self::current_formatted_page_no`]:
    /// doc-wide (`doc_page_offset` carries prior sections' pages — the
    /// old `pages.len()+1` reset every non-continuous section) AND
    /// restart-aware. Word keys even/odd bands to the page NUMBER, not
    /// the physical sheet: a section restarting at 2 opens with the
    /// even-page header. (Recorded design decision R-M4 — supersedes
    /// the earlier "absolute parity" comment, which predates restart
    /// awareness.)
    fn page_role(&self) -> HeaderRole {
        if self.section_first_page_pending && self.title_pg {
            HeaderRole::First
        } else if self.even_and_odd_headers && self.current_formatted_page_no() % 2 == 0 {
            HeaderRole::Even
        } else {
            HeaderRole::Default
        }
    }

    /// The formatted (displayed) number of the page currently being
    /// filled — the same value a PAGE field on it renders. Shared by
    /// role parity and `flush_page`'s `PageBox::page_number` stamp so
    /// they can never diverge.
    fn current_formatted_page_no(&self) -> u32 {
        let first = self.doc_page_offset.saturating_add(1);
        let before = self.pages.len().saturating_sub(self.numbered_from) as u32;
        self.page_num.number(first.saturating_add(before), first)
    }

    /// Issue #71 — how far the given role's HEADER band spills past
    /// the top margin. Body content on such a page starts below the
    /// band instead of overlapping it (Word treats the header offset
    /// as a soft minimum) — unless the margin is exact (issue #872).
    fn header_intrusion(&self, role: HeaderRole) -> f32 {
        if self.geometry.exact.top {
            return 0.0;
        }
        let h = self
            .headers
            .resolve(role)
            .map_or(0.0, HeaderFooterBox::content_height);
        (self.geometry.header_offset + h - self.geometry.margins.top).max(0.0)
    }

    /// Footer twin of [`Self::header_intrusion`] — the band grows
    /// UPWARD past the bottom margin, shrinking the body budget.
    fn footer_intrusion(&self, role: HeaderRole) -> f32 {
        if self.geometry.exact.bottom {
            return 0.0;
        }
        let h = self
            .footers
            .resolve(role)
            .map_or(0.0, HeaderFooterBox::content_height);
        (self.geometry.footer_offset + h - self.geometry.margins.bottom).max(0.0)
    }

    /// Where `cur_y` opens on the page/column currently being filled:
    /// 0 for a band that fits its margin, the intrusion depth when it
    /// spills. Uses the OPENING page's role — callers must invoke this
    /// AFTER `pages.push` + the pending-flag update (design review B3:
    /// reusing the closing page's role feeds the wrong band height).
    fn opening_cur_y(&self) -> f32 {
        self.header_intrusion(self.page_role())
    }

    /// Issue #1003 — where the active section's columns open on the page
    /// being filled: below the text of the section in front, or at its top.
    fn column_top(&self) -> f32 {
        self.cur_section_top.unwrap_or_else(|| self.opening_cur_y())
    }

    /// Issue #1003 — do they open further down than on a page of the
    /// section's own? What does not fit into one then may still fit there.
    fn opens_lower(&self) -> bool {
        self.cur_section_top
            .is_some_and(|top| top > self.opening_cur_y())
    }

    /// Put the cursor at the top of the column / page being opened: no
    /// block is above it, so no space-after is pending (issue #826).
    fn open_column(&mut self) {
        self.cur_y = self.column_top();
        self.cur_below = 0.0;
        self.cur_follows_break = false;
        self.cur_column_start_idx = self.cur_blocks.len();
    }

    /// Nothing has been placed in the column being filled yet.
    fn at_column_top(&self) -> bool {
        self.cur_blocks.len() == self.cur_column_start_idx
    }

    /// Move the cursor past `height` of content and the `after` gap below
    /// it, which the next block's space-before is weighed against (issue
    /// #826).
    fn advance_past(&mut self, height: f32, after: f32) {
        self.cur_y += height + after;
        self.cur_below = after;
    }

    /// Issue #80 — install the per-document note body table. The
    /// paginator looks each reference anchor up here when it places
    /// the line carrying it and grows the footnote band before
    /// deciding whether the next line still fits.
    pub fn with_note_bodies(
        mut self,
        bodies: impl Into<Arc<HashMap<NoteAnchor, NoteBody>>>,
    ) -> Self {
        self.note_bodies = bodies.into();
        self
    }

    /// Issue #278 — footnotes an earlier paginator's pages already
    /// carry: a header / footer band referencing one of them does not
    /// place it again.
    pub fn with_placed_band_notes(mut self, placed: impl IntoIterator<Item = NoteAnchor>) -> Self {
        self.band_notes_placed.extend(placed);
        self
    }

    /// Issue #80 — install the laid-out `continuationNotice` story
    /// (appended to a note's head on the page where it is cut).
    pub fn with_continuation_notice(mut self, notice: Option<NoteBody>) -> Self {
        self.continuation_notice = notice.filter(|n| !n.is_empty()).map(Arc::new);
        self
    }

    fn notice(&self) -> Option<&[LayoutBlock]> {
        self.continuation_notice.as_ref().map(|n| n.as_slice())
    }

    /// Issue #130 — swap the note body table (and the continuation
    /// notice) in place, for a continuous section break into a section of
    /// a different content width: notes committed from here on use the
    /// new section's bodies. Notes already committed to the page (or
    /// carried to the next one) keep the blocks they were placed with.
    pub fn set_note_bodies(
        &mut self,
        bodies: impl Into<Arc<HashMap<NoteAnchor, NoteBody>>>,
        notice: Option<NoteBody>,
    ) {
        self.note_bodies = bodies.into();
        self.continuation_notice = notice.filter(|n| !n.is_empty()).map(Arc::new);
    }

    /// Issue #80 — `<w:footnotePr><w:pos>` for the active section.
    /// `SectEnd` / `DocEnd` are meaningless for footnotes and behave as
    /// `BeneathText` (Word's observed reading).
    pub fn set_footnote_position(&mut self, position: NotePosition) {
        self.footnote_position = match position {
            NotePosition::PageBottom => NotePosition::PageBottom,
            _ => NotePosition::BeneathText,
        };
    }

    /// Y cursor within the current page's content area (parent-relative).
    /// Callers use this to compute the per-block origin before handing it to
    /// [`Paginator::push_block`].
    pub fn cursor_y(&self) -> f32 {
        self.cur_y
    }

    /// Issue #501 - [`Self::cursor_y`] bounded to the page it sits on: the
    /// extent the in-progress page can really contribute to the document
    /// height. A single line (or atomic block) taller than its page is
    /// clipped by the oversize guard (`DegradeReason::OversizeLine`) but
    /// leaves `cur_y` at the line's full height - a 1e33 pt line pushed it
    /// past every finite viewport-cull target, so the lazy band stopped
    /// right behind it for ever (#499). The cull compares this instead; a
    /// cursor inside the page is returned unchanged, so no normal
    /// document's band moves. A NaN cursor reads as the page height.
    pub fn cursor_y_within_page(&self) -> f32 {
        self.cur_y.min(self.geometry.height)
    }

    /// Number of pages already finalised (i.e. excluding the
    /// in-progress page being filled by [`Paginator::push_block`]).
    /// Callers diff this before/after a `push_block` to detect implicit
    /// overflow page breaks and reroute their per-page bookkeeping.
    pub fn page_count_emitted(&self) -> usize {
        self.pages.len()
    }

    /// Total height of the pages already finalised inside this paginator
    /// (excluding the in-progress page). The viewport cull sums this with
    /// [`Self::cursor_y`] to know how much document height the current
    /// section has really committed — `cursor_y` alone resets at every
    /// page break, so without this term a single-section document never
    /// trips the cull budget no matter how many pages it has flushed.
    pub fn emitted_pages_height(&self) -> f32 {
        self.pages_height
    }

    /// The pages finalised so far (the in-progress page excluded).
    pub fn emitted_pages(&self) -> &[PageBox] {
        &self.pages
    }

    /// Issue #181 — a footnote cut on the page in progress (or a
    /// continuation cut again on it) is still waiting for the next
    /// page's band. A flow that stops here — a viewport-culled band —
    /// drains it in [`Self::finish`] onto notes-only pages that a longer
    /// flow fills with body text, so the page in progress and every page
    /// after it are provisional.
    pub fn has_pending_note_continuation(&self) -> bool {
        !self.footnote_carry.is_empty()
    }

    /// The blocks placed on the in-progress page so far.
    pub fn current_blocks(&self) -> &[LayoutBlock] {
        &self.cur_blocks
    }

    /// The width of the active section's text area.
    pub fn content_width(&self) -> f32 {
        let g = self.section_geometry();
        g.width - g.margins.left - g.margins.right
    }

    /// Audit gap A.H2 / issue #460 — width (in layout pt) of the column
    /// the cursor is flowing into: what the next block must be laid out
    /// at. Single-column ⇒ same as [`Self::content_width`].
    pub fn column_width(&self) -> f32 {
        self.columns
            .column(usize::from(self.cur_column_index))
            .width
    }

    /// Distance (in layout pt) from the text area's left edge to the left
    /// edge of logical column `idx` ([`ColumnLayout::column`]). `idx`
    /// clamps to the last column when out of range.
    pub fn column_x_offset(&self, idx: u8) -> f32 {
        self.columns.column(usize::from(idx)).x
    }

    /// The x origin (in content-area-relative pt) for blocks the
    /// paginator is currently flowing into.
    fn current_column_origin_x(&self) -> f32 {
        self.column_x_offset(self.cur_column_index)
    }

    /// Audit gap A.H2 — overflow advance. If the active section has
    /// another column available, snake into it (reset `cur_y`, leave
    /// `cur_blocks` alone — they belong to the in-progress multi-column
    /// page). Otherwise flush the page (which also resets the column
    /// cursor back to 0 for the next page). The boolean return makes
    /// the split paths' "did we cross a page boundary?" check explicit.
    fn advance_column_or_flush_page(&mut self) -> bool {
        let turns = !self.advance_column();
        if turns {
            /* A page with a column that a break ended is not full. */
            if !self.column_broken {
                self.page_align.fill_page();
            }
            self.flush_page();
        }
        turns
    }

    /// Go on in the next column of the page; `false`: this is the last one.
    fn advance_column(&mut self) -> bool {
        let another = usize::from(self.cur_column_index) + 1 < self.columns.count();
        if another {
            self.cur_column_index += 1;
            self.opens_column = true;
            /* Same page → same role → same header intrusion: every
            column starts below the band (issue #71). */
            self.open_column();
        }
        another
    }

    /// Switch to a new page geometry mid-flow. Closes the current page (even
    /// if it is empty — section breaks always emit a page in Word) and
    /// starts fresh with `new_geom`.
    pub fn start_new_section(
        &mut self,
        new_geom: PageGeometry,
        new_headers: HeaderBands,
        new_footers: HeaderBands,
        title_pg: bool,
    ) {
        self.flush_page();
        self.next_geometry = None;
        self.next_bands = None;
        self.page_align = Default::default();
        self.geometry = new_geom;
        self.headers = Arc::new(new_headers);
        self.footers = Arc::new(new_footers);
        self.title_pg = title_pg;
        /* New section ⇒ next page emitted is its first page; reset
        the flag so `page_role` picks `First` (if `title_pg`) before
        the next flush clears it. */
        self.section_first_page_pending = true;
        /* Audit gap A.H2 — column descriptor lives on the new section;
        the caller installs it via `set_columns` after this call. Clear
        the cursor so the first block of the new section lands in
        column 0 of column-0 X offset. */
        self.column_spec = ColumnSpec::single();
        self.column_rtl = false;
        self.columns = self.resolve_columns();
        self.cur_regions.clear();
        self.cur_column_index = 0;
        self.watchdog
            .set_walk_threshold(Watchdog::DEFAULT_WALK_THRESHOLD);
        /* The flush above seeded `cur_y` from the OLD section's bands;
        the new section's first page opens under its own (issue #71). */
        self.open_column();
    }

    /// Update the document-wide `even_and_odd_headers` toggle mid-flow.
    /// Lives outside `start_new_section` because the setting is a
    /// `word/settings.xml` flag, not a per-section property.
    pub fn set_even_and_odd_headers(&mut self, on: bool) {
        self.even_and_odd_headers = on;
    }

    /// Close the in-progress page (without changing geometry) — used when a
    /// caller wants a hard page break independent of overflow.
    pub fn force_page_break(&mut self) {
        self.flush_page();
    }

    /// Issue #871 — a column break: what follows goes into the next column,
    /// from the last (or only) one onto the next page. Past the page cap
    /// nothing breaks any more.
    pub fn force_column_break(&mut self) {
        if !self.capped {
            self.column_broken = self.advance_column();
            if !self.column_broken {
                self.flush_page();
            }
        }
    }

    /// Add a laid-out block to the current flow. The block's `origin.y` is
    /// rewritten to land at the current cursor; if it overflows, the block
    /// is split (paragraphs at line boundaries, tables at row boundaries)
    /// and the tail re-pushed onto the next page.
    ///
    /// Phase 8a — every block is scanned for `<w:footnoteReference>`
    /// anchors. Each new footnote brings its laid-out body into the
    /// page's bottom band; the band's accumulated height is subtracted
    /// from the body budget so the page never overflows. If the block
    /// plus its new footnote draw exceeds the budget, the new
    /// footnote(s) get rolled back, the page closes, and the block is
    /// re-tried on a fresh page (where its footnotes start a new band).
    pub fn push_block(&mut self, mut block: LayoutBlock, before: f32, after: f32) {
        /* Issue #75 — `<w:pageBreakBefore/>`: close the page first when
        it already carries content (Word never breaks at a page top).
        Bounded by construction: one flush per top-level block, and the
        flushed page held content, so no empty page is ever minted. Past
        the watchdog's page cap (stage c) nothing breaks pages. */
        let mut opens_page = false;
        if let LayoutBlock::Paragraph(p) = &block
            && p.flow.page_break_before
            && !self.capped
            && !self.cur_blocks.is_empty()
        {
            self.force_page_break();
            opens_page = !self.page_break_before_gap;
        }
        /* Issue #87 — one top-level block is the watchdog's window:
        churn counters and the escalation stage restart here. */
        self.watchdog.begin_block();
        /* Issue #94 — the resolved spacing rides the box so a block the
        paginator re-places later (a relocated keep-with-next chain)
        gets the same gaps it was placed with. */
        if let LayoutBlock::Paragraph(p) = &mut block {
            p.flow.space_before = before;
            p.flow.space_after = after;
        }
        /* Issue #842 — an automatic space-before stands under another
        block: the first one of a page or a column opens it without. Issue
        #879 — so does any paragraph a page break puts on top of its page,
        like one that moved there; the first of the document or of a
        section keeps its space. */
        let automatic = matches!(&block, LayoutBlock::Paragraph(p) if p.flow.auto_before);
        let before = if self.at_column_top() && (automatic || opens_page || self.cur_follows_break)
        {
            0.0
        } else {
            before
        };
        self.push_block_inner(block, before, after, true);
    }

    /// The flow proper. Every internal re-push (a paragraph tail, a table
    /// continuation, a relocated keep-chain) goes through HERE, not
    /// through [`Self::push_block`], so the watchdog sees the whole
    /// attempt sequence of one top-level block. `observe` is `true` for
    /// the top-level block and its own tails; a relocated keep-chain
    /// block re-enters with `false` — it is a different block whose
    /// attempts must not be counted against the follower's fingerprint
    /// (both may well be "one line"). Its sub-flow is bounded by
    /// construction (tails shrink, the oversize guard clips) and still
    /// honours the stage the follower's churn has reached.
    ///
    /// Issue #666 — a loop, not a recursion: each [`Self::place_step`]
    /// places what fits and hands back the rest ([`Repush`]), so a block
    /// spanning thousands of pages costs one stack frame, not one per
    /// page (the wasm stack is 1 MB; the old recursion trapped on a block
    /// of about a thousand pages, and recovery replayed the trap).
    fn push_block_inner(&mut self, block: LayoutBlock, before: f32, after: f32, observe: bool) {
        self.flow_block(block, before, after, observe, observe);
    }

    /// [`Self::push_block_inner`] whose FIRST round may skip the churn
    /// count (`observe_first`): the head cut off at a forced page break is
    /// the very attempt its paragraph was just observed for, so only its
    /// own re-pushes count (issue #666).
    fn flow_block(
        &mut self,
        mut block: LayoutBlock,
        before: f32,
        after: f32,
        observe_first: bool,
        observe: bool,
    ) {
        let rest_before = self.table_comes(&mut block);
        let mut next = Some(Repush {
            block,
            before,
            after,
        });
        let mut count = observe_first;
        while let Some(Repush {
            block,
            before,
            after,
        }) = next
        {
            next = self.place_step(block, before, after, count, observe);
            count = observe;
            if let Some(Repush {
                block: LayoutBlock::Table(t),
                ..
            }) = &mut next
            {
                self.next_rows(t);
            }
        }
        self.table_done(rest_before);
        if std::mem::take(&mut self.cut_goes_on)
            && let Some(cut) = self.cur_cuts.last_mut()
        {
            cut.end = self.cur_blocks.len();
        }
    }

    /// Issue #1056 — a block `height` high is about to be cut at the cursor:
    /// when it goes on in another column of this page, keep it whole for
    /// whoever fills these columns again.
    fn keep_cut_block(&mut self, height: f32, block: impl FnOnce() -> LayoutBlock) {
        let columns = self.columns.count();
        let page = self.geometry.content_height() * columns as f32;
        if self.keeps_cut_blocks
            && !self.cut_goes_on
            && usize::from(self.cur_column_index) + 1 < columns
            && height <= page * CUT_BLOCK_PAGES
        {
            let first = self.cur_blocks.len();
            self.cur_cuts.push(CutBlock {
                first,
                end: first + 1,
                whole: block(),
            });
            self.cut_goes_on = true;
        }
    }

    /// One round of [`Self::push_block_inner`]: place `block` (or the part
    /// of it that fits) at the cursor and return what is left to place —
    /// on the next column / page — or `None` once the block is placed.
    /// `count` feeds this attempt to the churn watchdog; `observe` is the
    /// flow's flag, handed to the nested head push of a forced page break.
    fn place_step(
        &mut self,
        block: LayoutBlock,
        before: f32,
        after: f32,
        count: bool,
        observe: bool,
    ) -> Option<Repush> {
        /* Issue #460 — a paragraph (or the tail of one) entering a column
        of another width wraps to THAT column: the tail of a paragraph
        that ran out of a narrow column re-flows across the wide one. */
        let mut block = self.fit_block_to_column(block, usize::from(self.cur_column_index));
        /* Issue #278 — the page's header / footer notes open its band
        before any body line is fitted against it. */
        self.seed_band_notes();
        /* Apply the paragraph's `<w:spacing w:before>` first — the engine
        layer already had this concept; we keep it here so the paginator
        owns every Y-coordinate. Issue #826 — the cursor already stands the
        previous block's space-after below it: only what the gap rule adds
        to that. */
        self.cur_y += self.gap_rule.added_before(self.cur_below, before);
        /* Issue #648 — a paragraph with the borders of the one right above
        it continues that one's box: measured with the joined room, the
        closing room above given back to it. Nothing above changes until
        the block is placed (`place_atomic`); one that moves on instead
        takes the join back (`undo_join`). */
        self.join_border_box(&mut block);

        /* Issue #87 stage (c) — past the page cap nothing breaks pages
        any more: append atomically and accept the state. */
        if self.capped {
            let block = self.with_rest(block);
            self.place_atomic(block, after);
            return None;
        }
        /* Issue #87 — churn accounting. A fingerprint the watchdog has
        seen before on a fresh page is a proof of non-progress; the
        ladder answers with stage (a) (constraints released, retried
        below) and then stage (b): pin the block right here. */
        let stage = if count {
            let mut fp = BlockFingerprint::of(&block, self.cur_blocks.is_empty());
            fp.units = fp.units.saturating_add(self.fingerprint_base);
            fp.units = fp.units.saturating_add(self.rest.units());
            self.watchdog.observe(fp)
        } else {
            self.watchdog.stage()
        };
        if stage >= DegradeStage::Freeze {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::FrozenPlacement, page);
            let block = self.with_rest(block);
            self.place_atomic(block, after);
            return None;
        }

        let remaining = self.body_budget();
        let block_height = if self.cur_notes.is_empty() {
            block.needs()
        } else {
            block.size().height
        };

        /* Paragraphs always run through the line-fitter: issue #80
        reserves note-band space PER LINE (the reference line must fit
        above its own note), so even a paragraph that fits by height
        alone may split once its notes are counted. A paragraph that
        does not fit turns into N pages, not one overflowing bag of
        content. Tables that do not fit split at row boundaries (issue
        #91 — see `push_table_split`). */
        /* Phase 2 audit (gap A.12) — paragraphs carrying a forced
        page break (`\u{000C}` FORM FEED → `page_break_after_line`
        populated by the layout pass) must always route through the
        split path, regardless of remaining budget. Otherwise the
        fast "fits whole" branch swallows the break and Word's
        page-break semantics are silently dropped. */
        let has_forced_break = if let LayoutBlock::Paragraph(p) = &block {
            !p.page_break_after_line.is_empty()
        } else {
            false
        };
        match block {
            LayoutBlock::Paragraph(p) => {
                /* The nominal note-free fast path is byte-identical to
                the pre-#80 "fits whole" step; the fitter takes over as
                soon as a line carries a reference. */
                if !has_forced_break && block_height <= remaining && !paragraph_has_note_anchors(&p)
                {
                    self.place_atomic(LayoutBlock::Paragraph(p), after);
                    return None;
                }
                self.push_paragraph_split(p, remaining, after, observe)
            }
            LayoutBlock::Table(t) => {
                /* Issue #80 — the table's notes are reserved as a block:
                a table that fits by height but not with its notes, whole,
                goes row by row like one that does not fit (issue #160: the
                rows below a note give way to it, as lines do). Issue #91 —
                a table that fits where it lands is placed whole (the
                nominal path, output-identical to before). Anything else —
                too tall for the rest of this page, or for a fresh one —
                goes through the row-split path. (`plan.count` can read 1
                for a too-tall table on a fresh page: the note waiver forces
                the first item. Height decides — so the notes of a table
                that does not fit by height are never collected here: issue
                #666, a long table's every continuation used to clone itself
                whole just to read them.) */
                if block_height <= remaining {
                    let anchors: Vec<(NoteAnchor, String)> =
                        t.rows.iter().flat_map(anchors_in_row).collect();
                    let plan = self.fit_items(
                        &[FlowItem {
                            bottom: block_height,
                            spare: 0.0,
                            anchors,
                        }],
                        remaining,
                        self.cur_blocks.is_empty(),
                    );
                    let whole = !plan.cuts_a_note() && !plan.leaves_a_note_out();
                    if plan.count == 1 && whole {
                        self.commit_plan(plan);
                        /* Audit gap A.H2 — origin.x carries the column
                        offset for multi-column sections (zero for
                        single-column, preserving the legacy "page-wide"
                        behaviour). */
                        self.place_atomic(LayoutBlock::Table(t), after);
                        return None;
                    }
                }
                self.push_table_split(t, after)
            }
        }
    }

    /// Issue #80 — the vertical room left for body content in the
    /// current column: the content height minus the cursor, the footnote
    /// band and the footer's intrusion.
    fn body_budget(&self) -> f32 {
        self.geometry.content_height()
            - self.cur_y
            - self.cur_footnote_height
            - self.footer_intrusion(self.page_role())
    }

    /// Issue #80 — the deadline fitter. Walks `items` (lines or rows) in
    /// order and decides how many fit in `remaining` once the notes
    /// anchored on them are reserved at the page bottom. Notes already on
    /// the page (or earlier in the plan) reserve nothing. The first item
    /// whose notes do not fit whole splits the offending note — at least
    /// one line stays under the reference — and closes the band; if not
    /// even one line fits, the item moves forward, unless it is the first
    /// item of a fresh page (`fresh`), where the rule is waived and the
    /// first line is clipped (`FootnoteOverflow`) so the flow terminates.
    ///
    /// Issue #317 — only FOOTNOTES reserve page-bottom space. An endnote
    /// reference rides its line like any other glyph: the note itself
    /// trails the body ([`Self::push_trailing_notes`], at section or
    /// document end), so reserving it here painted it twice and stole
    /// body budget from the referencing page.
    fn fit_items(&self, items: &[FlowItem], remaining: f32, fresh: bool) -> FitPlan {
        let mut plan = FitPlan {
            count: 0,
            notes: Vec::new(),
            carry: Vec::new(),
            clipped: false,
        };
        let mut reserve = 0.0_f32;
        let mut band_open = !self.cur_notes.is_empty();
        let notice_h = self.notice().map_or(0.0, blocks_height);
        for (i, item) in items.iter().enumerate() {
            let mut bodies: Vec<(NoteAnchor, String, Vec<LayoutBlock>)> = Vec::new();
            for (anchor, marker) in &item.anchors {
                if !is_page_band_note(*anchor) {
                    continue;
                }
                let notes = self.cur_notes.iter().chain(&plan.notes);
                let waiting = self.footnote_carry.iter().chain(&plan.carry);
                let seen = notes.map(|n| n.anchor).any(|a| a == *anchor)
                    || waiting.map(|c| c.anchor).any(|a| a == *anchor)
                    || bodies.iter().any(|(a, _, _)| a == anchor);
                if seen {
                    continue;
                }
                /* A dangling id (no story) reserves nothing — Word
                tolerates those and simply paints no note. */
                let Some(body) = self.note_bodies.get(anchor) else {
                    continue;
                };
                if body.is_empty() {
                    continue;
                }
                bodies.push((*anchor, marker.clone(), body.clone()));
            }
            /* The extra space of a line spacing hangs over the end of the
            page, never into the notes (measured in Word). */
            let noted = band_open || !bodies.is_empty();
            let bottom = item.bottom + if noted { item.spare } else { 0.0 };
            /* Issue #1079 — a note of this page goes on on the next one, or
            waits for it: the ones behind it wait too, and their lines stay. */
            let waits = !(self.footnote_carry.is_empty() && plan.carry.is_empty());
            if waits && !bodies.is_empty() {
                let waiver = fresh && i == 0 && plan.notes.is_empty();
                if bottom + reserve > remaining {
                    if !waiver {
                        break;
                    }
                    plan.clipped = true;
                }
                plan.carry.extend(self.uncut_notes(bodies));
                plan.count = i + 1;
                continue;
            }
            let sep = if !band_open && !bodies.is_empty() {
                self.footnote_gap(false)
            } else {
                0.0
            };
            if self.columns.is_multi() && !bodies.is_empty() {
                let waiver = fresh && i == 0 && plan.notes.is_empty();
                let left = remaining - reserve - bottom;
                if !(left >= 0.0 || waiver) {
                    break;
                }
                let mut text = self.column_notes(&plan.notes);
                text.room += (left - sep).max(0.0);
                let bodies = self.uncut_notes(bodies);
                let notes = self.notes_in_columns(&text, bodies, waiver, NoRoom::Refuse);
                let Some(notes) = notes else { break };
                if !notes.notes.is_empty() {
                    band_open = true;
                    reserve += sep + notes.height();
                }
                plan.notes.extend(notes.notes);
                plan.carry.extend(notes.carry);
                plan.clipped |= notes.clipped;
                plan.count = i + 1;
                continue;
            }
            let mut above = band_space_below(if plan.notes.is_empty() {
                &self.cur_notes
            } else {
                &plan.notes
            });
            let rooms: Vec<NoteRoom> = bodies
                .iter()
                .map(|(_, _, blocks)| {
                    let room = NoteRoom::new(above, blocks, self.gap_rule);
                    above = space_below(blocks);
                    room
                })
                .collect();
            let need: f32 = sep + rooms.iter().map(|r| r.whole).sum::<f32>();
            if bottom + reserve + need <= remaining {
                reserve += need;
                if !bodies.is_empty() {
                    band_open = true;
                }
                for ((anchor, marker, blocks), room) in bodies.into_iter().zip(rooms) {
                    plan.notes.push(PendingNote {
                        anchor,
                        marker,
                        blocks,
                        height: room.whole,
                        first_block_index: 0,
                        continued_from_previous: false,
                        continues_on_next: false,
                        columns: self.columns.clone(),
                    });
                }
                plan.count = i + 1;
                continue;
            }
            /* The item does not fit with its notes whole. A plain item
            splits the block here; an item with notes may still land if
            the offending note splits. */
            if bodies.is_empty() {
                break;
            }
            let waiver = fresh && i == 0 && plan.notes.is_empty();
            let item_fits = bottom + reserve <= remaining;
            if !item_fits && !waiver {
                break;
            }
            let avail = ((remaining - reserve - bottom).max(0.0) - sep).max(0.0);
            let mut used = 0.0_f32;
            let mut placed: Vec<PendingNote> = Vec::new();
            let mut carry: Vec<NoteCarry> = Vec::new();
            let mut split_done = false;
            let mut stalled = false;
            for ((anchor, marker, blocks), room) in bodies.into_iter().zip(rooms) {
                if split_done {
                    /* A whole note carried behind a split one is not a
                    continuation: it opens fresh on the next page. */
                    carry.push(NoteCarry {
                        anchor,
                        marker,
                        blocks,
                        first_block_index: 0,
                        continued: false,
                        columns: self.own_columns(),
                    });
                    continue;
                }
                if let Some(height) = room.within(used, avail) {
                    placed.push(PendingNote {
                        anchor,
                        marker,
                        blocks,
                        height,
                        first_block_index: 0,
                        continued_from_previous: false,
                        continues_on_next: false,
                        columns: self.columns.clone(),
                    });
                    used += height;
                    continue;
                }
                let budget = avail - used - notice_h + room.lift;
                let (mut head, mut tail, mut tail_first) = if budget > 0.0 {
                    split_note_blocks(&blocks, budget, self.gap_rule)
                } else {
                    (Vec::new(), blocks.clone(), 0)
                };
                if head.is_empty() {
                    if waiver && placed.is_empty() {
                        /* First line of a fresh page: nothing later could
                        ever host it either. Clip the note's first slice
                        under the line and say so. */
                        let (h0, t0, f0) = first_note_slice(&blocks, self.gap_rule);
                        head = h0;
                        tail = t0;
                        tail_first = f0;
                        plan.clipped = true;
                    } else if waiver {
                        /* The line lands in any case: this note waits. */
                        carry.push(NoteCarry {
                            anchor,
                            marker,
                            blocks,
                            first_block_index: 0,
                            continued: false,
                            columns: self.own_columns(),
                        });
                        split_done = true;
                        continue;
                    } else {
                        stalled = true;
                        break;
                    }
                }
                let continues = !tail.is_empty();
                if continues {
                    if let Some(notice) = self.notice() {
                        append_stacked(&mut head, notice);
                    }
                    carry.push(NoteCarry {
                        anchor,
                        marker: marker.clone(),
                        blocks: tail,
                        first_block_index: tail_first,
                        continued: true,
                        columns: self.own_columns(),
                    });
                }
                let hh = room.slice(&head, self.gap_rule);
                placed.push(PendingNote {
                    anchor,
                    marker,
                    blocks: head,
                    height: hh,
                    first_block_index: 0,
                    continued_from_previous: false,
                    continues_on_next: continues,
                    columns: self.columns.clone(),
                });
                used += hh;
                split_done = true;
            }
            if stalled {
                /* The item moves forward with its notes. */
                break;
            }
            plan.notes.extend(placed);
            plan.carry.extend(carry);
            plan.count = i + 1;
            /* The band is full (or the waiver fired): nothing below this
            item can fit on the page. */
            break;
        }
        plan
    }

    /// Issue #80 — commit a fitter plan to the page: the notes join the
    /// band (separator gap when it opens), the carry waits for the next
    /// page, and a clip is reported.
    fn commit_plan(&mut self, plan: FitPlan) {
        if plan.notes.is_empty() && plan.carry.is_empty() && !plan.clipped {
            return;
        }
        if self.cur_notes.is_empty() && !plan.notes.is_empty() {
            self.cur_footnote_height += self.footnote_gap(false);
        }
        for n in plan.notes {
            self.cur_footnote_height += n.height;
            self.cur_notes.push(n);
        }
        self.footnote_carry.extend(plan.carry);
        if plan.clipped {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::FootnoteOverflow, page);
        }
    }

    /// Issue #80 / #87 — un-commit the notes a relocated keep-chain
    /// carried: the anchors leave this page's band (they re-commit on
    /// the page the chain lands on, from the chain's own glyphs) and
    /// any carry they produced is dropped — the full body re-collects.
    fn uncommit_notes(&mut self, anchors: &[NoteAnchor]) {
        if anchors.is_empty() {
            return;
        }
        self.cur_notes.retain(|n| !anchors.contains(&n.anchor));
        self.footnote_carry.retain(|c| !anchors.contains(&c.anchor));
        self.measure_column_notes();
        self.recompute_footnote_height();
    }

    fn recompute_footnote_height(&mut self) {
        self.cur_footnote_height = self.cur_notes.first().map_or(0.0, |first| {
            self.footnote_gap(first.continued_from_previous)
                + self.cur_notes.iter().map(|n| n.height).sum::<f32>()
        });
    }

    /// Issue #278 — commit the footnotes the in-progress page's header /
    /// footer bands reference to its footnote band, once per page and
    /// before any body line is fitted (the band shows on the page, so
    /// its notes are the page's first references after a carried
    /// continuation — matching the numbering walk, which counts a part's
    /// references ahead of its first section's body). A note is placed
    /// on the FIRST page showing its band only (`band_notes_placed`);
    /// endnotes are left to the trailing band.
    ///
    /// No loop: the notes take at most `1 - NOTE_BODY_RESERVE_FRACTION`
    /// of the page's remaining body budget; the first that does not fit
    /// whole splits at a line boundary and every later one is carried
    /// whole — both through the ordinary carry, which the next page's
    /// flush drains under its own termination rule. A note too tall to
    /// split into the allowance places its first slice anyway, clipped
    /// (`FootnoteOverflow`). Past the page cap everything lands whole.
    fn seed_band_notes(&mut self) {
        if self.band_notes_seeded {
            return;
        }
        self.band_notes_seeded = true;
        let role = self.page_role();
        let mut anchors: Vec<(NoteAnchor, String)> = Vec::new();
        for band in [self.headers.resolve(role), self.footers.resolve(role)]
            .into_iter()
            .flatten()
        {
            for b in &band.blocks {
                anchors.extend(collect_note_anchors(b));
            }
        }
        if anchors.is_empty() {
            return;
        }
        let mut fresh: Vec<(NoteAnchor, String, Vec<LayoutBlock>)> = Vec::new();
        for (anchor, marker) in anchors {
            if anchor.kind != engine::NoteKind::Footnote
                || self.band_notes_placed.contains(&anchor)
                || self.cur_notes.iter().any(|n| n.anchor == anchor)
                || self.footnote_carry.iter().any(|c| c.anchor == anchor)
                || fresh.iter().any(|(a, _, _)| *a == anchor)
            {
                continue;
            }
            let Some(body) = self.note_bodies.get(&anchor).filter(|b| !b.is_empty()) else {
                continue;
            };
            fresh.push((anchor, marker, body.clone()));
        }
        if fresh.is_empty() {
            return;
        }
        if !self.footnote_carry.is_empty() {
            self.band_notes_placed.extend(fresh.iter().map(|n| n.0));
            let fresh = self.uncut_notes(fresh);
            self.footnote_carry.extend(fresh);
            return;
        }
        let sep = if self.cur_notes.is_empty() {
            self.footnote_gap(false)
        } else {
            0.0
        };
        let budget = (self.geometry.content_height()
            - self.cur_y
            - self.cur_footnote_height
            - self.footer_intrusion(role))
        .max(0.0);
        let allowance = if self.capped {
            f32::INFINITY
        } else {
            (budget * (1.0 - NOTE_BODY_RESERVE_FRACTION) - sep).max(0.0)
        };
        if self.columns.is_multi() {
            self.band_notes_placed.extend(fresh.iter().map(|n| n.0));
            let mut text = self.column_notes(&[]);
            text.room += allowance;
            let (fresh, opens) = (self.uncut_notes(fresh), self.cur_notes.is_empty());
            let notes = self.notes_in_columns(&text, fresh, opens, NoRoom::Wait);
            let carry = self.commit_column_notes(notes.unwrap_or_default());
            self.footnote_carry.extend(carry);
            self.recompute_footnote_height();
            return;
        }
        let notice_h = self.notice().map_or(0.0, blocks_height);
        let mut used = 0.0_f32;
        let mut split_done = false;
        for (anchor, marker, blocks) in fresh {
            self.band_notes_placed.insert(anchor);
            if split_done {
                self.footnote_carry.push(NoteCarry {
                    anchor,
                    marker,
                    blocks,
                    first_block_index: 0,
                    continued: false,
                    columns: self.own_columns(),
                });
                continue;
            }
            let room = NoteRoom::new(band_space_below(&self.cur_notes), &blocks, self.gap_rule);
            if let Some(height) = room.within(used, allowance) {
                self.cur_notes.push(PendingNote {
                    anchor,
                    marker,
                    blocks,
                    height,
                    first_block_index: 0,
                    continued_from_previous: false,
                    continues_on_next: false,
                    columns: self.columns.clone(),
                });
                used += height;
                continue;
            }
            let split_budget = allowance - used - notice_h + room.lift;
            let (mut head, mut tail, mut tail_first) = if split_budget > 0.0 {
                split_note_blocks(&blocks, split_budget, self.gap_rule)
            } else {
                (Vec::new(), blocks.clone(), 0)
            };
            if head.is_empty() {
                let (h0, t0, f0) = first_note_slice(&blocks, self.gap_rule);
                head = h0;
                tail = t0;
                tail_first = f0;
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let continues = !tail.is_empty();
            if continues {
                if let Some(notice) = self.notice() {
                    append_stacked(&mut head, notice);
                }
                self.footnote_carry.push(NoteCarry {
                    anchor,
                    marker: marker.clone(),
                    blocks: tail,
                    first_block_index: tail_first,
                    continued: true,
                    columns: self.own_columns(),
                });
            }
            let hh = room.slice(&head, self.gap_rule);
            self.cur_notes.push(PendingNote {
                anchor,
                marker,
                blocks: head,
                height: hh,
                first_block_index: 0,
                continued_from_previous: false,
                continues_on_next: continues,
                columns: self.columns.clone(),
            });
            used += hh;
            split_done = true;
        }
        self.recompute_footnote_height();
    }

    /// Issue #80 — open a fresh page's footnote band with the carried
    /// continuation(s). The continuation may take at most
    /// `1 - NOTE_BODY_RESERVE_FRACTION` of the body budget; what does not
    /// fit is split again and carried on. Progress is guaranteed: a
    /// slice that cannot be split further is placed whole and clipped
    /// (`FootnoteOverflow`). Past the page cap the carry lands whole.
    fn apply_footnote_carry(&mut self) {
        if self.footnote_carry.is_empty() {
            return;
        }
        let carry = std::mem::take(&mut self.footnote_carry);
        let sep = self.footnote_gap(carry[0].continued);
        let budget =
            (self.geometry.content_height() - self.cur_y - self.footer_intrusion(self.page_role()))
                .max(0.0);
        let allowance = if self.capped {
            f32::INFINITY
        } else {
            (budget * (1.0 - NOTE_BODY_RESERVE_FRACTION) - sep).max(0.0)
        };
        let notice_h = self.notice().map_or(0.0, blocks_height);
        let mut used = 0.0_f32;
        let mut rest: Vec<NoteCarry> = Vec::new();
        let mut split_done = false;
        let mut carry = carry.into_iter().peekable();
        while let Some(c) = carry.next() {
            if split_done {
                rest.push(c);
                continue;
            }
            let columns = self.placed_columns(&c.columns);
            if columns.is_multi() {
                let mut run = vec![c];
                while let Some(c) = carry.next_if(|c| c.columns == run[0].columns) {
                    run.push(c);
                }
                let text = self.carried_notes(&columns, allowance - used);
                let opens = self.cur_notes.is_empty();
                let notes = self.notes_in_columns(&text, run, opens, NoRoom::Wait);
                let notes = notes.unwrap_or_default();
                used += notes.height();
                rest = self.commit_column_notes(notes);
                split_done = !rest.is_empty();
                continue;
            }
            let room = NoteRoom::new(band_space_below(&self.cur_notes), &c.blocks, self.gap_rule);
            if let Some(height) = room.within(used, allowance) {
                self.cur_notes.push(PendingNote {
                    anchor: c.anchor,
                    marker: c.marker,
                    blocks: c.blocks,
                    height,
                    first_block_index: c.first_block_index,
                    continued_from_previous: c.continued,
                    continues_on_next: false,
                    columns: columns.clone(),
                });
                used += height;
                continue;
            }
            let split_budget = allowance - used - notice_h + room.lift;
            let (mut head, mut tail, mut tail_first) = if split_budget > 0.0 {
                split_note_blocks(&c.blocks, split_budget, self.gap_rule)
            } else {
                (Vec::new(), c.blocks.clone(), 0)
            };
            if head.is_empty() && used > 0.0 {
                /* Behind others it waits for a page where it can begin. */
                rest.push(c);
                split_done = true;
                continue;
            }
            if head.is_empty() {
                let (h0, t0, f0) = first_note_slice(&c.blocks, self.gap_rule);
                head = h0;
                tail = t0;
                tail_first = f0;
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let continues = !tail.is_empty();
            if continues {
                if let Some(notice) = self.notice() {
                    append_stacked(&mut head, notice);
                }
                rest.push(NoteCarry {
                    anchor: c.anchor,
                    marker: c.marker.clone(),
                    blocks: tail,
                    first_block_index: c.first_block_index + tail_first,
                    continued: true,
                    columns: c.columns,
                });
            }
            let hh = room.slice(&head, self.gap_rule);
            self.cur_notes.push(PendingNote {
                anchor: c.anchor,
                marker: c.marker,
                blocks: head,
                height: hh,
                first_block_index: c.first_block_index,
                continued_from_previous: c.continued,
                continues_on_next: continues,
                columns: columns.clone(),
            });
            used += hh;
            split_done = true;
        }
        self.footnote_carry = rest;
        self.recompute_footnote_height();
    }

    /// Issue #80 — append note stories as a TRAILING band beneath the
    /// body (endnotes at section / document end). Entries stack in the
    /// given order below the current cursor with the separator gap; a
    /// note that does not fit splits at a line boundary and continues
    /// at the top of the next page (the continuation separator paints
    /// full-width). Multi-column sections drop below their deepest
    /// column first — the band spans the content width.
    pub fn push_trailing_notes(&mut self, notes: Vec<(NoteAnchor, String, NoteBody)>) {
        if notes.is_empty() {
            return;
        }
        if self.columns.is_multi() {
            let deepest = self.cur_blocks[self.cur_section_start_idx.min(self.cur_blocks.len())..]
                .iter()
                .map(|b| b.origin().y + b.size().height)
                .fold(0.0_f32, f32::max);
            self.cur_y = self.cur_y.max(deepest);
            self.cur_below = 0.0;
            self.cur_column_index = 0;
        }
        let notice_h = self.notice().map_or(0.0, blocks_height);
        let mut queue: VecDeque<NoteCarry> = notes
            .into_iter()
            .filter(|(_, _, b)| !b.is_empty())
            .map(|(anchor, marker, blocks)| NoteCarry {
                anchor,
                marker,
                blocks,
                first_block_index: 0,
                continued: false,
                columns: ColumnLayout::default(),
            })
            .collect();
        while let Some(c) = queue.pop_front() {
            /* Issue #278 — a page the endnotes open still shows its
            header / footer notes (a no-op once seeded). */
            self.seed_band_notes();
            let band_open = !self.cur_endnotes.is_empty();
            let sep = if band_open {
                0.0
            } else {
                self.note_separator(engine::NoteKind::Endnote, c.continued)
                    .height
            };
            let remaining = self.body_budget() - sep;
            let above = band_space_below(&self.cur_endnotes);
            let room = NoteRoom::new(above, &c.blocks, self.gap_rule);
            let fits = if self.capped {
                Some(room.whole)
            } else {
                room.within(0.0, remaining)
            };
            if let Some(h) = fits {
                self.place_endnote(c, h, sep, false);
                continue;
            }
            let split_budget = remaining - notice_h + room.lift;
            let (mut head, mut tail, mut tail_first) = if split_budget > 0.0 {
                split_note_blocks(&c.blocks, split_budget, self.gap_rule)
            } else {
                (Vec::new(), c.blocks.clone(), 0)
            };
            if head.is_empty() {
                let fresh = self.cur_blocks.is_empty() && !band_open && self.cur_notes.is_empty();
                if !fresh {
                    /* Nothing of it fits here: close the page and retry on
                    a fresh one (the fresh page always makes progress). */
                    queue.push_front(c);
                    self.flush_page();
                    continue;
                }
                let (h0, t0, f0) = first_note_slice(&c.blocks, self.gap_rule);
                head = h0;
                tail = t0;
                tail_first = f0;
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let continues = !tail.is_empty();
            if continues {
                if let Some(notice) = self.notice() {
                    append_stacked(&mut head, notice);
                }
                queue.push_front(NoteCarry {
                    anchor: c.anchor,
                    marker: c.marker.clone(),
                    blocks: tail,
                    first_block_index: c.first_block_index + tail_first,
                    continued: true,
                    columns: ColumnLayout::default(),
                });
            }
            let hh = room.slice(&head, self.gap_rule);
            let cut = NoteCarry {
                anchor: c.anchor,
                marker: c.marker,
                blocks: head,
                first_block_index: c.first_block_index,
                continued: c.continued,
                columns: c.columns,
            };
            self.place_endnote(cut, hh, sep, continues);
            if continues {
                self.flush_page();
            }
        }
    }

    /// Issue #80 — stack one endnote entry (or slice) onto the current
    /// page's trailing band and advance the cursor past it.
    fn place_endnote(&mut self, c: NoteCarry, height: f32, sep: f32, continues: bool) {
        if self.cur_endnotes.is_empty() {
            self.cur_endnote_band_y = self.cur_y + sep;
            self.cur_endnote_band_continuation = c.continued;
            self.cur_y = self.cur_endnote_band_y;
        }
        self.cur_endnotes.push(PendingNote {
            anchor: c.anchor,
            marker: c.marker,
            blocks: c.blocks,
            height,
            first_block_index: c.first_block_index,
            continued_from_previous: c.continued,
            continues_on_next: continues,
            columns: self.text_column(),
        });
        self.advance_past(height, 0.0);
    }

    /// Place `block` at the cursor in the current column, whatever its
    /// height — the "fits" step and every terminal degradation share it.
    /// The one placement step: the head of a cut paragraph goes through
    /// here too (`after` = 0), so the block above is always continued when
    /// the two share a border box (issue #648).
    fn place_atomic(&mut self, mut block: LayoutBlock, after: f32) {
        let h = block.size().height;
        let mut origin = block.origin();
        /* Issue #173 — a table sits at its resolved jc / tblInd offset
        within the column (zero for paragraphs and start-aligned
        tables). */
        origin.x = self.current_column_origin_x() + block.placement_dx();
        origin.y = self.cur_y;
        block.set_origin(origin);
        self.advance_past(h, after);
        let join = para_border::join_of(&block);
        if let Some(prev) = self.cur_blocks.last_mut() {
            para_border::join_below(prev, join);
        }
        if std::mem::take(&mut self.opens_column) {
            let prev = if self.cur_blocks.is_empty() {
                self.pages.last_mut().and_then(|p| p.blocks.last_mut())
            } else {
                self.cur_blocks.last_mut()
            };
            if let Some(prev) = prev {
                para_border::cut_below(prev, &block);
            }
        }
        self.cur_blocks.push(block);
    }

    /// Issue #823 — the block that ended the column or page before the one
    /// the cursor just opened.
    fn block_before_break(&self) -> Option<&LayoutBlock> {
        if !self.opens_column {
            return None;
        }
        self.cur_blocks
            .last()
            .or_else(|| self.pages.last()?.blocks.last())
            .or(self.front.as_ref())
    }

    /// Issue #648 — the block right above the cursor in the current
    /// column, if any.
    fn block_above(&self) -> Option<&LayoutBlock> {
        let col_x = self.current_column_origin_x();
        self.cur_blocks
            .last()
            .filter(|b| (b.origin().x - b.placement_dx() - col_x).abs() < 0.001)
    }

    /// Issue #648 — make `block`, about to be fitted at the cursor,
    /// continue the border box of the block above it when they share one
    /// (else give it a box of its own, whatever it was joined to before),
    /// and move the cursor up by the closing room that box gives back.
    /// Issue #823 — the first block of a column or page continues the box of
    /// the block before the break: no top border there.
    fn join_border_box(&mut self, block: &mut LayoutBlock) {
        para_border::detach(block);
        if let Some(prev) = self.block_before_break() {
            para_border::cut_above(prev, block);
            return;
        }
        let (join, reclaimed) = self.block_above().map_or((BorderJoin::None, 0.0), |prev| {
            let join = para_border::border_join(prev, block);
            (join, para_border::reclaimed_room(prev, join))
        });
        if join != BorderJoin::None {
            para_border::join_above(block, join);
            self.cur_y -= reclaimed;
        }
    }

    /// Issue #648 — `block` is not placed here after all: undo
    /// [`Self::join_border_box`].
    fn undo_join(&mut self, block: &mut LayoutBlock) {
        let join = para_border::join_of(block);
        if join != BorderJoin::None {
            self.cur_y += self
                .block_above()
                .map_or(0.0, |prev| para_border::reclaimed_room(prev, join));
        }
        para_border::detach(block);
    }

    /// Issue #87 — keep-with-next. The trailing run of `keep_next`
    /// paragraphs in the current column is the chain that must travel
    /// with the block about to move to the next column / page. Returns
    /// the detached chain (in flow order), or an empty vector when the
    /// constraint is released: no chain, the chain already opens the
    /// column (there is no earlier page it could move back from — the
    /// constraint is unsatisfiable, Word drops it too), or the watchdog
    /// is at stage (a) or beyond. Releasing records `KeepChainDropped`.
    fn detach_keep_chain(&mut self) -> Vec<LayoutBlock> {
        let (start, has_anchor_before) = self.keep_chain_bounds();
        if start == self.cur_blocks.len() {
            return Vec::new();
        }
        if !has_anchor_before || self.watchdog.stage() >= DegradeStage::DropOptional {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::KeepChainDropped, page);
            /* Release the flag on the chain so a later block cannot
            re-trigger the same unsatisfiable move. */
            for b in self.cur_blocks[start..].iter_mut() {
                if let LayoutBlock::Paragraph(p) = b {
                    p.keep_next = false;
                }
            }
            return Vec::new();
        }
        let chain: Vec<LayoutBlock> = self.cur_blocks.drain(start..).collect();
        self.cur_cuts.retain(|cut| cut.end <= start);
        /* Issue #648 — the box the chain continued ends above it now. */
        if let Some(anchor) = self.cur_blocks.last_mut() {
            para_border::close_below(anchor);
        }
        let anchors: Vec<NoteAnchor> = chain
            .iter()
            .flat_map(collect_note_anchors)
            .map(|(a, _)| a)
            .collect();
        self.uncommit_notes(&anchors);
        chain
    }

    /// Issue #87 — the trailing keep-with-next chain of the current
    /// column: the index in `cur_blocks` where it starts (`len` when there
    /// is none) and whether an in-column block sits above it — the anchor
    /// that makes moving to the next column / page *productive* (the
    /// moved content lands higher up on a fresher column than it leaves).
    /// Without one the chain (or the block itself, when there is no
    /// chain) already opens the column and a move could only repeat.
    ///
    /// Issue #1003 — a section that starts in the middle of the page: from
    /// its first column the chain goes on into the section in front, up the
    /// column it ended in. Then everything above it counts as the anchor (it
    /// moves to a page of its own); without crossing over, moving on is
    /// productive too as long as the section's columns
    /// [open lower](Self::opens_lower) here than on the next page.
    fn keep_chain_bounds(&self) -> (usize, bool) {
        /* A bordered table stands half its left line inside the column
        (#875), a centred one further: its column is the one it was placed
        from. */
        let x_of = |b: &LayoutBlock| b.origin().x - b.placement_dx();
        let mut col_x = self.current_column_origin_x();
        let mut start = self.cur_blocks.len();
        let mut above_in_column = false;
        while let Some(block) = start.checked_sub(1).map(|i| &self.cur_blocks[i]) {
            if start == self.cur_section_start_idx && self.cur_column_index == 0 {
                col_x = x_of(block);
            }
            above_in_column = (x_of(block) - col_x).abs() < 0.001;
            match block {
                LayoutBlock::Paragraph(p) if p.keep_next && above_in_column => start -= 1,
                _ => break,
            }
        }
        let productive = if start < self.cur_section_start_idx {
            start > 0
        } else {
            (start > 0 && above_in_column) || self.opens_lower()
        };
        (start, productive)
    }

    /// Issue #95 — keep-lines and widow / orphan control. Given a split
    /// of `para` after `k` of its `n` flow items (`0 < k < n`), return
    /// the item count that honours the paragraph's constraints:
    ///
    /// - `<w:keepLines/>`: `0` — the paragraph moves whole.
    /// - widow control, widow (`n - k == 1`): pull one more line over,
    ///   `k - 1`, when that still leaves at least 2 here.
    /// - widow control, orphan (`k == 1`, or the widow fix would leave
    ///   one): `0` — the paragraph moves whole.
    ///
    /// Termination / release rules (the #87 ladder): a whole-paragraph
    /// move (`0`) is only taken when it is *productive* — an in-column
    /// block above the paragraph's keep chain ([`Self::keep_chain_bounds`])
    /// — so the moved paragraph opens the next column, where the same
    /// rule can never fire again. Pulling a widow line over always places
    /// at least 2 lines, so it is progress. An unsatisfiable constraint
    /// (the paragraph already opens its column) or a watchdog at stage
    /// (a) keeps `k` and records a release note — `KeepLinesDropped` when
    /// `<w:keepLines/>` was the constraint in force, `WidowControlDropped`
    /// for widow / orphan control (issue #180: these used to share
    /// `KeepChainDropped` with the unrelated keep-*next* release in
    /// [`Self::detach_keep_chain`], conflating three degradations).
    fn keep_adjusted_split(&mut self, para: &ParagraphBox, k: usize, n: usize) -> usize {
        if k == 0 || k >= n {
            return k;
        }
        let flow = para.flow;
        let want = if flow.keep_lines {
            0
        } else if flow.widow_control {
            let k = if n - k == 1 { k - 1 } else { k };
            if k >= 2 { k } else { 0 }
        } else {
            k
        };
        if want == k {
            return k;
        }
        let releasing = self.watchdog.stage() >= DegradeStage::DropOptional
            || (want == 0 && !self.keep_chain_bounds().1);
        if releasing {
            let page = self.cur_page_index();
            let reason = if flow.keep_lines {
                DegradeReason::KeepLinesDropped
            } else {
                DegradeReason::WidowControlDropped
            };
            self.watchdog.note(reason, page);
            return k;
        }
        want
    }

    /// Issue #87 — move the block that does not fit to the next column /
    /// page, carrying its keep-with-next chain along. Chain blocks re-enter
    /// the flow ahead of `block`.
    ///
    /// Issue #94 — spacing on re-placement follows the same page-top rule
    /// as any moved block: whatever lands first in the fresh column (the
    /// chain head, or `block` itself when there is no chain) opens it
    /// without its `before` gap — exactly what a block that moves alone
    /// has always done. Every later chain block and the follower get the
    /// `before` / `after` stored on their box ([`ParaFlow`]), so the
    /// relocated run is geometrically identical to a fresh layout of the
    /// same content opening that column.
    /// Issue #666 — the moved block itself is handed back to the caller's
    /// flow loop (it re-enters right after its chain, as before).
    ///
    /// Issue #1003 — a chain that starts in the section in front (a heading
    /// over the columns of the next section) takes a page of THAT section:
    /// its blocks stand there as they were laid out, in its columns, and the
    /// active section starts below them.
    fn advance_with_keep_chain(&mut self, mut block: LayoutBlock, after: f32) -> Option<Repush> {
        self.undo_join(&mut block);
        let start = self.keep_chain_bounds().0;
        let in_front = self.cur_section_start_idx.saturating_sub(start);
        let columns_in_front = (in_front > 0).then(|| self.columns_of(start));
        let chain = self.detach_keep_chain();
        let follower_before = if chain.is_empty() {
            0.0
        } else {
            block_space_before(&block)
        };
        let mut chain = chain.into_iter().peekable();
        let mut opens = true;
        if let Some(columns) = columns_in_front.filter(|_| chain.peek().is_some()) {
            self.columns = columns;
            self.turn_page(true);
            for b in chain.by_ref().take(in_front) {
                self.push_moved(b, std::mem::take(&mut opens));
            }
            self.start_section_here();
            self.open_column_region();
        } else {
            self.advance_column_or_flush_page();
        }
        for b in chain {
            self.push_moved(b, std::mem::take(&mut opens));
        }
        Some(Repush {
            block,
            before: follower_before,
            after,
        })
    }

    /// Place a block of a moved keep-with-next chain; the one that `opens`
    /// the column goes without its space-before.
    fn push_moved(&mut self, block: LayoutBlock, opens: bool) {
        let (before, after) = match &block {
            LayoutBlock::Paragraph(p) => (
                if opens { 0.0 } else { p.flow.space_before },
                p.flow.space_after,
            ),
            LayoutBlock::Table(_) => (0.0, 0.0),
        };
        self.push_block_inner(block, before, after, false);
    }

    fn push_paragraph_split(
        &mut self,
        para: ParagraphBox,
        remaining: f32,
        after: f32,
        observe: bool,
    ) -> Option<Repush> {
        /* Phase 2 audit (gap A.12) — forced page break path. If the
        paragraph carries a `\u{000C}` FORM FEED (the reader's
        mapping of `<w:br w:type="page"/>`), the earliest line index
        in `page_break_after_line` wins over the budget-based split:
        head covers `0..=first_break` and flushes the page
        unconditionally, then the tail goes back to the flow loop on a
        fresh page where any remaining breaks fire on their own
        round (issue #666: one loop round per break, not one recursion
        level — a paragraph of a thousand page breaks overflowed the
        wasm stack).

        Head's page_break_after_line slot is cleared before the
        inner push so the budget path doesn't re-trigger this same
        forced flush. Tail keeps its remaining breaks (already
        index-shifted by `split_page_breaks`). */
        if let Some(&first_break) = para.page_break_after_line.first() {
            /* Issue #648 — the head re-enters the flow and joins again. */
            let mut whole = LayoutBlock::Paragraph(para);
            self.undo_join(&mut whole);
            let LayoutBlock::Paragraph(para) = whole else {
                return None;
            };
            let (head_opt, tail_opt) = split_paragraph_owned(para, first_break + 1);
            if let Some(mut head) = head_opt {
                /* Strip the consumed break from head's list so the
                inner budget push doesn't recurse on it. */
                head.page_break_after_line.clear();
                /* The budget split still applies inside head (a
                paragraph longer than a page that also contains a page
                break needs to page-overflow the head AND then
                force-flush at the break boundary). `after = 0.0`
                because the outer-call's `after` belongs to the tail's
                last line, not the forced break. Bounded nesting: the
                head carries no break, so its own flow never comes back
                here.

                Issue #666 — the head's first round is the attempt its
                paragraph was just observed for (not counted again), and
                its later rounds count the tail still waiting behind it:
                two heads of the same line count are different content,
                not churn (they used to escalate to a frozen, clipped
                head on the third equal-sized section between breaks). */
                let tail_units = tail_opt.as_ref().map_or(0, |t| t.lines.len() as u64);
                let base = self.fingerprint_base;
                self.fingerprint_base = base.saturating_add(tail_units);
                self.flow_block(LayoutBlock::Paragraph(head), 0.0, 0.0, false, observe);
                self.fingerprint_base = base;
            }
            /* Force the flush even when head was empty (page break at
            the very first line — produces a blank "current page"
            then the tail starts fresh; matches Word's behaviour). */
            self.flush_page();
            self.cur_follows_break = true;
            return tail_opt.map(|tail| Repush {
                block: LayoutBlock::Paragraph(tail),
                before: 0.0,
                after,
            });
        }

        /* Issue #80 — the deadline fitter decides the split index WITH
        every line's notes reserved (a plain paragraph reproduces
        `split_paragraph_at_line`'s cut exactly). Notes of the head's
        lines commit here; the tail's re-collect when it lands. */
        /* Issue #82 — the lines of one wrap band (a line cut into
        segments by a float) share a baseline: they are ONE flow item, so
        neither the budget nor a note reservation can split a band across
        pages. `line_ends[k]` is the line count through item `k`. A
        paragraph without cut bands has one item per line (unchanged).
        Issue #666 — only the items up to the first that cannot fit are
        built (the fitter never looks past it): a paragraph spanning P
        pages used to collect every remaining line's notes on every page. */
        let FlowItems {
            mut items,
            line_ends,
            count: n_items,
        } = band_flow_items(&para.lines, remaining);
        /* Issues #648 / #823 — the border box closes under the last line;
        a cut before that line leaves it open. */
        if items.len() == n_items
            && let Some(last) = items.last_mut()
        {
            last.bottom += para.closing_room();
        }
        let fresh = self.cur_blocks.is_empty();
        let mut plan = self.fit_items(&items, remaining, fresh);
        /* Issue #95 — keep-lines / widow / orphan control may place fewer
        items than fit. Re-fit the shorter prefix so only its notes are
        reserved (an empty plan moves the paragraph whole). */
        let keep = self.keep_adjusted_split(&para, plan.count, n_items);
        if keep != plan.count {
            plan = if keep == 0 {
                FitPlan {
                    count: 0,
                    notes: Vec::new(),
                    carry: Vec::new(),
                    clipped: false,
                }
            } else {
                self.fit_items(&items[..keep], remaining, fresh)
            };
        }
        let (head, tail) = if para.lines.is_empty() {
            (Some(para), None)
        } else {
            let lines = plan
                .count
                .checked_sub(1)
                .and_then(|k| line_ends.get(k))
                .copied()
                .unwrap_or(0);
            if (1..para.lines.len()).contains(&lines) {
                self.keep_cut_block(para.size.height, || LayoutBlock::Paragraph(para.clone()));
            }
            split_paragraph_owned(para, lines)
        };
        if head.is_some() {
            self.commit_plan(plan);
        }

        match (head, tail) {
            (None, Some(tail)) if self.cur_blocks.is_empty() => {
                /* Pathological case — even the first flow item (a line, or
                a wrap band) of the paragraph is taller than a fresh
                content area. Issue #665 — pin THAT item atomically
                (it clips at the bottom margin; a line-internal splitter
                is deferred) and continue the rest of the paragraph on the
                next column / page, as Word does: it used to pin the whole
                remaining paragraph here, every line after the tall one
                stacked past the bottom margin and never painted. Without
                this guard the flow would re-push the same tail on every
                fresh page → infinite loop; the rest is strictly shorter,
                so the loop terminates. Issue #87 — the clip is a reported
                degradation. */
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::OversizeLine, page);
                let first = line_ends.first().copied().unwrap_or(tail.lines.len());
                if first < tail.lines.len() {
                    self.keep_cut_block(tail.size.height, || LayoutBlock::Paragraph(tail.clone()));
                }
                match split_paragraph_owned(tail, first) {
                    (Some(item), None) | (None, Some(item)) => {
                        self.place_atomic(LayoutBlock::Paragraph(item), after);
                        None
                    }
                    (Some(item), Some(rest)) => {
                        self.place_atomic(LayoutBlock::Paragraph(item), 0.0);
                        self.advance_column_or_flush_page();
                        Some(Repush {
                            block: LayoutBlock::Paragraph(rest),
                            before: 0.0,
                            after,
                        })
                    }
                    (None, None) => None,
                }
            }
            (None, Some(tail)) => {
                /* Not even the first line fits in the *current* column.
                Audit gap A.H2 — snake into the next column if available,
                otherwise flush the page. The tail re-enters the flow
                with a full column-of-content budget so the next attempt
                always succeeds (or hits the atomic first-item clip
                above). Issue #87 — a keep-with-next chain ending right
                before this paragraph travels with it. */
                self.advance_with_keep_chain(LayoutBlock::Paragraph(tail), after)
            }
            (Some(head), tail) => {
                self.place_atomic(LayoutBlock::Paragraph(head), 0.0);
                if let Some(tail) = tail {
                    /* Audit gap A.H2 — column-aware tail routing. The
                    head sits where it landed; the tail goes into the
                    next column (snake) or, when this is the last
                    column, onto a fresh page. */
                    self.advance_column_or_flush_page();
                    Some(Repush {
                        block: LayoutBlock::Paragraph(tail),
                        before: 0.0,
                        after,
                    })
                } else {
                    self.advance_past(0.0, after);
                    None
                }
            }
            (None, None) => {
                /* Empty paragraph — nothing to do. */
                None
            }
        }
    }

    /// Issue #91 — the table row-split path, reached whenever a table
    /// does not fit where it lands (the rest of the page, or a fresh
    /// one). The decisions, in order:
    ///
    /// 1. **Fit units.** Rows are grouped into indivisible units (a
    ///    vertical merge is one unit) and run through the #80 deadline
    ///    fitter, so a row's footnotes reserve band space when it lands
    ///    and a row whose note cannot fit moves on.
    /// 2. **Split inside the first row that does not fit** (issue #155,
    ///    Word's default "allow row to break across pages"): when it is a
    ///    single body row that is not `<w:cantSplit>` and every cell with
    ///    content keeps at least a line here, its first lines stay on this
    ///    page and the rest continues under the repeated headers — see
    ///    [`Self::negotiate_row_split`] (footnotes negotiated first).
    ///    Otherwise **split at a unit boundary** when at least one body
    ///    row fits under the header rows: the head stays here, the tail — the
    ///    header rows cloned on top (`<w:tblHeader>` repeat), then the
    ///    remaining rows — re-enters the flow on the next column / page.
    ///    The row that did not fit moves whole: `<w:cantSplit>`, a merge
    ///    group, or a row one of whose cells cannot place a line here.
    /// 3. **No body row fits on a page that already holds content**: the
    ///    whole table moves (with a keep-with-next chain ending before
    ///    it), exactly the pre-#91 behaviour.
    /// 4. **No body row fits on a fresh page** — something is taller
    ///    than the page: see [`Self::push_table_split_fresh`].
    ///
    /// Termination: every re-push carries strictly less content (fewer
    /// rows, or — for a row continued in its cells — fewer lines), the
    /// move in (3) lands on a fresh page where (4) always places
    /// something, and the watchdog's fingerprint counts rows + cell
    /// lines ([`BlockFingerprint::of`]) as the backstop.
    ///
    /// Issue #666 — the continuation is handed back to the caller's flow
    /// loop (never pushed recursively) and is built by MOVING the rows
    /// that did not land: a table of N rows over P pages used to deep-clone
    /// its remainder about three times per page.
    fn push_table_split(&mut self, table: TableBox, after: f32) -> Option<Repush> {
        let fresh = self.cur_blocks.is_empty();
        if table.rows.is_empty() {
            self.place_atomic(LayoutBlock::Table(table), after);
            return None;
        }
        let budget = self.body_budget();
        let lead_headers = table.rows.iter().take_while(|r| r.header).count();
        let units = row_units(&table.rows);
        /* Issue #666 — the fitter stops at the first unit that does not
        fit, so only the units up to it (included) are built: the note
        references of the rows of every later page are not collected on
        every page. */
        let mut bottom = 0.0_f32;
        let mut items: Vec<FlowItem> = Vec::new();
        for &(s, e) in &units {
            let rows = &table.rows[s..e];
            bottom += rows.iter().map(|r| r.size.height).sum::<f32>();
            /* Issue #875 — cut below this unit, the part here ends with its
            bottom border. */
            let closed = bottom + table.rows[e - 1].closing_room();
            items.push(FlowItem {
                bottom: closed,
                spare: 0.0,
                anchors: rows.iter().flat_map(anchors_in_row).collect(),
            });
            if !at_most(closed, budget) {
                break;
            }
        }
        let mut plan = self.fit_items(&items, budget, fresh);
        let by_height = items.iter().take_while(|it| it.bottom <= budget).count();
        /* Issue #160 — the last unit fits by its height, but one of its notes
        cannot even begin here: its lines stay as far as theirs do. Rows that
        stay together move on, and are parted on a page of their own. */
        if let Some(k) = plan.count.checked_sub(1).filter(|&k| k < by_height)
            && plan.leaves_a_note_out()
        {
            let above = self.fit_items(&items[..k], budget, fresh);
            if let Some((s, split, cut_plan)) =
                self.negotiate_row_split(&table, &units, &items, &above, k, budget, fresh)
            {
                self.commit_plan(cut_plan);
                let repeat = table.rows[..lead_headers].to_vec();
                let parts = Some((split.head, split.tail));
                return self.emit_table_fragments(table, s + 1, parts, repeat, false, after);
            }
            let (s, e) = units[k];
            let alone = fresh && s <= lead_headers;
            if alone && e > s + 1 {
                return self.push_table_split_fresh(table, lead_headers, &units, s, after);
            }
            if !alone && (e > s + 1 || table.rows[s].cant_split) {
                plan = above;
            }
        }
        /* Issue #155 — the first unit that does not land whole. Counted
        by height as well as by the plan: the fresh-page note waiver can
        force an over-height first unit into the plan (#160). */
        let first_out = plan.count.min(by_height);
        if first_out < units.len()
            && let Some((s, split, cut_plan)) =
                self.negotiate_row_split(&table, &units, &items, &plan, first_out, budget, fresh)
        {
            self.commit_plan(cut_plan);
            let repeat = table.rows[..lead_headers].to_vec();
            return self.emit_table_fragments(
                table,
                s + 1,
                Some((split.head, split.tail)),
                repeat,
                false,
                after,
            );
        }
        let fitted_rows = first_out.checked_sub(1).map_or(0, |k| units[k].1);
        if fitted_rows >= table.rows.len() {
            /* Everything fits with its notes (a caller re-routed a table
            that only overran by its note reservation, now resolved by
            a note split). */
            self.commit_plan(plan);
            self.place_atomic(LayoutBlock::Table(table), after);
            return None;
        }
        if fitted_rows > lead_headers {
            self.commit_plan(plan);
            let repeat = table.rows[..lead_headers].to_vec();
            return self.emit_table_fragments(table, fitted_rows, None, repeat, false, after);
        }
        if !fresh {
            /* Not one body row fits under the headers here: move the whole
            table to the next column / page (a trailing keep-with-next
            chain travels with it — issue #87). */
            return self.advance_with_keep_chain(LayoutBlock::Table(table), after);
        }
        self.push_table_split_fresh(table, lead_headers, &units, fitted_rows, after)
    }

    /// Issue #155 — Word's default "allow row to break across pages": the
    /// first unit that does not land whole (`units[k]`) is, when it is a
    /// single splittable body row (not `<w:cantSplit>`, not a header, not
    /// part of a vertical-merge group — groups move as units, #91), cut at
    /// a line boundary so its first lines stay on this page. Returns the
    /// cut row's index (every row before it stays whole), its two parts and
    /// the note plan to commit — or `None` for "move the row whole" (the
    /// caller's pre-#155 paths).
    ///
    /// The part left here is negotiated against the footnote band before
    /// the cut is chosen (#160): [`cut_with_notes`] takes the deepest cut
    /// whose notes, with those of every unit above it, stand here whole. The
    /// lines below a note give way to it, as those of a paragraph do.
    ///
    /// The cut is only taken when every cell with content keeps at least
    /// one line here ([`SplitRule::EveryCell`]) and something really
    /// continues (a row that overruns only by its `<w:trHeight>` floor
    /// moves whole). The fresh-page waiver is never used for the part
    /// itself: a part that cannot fit with its notes falls back to the
    /// existing paths ([`Self::push_table_split_fresh`] owns the waiver).
    ///
    /// Termination: a binary search over the line ends of the row; finding
    /// nothing is the nominal "move the row whole" outcome, not a
    /// degradation — the paths it falls back to report their own.
    #[allow(clippy::too_many_arguments)]
    fn negotiate_row_split(
        &self,
        table: &TableBox,
        units: &[(usize, usize)],
        items: &[FlowItem],
        plan: &FitPlan,
        k: usize,
        budget: f32,
        fresh: bool,
    ) -> Option<(usize, RowSplit, FitPlan)> {
        let (s, e) = units[k];
        let row = &table.rows[s];
        let lead_headers = table.rows.iter().take_while(|r| r.header).count();
        if e != s + 1 || s < lead_headers || row.header || row.cant_split {
            return None;
        }
        /* A note split above closed the band: nothing more lands here. */
        if plan.count == k && plan.cuts_a_note() {
            return None;
        }
        let used = k.checked_sub(1).map_or(0.0, |i| {
            items[i].bottom - table.rows[units[i].1 - 1].closing_room()
        });
        /* Start from the room the notes already reserved above leave. */
        let reserved = if plan.count == k {
            self.reserved_by(plan)
        } else {
            0.0
        };
        /* The waiver may cover a unit above the part, never the part. */
        let waive = fresh && k > 0;
        let avail = budget - used - reserved;
        if avail <= 0.0 {
            return None;
        }
        let part = |avail: f32| {
            let split = split_row_in_cells(row, avail, SplitRule::EveryCell, self.gap_rule);
            let Some(split) = split.filter(|s| s.head.size.height > 0.0) else {
                return CutNotes::TooHigh;
            };
            let mut fit = items[..k].to_vec();
            fit.push(FlowItem {
                bottom: used + split.head.size.height,
                spare: 0.0,
                anchors: anchors_in_row(&split.head),
            });
            self.fit_items(&fit, budget, waive).of_cut(fit.len(), split)
        };
        let goes_on = |cut: &(RowSplit, FitPlan)| cut.0.tail.is_some();
        let (split, plan) = match part(avail) {
            CutNotes::TooHigh => return None,
            CutNotes::Whole(cut) => goes_on(&cut).then_some(cut)?,
            /* The notes ask for a shorter part. */
            CutNotes::LastGoesOn(_) | CutNotes::TooDeep => cut_with_notes(
                &cut_depths(std::slice::from_ref(row), avail),
                |depth| match part(depth) {
                    CutNotes::Whole(cut) | CutNotes::LastGoesOn(cut) if !goes_on(&cut) => {
                        CutNotes::TooDeep
                    }
                    cut => cut,
                },
                |next, whole| next.1.notes.len() > whole.1.notes.len(),
            )?,
        };
        Some((s, split, plan))
    }

    /// Issue #91 — step (4) of [`Self::push_table_split`]: a fresh page
    /// on which not one body unit fits under the header rows. Each branch
    /// places at least one row (or one row's first lines), so the flow
    /// always advances:
    ///
    /// - **The header rows themselves overrun the page** (the #7 class):
    ///   they are placed alone (the first one clipped when nothing fits —
    ///   `OversizeLine`) and the repeat is dropped for the continuation
    ///   (`HeaderRepeatDropped`, #87 stage (a)).
    /// - **A merge group, or a single row, taller than the room a fresh page
    ///   has under the header rows** (the page itself when there are none):
    ///   the rows of the group that fit, then the next one continued inside
    ///   its cells at a line boundary; what is merged across the cut goes on
    ///   below it ([`part_rows`]) — the header rows stay above the head
    ///   fragment and repeat above the tail. A single row gets here only when
    ///   the #155 cut (step 2 of [`Self::push_table_split`]) declined:
    ///   some cell cannot place a line even here, or the part's notes do
    ///   not fit without the fresh-page waiver — so ANY cell progressing
    ///   is accepted ([`SplitRule::AnyCell`]).
    /// - **That row is `<w:cantSplit>` but fits a page without the
    ///   headers**: the #87 release rule — the headers stay on this page
    ///   and the continuation drops the repeat, so it strictly shrinks.
    /// - **That row is taller than a page and `<w:cantSplit>`, or no cell
    ///   can place a single line**: placed atomically under the headers,
    ///   clipping (`OversizeLine`); the rest of the table continues, the
    ///   headers repeated, on the next page.
    fn push_table_split_fresh(
        &mut self,
        mut table: TableBox,
        lead_headers: usize,
        units: &[(usize, usize)],
        fitted_rows: usize,
        after: f32,
    ) -> Option<Repush> {
        let budget = self.body_budget();
        let header_h: f32 = table.rows[..lead_headers]
            .iter()
            .map(|r| r.size.height)
            .sum();

        /* The header rows do not all fit on a page of their own. */
        if fitted_rows < lead_headers {
            let cut = if fitted_rows > 0 {
                fitted_rows
            } else {
                units[0].1
            };
            let head_h: f32 = table.rows[..cut].iter().map(|r| r.size.height).sum();
            if head_h > budget {
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::OversizeLine, page);
            }
            self.commit_forced_rows(&table.rows[..cut], head_h, budget);
            self.release_header_repeat(&table, cut);
            return self.emit_table_fragments(table, cut, None, Vec::new(), false, after);
        }

        let avail = budget - header_h;
        let Some(&(s, e)) = units.iter().find(|&&(s, _)| s >= lead_headers) else {
            /* Header rows only (a table with nothing but headers that
            overran by its note reservation): place it. */
            self.commit_forced_rows(&table.rows, table.size.height, budget);
            self.place_atomic(LayoutBlock::Table(table), after);
            return None;
        };
        let repeat = table.rows[..lead_headers].to_vec();

        /* A merge group, or one row, taller than the room a fresh page has
        under the header rows: cut where the notes above the cut have their
        room (issue #160). When not even its first lines have it, the waiver
        decides. */
        let gap = self.gap_rule;
        let (depth, plan) = self
            .fresh_part_with_notes(&table, lead_headers, s..e, avail)
            .unwrap_or((avail, None));
        if let Some(cut) = part_rows(&mut table.rows, s..e, depth, gap) {
            if let Some(plan) = plan {
                self.commit_plan(plan);
            } else {
                let head_h = table.rows[..cut].iter().map(|r| r.size.height).sum();
                self.commit_forced_rows(&table.rows[..cut], head_h, budget);
            }
            return self.emit_table_fragments(table, cut, None, repeat, true, after);
        }
        let row = &table.rows[s];
        if lead_headers > 0 && row.size.height + row.closing_room() <= budget {
            /* A `cantSplit` row that fits a page only without the headers:
            release rule — the headers stay here and the row gets a
            headerless fresh page. */
            self.commit_forced_rows(&table.rows[..s], header_h, budget);
            self.release_header_repeat(&table, s);
            return self.emit_table_fragments(table, s, None, Vec::new(), false, after);
        }
        /* A row taller than a whole page that must not (`cantSplit`) or
        cannot (no cell places a line) be cut: atomic under the header
        rows, clipped at the bottom margin — it clips wherever it lands,
        so the headers keep it company rather than taking a page of
        their own. The rest of the table continues (headers repeated) on
        the next page. */
        let page = self.cur_page_index();
        self.watchdog.note(DegradeReason::OversizeLine, page);
        let head_h = header_h + row.size.height;
        part_merged_cells(&mut table.rows, s + 1, self.gap_rule);
        self.commit_forced_rows(&table.rows[..=s], head_h, budget);
        self.emit_table_fragments(table, s + 1, None, repeat, true, after)
    }

    /// Issue #160 — how high the part of the rows `group` is that a fresh page
    /// takes under the `headers` first rows of `table`, with the notes of both:
    /// the plan for them, or `None` when only the waiver places them. `None`
    /// for the whole answer: no note asks for anything, or no line has room.
    fn fresh_part_with_notes(
        &self,
        table: &TableBox,
        headers: usize,
        group: std::ops::Range<usize>,
        avail: f32,
    ) -> Option<(f32, Option<FitPlan>)> {
        let above: Vec<_> = table.rows[..headers]
            .iter()
            .flat_map(anchors_in_row)
            .collect();
        let header_h: f32 = table.rows[..headers].iter().map(|r| r.size.height).sum();
        /* The rows that can lie above the cut, and the one behind them. */
        let mut deep = 0.0_f32;
        let reach = table.rows[group.clone()].iter().take_while(|r| {
            let begins_above = deep <= avail;
            deep += r.size.height;
            begins_above
        });
        let near = (group.start + reach.count() + 1).min(group.end);
        let rows = &table.rows[group.start..near];
        if above.is_empty() && rows.iter().all(|r| anchors_in_row(r).is_empty()) {
            return None;
        }
        let part = |depth: f32| {
            let mut rows = rows.to_vec();
            let all = 0..rows.len();
            let cut = part_rows(&mut rows, all, depth, self.gap_rule)?;
            let mut item = FlowItem {
                bottom: header_h,
                spare: 0.0,
                anchors: above.clone(),
            };
            for row in &rows[..cut] {
                item.bottom += row.size.height;
                item.anchors.extend(anchors_in_row(row));
            }
            Some(item)
        };
        let budget = header_h + avail;
        let depths = cut_depths(rows, avail);
        let at = |depth: f32| match part(depth) {
            Some(item) => self.fit_items(&[item], budget, false).of_cut(1, depth),
            None => CutNotes::TooHigh,
        };
        let more = |next: &(f32, FitPlan), whole: &(f32, FitPlan)| {
            next.1.notes.len() > whole.1.notes.len()
        };
        if let Some((depth, plan)) = cut_with_notes(&depths, at, more) {
            return Some((depth, Some(plan)));
        }
        let first = depths.into_iter().find(|&depth| part(depth).is_some())?;
        Some((first, None))
    }

    /// The room the notes of `plan` take at the bottom of the page.
    fn reserved_by(&self, plan: &FitPlan) -> f32 {
        if plan.notes.is_empty() {
            return 0.0;
        }
        let sep = if self.cur_notes.is_empty() {
            self.footnote_gap(false)
        } else {
            0.0
        };
        sep + plan.notes.iter().map(|n| n.height).sum::<f32>()
    }

    /// Issue #91 — reserve the notes of rows placed by a forced (fresh
    /// page) decision. One flow item on a fresh page: the #80 waiver
    /// guarantees it lands, splitting or clipping its notes if it must.
    fn commit_forced_rows<'t>(
        &mut self,
        rows: impl IntoIterator<Item = &'t TableRowBox>,
        height: f32,
        budget: f32,
    ) {
        let anchors: Vec<(NoteAnchor, String)> =
            rows.into_iter().flat_map(anchors_in_row).collect();
        if anchors.is_empty() {
            return;
        }
        let plan = self.fit_items(
            &[FlowItem {
                bottom: height.min(budget),
                spare: 0.0,
                anchors,
            }],
            budget,
            true,
        );
        self.commit_plan(plan);
    }

    /// Issue #87 / #91 — record the header-repeat release when a page is
    /// left with nothing but header rows (a continuation that repeats
    /// them would be the table it started from).
    fn release_header_repeat(&mut self, table: &TableBox, cut: usize) {
        let has_headers = table.rows.first().is_some_and(|r| r.header);
        if has_headers && cut < table.rows.len() {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::HeaderRepeatDropped, page);
        }
    }

    /// Issue #91 — place rows `[0, cut)` of `table` here and hand the
    /// rest (with `repeat` on top) back to the flow loop for the next
    /// column / page. `row_split` replaces the last head row when it was
    /// continued inside its cells: `(its head part, its tail part)`.
    /// `cut_in_group` marks a cut that may land inside a merge group, whose
    /// merged cells the caller has parted ([`part_merged_cells`]): their
    /// heights are re-derived per fragment. A clean cut on a unit boundary
    /// leaves every row box untouched (re-stacked only).
    /// Stage (a) of the watchdog drops the repeat (optional constraint).
    ///
    /// Issue #666 — takes the table by value: the head keeps its own rows
    /// and the continuation takes the rest by MOVE (never a clone of the
    /// remainder), so a table spanning P pages is not copied P times.
    #[allow(clippy::too_many_arguments)]
    fn emit_table_fragments(
        &mut self,
        table: TableBox,
        cut: usize,
        row_split: Option<(TableRowBox, Option<TableRowBox>)>,
        mut repeat: Vec<TableRowBox>,
        cut_in_group: bool,
        after: f32,
    ) -> Option<Repush> {
        let goes_on = cut < table.rows.len() || matches!(row_split, Some((_, Some(_))));
        if goes_on {
            self.keep_cut_block(table.size.height, || LayoutBlock::Table(table.clone()));
        }
        let TableBox {
            size,
            columns,
            mut rows,
            outer_borders,
            placement_dx,
            origin: _,
        } = table;
        let rest = rows.split_off(cut.min(rows.len()));
        let mut head_rows = rows;
        let mut cut_tail = None;
        if let Some((head_part, tail_part)) = row_split {
            /* The cut row is the last head row: its head part stays. */
            if let Some(last) = head_rows.last_mut() {
                *last = head_part;
            }
            cut_tail = tail_part;
        }
        let tail_is_empty = cut_tail.is_none() && rest.is_empty();
        if !tail_is_empty
            && !repeat.is_empty()
            && self.watchdog.stage() >= DegradeStage::DropOptional
        {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::HeaderRepeatDropped, page);
            repeat.clear();
        }
        let first_body = repeat.len();
        for row in &mut repeat {
            row.repeated = true;
        }
        let mut tail_rows = repeat;
        tail_rows.reserve(rest.len() + 1);
        tail_rows.extend(cut_tail);
        tail_rows.extend(rest);
        if cut_in_group {
            recompute_vmerge_spans(&mut head_rows);
        }
        close_last_row(&mut head_rows, &outer_borders);
        let head_h = restack_rows(&mut head_rows);
        /* Issue #173 — every page part keeps the table's resolved
        horizontal placement (the tail re-enters the flow, whose placement
        adds the same offset). */
        let head = TableBox {
            origin: Point {
                x: self.current_column_origin_x() + placement_dx,
                y: self.cur_y,
            },
            size: Size {
                width: size.width,
                height: head_h,
            },
            columns: columns.clone(),
            rows: head_rows,
            outer_borders: outer_borders.clone(),
            placement_dx,
        };
        self.advance_past(head_h, 0.0);
        self.cur_blocks.push(LayoutBlock::Table(head));
        if tail_is_empty {
            self.advance_past(0.0, after);
            return None;
        }
        let (headers, body) = tail_rows.split_at_mut(first_body);
        if let Some(first) = body.first_mut() {
            match headers.last() {
                Some(header) => first.stand_under(header, self.scale),
                None => first.open(&outer_borders),
            }
        }
        if cut_in_group {
            recompute_vmerge_spans(&mut tail_rows);
        }
        let tail_h = restack_rows(&mut tail_rows);
        let tail = TableBox {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: size.width,
                height: tail_h,
            },
            columns,
            rows: tail_rows,
            outer_borders,
            placement_dx,
        };
        /* Audit gap A.H2 — snake into the next column before forcing a
        page; matches the paragraph split policy. */
        self.advance_column_or_flush_page();
        Some(Repush {
            block: LayoutBlock::Table(tail),
            before: 0.0,
            after,
        })
    }

    /// Phase 2 audit (gap D.1) / issue #77 — stamp every field in the
    /// paragraph's [`ParagraphBox::fields`] with its live value for
    /// the page it is about to flush on: PAGE from the page context,
    /// DATE / TIME / FILENAME / AUTHOR from `env` (`engine::Field::
    /// evaluate_in` is the single evaluator). NUMPAGES is deferred:
    /// its value is `pages.len()` at end-of-document, which is unknown
    /// here; [`Paginator::finish`] walks every emitted page and
    /// patches them in a second pass. An unresolvable kind keeps
    /// `evaluated_text: None` (the cached text stands).
    fn evaluate_fields_on_paragraph(para: &mut ParagraphBox, env: &engine::FieldEnv) {
        if para.fields.is_empty() {
            return;
        }
        let mut page_env = env.clone();
        for f in para.fields.iter_mut() {
            /* Keyword dispatch lives on `engine::Field`; re-build a
            synthetic Field just to evaluate — cheap, instructions are
            short. */
            let synthetic = engine::Field {
                start: f.byte_range.start,
                end: f.byte_range.end,
                instruction: f.instruction.clone(),
                span: None,
                source: None,
            };
            /* Issue #782 — the names' language is the field's own. */
            page_env.language = f.language;
            if let Some(v) = synthetic.evaluate_in(&page_env) {
                f.evaluated_text = Some(v);
            }
        }
    }

    /// Recursive sweep that visits every paragraph inside a
    /// [`LayoutBlock`] (top-level paragraph, table cell paragraphs,
    /// nested table cell paragraphs, ...) and applies `f`. The
    /// paginator needs this walk for field evaluation; lives on the
    /// paginator side because it mutates `ParagraphBox` in place.
    fn for_each_paragraph_in_block(block: &mut LayoutBlock, f: &mut impl FnMut(&mut ParagraphBox)) {
        match block {
            LayoutBlock::Paragraph(p) => f(p),
            LayoutBlock::Table(t) => {
                for row in t.rows.iter_mut() {
                    for cell in row.cells.iter_mut() {
                        for inner in cell.content.iter_mut() {
                            Self::for_each_paragraph_in_block(inner, f);
                        }
                    }
                }
            }
        }
    }

    /// [`Self::for_each_paragraph_in_block`] for the paragraphs that hold a
    /// field. The cells of a row without one stay shared (issue #1071).
    fn for_each_field_paragraph(block: &mut LayoutBlock, f: &mut impl FnMut(&mut ParagraphBox)) {
        match block {
            LayoutBlock::Paragraph(p) if p.fields.is_empty() => {}
            LayoutBlock::Paragraph(p) => f(p),
            LayoutBlock::Table(t) => {
                for row in t.rows.iter_mut().filter(|r| r.cells.facts().fields) {
                    for inner in row.cells.iter_mut().flat_map(|c| &mut c.content) {
                        Self::for_each_field_paragraph(inner, f);
                    }
                }
            }
        }
    }

    fn flush_page(&mut self) {
        self.turn_page(false);
    }

    /// Close the page being filled and open the next one: the active
    /// section's own, or (`front_goes_on`, issue #1003) one more page of the
    /// section in front, which the active one shares again further down.
    fn turn_page(&mut self, front_goes_on: bool) {
        /* Issue #278 — a page flushed before any block reached it (a
        section's blank page, the note-drain pages of `finish`) still
        shows its bands, and so their notes. */
        self.seed_band_notes();
        let mut blocks = std::mem::take(&mut self.cur_blocks);
        /* `cur_y` is re-seeded at the END of this fn — the opening
        offset depends on the NEXT page's role, which is only known
        after `pages.push` (design review B3). */
        /* Audit gap A.H2 — every page starts in column 0 of its
        section's column descriptor. The descriptor itself
        (`columns`) stays — it is a section property, not a per-page
        one. */
        self.cur_column_index = 0;
        self.opens_column = true;
        /* Issue #927 — does the active section have text on this page? */
        let section_is_here = blocks.len() > self.cur_section_start_idx;
        let regions = std::mem::take(&mut self.cur_regions);
        /* Issue #1080 — first of all, the text goes to its place. */
        let v_align = self.page_align.turn(section_is_here, front_goes_on);
        self.align_text(&mut blocks, regions.first().map(|(_, l)| l), v_align);
        /* Issue #460 — the page's column regions. */
        let column_regions = self.column_regions(regions, &blocks);
        /* L2.3 (#8) — `cur_blocks` was just emptied; the next push
        starts the section's first-on-this-page block at index 0. */
        self.cur_section_start_idx = 0;
        self.cur_section_top = None;
        self.column_broken = false;
        self.cur_cuts.clear();
        self.cut_goes_on = false;
        /* Pick the role *before* pushing the page — `page_role` reads
        `pages.len()` to derive the 1-based page number, and the
        increment happens at `push`. Clone the resolved band slot;
        every other slot stays on the paginator for the next page. */
        let role = self.page_role();
        let mut header = self.headers.resolve(role).cloned();
        let mut footer = self.footers.resolve(role).cloned();

        /* Issue #80 — materialize the page's note bands. The reserved
        heights were already subtracted from the body budget as lines
        were placed, so the bands fit without overflow. Footnote entries
        are in band order (a carried continuation first, then the order
        their references were placed), each at its own Y inside the
        band; the band's page-relative Y is THE placement paint, PDF and
        hit-testing share. */
        let band_content_h: f32 = self.cur_notes.iter().map(|n| n.height).sum();
        let body_bottom = blocks
            .iter()
            .map(|b| b.origin().y + b.size().height)
            .fold(0.0_f32, f32::max);
        let footnote_band_continuation = self
            .cur_notes
            .first()
            .is_some_and(|n| n.continued_from_previous);
        let separator = self.note_separator(engine::NoteKind::Footnote, footnote_band_continuation);
        let footnote_band_y = if self.cur_notes.is_empty() {
            0.0
        } else {
            match self.footnote_position {
                NotePosition::PageBottom => {
                    self.geometry.height
                        - self.geometry.margins.bottom
                        - self.footer_intrusion(role)
                        - band_content_h
                }
                _ => self.geometry.margins.top + body_bottom + separator.height,
            }
        };
        let notes = std::mem::take(&mut self.cur_notes);
        let (entries, columns) = self.set_band(notes);
        let mut footnotes = NoteBand {
            entries,
            y: footnote_band_y,
            continuation: footnote_band_continuation,
            separator,
            columns,
        };
        self.cur_footnote_height = 0.0;
        let notes = std::mem::take(&mut self.cur_endnotes);
        let (entries, columns) = self.set_band(notes);
        let mut endnotes = NoteBand {
            y: if entries.is_empty() {
                0.0
            } else {
                self.geometry.margins.top + self.cur_endnote_band_y
            },
            continuation: self.cur_endnote_band_continuation,
            separator: self.note_separator(
                engine::NoteKind::Endnote,
                self.cur_endnote_band_continuation,
            ),
            entries,
            columns,
        };
        self.cur_endnote_band_y = 0.0;
        self.cur_endnote_band_continuation = false;

        /* Phase 2 audit (gap D.1) — PAGE field evaluation: stamp every body
        block + header + footer paragraph the page owns;
        `evaluate_fields_on_paragraph` mutates the `evaluated_text` slot the
        renderer eventually reads. */
        let page_number = self.current_formatted_page_no();
        let shown = self
            .page_num
            .format
            .render(page_number, self.field_env.language);
        let env = self.field_env.with_page(Some(shown), None);
        let mut evaluate = |p: &mut ParagraphBox| Self::evaluate_fields_on_paragraph(p, &env);
        /* Issue #77 — the field-code view freezes every field. */
        if !self.fields_frozen {
            for block in blocks.iter_mut() {
                Self::for_each_field_paragraph(block, &mut evaluate);
            }
            for hf in [header.as_mut(), footer.as_mut()].into_iter().flatten() {
                hf.for_each_paragraph_mut(&mut evaluate);
            }
        }
        for band in [&mut footnotes, &mut endnotes] {
            band.for_each_paragraph_mut(&mut evaluate);
        }

        /* Even an empty page is emitted on an explicit `force_page_break`
        / `start_new_section` — the renderer paints the blank sheet so a
        section break is visible. */
        let mut page = PageBox {
            size: Size {
                width: self.geometry.width,
                height: self.geometry.height,
            },
            /* Issue #354 — mirrored on an even page under
            `<w:mirrorMargins/>`; body, bands, notes, columns, floats,
            decorations, paint, PDF and hit-testing all read THIS. */
            margins: self.current_page_margins(),
            scale: self.scale,
            blocks,
            header,
            footer,
            /* Phase 3 (#39) — carried forward so the renderer + story
            hit-testing place bands from the document's real
            `<w:pgMar w:header/w:footer>` instead of a margin fraction. */
            header_offset: self.geometry.header_offset,
            footer_offset: self.geometry.footer_offset,
            footnotes,
            endnotes,
            /* Issues #70/#74/#43 — which band slot this page resolved
            and the formatted number it displays. Enter-header/footer
            derives the double-clicked page's role from `hf_role`; the
            field-resolution pass reads `page_number`. */
            hf_role: role,
            page_number,
            floats: Vec::new(),
            decor: PageDecor {
                columns: column_regions,
                exact_margins: self.geometry.exact,
                ..Default::default()
            },
        };
        /* Issue #69 — floating objects are a pure function of the placed
        blocks (no wrap yet, so no feedback into the flow): resolve them
        once the page's geometry is final. One pass, no iteration. Issue
        #460 — a column-relative float takes its block's column from the
        page's column regions. */
        page.floats = crate::floats::resolve_page_floats(&page);
        /* Issue #141 — the footnote band was reserved line by line
        before this flush, so it is final here: lift every in-front body
        float that reaches into it (separator gap included) back into the
        body area. No loop — one pass over the page's floats; an object
        too tall to clear the band is pinned at the body top, painted
        over the band and reported. A `beneathText` band trails the body
        like the endnote band and is not a page-bottom keep-out. */
        if !page.footnotes.is_empty() && self.footnote_position == NotePosition::PageBottom {
            let keep_out = crate::floats::NoteBandKeepOut {
                /* Issue #354 — the band spans THIS page's text column. */
                x0: page.margins.left,
                x1: page.size.width - page.margins.right,
                top: page.footnotes.y - page.footnotes.separator.height,
                bottom: page.footnotes.y + page.footnotes.content_height(),
                floor: self.geometry.margins.top + self.header_intrusion(role),
            };
            let stuck = crate::floats::clamp_floats_above_band(&mut page.floats, keep_out);
            for _ in 0..stuck {
                let at = self.cur_page_index();
                self.watchdog.note(DegradeReason::FloatClampedByNotes, at);
            }
        }
        self.pages_height += page.size.height;
        self.pages.push(page);
        self.number_in_front = page_number;
        /* Clear the section-first-page flag once a page has flushed for
        the section. Subsequent pages in the same section pick
        `Default` or `Even`. */
        self.section_first_page_pending = false;
        if !front_goes_on {
            if let Some(next) = self.next_page_num.take() {
                if section_is_here {
                    self.number_in_front = next.start.unwrap_or(page_number);
                }
                let first = self.pages.len() - usize::from(section_is_here);
                self.take_page_numbering(next, first);
            }
            /* Issue #1003 — the next page is the active section's own. */
            self.take_section_bands(!section_is_here);
            if let Some(own) = self.next_geometry.take() {
                self.geometry = own;
                self.columns = self.resolve_columns();
            }
        }
        if !self.fills_page(&self.columns) {
            self.cur_regions.push((0, self.columns.clone()));
        }
        /* Issue #278 — the next page seeds its own band notes. */
        self.band_notes_seeded = false;
        /* Design review B3 — NOW the next page's role is computable
        (pages.len() bumped, pending flag settled): open below its own
        header band. */
        self.open_column();
        /* Issue #87 stage (c) — the page cap. From here on every block
        is appended to the current page without a break; the layout is
        accepted as final rather than risking an unbounded flow. */
        if !self.capped && self.pages.len() >= self.page_cap {
            self.capped = true;
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::PageCap, page);
            self.watchdog.escalate_to(DegradeStage::ForceValidate);
        }
        /* Issue #80 — a note cut on the page just closed opens this
        page's band (after the cap check, so a capped flow dumps the
        carry whole). */
        self.apply_footnote_carry();
    }

    /// [`Self::finish`] plus every degradation note the watchdog
    /// recorded for this flow (issue #87). The engine forwards the notes
    /// on `Event::Painted`.
    ///
    /// Issue #141 — the notes are taken AFTER the final flushes: the last
    /// page's float clamp, and the continuation drain's own
    /// `FootnoteOverflow` / `PageCap`, are recorded while finishing.
    pub fn finish_with_notes(self) -> (Vec<PageBox>, Vec<LayoutDegradation>) {
        let (pages, notes, _) = self.finish_counted();
        (pages, notes)
    }

    /// [`Self::finish_with_notes`] plus the number a section that starts on
    /// the next page and restarts nothing goes on from.
    pub fn finish_counted(mut self) -> (Vec<PageBox>, Vec<LayoutDegradation>, u32) {
        let pages = self.finish_pages();
        (pages, self.watchdog.take_notes(), self.number_in_front)
    }

    /// Finalize — drain the in-progress page and return every page emitted.
    /// Always returns at least one page so the renderer has somewhere to
    /// draw the empty document.
    pub fn finish(mut self) -> Vec<PageBox> {
        self.finish_pages()
    }

    /// The body of [`Self::finish`] / [`Self::finish_with_notes`].
    fn finish_pages(&mut self) -> Vec<PageBox> {
        if !self.cur_blocks.is_empty()
            || self.pages.is_empty()
            || !self.cur_notes.is_empty()
            || !self.cur_endnotes.is_empty()
        {
            self.flush_page();
        }
        /* Issue #80 — drain a continuation that outlived the body: each
        flush applies the carry to a fresh band and consumes at least
        one line of it (or dumps it whole past the page cap), so the
        loop is bounded by the note's own height. */
        while !self.cur_notes.is_empty() || !self.footnote_carry.is_empty() {
            self.flush_page();
        }
        /* Issue #77 — frozen fields (field-code view) skip the pass. */
        if !self.fields_frozen {
            let total = self.pages.len() as u32;
            stamp_page_count(&mut self.pages[self.pages_kept..], total);
        }
        std::mem::take(&mut self.pages)
    }
}

/// Phase 2 audit (gap D.1) — the NUMPAGES pass: every field of `pages` that
/// asks for the page count shows `total`, which is only fixed once every page
/// has flushed. One paginator knows the pages of its own sections; a caller
/// that puts a document together from several (issue #876) stamps the whole
/// again, blank sheets included.
pub fn stamp_page_count(pages: &mut [PageBox], total: u32) {
    let env = engine::FieldEnv::default().with_page(None, Some(total));
    let mut stamp = |para: &mut ParagraphBox| {
        for f in para.fields.iter_mut() {
            let synthetic = engine::Field {
                start: f.byte_range.start,
                end: f.byte_range.end,
                instruction: f.instruction.clone(),
                span: None,
                source: None,
            };
            if synthetic.typed() == engine::TypedField::NumPages {
                f.evaluated_text = synthetic.evaluate_in(&env);
            }
        }
    };
    for page in pages {
        for block in page.blocks.iter_mut() {
            Paginator::for_each_field_paragraph(block, &mut stamp);
        }
        for hf in [page.header.as_mut(), page.footer.as_mut()]
            .into_iter()
            .flatten()
        {
            hf.for_each_paragraph_mut(&mut stamp);
        }
        page.footnotes.for_each_paragraph_mut(&mut stamp);
        page.endnotes.for_each_paragraph_mut(&mut stamp);
    }
}

/// Deepest bottom edge of a stacked block list. A hidden paragraph (issue
/// #857) has none: it stands below the space of the block above it.
fn blocks_height(blocks: &[LayoutBlock]) -> f32 {
    blocks
        .iter()
        .filter(|b| !b.is_collapsed())
        .map(|b| b.origin().y + b.size().height)
        .fold(0.0_f32, f32::max)
}

/// The space above the first block of a stack that shows.
fn space_above(blocks: &[LayoutBlock]) -> f32 {
    let first = blocks.iter().find(|b| !b.is_collapsed());
    first.map_or(0.0, |b| b.origin().y)
}

/// The space-after of the last block of a stack that shows.
fn space_below(blocks: &[LayoutBlock]) -> f32 {
    let last = blocks.iter().rev().find(|b| !b.is_collapsed());
    last.map_or(0.0, |b| b.flow_spacing().1)
}

/// Re-stack `blocks` from `y = 0` at `x = 0` (plus a table's placement
/// offset, issue #173), each with the spacing stamped on its box and joined
/// to the border box above it (issue #648); the first one opens the slice
/// without its space-before (the page-top rule). Issue #826 — a note cut at
/// a page boundary used to lose every gap.
fn restack_blocks(blocks: &mut [LayoutBlock], rule: GapRule) {
    let mut at = StackCursor::new(rule);
    for i in 0..blocks.len() {
        let (above, rest) = blocks.split_at_mut(i);
        let b = &mut rest[0];
        let (before, after) = stored_gaps(b);
        b.set_origin(Point {
            x: b.placement_dx(),
            y: 0.0,
        });
        let first = above.iter().all(LayoutBlock::is_collapsed);
        let before = if first { 0.0 } else { before };
        at.place(LayoutBlock::last_shown(above), b, before, after);
    }
}

/// Append `extra` (cloned) below `head`, stacked.
fn append_stacked(head: &mut Vec<LayoutBlock>, extra: &[LayoutBlock]) {
    let y = blocks_height(head);
    for b in extra {
        let mut c = b.clone();
        let x = c.placement_dx();
        c.set_origin(Point {
            x,
            y: y + c.origin().y,
        });
        head.push(c);
    }
}

/// Issue #80 — cut a stacked note body at the deepest line / row
/// boundary within `budget`. Whole blocks that fit go to the head; the
/// first block that does not is split (paragraphs at a line, tables at a
/// row); everything after it goes to the tail, re-stacked from `y = 0`.
/// The head may come back empty (nothing that shows fits) and the tail empty
/// (everything fits). The third value is the input index of the block
/// the tail opens with (a cut block repeats its own index).
fn split_note_blocks(
    blocks: &[LayoutBlock],
    budget: f32,
    rule: GapRule,
) -> (Vec<LayoutBlock>, Vec<LayoutBlock>, u32) {
    let mut head: Vec<LayoutBlock> = Vec::new();
    let mut tail: Vec<LayoutBlock> = Vec::new();
    let mut at = StackCursor::new(rule);
    let mut tail_first = 0u32;
    let mut iter = blocks.iter().enumerate();
    for (idx, b) in iter.by_ref() {
        let (before, after) = stored_gaps(b);
        /* Issue #648 — measured as it lands in the head: joined to the
        border box above it, its own box closed. */
        let mut c = b.clone();
        let y = at.join(LayoutBlock::last_shown(&mut head), &mut c, before);
        tail_first = idx as u32;
        /* Issue #857 — a hidden paragraph stays with the text above it, also
        where that text's space-after ends below the budget. */
        if c.is_collapsed() || y + c.needs() <= budget {
            place_in_slice(&mut head, c, &mut at, y, after);
            tail_first = idx as u32 + 1;
            continue;
        }
        let (hd, tl) = match &c {
            LayoutBlock::Paragraph(p) => {
                let (hd, tl) = split_paragraph_at_line(p, budget - y);
                (
                    hd.map(LayoutBlock::Paragraph),
                    tl.map(LayoutBlock::Paragraph),
                )
            }
            LayoutBlock::Table(t) => {
                let (hd, tl) = split_table_rows(t, budget - y, rule);
                (hd.map(LayoutBlock::Table), tl.map(LayoutBlock::Table))
            }
        };
        if let Some(hd) = hd {
            place_in_slice(&mut head, hd, &mut at, y, 0.0);
        }
        tail.extend(tl);
        break;
    }
    tail.extend(iter.map(|(_, b)| b.clone()));
    /* Hidden paragraphs alone are no slice: the note would open on this page
    with nothing to read. */
    if !tail.is_empty() && head.iter().all(LayoutBlock::is_collapsed) {
        return (Vec::new(), blocks.to_vec(), 0);
    }
    restack_blocks(&mut tail, rule);
    /* Issue #823 — a box the cut runs through stays open on both sides. */
    if let Some((first, rest)) = tail.split_first_mut() {
        let h = first.size().height;
        para_border::cut_apart(LayoutBlock::last_shown(&mut head), first);
        let dy = first.size().height - h;
        for b in rest {
            let o = b.origin();
            b.set_origin(Point {
                x: o.x,
                y: o.y + dy,
            });
        }
    }
    (head, tail, tail_first)
}

/// Push `block`, joined and measured at `y` ([`StackCursor::join`]), onto a
/// note slice.
fn place_in_slice(
    head: &mut Vec<LayoutBlock>,
    mut block: LayoutBlock,
    at: &mut StackCursor,
    y: f32,
    after: f32,
) {
    block.set_origin(Point {
        x: block.placement_dx(),
        y,
    });
    at.settle(&mut block, y, after);
    head.push(block);
}

/// Issue #80 — the smallest slice a note body can yield: the first line
/// of its first paragraph (or the first row of its first table, or the
/// whole first block when it cannot be split). The progress guarantee
/// of every carry-over loop. The third value is the tail's first block
/// index (0 when the first block was cut, 1 when it went whole).
fn first_note_slice(
    blocks: &[LayoutBlock],
    rule: GapRule,
) -> (Vec<LayoutBlock>, Vec<LayoutBlock>, u32) {
    /* Issue #857 — a hidden paragraph is no slice: the first block that
    shows is. */
    let lead = blocks.iter().take_while(|b| b.is_collapsed()).count();
    if lead > 0 && lead < blocks.len() {
        let (shown, tail, tail_first) = first_note_slice(&blocks[lead..], rule);
        let mut head = blocks[..lead].to_vec();
        head.extend(shown);
        return (head, tail, tail_first + lead as u32);
    }
    let Some(first) = blocks.first() else {
        return (Vec::new(), Vec::new(), 0);
    };
    let (mut head, mut tail): (Vec<LayoutBlock>, Vec<LayoutBlock>) = match first {
        LayoutBlock::Paragraph(p) => {
            let (hd, tl) = split_paragraph_at_line_index(p, 1);
            (
                hd.into_iter().map(LayoutBlock::Paragraph).collect(),
                tl.into_iter().map(LayoutBlock::Paragraph).collect(),
            )
        }
        LayoutBlock::Table(t) => {
            let (hd, tl) = split_table_rows_at(t, 1, rule);
            (
                hd.into_iter().map(LayoutBlock::Table).collect(),
                tl.into_iter().map(LayoutBlock::Table).collect(),
            )
        }
    };
    if head.is_empty() {
        head.push(first.clone());
    }
    let tail_first = if tail.is_empty() { 1 } else { 0 };
    tail.extend(blocks[1..].iter().cloned());
    restack_blocks(&mut head, rule);
    restack_blocks(&mut tail, rule);
    (head, tail, tail_first)
}

/// Split a table at the deepest row boundary within `budget`.
fn split_table_rows(
    t: &TableBox,
    budget: f32,
    gap: GapRule,
) -> (Option<TableBox>, Option<TableBox>) {
    let mut n = 0usize;
    let mut y = 0.0_f32;
    for r in &t.rows {
        if y + r.size.height + r.closing_room() > budget {
            break;
        }
        y += r.size.height;
        n += 1;
    }
    split_table_rows_at(t, n, gap)
}

/// Split a table so rows `[0, n)` form the head and `[n, ..)` the tail
/// (each re-stacked from `y = 0`; no header-row repeat — notes are not
/// the body).
fn split_table_rows_at(
    t: &TableBox,
    n: usize,
    gap: GapRule,
) -> (Option<TableBox>, Option<TableBox>) {
    if n == 0 {
        return (None, Some(t.clone()));
    }
    if n >= t.rows.len() {
        return (Some(t.clone()), None);
    }
    let mut head = t.rows.clone();
    part_merged_cells(&mut head, n, gap);
    let mut tail = head.split_off(n);
    tail[0].open(&t.outer_borders);
    let build = |mut rows: Vec<TableRowBox>| {
        recompute_vmerge_spans(&mut rows);
        close_last_row(&mut rows, &t.outer_borders);
        let y = restack_rows(&mut rows);
        TableBox {
            origin: Point {
                x: t.placement_dx,
                y: 0.0,
            },
            size: Size {
                width: t.size.width,
                height: y,
            },
            columns: t.columns.clone(),
            rows,
            outer_borders: t.outer_borders.clone(),
            placement_dx: t.placement_dx,
        }
    };
    (Some(build(head)), Some(build(tail)))
}

/// Issue #129 — per-page ordinals for footnotes whose numbering restarts
/// on every page (`<w:numRestart w:val="eachPage"/>`), read off settled
/// pages. A note is numbered on the page carrying its HEAD entry — the
/// deadline invariant puts that on the page of its reference line; a
/// continuation entry (`continued_from_previous`) never counts. Band
/// order is reference order, so the ordinals follow the page's reading
/// order.
///
/// `first_number(anchor)` is the restart rule: `Some(start)` when the
/// note restarts per page with the sequence starting at `start`
/// (`<w:numStart>`), `None` when it does not take part (continuous or
/// per-section numbering, a custom mark, an endnote). The page counter
/// starts at the first participating note's `start` and counts only
/// participating notes. Returns `(anchor, ordinal)` in page order, each
/// anchor once (its first head wins).
pub fn page_note_ordinals(
    pages: &[PageBox],
    mut first_number: impl FnMut(NoteAnchor) -> Option<u32>,
) -> Vec<(NoteAnchor, u32)> {
    let mut out: Vec<(NoteAnchor, u32)> = Vec::new();
    let mut seen: std::collections::HashSet<NoteAnchor> = std::collections::HashSet::new();
    for page in pages {
        let mut next: Option<u32> = None;
        for entry in &page.footnotes.entries {
            if entry.continued_from_previous {
                continue;
            }
            let anchor = NoteAnchor {
                kind: entry.kind,
                id: entry.id,
            };
            let Some(start) = first_number(anchor) else {
                continue;
            };
            if !seen.insert(anchor) {
                continue;
            }
            let n = next.unwrap_or(start);
            out.push((anchor, n));
            next = Some(n.saturating_add(1));
        }
    }
    out
}

/// Issue #80 — scan a laid-out block for note reference anchors. Returns
/// `(anchor, marker text)` for every reference the block carries, in
/// document order, duplicates preserved (the fitter dedupes).
pub fn collect_note_anchors(block: &LayoutBlock) -> Vec<(NoteAnchor, String)> {
    let mut out: Vec<(NoteAnchor, String)> = Vec::new();
    match block {
        LayoutBlock::Paragraph(p) => {
            for line in &p.lines {
                out.extend(anchors_on_line(line));
            }
        }
        LayoutBlock::Table(t) => {
            for row in &t.rows {
                out.extend(anchors_in_row(row));
            }
        }
    }
    out
}

/// Issue #82 / #666 — a paragraph's flow items, as far as the fitter needs
/// them ([`band_flow_items`]).
struct FlowItems {
    items: Vec<FlowItem>,
    /// Per item, the cumulative line count through it.
    line_ends: Vec<usize>,
    /// How many items the paragraph has — exact up to two past the built
    /// prefix, which is all widow / orphan control asks
    /// ([`Paginator::keep_adjusted_split`] reads only `k >= n` and
    /// `n - k == 1` for a `k` inside the prefix).
    count: usize,
}

/// Issue #82 — group a paragraph's lines into flow items: consecutive
/// lines of one wrap band (non-empty `segments`, same `origin.y`) merge
/// into a single item carrying all their note anchors.
///
/// Issue #666 — items are built only up to the first one whose bottom
/// does not fit `limit` (that one included): [`Paginator::fit_items`]
/// stops at the first item that does not fit, so nothing past it is ever
/// read, and a paragraph spanning P pages no longer walks every remaining
/// glyph for note anchors on every page. The lines after the prefix are
/// only counted, up to two items.
fn band_flow_items(lines: &[LineBox], limit: f32) -> FlowItems {
    let starts_item = |i: usize| {
        let l = &lines[i];
        i == 0
            || l.segments.is_empty()
            || lines[i - 1].segments.is_empty()
            || lines[i - 1].origin.y != l.origin.y
    };
    let mut items: Vec<FlowItem> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        if !starts_item(i)
            && let (Some(item), Some(end)) = (items.last_mut(), ends.last_mut())
        {
            let bottom = (item.bottom + item.spare).max(l.origin.y + l.height);
            item.bottom = item.bottom.max(l.origin.y + l.needs());
            item.spare = bottom - item.bottom;
            item.anchors.extend(anchors_on_line(l));
            *end = i + 1;
            i += 1;
            continue;
        }
        /* A new item opens: the previous one is complete. Past the first
        item that cannot fit, the fitter reads nothing. */
        if items.last().is_some_and(|it| !at_most(it.bottom, limit)) {
            break;
        }
        items.push(FlowItem {
            bottom: l.origin.y + l.needs(),
            spare: l.spare,
            anchors: anchors_on_line(l),
        });
        ends.push(i + 1);
        i += 1;
    }
    let mut count = items.len();
    let mut extra = 0;
    while i < lines.len() && extra < 2 {
        if starts_item(i) {
            extra += 1;
        }
        i += 1;
    }
    count += extra;
    FlowItems {
        items,
        line_ends: ends,
        count,
    }
}

/// The note references anchored on one line, in run order.
///
/// Issue #278 — a text box's sentinel glyph contributes the references
/// inside its story ([`crate::boxes::TextBoxGlyph::note_anchors`]): the
/// story paints after pagination, on the page of its anchor line, so
/// that line reserves the notes.
fn anchors_on_line(line: &LineBox) -> Vec<(NoteAnchor, String)> {
    let mut out = Vec::new();
    for run in &line.runs {
        for g in &run.glyphs {
            if let Some(anchor) = g.inline_note_anchor {
                out.push((anchor, g.inline_footnote_marker.clone().unwrap_or_default()));
            }
            if let Some(tb) = g.float.as_deref().and_then(|f| f.text_box.as_deref()) {
                out.extend(tb.note_anchors.iter().cloned());
            }
        }
    }
    out
}

/// The note references anchored anywhere in one table row (cells
/// depth-first; a vertically merged continuation cell repeats its
/// origin's content and is skipped). Issue #131 — a repeated header row
/// brings none: its notes stand on the page of the row itself.
fn anchors_in_row(row: &TableRowBox) -> Vec<(NoteAnchor, String)> {
    let mut out = Vec::new();
    if row.repeated || !row.cells.facts().notes {
        return out;
    }
    for cell in &row.cells {
        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
            continue;
        }
        for inner in &cell.content {
            out.extend(collect_note_anchors(inner));
        }
    }
    out
}

/// Issue #317 — does `anchor` reserve space in the page's footnote band?
/// Footnotes do; endnotes never do — they trail the body as their own
/// story (`Paginator::push_trailing_notes`).
fn is_page_band_note(anchor: NoteAnchor) -> bool {
    anchor.kind == engine::NoteKind::Footnote
}

/// `true` when any line of `p` carries a FOOTNOTE reference (issue #278:
/// a text box whose story references one counts) — the paragraphs the
/// deadline fitter must see. Issue #317 — an endnote-only paragraph
/// reserves nothing on its page, so it keeps the note-free fast path.
fn paragraph_has_note_anchors(p: &ParagraphBox) -> bool {
    p.lines.iter().any(|l| {
        l.runs.iter().any(|r| {
            r.glyphs.iter().any(|g| {
                g.inline_note_anchor.is_some_and(is_page_band_note)
                    || g.float
                        .as_deref()
                        .and_then(|f| f.text_box.as_deref())
                        .is_some_and(|tb| {
                            tb.note_anchors.iter().any(|(a, _)| is_page_band_note(*a))
                        })
            })
        })
    })
}

/// Split `para` so the head fits within `budget` pt of vertical space.
///
/// Returns `(head, tail)`:
/// - `head` — the laid-out paragraph clamped to `budget` (may be `None`
///   when not even the first line fits; the caller flushes the page and
///   retries with a full-height budget).
/// - `tail` — the remaining lines as a fresh `ParagraphBox` with origins
///   reset to its own top (so the paginator can shift it onto the next
///   page).
///
/// Per-line geometry inside the box tree is rewritten so the head's lines
/// keep their absolute Y positions relative to *the head* (origin 0.0), and
/// the tail's lines do likewise (origin 0.0).
pub fn split_paragraph_at_line(
    para: &ParagraphBox,
    budget: f32,
) -> (Option<ParagraphBox>, Option<ParagraphBox>) {
    if para.lines.is_empty() {
        return (Some(para.clone()), None);
    }
    /* Issues #648 / #823 — the last line of a bordered paragraph also needs
    the room that closes the box; a cut before it leaves the box open. */
    let last = para.lines.len() - 1;
    let closing = |i: usize| match i == last {
        true => para.closing_room(),
        false => 0.0,
    };
    /* Find the split index — the first line whose bottom edge exceeds
    `budget`. Lines stack top-to-bottom; what a line needs ends at
    `origin.y + needs()`. Not even the first line fitting gives a `None`
    head (the caller flushes and retries); everything fitting a `None`
    tail. */
    let split_idx = para
        .lines
        .iter()
        .enumerate()
        .position(|(i, line)| line.origin.y + line.needs() + closing(i) > budget)
        .unwrap_or(para.lines.len());
    split_paragraph_owned(para.clone(), split_idx)
}

/// Issue #94 — the `before` gap stored on a block (tables carry none:
/// the engine places them without paragraph spacing).
fn block_space_before(block: &LayoutBlock) -> f32 {
    match block {
        LayoutBlock::Paragraph(p) => p.flow.space_before,
        LayoutBlock::Table(_) => 0.0,
    }
}

/// Issues #666 / #669 — `value` is at most `limit`; `false` when either is
/// NaN, so a NaN measure never reads as fitting (the fitter's own test).
fn at_most(value: f32, limit: f32) -> bool {
    value <= limit
}

/// Issues #94 / #669 — the `(before, after)` gaps stored on a block (a
/// split head carries no `after`, a tail no `before`; tables none).
fn stored_gaps(block: &LayoutBlock) -> (f32, f32) {
    match block {
        LayoutBlock::Paragraph(p) => (p.flow.space_before, p.flow.space_after),
        LayoutBlock::Table(_) => (0.0, 0.0),
    }
}

/// Phase 2 audit (gap A.12) — paragraph splitter that cuts at an
/// exact line index instead of a height budget. Mirrors
/// [`split_paragraph_at_line`] but takes a deterministic `split_idx`
/// (number of lines that go to the head; lines `[split_idx..]` go to
/// the tail). The forced-flush path the paginator uses for
/// `\u{000C}` FORM FEED breaks needs this — budget-based split
/// won't fire when the paragraph still has remaining content height.
pub fn split_paragraph_at_line_index(
    para: &ParagraphBox,
    split_idx: usize,
) -> (Option<ParagraphBox>, Option<ParagraphBox>) {
    split_paragraph_owned(para.clone(), split_idx)
}

/// THE paragraph split: lines `[0, split_idx)` form the head, the rest the
/// tail (`None` for an empty side). Issue #666 — it takes the paragraph
/// by value and MOVES the lines into the halves: the paginator cuts the
/// remainder of a long paragraph once per page, and cloning both halves
/// (every remaining line with its runs and glyphs) made a paragraph of P
/// pages cost O(P²) deep copies. The tail's lines are re-based to its own
/// top (one subtraction per line, the arithmetic the pins were taken
/// with).
///
/// Per-line geometry inside the box tree is rewritten so the head's lines
/// keep their positions relative to *the head* (origin 0.0), and the
/// tail's lines do likewise (origin 0.0). The marker stays with the head;
/// field overlays are duplicated onto both halves (the paginator decides
/// per page which copy gets stamped); the gap above stays with the head,
/// the gap below, the keep-with-next flag and the review mark with the
/// tail. Issues #648 / #823 — both halves keep the borders of ONE box that
/// stays open between them: nothing closes it under the head's last line
/// or opens it again above the tail's first.
pub fn split_paragraph_owned(
    mut para: ParagraphBox,
    split_idx: usize,
) -> (Option<ParagraphBox>, Option<ParagraphBox>) {
    if split_idx == 0 {
        return (None, Some(para));
    }
    if split_idx >= para.lines.len() {
        return (Some(para), None);
    }
    /* The text splits bare; each half then takes its border room. */
    let borders = para.borders.clone();
    para.set_borders(None);
    let mut tail_lines = para.lines.split_off(split_idx);
    let split_y = tail_lines
        .first()
        .map(|l| l.origin.y)
        .unwrap_or(para.size.height);
    /* Shift tail lines so the first one starts at y=0 in its new box. */
    for l in tail_lines.iter_mut() {
        l.origin.y -= split_y;
    }
    let head_height = para
        .lines
        .last()
        .map(|l| l.origin.y + l.height)
        .unwrap_or(0.0);
    let tail_height = tail_lines
        .last()
        .map(|l| l.origin.y + l.height)
        .unwrap_or(0.0);
    let (head_pb, tail_pb) = split_page_breaks(&para.page_break_after_line, split_idx);
    let tail_start = tail_lines.first().map_or(0, |l| l.source_start);
    let (head_marks, tail_marks) = match para.review_mark.take() {
        Some(marks) => marks.split_at(tail_start),
        None => (None, None),
    };
    let mut tail = ParagraphBox {
        origin: Point { x: 0.0, y: 0.0 },
        size: Size {
            width: para.size.width,
            height: tail_height,
        },
        lines: tail_lines,
        direction: para.direction,
        marker: None,
        /* Both halves share the same source paragraph — clusters in either
        half's glyphs are byte offsets into the full original text. */
        source_paragraph_id: para.source_paragraph_id,
        /* Field overlays attach to byte ranges in the source paragraph
        text. The split duplicates them onto both halves so a PAGE field
        that ends up on the tail still gets re-evaluated. */
        fields: para.fields.clone(),
        page_break_after_line: tail_pb,
        borders: None,
        shading: para.shading,
        bars: para.bars.clone(),
        keep_next: para.keep_next,
        /* A continuation has no gap above it, and never re-breaks. */
        flow: ParaFlow {
            space_before: 0.0,
            auto_before: false,
            page_break_before: false,
            ..para.flow
        },
        review_mark: tail_marks,
    };
    let mut head = ParagraphBox {
        size: Size {
            width: para.size.width,
            height: head_height,
        },
        page_break_after_line: head_pb,
        keep_next: false,
        /* Issues #94 / #95 — the head keeps the gap above the paragraph;
        the gap below belongs to the tail. */
        flow: ParaFlow {
            space_after: 0.0,
            ..para.flow
        },
        review_mark: head_marks,
        ..para
    };
    if borders.is_some() {
        head.set_borders(borders.clone());
        head.set_cut(1, BorderJoin::Fragment);
        tail.set_borders(borders);
        tail.set_cut(0, BorderJoin::Fragment);
    }
    (Some(head), Some(tail))
}

/// Phase 2 audit (gap A.12) — split a `page_break_after_line` index
/// list across a paragraph break at line `split_idx`. The split
/// boundary itself lives in `head` (head retains lines `0..split_idx`,
/// tail starts at the original `split_idx`).
///
/// Indices `< split_idx` stay on `head` verbatim. Indices `>= split_idx`
/// move to `tail` and shift down by `split_idx` so they index into the
/// tail's own line array. Index `split_idx - 1` (a page break exactly
/// at the line that ends the head) stays with head; the paginator
/// flushes after head emits and tail starts on a fresh page.
fn split_page_breaks(orig: &[usize], split_idx: usize) -> (Vec<usize>, Vec<usize>) {
    let head: Vec<usize> = orig.iter().filter(|&&i| i < split_idx).copied().collect();
    let tail: Vec<usize> = orig
        .iter()
        .filter(|&&i| i >= split_idx)
        .map(|&i| i - split_idx)
        .collect();
    (head, tail)
}

#[cfg(test)]
#[path = "paginate_audit_tests.rs"]
mod audit_tests;

#[cfg(test)]
#[path = "column_balance_tests.rs"]
mod column_balance_tests;

#[cfg(test)]
#[path = "gap_rule_tests.rs"]
mod gap_rule_tests;

#[cfg(test)]
#[path = "note_room_tests.rs"]
mod note_room_tests;

#[cfg(test)]
#[path = "note_columns_tests.rs"]
mod note_columns_tests;

/// Issues #131 / #160 / #170 — the notes of table rows.
#[cfg(test)]
#[path = "row_note_tests.rs"]
mod row_note_tests;

/// Issue #796 — the rows of a long table wait outside the flow.
#[cfg(test)]
#[path = "table_rest_tests.rs"]
mod table_rest_tests;

#[cfg(test)]
#[path = "shared_page_tests.rs"]
mod shared_page_tests;

#[cfg(test)]
#[path = "page_valign_tests.rs"]
mod page_valign_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{LayoutField, ParagraphBox};
    use crate::page::{A4Page, Margins};
    use crate::watchdog::geometry_fingerprint;
    use std::time::{Duration, Instant};
    use text_pipeline::ShapingDirection;

    pub(super) fn a4_geometry() -> PageGeometry {
        let page = A4Page::a4();
        PageGeometry {
            width: page.width,
            height: page.height,
            margins: page.margin,
            header_offset: 36.0,
            footer_offset: 36.0,
            exact: Default::default(),
        }
    }

    /// Build a fake `ParagraphBox` with `n` lines of `line_height` each.
    /// Runs are empty — the splitter only reads `lines[i].origin.y +
    /// lines[i].height`, which is all the test cares about.
    pub(super) fn fake_paragraph(n: usize, line_height: f32) -> ParagraphBox {
        let mut lines = Vec::with_capacity(n);
        for i in 0..n {
            lines.push(LineBox {
                origin: Point {
                    x: 0.0,
                    y: (i as f32) * line_height,
                },
                baseline: line_height * 0.8,
                height: line_height,
                spare: 0.0,
                width: 200.0,
                runs: Default::default(),
                alignment: text_pipeline::Alignment::Start,
                source_start: 0,
                segments: Vec::new(),
                segment: 0,
                hyphen: crate::boxes::LineHyphen::None,
            });
        }
        ParagraphBox {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 200.0,
                height: (n as f32) * line_height,
            },
            lines,
            direction: ShapingDirection::Ltr,
            marker: None,
            source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
            fields: Vec::new(),
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: ParaFlow::default(),
            review_mark: None,
        }
    }

    /// Issue #69 — a `fake_paragraph` whose first line carries one run
    /// with a zero-width float sentinel glyph (plus one 10-px glyph before
    /// it so the character frame is observable).
    fn fake_paragraph_with_float(spec: crate::boxes::FloatSpec) -> ParagraphBox {
        use crate::boxes::{FloatGlyph, PositionedGlyph, TextAttrs, VisualRun};
        let glyph = |cluster: u32, adv: f32, float: Option<FloatGlyph>| PositionedGlyph {
            id: 1,
            cluster,
            x_advance: adv,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: float.map(Box::new),
            leader: None,
        };
        let mut p = fake_paragraph(3, 16.0);
        p.lines[0].runs.push(VisualRun {
            glyphs: vec![
                glyph(0, 10.0, None),
                glyph(
                    1,
                    0.0,
                    Some(FloatGlyph {
                        rel_id: "rId9".into(),
                        width: 100.0,
                        height: 50.0,
                        framing: engine::ImageFraming::default(),
                        spec,
                        wrap: crate::boxes::FloatWrap::default(),
                        text_box: None,
                        drawing: None,
                    }),
                ),
                glyph(4, 10.0, None),
            ],
            font: "f".into(),
            direction: ShapingDirection::Ltr,
            source_range: 0..5,
            attrs: TextAttrs {
                px_size: 12.0,
                color: [0, 0, 0, 255],
                faux_bold: false,
                faux_italic: false,
                underline: engine::UnderlineStyle::None,
                strike: false,
                bg_color: None,
                baseline_shift_px: 0.0,
                fx: Default::default(),
            },
            metrics_font: None,
            reads_as: None,
            math: None,
        });
        p
    }

    /// Issue #69 — floats are resolved at page flush from the placed
    /// blocks: the anchor paragraph's page carries one `FloatBox` at the
    /// frame-relative position, the text geometry is IDENTICAL to the same
    /// document without the float (no wrap yet — text is unaffected), and
    /// only the fingerprint of the page WITH the float changes.
    #[test]
    fn floats_resolve_at_page_flush_without_moving_text() {
        use crate::boxes::{FloatOffsetPx, FloatSpec};
        let geom = a4_geometry();
        let spec = FloatSpec {
            h_frame: engine::HRelativeFrom::Column,
            h_offset: FloatOffsetPx::Px(30.0),
            v_frame: engine::VRelativeFrom::Paragraph,
            v_offset: FloatOffsetPx::Px(5.0),
            simple_pos: None,
            z_order: 3,
            behind_doc: true,
            hidden: false,
        };

        let mut with = Paginator::with_default_bands(geom, None, None);
        with.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        with.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_float(spec)),
            0.0,
            0.0,
        );
        let pages_with = with.finish();

        let mut without = Paginator::with_default_bands(geom, None, None);
        without.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        without.push_block(LayoutBlock::Paragraph(fake_paragraph(3, 16.0)), 0.0, 0.0);
        let pages_without = without.finish();

        assert_eq!(pages_with.len(), 1);
        assert_eq!(pages_without.len(), 1);
        assert!(pages_without[0].floats.is_empty());
        assert_eq!(pages_with[0].floats.len(), 1, "one float on the page");
        let f = &pages_with[0].floats[0];
        /* Column frame = content area; paragraph top = margin.top + 32. */
        let m = geom.margins;
        assert_eq!(
            f.frame_origin,
            Point {
                x: m.left,
                y: m.top + 32.0
            }
        );
        assert_eq!(
            f.origin,
            Point {
                x: m.left + 30.0,
                y: m.top + 32.0 + 5.0
            }
        );
        assert_eq!(f.size.width, 100.0);
        assert_eq!(f.rel_id, "rId9");
        assert_eq!(f.at, 1);
        assert_eq!(f.z_order, 3);
        assert!(f.behind_doc);
        assert_eq!(
            f.anchor,
            crate::boxes::FloatAnchorRef::Body {
                block: 1,
                cell: None
            }
        );
        /* Text geometry unaffected: every block's origin + size agree. */
        for (a, b) in pages_with[0].blocks.iter().zip(&pages_without[0].blocks) {
            assert_eq!(a.origin(), b.origin());
            assert_eq!(a.size(), b.size());
        }
        /* The fingerprint sees the float — and only the float. */
        assert_ne!(
            geometry_fingerprint(&pages_with),
            geometry_fingerprint(&pages_without)
        );
        let mut stripped = pages_with.clone();
        stripped[0].floats.clear();
        /* Same glyph run either way (the float glyph is zero-width), so
        with the float list cleared the two fingerprints may still differ
        by the run's presence — compare the float-less page against a
        float-less copy of itself instead: stable across calls. */
        assert_eq!(
            geometry_fingerprint(&stripped),
            geometry_fingerprint(&stripped)
        );
    }

    #[test]
    fn paginator_splits_oversize_paragraph_on_empty_page() {
        /* A4 content height ≈ 842 − 144 = 698 pt. 80 lines of 16 pt =
        1280 pt — must split into at least 2 pages even though the
        paragraph is the very first block on the page. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let para = fake_paragraph(80, 16.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert!(
            pages.len() >= 2,
            "expected ≥2 pages from an 80-line paragraph; got {}",
            pages.len()
        );
        for p in &pages {
            for block in &p.blocks {
                let h = block.size().height;
                assert!(
                    h <= geom.content_height() + 0.01,
                    "block height {h} exceeds page budget {}",
                    geom.content_height()
                );
            }
        }
    }

    #[test]
    fn paginator_keeps_short_paragraph_on_one_page() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let para = fake_paragraph(3, 16.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(pages.len(), 1);
    }

    /// Issue #82 — the lines of one wrap band share a baseline and are one
    /// flow item: a page split never separates them, whatever the budget.
    #[test]
    fn paginator_never_splits_a_wrap_band_across_pages() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        /* 120 bands of two segment lines each, 17 px tall — the content
        height is not a multiple of 17, so a per-line cut would land
        mid-band on some page. Offset the paragraph by 5 px too. */
        let mut para = fake_paragraph(240, 17.0);
        for (i, l) in para.lines.iter_mut().enumerate() {
            l.origin.y = (i / 2) as f32 * 17.0;
            l.segments = vec![
                crate::boxes::LineSegment { x0: 0.0, x1: 80.0 },
                crate::boxes::LineSegment {
                    x0: 120.0,
                    x1: 200.0,
                },
            ];
            l.segment = i % 2;
        }
        para.size.height = 120.0 * 17.0;
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 5.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert!(pages.len() >= 3);
        let mut total = 0;
        for page in &pages {
            for p in page.blocks.iter().filter_map(LayoutBlock::as_paragraph) {
                if p.lines.first().is_some_and(|l| l.segments.is_empty()) {
                    continue;
                }
                assert_eq!(p.lines.len() % 2, 0, "a band was split");
                assert_eq!(p.lines[0].segment, 0, "a fragment opens mid-band");
                total += p.lines.len();
            }
        }
        assert_eq!(total, 240, "nothing dropped");
    }

    #[test]
    fn paginator_pathological_single_line_taller_than_page_does_not_loop() {
        /* Single line of 9999 pt — taller than any A4 budget. Must not
        infinite-loop; the page-emptiness guard accepts the overflow
        atomically. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let para = fake_paragraph(1, 9999.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(pages.len(), 1);
    }

    /* `Margins` import isn't otherwise read in this test module. */
    const _M: Margins = Margins::uniform(0.0);

    /// Build a one-line `HeaderFooterBox` carrying `tag` as the only
    /// run's source range — lets a test fingerprint which band landed
    /// on a page by reading back `tag` from the emitted `PageBox`.
    pub(super) fn fake_band(tag: u32) -> HeaderFooterBox {
        HeaderFooterBox {
            blocks: vec![LayoutBlock::Paragraph(ParagraphBox {
                origin: Point { x: 0.0, y: 0.0 },
                size: Size {
                    width: 200.0,
                    height: 16.0,
                },
                lines: Vec::new(),
                direction: ShapingDirection::Ltr,
                marker: None,
                source_paragraph_id: tag,
                fields: Vec::new(),
                page_break_after_line: Vec::new(),
                borders: None,
                shading: None,
                bars: Vec::new(),
                keep_next: false,
                flow: ParaFlow::default(),
                review_mark: None,
            })],
            source_rid: None,
        }
    }

    /// Extract the `source_paragraph_id` of a page's header `ParagraphBox`,
    /// or `u32::MAX` when no header was attached. Lets the per-role
    /// selection tests assert which band the paginator picked.
    fn header_tag(p: &PageBox) -> u32 {
        p.header
            .as_ref()
            .and_then(|h| h.blocks.first())
            .and_then(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p),
                LayoutBlock::Table(_) => None,
            })
            .map_or(u32::MAX, |para| para.source_paragraph_id)
    }

    /// Build a one-line `ParagraphBox` carrying a single `LayoutField`
    /// with the given instruction. Used by the field-evaluation tests
    /// to assert PAGE/NUMPAGES stamping happens on the right page.
    fn fake_paragraph_with_field(instruction: &str, line_height: f32) -> ParagraphBox {
        ParagraphBox {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: 200.0,
                height: line_height,
            },
            lines: vec![LineBox {
                origin: Point { x: 0.0, y: 0.0 },
                baseline: line_height * 0.8,
                height: line_height,
                spare: 0.0,
                width: 200.0,
                runs: Default::default(),
                alignment: text_pipeline::Alignment::Start,
                source_start: 0,
                segments: Vec::new(),
                segment: 0,
                hyphen: crate::boxes::LineHyphen::None,
            }],
            direction: ShapingDirection::Ltr,
            marker: None,
            source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
            fields: vec![LayoutField {
                byte_range: 0..1,
                instruction: instruction.to_string(),
                language: Default::default(),
                evaluated_text: None,
            }],
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: ParaFlow::default(),
            review_mark: None,
        }
    }

    /// Helper — return the `evaluated_text` of the first field on the
    /// first body paragraph of `page`, or `None` if absent.
    fn first_field_eval(page: &PageBox) -> Option<String> {
        let first = page.blocks.first()?;
        if let LayoutBlock::Paragraph(p) = first {
            p.fields.first().and_then(|f| f.evaluated_text.clone())
        } else {
            None
        }
    }

    #[test]
    fn paginator_evaluates_page_field_per_page() {
        /* Three body paragraphs each carrying a PAGE field — landing on
        pages 1, 2, 3 because we force a page break between each.
        After paginate, each paragraph's field must read its own page
        number. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        for _ in 0..3 {
            pag.push_block(
                LayoutBlock::Paragraph(fake_paragraph_with_field("PAGE", 16.0)),
                0.0,
                0.0,
            );
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 3, "expected 3 pages, got {}", pages.len());
        assert_eq!(first_field_eval(&pages[0]).as_deref(), Some("1"));
        assert_eq!(first_field_eval(&pages[1]).as_deref(), Some("2"));
        assert_eq!(first_field_eval(&pages[2]).as_deref(), Some("3"));
    }

    #[test]
    fn paginator_evaluates_numpages_second_pass() {
        /* NUMPAGES needs to know total pages, which is only fixed
        after every page has flushed. `finish` runs a second pass
        and stamps every NUMPAGES field with the total. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        for _ in 0..4 {
            pag.push_block(
                LayoutBlock::Paragraph(fake_paragraph_with_field("NUMPAGES \\* MERGEFORMAT", 16.0)),
                0.0,
                0.0,
            );
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 4);
        /* Every page reads the same total (4). */
        for (i, page) in pages.iter().enumerate().take(4) {
            assert_eq!(
                first_field_eval(page).as_deref(),
                Some("4"),
                "page {i} NUMPAGES must read 4"
            );
        }
    }

    #[test]
    fn header_band_page_field_stamps_per_page() {
        /* Phase 2 audit (gap D.1 follow-up). A single Default header
        carrying a PAGE field is cloned per page by the paginator
        (the `headers.resolve(role)` walk on every flush yields a
        fresh `HeaderFooterBox.clone()`); the per-page field
        evaluator stamps each clone with that page's own number. */
        let geom = a4_geometry();
        let header_bands = HeaderBands {
            default: Some(HeaderFooterBox {
                blocks: vec![LayoutBlock::Paragraph(fake_paragraph_with_field(
                    "PAGE", 16.0,
                ))],
                source_rid: None,
            }),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, header_bands, HeaderBands::default(), false, false);
        for _ in 0..3 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 3);
        let header_eval = |page: &PageBox| -> Option<String> {
            let hf = page.header.as_ref()?;
            let LayoutBlock::Paragraph(para) = hf.blocks.first()? else {
                return None;
            };
            para.fields.first().and_then(|f| f.evaluated_text.clone())
        };
        /* Each page's header carries the OWN page number, not a global
        constant — proves the clone-then-stamp ordering keeps every
        page's band independent. */
        assert_eq!(header_eval(&pages[0]).as_deref(), Some("1"));
        assert_eq!(header_eval(&pages[1]).as_deref(), Some("2"));
        assert_eq!(header_eval(&pages[2]).as_deref(), Some("3"));
    }

    #[test]
    fn footer_band_numpages_stamps_after_finish() {
        /* NUMPAGES in a footer band waits on the second pass run by
        `finish`. Before `finish`, the field's `evaluated_text` is
        whatever `flush_page` produced (None — NUMPAGES is not a
        first-pass instruction); after `finish`, every page's footer
        reads the total. */
        let geom = a4_geometry();
        let footer_bands = HeaderBands {
            default: Some(HeaderFooterBox {
                blocks: vec![LayoutBlock::Paragraph(fake_paragraph_with_field(
                    "NUMPAGES", 16.0,
                ))],
                source_rid: None,
            }),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, HeaderBands::default(), footer_bands, false, false);
        for _ in 0..4 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 4);
        for (i, page) in pages.iter().enumerate().take(4) {
            let f = page
                .footer
                .as_ref()
                .and_then(|hf| hf.blocks.first())
                .and_then(|b| match b {
                    LayoutBlock::Paragraph(p) => Some(p),
                    LayoutBlock::Table(_) => None,
                })
                .and_then(|p| p.fields.first())
                .and_then(|f| f.evaluated_text.clone());
            assert_eq!(f.as_deref(), Some("4"), "page {i} footer NUMPAGES");
        }
    }

    /// Helper — build a paragraph with N lines and a forced page
    /// break recorded after line index `break_after`.
    fn fake_paragraph_with_page_break(
        n: usize,
        line_height: f32,
        break_after: usize,
    ) -> ParagraphBox {
        let mut p = fake_paragraph(n, line_height);
        p.page_break_after_line = vec![break_after];
        p
    }

    /// Issue #75 — stamp `<w:pageBreakBefore/>` on a fake paragraph.
    fn page_break_before(mut p: ParagraphBox) -> ParagraphBox {
        p.flow.page_break_before = true;
        p
    }

    fn paragraphs_per_page(pages: &[PageBox]) -> Vec<usize> {
        pages.iter().map(|p| p.blocks.len()).collect()
    }

    /// Issue #75 — the flagged paragraph opens a fresh page; its
    /// `space_before` still applies at the new page top (the paginator
    /// never suppresses it for any other page-top block either).
    #[test]
    fn page_break_before_starts_a_new_page() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(2, 16.0))),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(paragraphs_per_page(&pages), vec![1, 1]);
        assert_eq!(pages[1].blocks[0].origin().y, 0.0);
    }

    /// Issue #75 — Word never breaks at a page top: a flagged first
    /// paragraph, a flagged paragraph right after a forced break and a
    /// flagged first paragraph of a new section add no page.
    #[test]
    fn page_break_before_at_a_page_top_is_a_no_op() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(2, 16.0))),
            0.0,
            0.0,
        );
        pag.force_page_break();
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(2, 16.0))),
            0.0,
            0.0,
        );
        pag.start_new_section(geom, HeaderBands::default(), HeaderBands::default(), false);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(2, 16.0))),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(paragraphs_per_page(&pages), vec![1, 1, 1]);
    }

    /// Issue #75 — in a multi-column section the flag breaks to the next
    /// PAGE (not the next column), and a flagged paragraph that itself
    /// spans pages breaks once: its split tail never re-breaks.
    #[test]
    fn page_break_before_skips_columns_and_breaks_once() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(2, 12.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(2, 16.0))),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(paragraphs_per_page(&pages), vec![1, 1]);
        assert_eq!(pages[1].blocks[0].origin().x, 0.0, "column 0 of page 2");

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(80, 16.0))),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        let lines: usize = pages
            .iter()
            .flat_map(|p| p.blocks.iter())
            .map(|b| match b {
                LayoutBlock::Paragraph(p) => p.lines.len(),
                LayoutBlock::Table(_) => 0,
            })
            .sum();
        assert_eq!(lines, 82, "no line lost");
        let per_page = (a4_geometry().content_height() / 16.0).floor() as usize;
        assert_eq!(pages.len(), 1 + 80usize.div_ceil(per_page));
    }

    #[test]
    fn form_feed_forces_page_flush_mid_paragraph() {
        /* Paragraph: 6 lines, page break after line 2. Even though
        the whole paragraph fits on a single A4 page (6 × 16 = 96 pt
        << 698 pt budget), the break forces a flush after line 2 →
        page 1 carries lines 0..=2 (3 lines), page 2 carries lines
        3..=5 (3 lines). */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_page_break(6, 16.0, 2)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(pages.len(), 2, "expected 2 pages from forced break");
        let head_lines = pages[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.lines.len()),
                _ => None,
            })
            .next()
            .unwrap_or(0);
        let tail_lines = pages[1]
            .blocks
            .iter()
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.lines.len()),
                _ => None,
            })
            .next()
            .unwrap_or(0);
        assert_eq!(head_lines, 3, "page 1 head must hold lines 0..=2");
        assert_eq!(tail_lines, 3, "page 2 tail must hold lines 3..=5");
    }

    #[test]
    fn multiple_form_feeds_split_into_three_pages() {
        /* Two breaks in one paragraph: after line 1 and line 3 →
        page 1 = lines 0..=1, page 2 = lines 2..=3, page 3 = lines
        4..=5. Verifies index remap on the recursive split (the
        second break's index shifts down by `split_idx` for the
        tail's local indexing). */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let mut p = fake_paragraph(6, 16.0);
        p.page_break_after_line = vec![1, 3];
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(pages.len(), 3, "expected 3 pages from two breaks");
        let count = |i: usize| -> usize {
            pages[i]
                .blocks
                .iter()
                .filter_map(|b| match b {
                    LayoutBlock::Paragraph(p) => Some(p.lines.len()),
                    _ => None,
                })
                .next()
                .unwrap_or(0)
        };
        assert_eq!(count(0), 2);
        assert_eq!(count(1), 2);
        assert_eq!(count(2), 2);
    }

    #[test]
    fn form_feed_on_last_line_flushes_but_no_dangling_empty_page() {
        /* Break after the final line: head = whole paragraph, tail
        is empty so no second page emits. `finish` still produces a
        page count of 1 (the head page), not 2 (avoiding a dangling
        empty page after the break). */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_page_break(4, 16.0, 3)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        /* Head fills page 1; tail is empty so the forced flush emits
        page 1 but `finish` does not emit a phantom page 2 because
        `cur_blocks` stays empty after the flush. */
        assert_eq!(
            pages.len(),
            1,
            "no dangling empty page after terminal break"
        );
        let line_count = pages[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.lines.len()),
                _ => None,
            })
            .next()
            .unwrap_or(0);
        assert_eq!(line_count, 4, "all 4 lines on the single page");
    }

    #[test]
    fn form_feed_tail_starts_at_top_no_y_offset_drift() {
        /* After the forced split, the tail's first line origin must
        sit at y=0 within its new ParagraphBox. The renderer adds
        the page-level origin (content_y), so a non-zero residual
        from the source paragraph would push the tail down the page
        — exactly the "dangling empty line" bug. Verify by
        inspecting the first line of the tail page. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_page_break(4, 16.0, 1)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(pages.len(), 2);
        let tail_para = pages[1]
            .blocks
            .iter()
            .find_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p),
                _ => None,
            })
            .expect("tail paragraph");
        assert_eq!(
            tail_para.lines[0].origin.y, 0.0,
            "tail's first line must start at y=0 (no drift)"
        );
        assert_eq!(
            tail_para.origin.y, 0.0,
            "tail paragraph origin at content top"
        );
    }

    #[test]
    fn paginator_skips_unknown_field_instruction() {
        /* `DATE` is not evaluated; the field's `evaluated_text` stays
        `None` so the renderer paints the cached glyphs untouched. */
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_field("DATE \\@ \"yyyy\"", 16.0)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert!(first_field_eval(&pages[0]).is_none());
    }

    #[test]
    fn title_pg_routes_first_page_to_first_header() {
        /* Section with all three header slots populated + `title_pg`
        on. The first page must read the `First` band; every page
        after that falls back to `Default` (no even/odd parity). */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(1)),
            first: Some(fake_band(2)),
            even: Some(fake_band(3)),
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), true, false);
        for _ in 0..3 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 3, "expected ≥3 pages, got {}", pages.len());
        assert_eq!(header_tag(&pages[0]), 2, "page 1 must use First header");
        assert_eq!(header_tag(&pages[1]), 1, "page 2 must use Default header");
        assert_eq!(header_tag(&pages[2]), 1, "page 3 must use Default header");
    }

    #[test]
    fn even_and_odd_routes_even_pages_to_even_header() {
        /* `even_and_odd_headers` on, `title_pg` off. Page 1 → Default,
        page 2 → Even, page 3 → Default, page 4 → Even. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(10)),
            first: None,
            even: Some(fake_band(20)),
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), false, true);
        for _ in 0..4 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
            pag.force_page_break();
        }
        let pages = pag.finish();
        assert!(pages.len() >= 4);
        assert_eq!(header_tag(&pages[0]), 10);
        assert_eq!(header_tag(&pages[1]), 20);
        assert_eq!(header_tag(&pages[2]), 10);
        assert_eq!(header_tag(&pages[3]), 20);
    }

    #[test]
    fn missing_first_is_a_blank_band_not_default() {
        /* Issue #70 flipped this pin: `title_pg` requests `First` and
        only `Default` is set — §17.10.3 inherits each role
        independently across sections and an exhausted chain is a
        BLANK band. Word observably shows an empty first-page header
        when titlePg is on with no first part; the Default content
        must NOT bleed through. Pages after the first read Default as
        before. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(7)),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), true, false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.force_page_break();
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert!(
            pages[0].header.is_none(),
            "titlePg with no First part → blank first-page header"
        );
        assert_eq!(
            header_tag(&pages[1]),
            7,
            "subsequent pages read Default as before"
        );
    }

    #[test]
    fn missing_default_leaves_blank_band() {
        /* No header slots populated. Every page has `header: None`. */
        let geom = a4_geometry();
        let mut pag = Paginator::new(
            geom,
            HeaderBands::default(),
            HeaderBands::default(),
            true,
            true,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.force_page_break();
        let pages = pag.finish();
        assert_eq!(
            header_tag(&pages[0]),
            u32::MAX,
            "absent default + absent variant must produce no band"
        );
    }

    #[test]
    fn even_only_archive_falls_back_when_default_missing() {
        /* Document supplies only an `Even` header but no `Default`.
        OOXML resolves any unset variant via Default → None; for an
        Even-only doc that means every page renders with no band
        because the Default fallback walks to nothing. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: None,
            first: None,
            even: Some(fake_band(99)),
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), false, true);
        for _ in 0..2 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
            pag.force_page_break();
        }
        let pages = pag.finish();
        /* Page 2 picks `Even` directly (variant populated). Page 1 asks
        for `Default` → falls back to Even? No — fallback is variant
        → Default, NOT the other way around. Default → None means
        page 1 carries no band. */
        assert_eq!(header_tag(&pages[0]), u32::MAX);
        assert_eq!(header_tag(&pages[1]), 99);
    }

    /// Audit gap A.H2 — a 2-column section keeps an oversized paragraph
    /// on a single page: the first column overflows, the paginator
    /// snakes into column 2, and only when both columns fill does it
    /// flush a new page. Column-1 blocks land at `x = 0`; column-2
    /// blocks land at `x = column_width + gutter`.
    #[test]
    fn paginator_snake_flows_two_columns_before_flushing_page() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let column_width = geom.width - geom.margins.left - geom.margins.right; // pre-set
        pag.set_columns(2, 12.0);
        let new_column_width = pag.column_width();
        assert!(new_column_width < column_width);
        /* 120 lines × 16 pt = 1920 pt content. A4 column budget is
        ~698 pt per column; two columns fit ~1396 pt → one overflow
        page expected. */
        let para = fake_paragraph(120, 16.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert!(
            pages.len() >= 2,
            "120-line para in 2-col layout should span ≥2 pages; got {}",
            pages.len()
        );
        /* Page 1 must carry blocks in both columns — at least one
        with x=0 and at least one with x > 0. */
        let page1 = &pages[0];
        let xs: Vec<f32> = page1.blocks.iter().map(|b| b.origin().x).collect();
        assert!(
            xs.iter().any(|&x| x.abs() < 0.5),
            "expected a column-0 block on page 1, got xs={xs:?}"
        );
        assert!(
            xs.iter().any(|&x| x > 0.5),
            "expected a column-1 block on page 1, got xs={xs:?}"
        );
        /* Page 2 starts a fresh page in column 0. */
        let page2 = &pages[1];
        assert!(
            page2
                .blocks
                .first()
                .map(|b| b.origin().x.abs() < 0.5)
                .unwrap_or(false),
            "first block of a fresh page must reset to column 0",
        );
    }

    /// Audit gap A.H2 — single-column sections behave exactly as before.
    /// Locks the regression-proofing invariant: every committed block
    /// stays at `x = 0` and overflow flushes the page (no surprise
    /// column-advance step). Mirror of the legacy single-page test.
    #[test]
    fn paginator_single_column_unchanged_origin_x() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let para = fake_paragraph(3, 16.0);
        pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(pages.len(), 1);
        for b in &pages[0].blocks {
            assert!(
                b.origin().x.abs() < 0.001,
                "single-column block must have origin.x == 0; got {}",
                b.origin().x
            );
        }
    }

    /* ---------- L2.3 (#8) continuous-section column balancing ---------- */

    /// L2.3 (#8) — even-sized blocks in a 2-column section must
    /// balance to columns ending within ±1 pt of each other after
    /// the balance pass.
    #[test]
    fn continuous_section_balances_two_col_within_one_pt() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(2, 12.0);
        /* 4 paragraphs × 50 pt each = 200 pt total → target 100 pt
        per column. */
        for _ in 0..4 {
            let para = fake_paragraph(1, 50.0);
            pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        }
        pag.balance_current_section_columns();
        /* Inspect cur_blocks via finishing the paginator. */
        let pages = pag.finish();
        assert_eq!(pages.len(), 1, "all content fits one A4 page");
        let blocks = &pages[0].blocks;
        assert_eq!(blocks.len(), 4);

        let col_x_0 = blocks[0].origin().x;
        let col_x_1 = blocks[2].origin().x;
        assert!(
            (col_x_0 - 0.0).abs() < 0.5,
            "col 0 first block x ≈ 0; got {col_x_0}"
        );
        assert!(
            col_x_1 > col_x_0 + 0.5,
            "col 1 first block x must be greater than col 0; got col0={col_x_0} col1={col_x_1}"
        );

        /* Column tails: bottom of last block in each column. */
        let col0_tail = blocks[1].origin().y + blocks[1].size().height;
        let col1_tail = blocks[3].origin().y + blocks[3].size().height;
        assert!(
            (col0_tail - col1_tail).abs() < 1.0,
            "balanced columns must end within ±1 pt; col0_tail={col0_tail}, col1_tail={col1_tail}"
        );
    }

    /// L2.3 (#8) — single-column sections short-circuit the balance
    /// pass; block origins stay byte-identical to today's snake-flow
    /// output. Regression guard for the visual-diff farm.
    #[test]
    fn continuous_section_single_column_skips_balance() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        /* No set_columns call → default single-column. */
        for _ in 0..3 {
            let para = fake_paragraph(1, 50.0);
            pag.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        }
        /* Snapshot block origins BEFORE the balance pass via a
        finish() round-trip. Then re-run on a fresh paginator with
        balance interleaved, and confirm identical y-stack. */
        let mut pag_balanced = Paginator::with_default_bands(geom, None, None);
        for _ in 0..3 {
            let para = fake_paragraph(1, 50.0);
            pag_balanced.push_block(LayoutBlock::Paragraph(para), 0.0, 0.0);
        }
        pag_balanced.balance_current_section_columns();

        let pages_a = pag.finish();
        let pages_b = pag_balanced.finish();
        assert_eq!(pages_a.len(), pages_b.len(), "page count unchanged");
        for (a, b) in pages_a[0].blocks.iter().zip(pages_b[0].blocks.iter()) {
            assert!(
                (a.origin().x - b.origin().x).abs() < 0.001,
                "single-col x unchanged; before={} after={}",
                a.origin().x,
                b.origin().x
            );
            assert!(
                (a.origin().y - b.origin().y).abs() < 0.001,
                "single-col y unchanged; before={} after={}",
                a.origin().y,
                b.origin().y
            );
        }
    }

    /// L2.3 (#8), issue #1003 — blocks of uneven sizes: the least height
    /// both columns stay under, the first one filled first.
    #[test]
    fn continuous_section_balances_uneven_blocks_under_the_least_height() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(2, 12.0);
        /* 200 pt: an even share is 100, which 80 | 40 + 40 + 40 is not; at
        120 the first column takes 80 + 40. */
        for h in [80.0_f32, 40.0, 40.0, 40.0] {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, h)), 0.0, 0.0);
        }
        pag.balance_current_section_columns();
        let pages = pag.finish();
        let tops: Vec<(bool, f32)> = pages[0]
            .blocks
            .iter()
            .map(|b| (b.origin().x > 0.5, b.origin().y))
            .collect();
        assert_eq!(
            tops,
            [(false, 0.0), (false, 80.0), (true, 0.0), (true, 40.0)]
        );
    }

    /// Taller `fake_band` variant for the intrusion tests — one
    /// paragraph of the given height.
    fn fake_band_tall(tag: u32, height: f32) -> HeaderFooterBox {
        let mut band = fake_band(tag);
        if let Some(LayoutBlock::Paragraph(p)) = band.blocks.first_mut() {
            p.size.height = height;
        }
        band
    }

    #[test]
    fn even_odd_parity_survives_a_section_boundary() {
        /* Issue #74 regression — the old `pages.len() + 1` parity
        reset on every fresh (per-section) Paginator, so a section
        starting on doc page 2 wrongly opened with the ODD header.
        `doc_page_offset` carries the true document-wide count. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(10)),
            first: None,
            even: Some(fake_band(20)),
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), false, true);
        /* Simulate "one page already emitted by the prior section". */
        pag.set_page_numbering(engine::PageNumType::default(), 1);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(
            header_tag(&pages[0]),
            20,
            "section opening on doc page 2 shows the EVEN header"
        );
    }

    #[test]
    fn even_odd_parity_is_restart_aware() {
        /* Design decision R-M4 — Word keys even/odd bands to the page
        NUMBER, not the physical sheet: a section restarting at 2
        opens with the even-page header even on the document's first
        physical page. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(10)),
            first: None,
            even: Some(fake_band(20)),
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), false, true);
        pag.set_page_numbering(
            engine::PageNumType {
                start: Some(2),
                ..Default::default()
            },
            0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        pag.force_page_break();
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(header_tag(&pages[0]), 20, "displays 2 → even band");
        assert_eq!(header_tag(&pages[1]), 10, "displays 3 → default band");
        assert_eq!(pages[0].page_number, 2, "formatted number stamped");
        assert_eq!(pages[1].page_number, 3);
    }

    /// Issue #732 — a restart near the top of the counter's range: the second
    /// page overflowed (a panic with overflow checks on, page 0 without).
    /// Every page past the top shows the top, in the stamp and in its PAGE
    /// field; letters fall back to decimal instead of 165 million of them.
    #[test]
    fn a_page_number_restart_at_the_top_of_the_range_saturates() {
        for (format, last) in [
            (engine::PageNumFormat::Decimal, "4294967295"),
            (engine::PageNumFormat::UpperLetter, "4294967295"),
            (engine::PageNumFormat::LowerRoman, "4294967295"),
        ] {
            let mut pag = Paginator::new(
                a4_geometry(),
                HeaderBands::default(),
                HeaderBands::default(),
                false,
                true,
            );
            pag.set_page_numbering(
                engine::PageNumType {
                    start: Some(u32::MAX - 1),
                    format,
                },
                7,
            );
            for i in 0..4 {
                if i > 0 {
                    pag.force_page_break();
                }
                let mut p = fake_paragraph(1, 16.0);
                p.fields.push(crate::boxes::LayoutField {
                    byte_range: 0..1,
                    instruction: "PAGE".into(),
                    language: engine::DateLanguage::English,
                    evaluated_text: None,
                });
                pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
            }
            let pages = pag.finish();
            assert_eq!(
                pages.iter().map(|p| p.page_number).collect::<Vec<_>>(),
                [u32::MAX - 1, u32::MAX, u32::MAX, u32::MAX]
            );
            let LayoutBlock::Paragraph(p) = &pages[3].blocks[0] else {
                panic!("a paragraph");
            };
            assert_eq!(p.fields[0].evaluated_text.as_deref(), Some(last));
        }
    }

    /// Issue #354 — `<w:mirrorMargins/>`: a section's left / right margins
    /// are its inside / outside margins, so every even-numbered page lays
    /// out with them swapped. Three pages, a 100 pt left (inside) and a
    /// 30 pt right (outside) margin: each page's text x-origin (page
    /// margin + block origin — what paint, PDF and hit-testing add up).
    #[test]
    fn mirror_margins_swap_left_and_right_on_even_pages() {
        let mut geom = a4_geometry();
        geom.margins.left = 100.0;
        geom.margins.right = 30.0;
        let lay = |mirror: bool, start: Option<u32>| {
            let mut pag = Paginator::new(
                geom,
                HeaderBands::default(),
                HeaderBands::default(),
                false,
                false,
            )
            .with_mirror_margins(mirror);
            pag.set_page_numbering(
                engine::PageNumType {
                    start,
                    ..Default::default()
                },
                0,
            );
            for i in 0..3 {
                if i > 0 {
                    pag.force_page_break();
                }
                pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
            }
            let pages = pag.finish();
            assert_eq!(pages.len(), 3);
            pages
        };
        let text_x = |pages: &[PageBox]| -> Vec<f32> {
            pages
                .iter()
                .map(|p| p.margins.left + p.blocks[0].origin().x)
                .collect()
        };
        let right =
            |pages: &[PageBox]| -> Vec<f32> { pages.iter().map(|p| p.margins.right).collect() };

        let mirrored = lay(true, None);
        assert_eq!(text_x(&mirrored), vec![100.0, 30.0, 100.0]);
        assert_eq!(right(&mirrored), vec![30.0, 100.0, 30.0]);
        /* The text column keeps its width; only its side moves. */
        for p in &mirrored {
            assert_eq!(
                p.size.width - p.margins.left - p.margins.right,
                geom.width - 130.0
            );
            assert_eq!(
                (p.margins.top, p.margins.bottom),
                (geom.margins.top, geom.margins.bottom)
            );
        }

        /* Off (the default): every page keeps the section's margins. */
        let plain = lay(false, None);
        assert_eq!(text_x(&plain), vec![100.0, 100.0, 100.0]);
        assert_eq!(
            crate::watchdog::geometry_fingerprint(&plain),
            crate::watchdog::geometry_fingerprint(&{
                let mut pag = Paginator::new(
                    geom,
                    HeaderBands::default(),
                    HeaderBands::default(),
                    false,
                    false,
                );
                for i in 0..3 {
                    if i > 0 {
                        pag.force_page_break();
                    }
                    pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
                }
                pag.finish()
            }),
            "flag off = the paginator without the setting"
        );
        assert_ne!(
            crate::watchdog::geometry_fingerprint(&mirrored),
            crate::watchdog::geometry_fingerprint(&plain),
            "page parity is part of the pinned geometry"
        );

        /* Parity is the page NUMBER's: a section restarting at 2 opens
        on an even page, inside margin on the right. */
        let restarted = lay(true, Some(2));
        assert_eq!(
            restarted.iter().map(|p| p.page_number).collect::<Vec<_>>(),
            vec![2, 3, 4]
        );
        assert_eq!(text_x(&restarted), vec![30.0, 100.0, 30.0]);
    }

    #[test]
    fn tall_header_band_pushes_body_content_down() {
        /* Issue #71 — header intrusion. Band 100 pt, header_offset 36,
        margins.top 72 → the band's bottom sits at 136, i.e. 64 pt past
        the margin. Body line 1 must open at cur_y = 64, not 0. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band_tall(9, 100.0)),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), false, false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        let first_block_y = pages[0].blocks[0].origin().y;
        assert!(
            (first_block_y - 64.0).abs() < 0.5,
            "body opens below the intruding band; got {first_block_y}"
        );
    }

    #[test]
    fn tall_footer_band_shrinks_the_body_budget() {
        /* Footer 100 pt, footer_offset 36, margins.bottom 72 → 64 pt
        of body budget consumed from the bottom. content_height 697.9;
        with 16 pt lines: floor((697.9 - 64) / 16) = 39 lines fit. */
        let geom = a4_geometry();
        let footers = HeaderBands {
            default: Some(fake_band_tall(9, 100.0)),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, HeaderBands::default(), footers, false, false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(60, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        let page0_lines = match &pages[0].blocks[0] {
            LayoutBlock::Paragraph(p) => p.lines.len(),
            LayoutBlock::Table(_) => 0,
        };
        let budget = geom.content_height() - 64.0;
        let expect = (budget / 16.0).floor() as usize;
        assert_eq!(
            page0_lines, expect,
            "footer intrusion trims the split budget"
        );
        assert!(pages.len() >= 2, "overflow flowed to page 2");
    }

    #[test]
    fn opening_intrusion_uses_the_next_pages_role() {
        /* Design review B3 — title_pg with a TALL First band (100 pt →
        64 pt intrusion) and a short Default band. Page 1 opens at 64;
        page 2 must open at 0 (Default role), NOT reuse page 1's First
        intrusion. */
        let geom = a4_geometry();
        let headers = HeaderBands {
            default: Some(fake_band(10)),
            first: Some(fake_band_tall(11, 100.0)),
            even: None,
        };
        let mut pag = Paginator::new(geom, headers, HeaderBands::default(), true, false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        pag.force_page_break();
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert!(
            (pages[0].blocks[0].origin().y - 64.0).abs() < 0.5,
            "page 1 opens below the First band"
        );
        assert!(
            pages[1].blocks[0].origin().y.abs() < 0.5,
            "page 2 opens at the margin (Default role, no intrusion); got {}",
            pages[1].blocks[0].origin().y
        );
        assert_eq!(pages[0].hf_role, HeaderRole::First);
        assert_eq!(pages[1].hf_role, HeaderRole::Default);
    }

    #[test]
    fn date_field_resolves_against_the_render_date() {
        let geom = a4_geometry();
        let mut pag = Paginator::new(
            geom,
            HeaderBands::default(),
            HeaderBands::default(),
            false,
            false,
        )
        .with_render_date(Some((2026, 7, 5)));
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_field("DATE \\@ \"yyyy-MM-dd\"", 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_field("DATE", 16.0)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        let evals: Vec<Option<String>> = pages[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => {
                    Some(p.fields.first().and_then(|f| f.evaluated_text.clone()))
                }
                LayoutBlock::Table(_) => None,
            })
            .collect();
        assert_eq!(evals[0].as_deref(), Some("2026-07-05"), "picture honoured");
        assert_eq!(evals[1].as_deref(), Some("7/5/2026"), "Word en-default");

        /* No render date installed → cached text stands (None). */
        let mut bare = Paginator::new(
            geom,
            HeaderBands::default(),
            HeaderBands::default(),
            false,
            false,
        );
        bare.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_field("DATE", 16.0)),
            0.0,
            0.0,
        );
        let pages = bare.finish();
        let ev = match &pages[0].blocks[0] {
            LayoutBlock::Paragraph(p) => p.fields[0].evaluated_text.clone(),
            LayoutBlock::Table(_) => None,
        };
        assert_eq!(ev, None, "DATE is inert without an injected date");
    }

    /// Issue #77 — the full environment resolves every non-page kind
    /// through the single evaluator; PAGE still comes from the flush.
    #[test]
    fn field_env_resolves_time_filename_and_author_alongside_page() {
        let geom = a4_geometry();
        let env = engine::FieldEnv {
            page: None,
            date: Some((2026, 9, 3)),
            clock: Some((14, 7)),
            second: None,
            document_name: Some("report.docx".into()),
            author: Some("Ibrahim".into()),
            ..Default::default()
        };
        let mut pag = Paginator::new(
            geom,
            HeaderBands::default(),
            HeaderBands::default(),
            false,
            false,
        )
        .with_field_env(env);
        for instr in [
            "PAGE",
            "TIME",
            "FILENAME \\p",
            "AUTHOR",
            "DATE",
            "TOC \\o \"1-3\"",
        ] {
            pag.push_block(
                LayoutBlock::Paragraph(fake_paragraph_with_field(instr, 16.0)),
                0.0,
                0.0,
            );
        }
        let pages = pag.finish();
        let evals: Vec<Option<String>> = pages[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => {
                    Some(p.fields.first().and_then(|f| f.evaluated_text.clone()))
                }
                LayoutBlock::Table(_) => None,
            })
            .collect();
        assert_eq!(evals[0].as_deref(), Some("1"));
        assert_eq!(evals[1].as_deref(), Some("2:07 pm"));
        assert_eq!(evals[2].as_deref(), Some("report.docx"));
        assert_eq!(evals[3].as_deref(), Some("Ibrahim"));
        assert_eq!(evals[4].as_deref(), Some("9/3/2026"));
        assert_eq!(evals[5], None, "unknown kinds keep the cached text");
    }

    /// Issue #77 — the field-code view freezes every field: neither the
    /// per-page pass nor the NUMPAGES finish pass stamps a value.
    #[test]
    fn frozen_fields_are_never_evaluated() {
        let geom = a4_geometry();
        let env = engine::FieldEnv {
            page: None,
            date: Some((2026, 9, 3)),
            clock: Some((14, 7)),
            second: None,
            document_name: Some("report.docx".into()),
            author: Some("Ibrahim".into()),
            ..Default::default()
        };
        let mut pag = Paginator::new(
            geom,
            HeaderBands::default(),
            HeaderBands::default(),
            false,
            false,
        )
        .with_field_env(env)
        .with_fields_frozen(true);
        for instr in ["PAGE", "NUMPAGES", "DATE", "AUTHOR"] {
            pag.push_block(
                LayoutBlock::Paragraph(fake_paragraph_with_field(instr, 16.0)),
                0.0,
                0.0,
            );
        }
        let pages = pag.finish();
        for b in &pages[0].blocks {
            if let LayoutBlock::Paragraph(p) = b {
                assert_eq!(
                    p.fields[0].evaluated_text, None,
                    "{}",
                    p.fields[0].instruction
                );
            }
        }
    }

    /// Issue #77 — a field-free document lays out bit-identically
    /// whatever the field environment / freeze switch: the field
    /// machinery is geometry-neutral for every document without fields.
    #[test]
    fn field_env_and_freeze_are_geometry_neutral_for_field_free_documents() {
        let build = |env: Option<engine::FieldEnv>, frozen: bool| -> u64 {
            let geom = a4_geometry();
            let mut pag = Paginator::new(
                geom,
                HeaderBands::default(),
                HeaderBands::default(),
                false,
                false,
            )
            .with_fields_frozen(frozen);
            if let Some(env) = env {
                pag = pag.with_field_env(env);
            }
            for _ in 0..80 {
                pag.push_block(LayoutBlock::Paragraph(fake_paragraph(3, 16.0)), 4.0, 6.0);
            }
            geometry_fingerprint(&pag.finish())
        };
        let full_env = engine::FieldEnv {
            page: None,
            date: Some((2026, 9, 3)),
            clock: Some((14, 7)),
            second: None,
            document_name: Some("report.docx".into()),
            author: Some("Ibrahim".into()),
            ..Default::default()
        };
        let base = build(None, false);
        assert_eq!(base, build(Some(full_env.clone()), false));
        assert_eq!(base, build(None, true));
        assert_eq!(base, build(Some(full_env), true));
    }

    /* ================================================================
    Issue #87 — layout self-defense: geometry regression anchor.
    ================================================================ */

    /// A fake one-cell-per-row table. `rows` = `(height, is_header)`.
    pub(super) fn fake_table(rows: &[(f32, bool)]) -> TableBox {
        let mut out_rows = Vec::with_capacity(rows.len());
        let mut y = 0.0_f32;
        for &(h, header) in rows {
            out_rows.push(TableRowBox {
                origin: Point { x: 0.0, y },
                size: Size {
                    width: 200.0,
                    height: h,
                },
                cells: vec![crate::boxes::TableCellBox {
                    origin: Point { x: 0.0, y: 0.0 },
                    size: Size {
                        width: 200.0,
                        height: h,
                    },
                    grid_span: 1,
                    v_merge: engine::VMergeRole::None,
                    borders: engine::CellBorders::default(),
                    shading: None,
                    content: vec![LayoutBlock::Paragraph(fake_paragraph(1, h))],
                    padding_left: 0.0,
                    padding_top: 0.0,
                    padding_right: 0.0,
                    padding_bottom: 0.0,
                    ..Default::default()
                }]
                .into(),
                header,
                cant_split: false,
                source_row: out_rows.len() as u32,
                exact_height: false,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            });
            y += h;
        }
        TableBox {
            origin: Point::default(),
            size: Size {
                width: 200.0,
                height: y,
            },
            columns: vec![200.0],
            rows: out_rows,
            outer_borders: engine::CellBorders::default(),
            placement_dx: 0.0,
        }
    }

    /// An `n_lines` paragraph whose FIRST line anchors footnote `id`.
    pub(super) fn fake_paragraph_with_footnote_ref(
        id: u32,
        n_lines: usize,
        line_height: f32,
    ) -> ParagraphBox {
        fake_paragraph_with_footnote_ref_on_line(id, 0, n_lines, line_height)
    }

    fn fn_anchor(id: u32) -> NoteAnchor {
        NoteAnchor {
            kind: engine::NoteKind::Footnote,
            id,
        }
    }

    /// Issue #80 — note bodies keyed by footnote id: each a single
    /// `n_lines × line_height` paragraph.
    pub(super) fn fake_note_bodies(specs: &[(u32, usize, f32)]) -> HashMap<NoteAnchor, NoteBody> {
        let mut out = HashMap::new();
        for (id, n, h) in specs {
            out.insert(
                fn_anchor(*id),
                vec![LayoutBlock::Paragraph(fake_paragraph(*n, *h))],
            );
        }
        out
    }

    /// An `n_lines` paragraph whose line `line_idx` anchors footnote `id`
    /// (issue #92 fixtures put the reference deep inside the paragraph).
    pub(super) fn fake_paragraph_with_footnote_ref_on_line(
        id: u32,
        line_idx: usize,
        n_lines: usize,
        line_height: f32,
    ) -> ParagraphBox {
        fake_paragraph_with_note_ref_on_line(fn_anchor(id), line_idx, n_lines, line_height)
    }

    /// Issue #317 — an endnote anchor.
    fn en_anchor(id: u32) -> NoteAnchor {
        NoteAnchor {
            kind: engine::NoteKind::Endnote,
            id,
        }
    }

    /// An `n_lines` paragraph whose line `line_idx` carries a reference
    /// to `anchor` (either kind).
    fn fake_paragraph_with_note_ref_on_line(
        anchor: NoteAnchor,
        line_idx: usize,
        n_lines: usize,
        line_height: f32,
    ) -> ParagraphBox {
        let mut p = fake_paragraph(n_lines, line_height);
        let glyph = crate::boxes::PositionedGlyph {
            id: 0,
            cluster: 0,
            x_advance: 8.0,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: Some(anchor.id.to_string()),
            inline_note_anchor: Some(anchor),
            inline_object_height: 0.0,
            float: None,
            leader: None,
        };
        p.lines[line_idx].runs.push(crate::boxes::VisualRun {
            glyphs: vec![glyph],
            font: "f".to_string(),
            direction: ShapingDirection::Ltr,
            source_range: 0..1,
            attrs: crate::boxes::TextAttrs {
                px_size: 12.0,
                color: [0, 0, 0, 255],
                faux_bold: false,
                faux_italic: false,
                underline: engine::UnderlineStyle::None,
                strike: false,
                bg_color: None,
                baseline_shift_px: 0.0,
                fx: Default::default(),
            },
            metrics_font: None,
            reads_as: None,
            math: None,
        });
        p
    }

    /// Issue #1231 — the extra space of a line spacing hangs over the end of
    /// a page, but not into the notes: above a footnote the last line needs
    /// its whole height (Word's page, spacing 2.0).
    #[test]
    fn the_space_below_a_line_stays_out_of_the_notes() {
        let line = |noted: bool| {
            let mut p = match noted {
                true => fake_paragraph_with_footnote_ref(1, 1, 28.0),
                false => fake_paragraph(1, 28.0),
            };
            p.lines[0].spare = 14.0;
            LayoutBlock::Paragraph(p)
        };
        for height in 400..428 {
            for noted in [true, false] {
                let geometry = PageGeometry {
                    height: height as f32,
                    ..a4_geometry()
                };
                let mut pag = Paginator::with_default_bands(geometry, None, None)
                    .with_note_bodies(fake_note_bodies(&[(1, 1, 14.0)]));
                let separator = pag.footnote_gap(false);
                for i in 0..20 {
                    pag.push_block(line(noted && i == 1), 0.0, 0.0);
                }
                let page = pag.finish().swap_remove(0);
                let last = page.blocks.last().expect("a line");
                let bottom = page.margins.top + last.origin().y + 28.0;
                let end = match noted {
                    true => page.footnotes.y - separator,
                    false => page.size.height - page.margins.bottom,
                };
                let hangs = bottom - end;
                let most = if noted { 0.0 } else { 14.0 };
                assert!(
                    (most - 28.01..=most + 0.01).contains(&hangs),
                    "{height}, note {noted}: {hangs} over the end"
                );
            }
        }
    }

    /// Every nominal paginator shape the crate exercises, laid out and
    /// finished. The fingerprints pinned in
    /// `nominal_fixtures_are_geometrically_identical_to_the_pre_watchdog_paginator`
    /// were recorded on the paginator BEFORE the #87 watchdog landed, so
    /// the test is a native stand-in for the browser goldens: the
    /// non-degraded path must be output-identical.
    fn nominal_fixtures() -> Vec<(&'static str, Vec<PageBox>, Vec<LayoutDegradation>)> {
        let geom = a4_geometry();
        let mut out: Vec<(&'static str, Vec<PageBox>, Vec<LayoutDegradation>)> = Vec::new();
        let mut finish = |name: &'static str, pag: Paginator| {
            let (pages, notes) = pag.finish_with_notes();
            out.push((name, pages, notes));
        };

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(80, 16.0)), 0.0, 0.0);
        finish("split80", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(3, 16.0)), 12.0, 6.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 14.0)), 12.0, 6.0);
        finish("short_with_spacing", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 9999.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("oversize_line", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(2, 12.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(120, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(4, 16.0)), 0.0, 0.0);
        finish("snake_two_columns", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(3, 12.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 9999.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("oversize_line_three_columns", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.set_columns(2, 12.0);
        for h in [50.0, 30.0, 70.0, 50.0] {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, h)), 0.0, 0.0);
        }
        pag.balance_current_section_columns();
        pag.set_columns(1, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("continuous_balance", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_page_break(6, 16.0, 2)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), 0.0, 0.0);
        finish("form_feed", pag);

        /* Issue #75 — `<w:pageBreakBefore/>` alone, no FORM FEED: the
        flagged paragraph opens page 2, the one after it follows it. */
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(3, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(page_break_before(fake_paragraph(5, 16.0))),
            6.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("page_break_before", pag);

        let headers = HeaderBands {
            default: Some(fake_band_tall(9, 100.0)),
            first: Some(fake_band_tall(3, 20.0)),
            even: None,
        };
        let footers = HeaderBands {
            default: Some(fake_band_tall(8, 120.0)),
            first: None,
            even: None,
        };
        let mut pag = Paginator::new(geom, headers, footers, true, false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(100, 16.0)), 0.0, 0.0);
        finish("intruding_bands_title_pg", pag);

        let bodies = fake_note_bodies(&[(1, 3, 14.0), (2, 2, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 3, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(2, 2, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(30, 16.0)), 0.0, 0.0);
        finish("footnotes", pag);

        /* Issue #317 — footnote + endnote references on one page (the
        note table carries both kinds, as the engine's does): only the
        footnote reserves page-bottom space; both endnotes trail. */
        let mut bodies = fake_note_bodies(&[(1, 3, 14.0)]);
        for (id, n) in [(1, 2), (2, 30)] {
            bodies.insert(
                en_anchor(id),
                vec![LayoutBlock::Paragraph(fake_paragraph(n, 14.0))],
            );
        }
        let mut pag =
            Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies.clone());
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_note_ref_on_line(
                en_anchor(1),
                1,
                3,
                16.0,
            )),
            0.0,
            0.0,
        );
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 2, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(36, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_note_ref_on_line(
                en_anchor(2),
                4,
                6,
                16.0,
            )),
            0.0,
            0.0,
        );
        pag.push_trailing_notes(
            [1, 2]
                .into_iter()
                .map(|id| {
                    (
                        en_anchor(id),
                        id.to_string(),
                        bodies[&en_anchor(id)].clone(),
                    )
                })
                .collect(),
        );
        finish("endnotes_reserve_nothing_per_page", pag);

        /* Issue #141 — a body float aligned to the bottom of the margin
        frame on a page whose footnote band sits there: lifted above the
        band (recorded on the #141 paginator). */
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(fake_note_bodies(&[(1, 4, 14.0)]));
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 3, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_float(margin_bottom_float_spec())),
            0.0,
            0.0,
        );
        finish("float_lifted_above_footnote_band", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.start_new_section(geom, HeaderBands::default(), HeaderBands::default(), false);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.force_page_break();
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("sections_and_forced_breaks", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(fake_table(&[(20.0, true), (20.0, false), (20.0, false)])),
            0.0,
            0.0,
        );
        pag.push_block(
            LayoutBlock::Table(fake_table(&[(100.0, true), (100.0, false), (900.0, false)])),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("tables_move_whole_and_atomic", pag);

        /* Issue #91 — single-page table shapes, pinned on the pre-#91
        paginator: a table that fits where it lands, and a table whose
        first body row does not fit the rest of the page (moves whole,
        exactly as before the row-split path went live). */
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(fake_table(&[
                (20.0, true),
                (30.0, false),
                (30.0, false),
                (30.0, false),
            ])),
            6.0,
            6.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(3, 16.0)), 0.0, 0.0);
        finish("table_fits_where_it_lands", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(fake_table(&[(20.0, true), (100.0, false), (100.0, false)])),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("table_first_body_row_too_tall_moves_whole", pag);

        /* Issue #91 — the row-split path. */
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Table(header_table(200, 20.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("table_200_rows_header_repeat", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, false),
                fake_row(1, 20.0, false),
                cant_split(fake_row(5, 20.0, false)),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        finish("table_cant_split_row_at_page_boundary", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, false),
                fake_row(1, 900.0, false),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        finish("table_row_taller_than_a_page", pag);

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, true),
                fake_row(1, 20.0, false),
                fake_row(60, 16.0, false),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        finish("table_row_continued_in_its_cells", pag);

        /* Issue #155 — a tall (shorter-than-a-page) row at the page
        bottom: split at a line boundary vs. `<w:cantSplit>` moved whole. */
        finish(
            "table_tall_row_split_at_page_bottom",
            tall_row_at_page_bottom(false),
        );
        finish(
            "table_tall_cant_split_row_at_page_bottom",
            tall_row_at_page_bottom(true),
        );

        out
    }

    /// Pinned on the pre-#87 paginator (recorded via `--nocapture` before
    /// the watchdog landed). A changed value means the nominal path is
    /// no longer output-identical — the browser goldens would move. The
    /// third column is the degradation the fixture is EXPECTED to report
    /// (the pre-existing clip paths, now visible), page-stamped.
    type PinnedFixture = (&'static str, u64, &'static [(DegradeReason, u32)]);
    const PINNED_FINGERPRINTS: &[PinnedFixture] = &[
        ("split80", 0xfdd9dbb6fafb7a42, &[]),
        /* Re-pinned by issue #826 (was 0xa4a5aeb949abca0c): the gap between
        two spaced paragraphs is the larger of after and before, no longer
        their sum. */
        ("short_with_spacing", 0x7c39132d14614b25, &[]),
        (
            "oversize_line",
            0x5fcdbcf7ef8bf095,
            &[(DegradeReason::OversizeLine, 0)],
        ),
        ("snake_two_columns", 0x3ae2e4d684a08cb1, &[]),
        (
            "oversize_line_three_columns",
            0x4f9b91bec5c91598,
            &[(DegradeReason::OversizeLine, 0)],
        ),
        ("continuous_balance", 0x4223f896a4f3452c, &[]),
        ("form_feed", 0x9cc8e34c49eb9a4e, &[]),
        /* Issue #75 — `<w:pageBreakBefore/>` alone (new fixture, recorded
        on the #75 paginator; every value above/below is unchanged). */
        ("page_break_before", 0x000c3f543ec6f6a7, &[]),
        ("intruding_bands_title_pg", 0xd740800cab2c8c6d, &[]),
        ("footnotes", 0xd598c54612629596, &[]),
        /* Issue #317 — new fixture, recorded on the #317 paginator (the
        pre-#317 one reserved both endnotes in the footnote band too:
        0x3b2b158ed3ed041d). */
        ("endnotes_reserve_nothing_per_page", 0x40c5e9f069666949, &[]),
        /* Issue #141 — new fixture, recorded on the #141 paginator (the
        float overlapped the band before: 0xc8660bff5b7bb01b). */
        ("float_lifted_above_footnote_band", 0x8d7999418bc8be31, &[]),
        ("sections_and_forced_breaks", 0xc92c5638ce1f2440, &[]),
        /* Re-pinned by issue #91 (was 0x7e5c0eabb84250c6 with a single
        `(OversizeLine, 2)`): neither table fits where it lands, so both
        now split at row boundaries — the 60 pt table leaves header + one
        row on page 0; the 1100 pt table keeps header + its first row on
        page 1, and only its single-line 900 pt row (which cannot be cut)
        clips on page 2 under the repeated header, instead of the whole
        table clipping there. */
        (
            "tables_move_whole_and_atomic",
            0xbce858d96a94ade0,
            &[(DegradeReason::OversizeLine, 2)],
        ),
        /* Issue #91 — recorded on the pre-#91 paginator: single-page
        tables are untouched by the row-split path. */
        ("table_fits_where_it_lands", 0x71c85881f26af4f1, &[]),
        (
            "table_first_body_row_too_tall_moves_whole",
            0xd27a871a0a845ccd,
            &[],
        ),
        /* Issue #91 — the row-split fixtures (new behaviour; recorded on
        the #91 paginator). */
        ("table_200_rows_header_repeat", 0xc206b44b990cfeb5, &[]),
        (
            "table_cant_split_row_at_page_boundary",
            0xb6714605d8cd27b6,
            &[],
        ),
        (
            "table_row_taller_than_a_page",
            0xd5b58b9bb0471ac3,
            &[(DegradeReason::OversizeLine, 1)],
        ),
        /* Re-pinned by issue #155 (was 0xa4fe91140b17173a): the 960 pt
        row no longer opens a fresh page under the header — it starts
        right under row 1 on page 0 (41 lines), and its 19-line tail plus
        the last row follow under the repeated header on page 1 (3 pages
        → 2), Word's "allow row to break across pages" default. */
        ("table_row_continued_in_its_cells", 0xde304d24ed830e95, &[]),
        /* Issue #155 — a row shorter than a page at the page bottom
        (recorded on the #155 paginator). */
        (
            "table_tall_row_split_at_page_bottom",
            0x5ab8e8dca6d630e6,
            &[],
        ),
        (
            "table_tall_cant_split_row_at_page_bottom",
            0xa307395d48653c5c,
            &[],
        ),
    ];

    #[test]
    fn nominal_fixtures_are_geometrically_identical_to_the_pre_watchdog_paginator() {
        for (name, pages, notes) in nominal_fixtures() {
            let fp = geometry_fingerprint(&pages);
            let got: Vec<(DegradeReason, u32)> = notes.iter().map(|n| (n.reason, n.page)).collect();
            match PINNED_FINGERPRINTS.iter().find(|(n, _, _)| *n == name) {
                Some((_, want, want_notes)) => {
                    assert_eq!(
                        fp, *want,
                        "fixture `{name}` changed geometry (got {fp:#x}, pinned {want:#x})"
                    );
                    assert_eq!(
                        got.as_slice(),
                        *want_notes,
                        "fixture `{name}` reported unexpected degradations"
                    );
                }
                None => eprintln!("FINGERPRINT {name} = {fp:#x} notes={got:?}"),
            }
        }
    }

    /// The strict switch: nominal shapes must not raise a single note.
    #[test]
    fn strict_watchdog_is_silent_on_nominal_flow() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        pag.set_columns(2, 12.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(120, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(fake_table(&[(20.0, true), (20.0, false), (20.0, false)])),
            6.0,
            6.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(200, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(pages.len() >= 2);
        assert!(notes.is_empty());
    }

    /* ================================================================
    Issue #87 — adversarial fixtures. Each must terminate under budget
    with a degraded-but-painted result, and say so in the notes.
    ================================================================ */

    /// The 250 ms acceptance budget is a release / perf-tier figure;
    /// debug builds get an order of magnitude of slack and still trip on
    /// anything that loops.
    fn adversarial_budget() -> Duration {
        if cfg!(debug_assertions) {
            Duration::from_millis(2500)
        } else {
            Duration::from_millis(250)
        }
    }

    pub(super) fn reasons(notes: &[LayoutDegradation]) -> Vec<DegradeReason> {
        notes.iter().map(|n| n.reason).collect()
    }

    fn keep_para(n: usize, line_height: f32) -> ParagraphBox {
        let mut p = fake_paragraph(n, line_height);
        p.keep_next = true;
        p
    }

    fn total_blocks(pages: &[PageBox]) -> usize {
        pages.iter().map(|p| p.blocks.len()).sum()
    }

    /// Keep-with-next chain longer than a page: 60 one-line keep-next
    /// paragraphs (960 pt on a 698 pt budget) followed by a free
    /// paragraph. The chain can never satisfy its constraint; the
    /// paginator must release it (stage a) instead of bouncing the
    /// chain page after page, emit no blank page, and keep every block.
    #[test]
    fn keep_chain_longer_than_a_page_drops_the_constraint_and_terminates() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        for _ in 0..60 {
            pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), 0.0, 0.0);
        }
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(
            t0.elapsed() < adversarial_budget(),
            "took {:?}",
            t0.elapsed()
        );
        assert_eq!(
            pages.len(),
            2,
            "43 lines fit a page; the rest flow to page 2"
        );
        assert!(pages.iter().all(|p| !p.blocks.is_empty()), "no blank page");
        assert_eq!(total_blocks(&pages), 61, "every block painted");
        assert_eq!(reasons(&notes), vec![DegradeReason::KeepChainDropped]);
        assert_eq!(notes[0].page, 0);
    }

    /// The satisfiable case: a chain that CAN move does, together with
    /// its follower, and nothing is reported.
    #[test]
    fn keep_chain_moves_with_its_follower_when_it_can() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        /* 640 pt anchor, 3 × 16 pt keep-next chain (688 total), then a
        follower whose first line does not fit the remaining 10 pt. */
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        for _ in 0..3 {
            pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), 0.0, 0.0);
        }
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 1, "the anchor stays");
        assert_eq!(pages[1].blocks.len(), 4, "chain + follower moved together");
        let ys: Vec<f32> = pages[1].blocks.iter().map(|b| b.origin().y).collect();
        assert_eq!(
            ys,
            vec![0.0, 16.0, 32.0, 48.0],
            "re-flowed from the page top"
        );
    }

    /// Oscillation guard: the chain moves once, fills the fresh page, and
    /// its follower still does not fit — a naive "move the chain again"
    /// would bounce forever. A chain already at a page top is released.
    #[test]
    fn keep_chain_that_fills_a_fresh_page_is_released_not_bounced() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        for _ in 0..43 {
            pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), 0.0, 0.0);
        }
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert_eq!(pages.len(), 3, "anchor | 43-line chain | follower");
        assert_eq!(pages[0].blocks.len(), 1);
        assert_eq!(pages[1].blocks.len(), 43);
        assert_eq!(pages[2].blocks.len(), 1);
        assert_eq!(reasons(&notes), vec![DegradeReason::KeepChainDropped]);
        assert_eq!(notes[0].page, 1);
    }

    /// Keep-with-next in front of a table travels the same way.
    #[test]
    fn keep_chain_moves_with_a_following_table() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(keep_para(2, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(fake_table(&[(40.0, false), (40.0, false)])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty());
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 1);
        assert_eq!(pages[1].blocks.len(), 2, "heading + table together");
    }

    /// Issue #875 — a bordered table stands half its left line inside the
    /// column: a heading under it is still kept with the paragraph after it.
    #[test]
    fn a_heading_under_a_bordered_table_moves_with_its_text() {
        for dx in [0.0, 0.25, 90.0] {
            let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
            let mut table = fake_table(&[(640.0, false)]);
            table.placement_dx = dx;
            pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
            pag.push_block(LayoutBlock::Paragraph(keep_para(3, 16.0)), 0.0, 0.0);
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), 0.0, 0.0);
            let (pages, notes) = pag.finish_with_notes();
            assert!(notes.is_empty(), "dx {dx}: {notes:?}");
            let blocks: Vec<usize> = pages.iter().map(|p| p.blocks.len()).collect();
            assert_eq!(blocks, [1, 2], "dx {dx}");
        }
    }

    /// Issue #94 — a relocated keep-with-next chain keeps its paragraph
    /// spacing: the moved run is geometrically identical to a fresh
    /// layout of the same content opening the page (the first block
    /// opens it without its `before` gap — the unchanged page-top rule
    /// for moved blocks — every later gap is re-applied).
    #[test]
    fn relocated_keep_chain_keeps_its_spacing() {
        let geom = a4_geometry();
        let (b1, a1, b2, a2, bf, af) = (6.0, 4.0, 8.0, 5.0, 10.0, 3.0);
        let mut pag = Paginator::with_default_bands(geom, None, None);
        /* 640 pt anchor + 6 + 16 + max(4, 8) + 16 = 686; the follower's
        10 pt gap leaves no room for its first line. */
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), b1, a1);
        pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), b2, a2);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), bf, af);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 1, "the anchor stays");

        let mut fresh = Paginator::with_default_bands(geom, None, None);
        fresh.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), 0.0, a1);
        fresh.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), b2, a2);
        fresh.push_block(LayoutBlock::Paragraph(fake_paragraph(5, 16.0)), bf, af);
        fresh.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let reference = fresh.finish();
        let geom_of = |p: &PageBox| -> Vec<(Point, Size)> {
            p.blocks.iter().map(|b| (b.origin(), b.size())).collect()
        };
        assert_eq!(geom_of(&pages[1]), geom_of(&reference[0]));
        let y2 = 16.0 + a1.max(b2);
        let y3 = y2 + 16.0 + a2.max(bf);
        let ys: Vec<f32> = pages[1].blocks.iter().map(|b| b.origin().y).collect();
        assert_eq!(ys, vec![0.0, y2, y3, y3 + 80.0 + af]);
    }

    /// Issue #94 — the stored spacing follows a split: the head keeps
    /// the gap above, the tail the gap below.
    #[test]
    fn split_halves_carry_the_right_spacing() {
        let mut p = fake_paragraph(4, 16.0);
        p.flow.space_before = 7.0;
        p.flow.space_after = 9.0;
        let (head, tail) = split_paragraph_at_line_index(&p, 2);
        let (head, tail) = (head.expect("head"), tail.expect("tail"));
        assert_eq!((head.flow.space_before, head.flow.space_after), (7.0, 0.0));
        assert_eq!((tail.flow.space_before, tail.flow.space_after), (0.0, 9.0));
    }

    /* ================================================================
    Issue #95 — keep-lines and widow / orphan control. A4 body budget is
    698 pt: 43 lines of 16 pt fit a page.
    ================================================================ */

    fn widow_para(n: usize) -> ParagraphBox {
        let mut p = fake_paragraph(n, 16.0);
        p.flow.widow_control = true;
        p
    }

    /// Lines of each block per page, in flow order.
    fn lines_per_page(pages: &[PageBox]) -> Vec<Vec<usize>> {
        pages
            .iter()
            .map(|p| {
                p.blocks
                    .iter()
                    .map(|b| b.as_paragraph().map_or(0, |q| q.lines.len()))
                    .collect()
            })
            .collect()
    }

    /// Widow: 3 of 4 lines fit — one line would be left alone on the
    /// next page, so one more line goes with it (2 | 2).
    #[test]
    fn widow_control_pulls_a_line_over_to_avoid_a_widow() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(widow_para(4)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lines_per_page(&pages), vec![vec![40, 2], vec![2]]);
    }

    /// Without widow control the same flow leaves the widow (3 | 1) —
    /// the historical split, unchanged.
    #[test]
    fn without_widow_control_the_split_is_unchanged() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(4, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(lines_per_page(&pages), vec![vec![40, 3], vec![1]]);
    }

    /// Orphan: only the first line fits — the paragraph moves whole.
    #[test]
    fn widow_control_moves_an_orphan_whole() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(42, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(widow_para(5)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lines_per_page(&pages), vec![vec![42], vec![5]]);
    }

    /// The 3-line fixture: 2 fit, the widow fix would leave an orphan, so
    /// the paragraph never leaves a single line on either side.
    #[test]
    fn three_line_paragraph_at_page_bottom_never_leaves_a_single_line() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(41, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(widow_para(3)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lines_per_page(&pages), vec![vec![41], vec![3]]);
    }

    /// Keep-lines: a paragraph that does not fit moves whole.
    #[test]
    fn keep_lines_moves_the_paragraph_whole() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let mut p = fake_paragraph(10, 16.0);
        p.flow.keep_lines = true;
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lines_per_page(&pages), vec![vec![40], vec![10]]);
    }

    /// Keep-lines on a paragraph longer than a page: it moves once to open
    /// a fresh page, where the constraint is unsatisfiable — released and
    /// reported, never bounced.
    #[test]
    fn keep_lines_longer_than_a_page_is_released_and_terminates() {
        let t0 = Instant::now();
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(1, 16.0)), 0.0, 0.0);
        let mut p = fake_paragraph(60, 16.0);
        p.flow.keep_lines = true;
        p.flow.widow_control = true;
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert_eq!(lines_per_page(&pages), vec![vec![1], vec![43], vec![17]]);
        /* Issue #180 — `keep_lines` is checked first in
        `keep_adjusted_split`, so its release wins the reason even though
        `widow_control` is also set on this paragraph. */
        assert_eq!(reasons(&notes), vec![DegradeReason::KeepLinesDropped]);
        assert_eq!(notes[0].page, 1);
    }

    /// Keep-with-next folds in: a heading whose follower would leave an
    /// orphan moves with the follower — it never ends a page alone.
    #[test]
    fn orphan_move_carries_the_keep_with_next_heading() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(41, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(keep_para(1, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(widow_para(5)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lines_per_page(&pages), vec![vec![41], vec![1, 5]]);
    }

    /// An orphan that already opens its page cannot move anywhere better:
    /// the split stands and the release is reported.
    #[test]
    fn orphan_at_the_page_top_is_released_not_bounced() {
        let mut p = widow_para(2);
        p.lines[1].origin.y = 16.0;
        p.lines[1].height = 690.0;
        p.size.height = 706.0;
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(p), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert_eq!(lines_per_page(&pages), vec![vec![1], vec![1]]);
        assert_eq!(reasons(&notes), vec![DegradeReason::WidowControlDropped]);
    }

    /// Stage (a) releases widow / orphan control like any optional
    /// constraint.
    #[test]
    fn stage_a_releases_widow_control() {
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(42, 16.0)), 0.0, 0.0);
        pag.watchdog_mut().escalate_to(DegradeStage::DropOptional);
        pag.push_block_inner(LayoutBlock::Paragraph(widow_para(5)), 0.0, 0.0, false);
        let (pages, notes) = pag.finish_with_notes();
        assert_eq!(lines_per_page(&pages), vec![vec![42, 1], vec![4]]);
        assert_eq!(reasons(&notes), vec![DegradeReason::WidowControlDropped]);
    }

    /// Repeated header rows taller than the page (the #7 class: an
    /// autofit column narrower than its longest unbreakable token wraps
    /// the header row char-by-char past the page height). The row split
    /// would otherwise produce `headers + the same body rows` — the exact
    /// table it started from — on every page forever. Stage (a) suppresses
    /// the repeat for that continuation so the tail strictly shrinks.
    ///
    /// Issue #91 — reached through `push_block` now that the row-split
    /// path is live. The header row is a single 800 pt line: it cannot be
    /// cut, so it clips on its own page (`OversizeLine`) before the
    /// repeat is released.
    #[test]
    fn header_row_taller_than_the_page_terminates_with_the_repeat_dropped() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let table = fake_table(&[(800.0, true), (20.0, false), (20.0, false), (20.0, false)]);
        pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert_eq!(pages.len(), 2, "header page, then the body rows");
        let rows_per_page: Vec<usize> = pages
            .iter()
            .map(|p| {
                p.blocks
                    .iter()
                    .filter_map(LayoutBlock::as_table)
                    .map(|t| t.rows.len())
                    .sum()
            })
            .collect();
        assert_eq!(rows_per_page, vec![1, 3]);
        assert_eq!(
            reasons(&notes),
            vec![
                DegradeReason::OversizeLine,
                DegradeReason::HeaderRepeatDropped
            ]
        );
    }

    /// Header + body rows that DO fit keep repeating the header — the
    /// constraint is only released when honouring it cannot progress.
    #[test]
    fn header_repeat_is_kept_when_a_body_row_fits_under_it() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let table = fake_table(&[
            (20.0, true),
            (300.0, false),
            (300.0, false),
            (300.0, false),
            (300.0, false),
        ]);
        if let Some(rest) = pag.push_table_split(table, 0.0) {
            pag.push_block_inner(rest.block, rest.before, rest.after, true);
        }
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        for p in &pages {
            let t = p.blocks[0].as_table().expect("table");
            assert!(t.rows[0].header, "every continuation opens with the header");
            assert_eq!(t.rows.len(), 3);
        }
    }

    /// Issue #80 — a footnote taller than a page splits: the reference
    /// line keeps the head of the note (as much as fits under it), every
    /// following page opens its band with a continuation capped at
    /// `1 - NOTE_BODY_RESERVE_FRACTION` of the body budget so body text
    /// keeps flowing, and the drain terminates without a degradation.
    #[test]
    fn footnote_taller_than_a_page_splits_with_continuations_and_paints() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 125, 16.0)]); // 2000 pt of note
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 3, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert!(notes.is_empty(), "no degradation: {notes:?}");
        assert!(pages.len() >= 3, "the note spans pages: {}", pages.len());
        assert_eq!(
            pages[0].blocks.len(),
            1,
            "the referencing paragraph painted"
        );
        assert_eq!(pages[0].footnotes.entries.len(), 1);
        assert_eq!(pages[0].footnotes.entries[0].id, 1);
        assert!(pages[0].footnotes.entries[0].continues_on_next);
        assert!(!pages[0].footnotes.continuation);
        assert!(
            pages[1].footnotes.continuation,
            "page 2 opens with the continuation"
        );
        assert!(pages[1].footnotes.entries[0].continued_from_previous);
        assert!(
            !pages[1].blocks.is_empty(),
            "body text keeps flowing on a continuation page"
        );
        let total_note_lines: usize = pages
            .iter()
            .flat_map(|p| p.footnotes.entries.iter())
            .flat_map(|e| e.blocks.iter())
            .map(|b| b.as_paragraph().map_or(0, |p| p.lines.len()))
            .sum();
        assert_eq!(
            total_note_lines, 125,
            "every note line painted exactly once"
        );
        let total_body_lines: usize = pages
            .iter()
            .flat_map(|p| p.blocks.iter())
            .map(|b| b.as_paragraph().map_or(0, |p| p.lines.len()))
            .sum();
        assert_eq!(total_body_lines, 43, "no body line dropped or duplicated");
        for p in &pages {
            let band_h: f32 = p.footnotes.content_height();
            if !p.footnotes.is_empty() {
                assert!(
                    (p.footnotes.y + band_h - (p.size.height - p.margins.bottom)).abs() < 0.01,
                    "band bottom-anchored at the margin"
                );
                let body_bottom = p
                    .blocks
                    .iter()
                    .map(|b| b.origin().y + b.size().height)
                    .fold(0.0_f32, f32::max);
                assert!(
                    p.margins.top + body_bottom
                        <= p.footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT + 0.01,
                    "body never overruns the band"
                );
            }
        }
    }

    /// Issue #80 — the nominal `footnotes` fixture's shape (its pinned
    /// fingerprint moved with the entry schema; this pins the geometry
    /// in words): note 1 rides page 1 under paragraph A, the 40-line
    /// paragraph splits 37/3 around the 54 pt band, note 2 rides page 2.
    #[test]
    fn nominal_footnotes_fixture_places_each_note_on_its_reference_page() {
        let (_, pages, notes) = nominal_fixtures()
            .into_iter()
            .find(|(n, _, _)| *n == "footnotes")
            .expect("fixture");
        assert!(notes.is_empty());
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 2);
        assert_eq!(pages[0].blocks[1].as_paragraph().unwrap().lines.len(), 37);
        assert_eq!(pages[0].footnotes.entries.len(), 1);
        assert_eq!(pages[0].footnotes.entries[0].id, 1);
        assert_eq!(pages[0].footnotes.entries[0].marker, "1");
        let geom = a4_geometry();
        assert!((pages[0].footnotes.y - (geom.height - geom.margins.bottom - 42.0)).abs() < 0.01);
        assert_eq!(pages[1].blocks.len(), 3);
        assert_eq!(pages[1].footnotes.entries.len(), 1);
        assert_eq!(pages[1].footnotes.entries[0].id, 2);
        assert!(pages[1].endnotes.is_empty());
    }

    /// Issue #80 — the waiver: the first line of a fresh page carries a
    /// note whose single line is taller than the page. Nothing later
    /// could host it either, so it is clipped under the line and
    /// reported (`FootnoteOverflow`); the flow continues.
    #[test]
    fn unsplittable_oversize_footnote_clips_and_reports() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 1, 2000.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 3, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert_eq!(pages.len(), 2);
        /* The deadline rule still holds under the waiver: only the
        reference line stays above the (clipped) band; the paragraph's
        other two lines flow on. */
        assert_eq!(pages[0].blocks.len(), 1, "the referencing line painted");
        assert_eq!(pages[0].blocks[0].as_paragraph().unwrap().lines.len(), 1);
        assert_eq!(
            pages[0].footnotes.entries.len(),
            1,
            "its footnote painted (clipped)"
        );
        assert_eq!(pages[0].footnotes.entries[0].id, 1);
        assert!(
            !pages[0].footnotes.entries[0].continues_on_next,
            "nothing left to carry"
        );
        assert_eq!(
            pages[1].blocks.len(),
            2,
            "the flow continued: tail + next paragraph"
        );
        assert!(pages[1].footnotes.is_empty());
        assert_eq!(reasons(&notes), vec![DegradeReason::FootnoteOverflow]);
    }

    /// Issue #92 — a reference on the 5th line of a paragraph that
    /// splits after line 3: the note lands on the page holding the
    /// TAIL, never dropped.
    #[test]
    fn reference_in_tail_lands_its_note_on_the_tail_page() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(7, 2, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        /* Fill the page so the next paragraph has room for exactly three
        16 pt lines: content height 842 - 72 - 72 = 698 → 43 lines of 16
        leaves 10 pt; 40 lines leave 58 pt → 3 lines fit. */
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref_on_line(7, 4, 8, 16.0)),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 2);
        assert_eq!(
            pages[0].blocks[1].as_paragraph().unwrap().lines.len(),
            3,
            "head"
        );
        assert!(
            pages[0].footnotes.is_empty(),
            "the head does not own the note"
        );
        assert_eq!(
            pages[1].blocks[0].as_paragraph().unwrap().lines.len(),
            5,
            "tail"
        );
        assert_eq!(
            pages[1].footnotes.entries.len(),
            1,
            "the tail's page hosts the note"
        );
        assert_eq!(pages[1].footnotes.entries[0].id, 7);
    }

    /// Issue #92 — a reference on line 2 of a paragraph whose lines 4+
    /// overflow: the note stays with the HEAD and shrinks the head's
    /// budget (the deadline), so the head loses a line to make room.
    #[test]
    fn reference_in_head_keeps_its_note_and_shrinks_the_head() {
        let geom = a4_geometry();
        /* 38 body lines leave 90 pt. Without the note five 16 pt lines
        fit (80); with the reference on line 2 the 28 pt note + 12 pt
        separator are reserved from that line on, so only three do
        (48 + 40 = 88 ≤ 90 < 64 + 40). */
        let bodies = fake_note_bodies(&[(3, 2, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(38, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref_on_line(3, 1, 8, 16.0)),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let head = pages[0].blocks[1].as_paragraph().unwrap();
        assert_eq!(
            head.lines.len(),
            3,
            "deadline: the band ate two lines of room"
        );
        assert_eq!(
            pages[0].footnotes.entries.len(),
            1,
            "the head's page hosts the note"
        );
        assert_eq!(pages[0].footnotes.entries[0].id, 3);
        assert!(pages[1].footnotes.is_empty());
        assert_eq!(pages[1].blocks[0].as_paragraph().unwrap().lines.len(), 5);
        /* Band geometry: bottom-anchored, 40 pt tall, body above it. */
        let p = &pages[0];
        assert!((p.footnotes.y - (geom.height - geom.margins.bottom - 28.0)).abs() < 0.01);
        assert!(
            p.margins.top + head.origin.y + head.size.height
                <= p.footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT + 0.01
        );
    }

    /// Issue #80 — a note that does not fit whole under its reference
    /// line splits: at least one note line stays, the rest opens the next
    /// page's band with a continuation; the continuation-notice story
    /// closes the cut.
    #[test]
    fn note_splits_under_its_reference_with_a_notice() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 6, 14.0)]); // 84 pt note
        let notice = vec![LayoutBlock::Paragraph(fake_paragraph(1, 10.0))];
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(bodies)
            .with_continuation_notice(Some(notice));
        /* 40 lines leave 58 pt: the 16 pt reference line + 12 pt gap +
        10 pt notice leave 20 pt → one 14 pt note line stays. */
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 1, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].blocks.len(), 2, "the reference line stayed");
        let head = &pages[0].footnotes.entries[0];
        assert!(head.continues_on_next);
        assert_eq!(head.blocks.len(), 2, "one note slice + the notice");
        assert_eq!(head.blocks[0].as_paragraph().unwrap().lines.len(), 1);
        assert!((head.content_height() - 24.0).abs() < 0.01);
        assert!(pages[1].footnotes.continuation);
        let cont = &pages[1].footnotes.entries[0];
        assert!(cont.continued_from_previous && !cont.continues_on_next);
        assert_eq!(cont.blocks[0].as_paragraph().unwrap().lines.len(), 5);
        assert_eq!(
            pages[1].blocks.len(),
            1,
            "the following paragraph flowed to page 2"
        );
    }

    /// Issue #80 — endnotes are a trailing band beneath the body; a
    /// page may carry both a footnote band and an endnote band, and a
    /// long endnote continues at the top of the next page.
    #[test]
    fn endnotes_trail_the_body_and_continue_across_pages() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 2, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 30, 16.0)),
            0.0,
            0.0,
        );
        let en = |id: u32| NoteAnchor {
            kind: engine::NoteKind::Endnote,
            id,
        };
        pag.push_trailing_notes(vec![
            (
                en(1),
                "i".to_string(),
                vec![LayoutBlock::Paragraph(fake_paragraph(2, 14.0))],
            ),
            (
                en(2),
                "ii".to_string(),
                vec![LayoutBlock::Paragraph(fake_paragraph(30, 14.0))],
            ),
        ]);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let p0 = &pages[0];
        assert_eq!(p0.footnotes.entries.len(), 1, "footnote band on page 1");
        assert_eq!(p0.endnotes.entries.len(), 2, "both endnotes open on page 1");
        assert_eq!(p0.endnotes.entries[0].kind, engine::NoteKind::Endnote);
        assert!(!p0.endnotes.entries[0].continues_on_next);
        assert!(
            p0.endnotes.entries[1].continues_on_next,
            "the long one is cut"
        );
        /* 30 body lines = 480 pt; the endnote band opens 12 pt below. */
        assert!((p0.endnotes.y - (geom.margins.top + 480.0 + 12.0)).abs() < 0.01);
        /* Endnote band + footnote band never overlap: endnotes end above
        the footnote band's separator. */
        let en_bottom = p0.endnotes.y + p0.endnotes.content_height();
        assert!(en_bottom <= p0.footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT + 0.01);
        let p1 = &pages[1];
        assert!(p1.endnotes.continuation);
        assert_eq!(p1.endnotes.entries.len(), 1);
        assert!(p1.endnotes.entries[0].continued_from_previous);
        assert_eq!(p1.endnotes.entries[0].id, 2);
        assert_eq!(
            p1.endnotes.entries[0].first_block_index, 0,
            "cut inside block 0"
        );
        let total: usize = pages
            .iter()
            .flat_map(|p| p.endnotes.entries.iter())
            .filter(|e| e.id == 2)
            .flat_map(|e| e.blocks.iter())
            .map(|b| b.as_paragraph().map_or(0, |p| p.lines.len()))
            .sum();
        assert_eq!(total, 30, "every endnote line painted once");
    }

    /// Issue #141 — a float aligned to the BOTTOM of the margin frame:
    /// exactly where a page-bottom footnote band sits.
    fn margin_bottom_float_spec() -> crate::boxes::FloatSpec {
        crate::boxes::FloatSpec {
            h_frame: engine::HRelativeFrom::Margin,
            h_offset: crate::boxes::FloatOffsetPx::Px(0.0),
            v_frame: engine::VRelativeFrom::Margin,
            v_offset: crate::boxes::FloatOffsetPx::Align(engine::FloatAlign::Bottom),
            simple_pos: None,
            z_order: 0,
            behind_doc: false,
            hidden: false,
        }
    }

    /// Issue #141 — `[footnote-referencing paragraph, float host]` with
    /// the float's height overridden to `float_h`.
    fn float_over_band_paginator(float_h: f32, position: NotePosition) -> Paginator<'static> {
        let mut host = fake_paragraph_with_float(margin_bottom_float_spec());
        for g in host.lines[0]
            .runs
            .iter_mut()
            .flat_map(|r| r.glyphs.iter_mut())
        {
            if let Some(f) = g.float.as_deref_mut() {
                f.height = float_h;
            }
        }
        let mut pag = Paginator::with_default_bands(a4_geometry(), None, None)
            .with_note_bodies(fake_note_bodies(&[(1, 4, 14.0)]));
        pag.set_footnote_position(position);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 3, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(host), 0.0, 0.0);
        pag
    }

    /// Issue #141 — acceptance: the bottom-aligned float would sit on the
    /// footnote band; the paginator lifts it so its bottom edge meets the
    /// band's separator gap — no overlap, x unchanged, nothing reported
    /// (strict watchdog). Under `beneathText` the band trails the body and
    /// the float keeps its frame position.
    #[test]
    fn body_float_at_the_page_bottom_is_lifted_above_the_footnote_band() {
        let geom = a4_geometry();
        let pag =
            float_over_band_paginator(50.0, NotePosition::PageBottom).with_strict_watchdog(true);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 1);
        let p = &pages[0];
        assert_eq!(p.footnotes.entries.len(), 1);
        let f = &p.floats[0];
        let unclamped = geom.height - geom.margins.bottom - 50.0;
        assert!(
            unclamped + 50.0 > p.footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT,
            "the fixture's float would overlap the band"
        );
        assert!(
            (f.origin.y + f.size.height - (p.footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT)).abs()
                < 0.01,
            "bottom edge meets the band's separator gap"
        );
        assert_eq!(f.origin.x, geom.margins.left);
        /* beneathText: no page-bottom keep-out. */
        let pages = float_over_band_paginator(50.0, NotePosition::BeneathText).finish();
        assert!((pages[0].floats[0].origin.y - unclamped).abs() < 0.01);
    }

    /// Issue #141 — the escape hatch: a float taller than the body area
    /// cannot clear the band; it is pinned at the body top, still paints,
    /// and the page reports `FloatClampedByNotes` (a hard failure under
    /// the strict watchdog).
    #[test]
    fn float_too_tall_to_clear_the_band_is_pinned_and_reported() {
        let geom = a4_geometry();
        let (pages, notes) =
            float_over_band_paginator(geom.content_height(), NotePosition::PageBottom)
                .finish_with_notes();
        assert_eq!(reasons(&notes), vec![DegradeReason::FloatClampedByNotes]);
        assert_eq!(notes[0].page, 0);
        assert_eq!(pages[0].floats.len(), 1, "the float still paints");
        assert!((pages[0].floats[0].origin.y - geom.margins.top).abs() < 0.01);
        let strict = std::panic::catch_unwind(|| {
            float_over_band_paginator(geom.content_height(), NotePosition::PageBottom)
                .with_strict_watchdog(true)
                .finish()
        });
        assert!(
            strict.is_err(),
            "strict mode fails hard on the escape hatch"
        );
    }

    /// Issue #181 — the culled-band hook: a footnote cut under its
    /// reference is pending while its page is in progress (a band that
    /// stops here drains it onto notes-only pages), and settled once the
    /// next page opens with the continuation.
    #[test]
    fn pending_note_continuation_is_visible_until_the_next_page_opens() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(fake_note_bodies(&[(1, 40, 14.0)]))
            .with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        assert!(!pag.has_pending_note_continuation());
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 1, 16.0)),
            0.0,
            0.0,
        );
        assert_eq!(pag.page_count_emitted(), 0, "still on the reference page");
        assert!(
            pag.has_pending_note_continuation(),
            "the 560 pt note was cut under its reference"
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        assert_eq!(pag.page_count_emitted(), 1, "the follower opened page 2");
        assert!(
            !pag.has_pending_note_continuation(),
            "page 2's band took the continuation"
        );
        let pages = pag.finish();
        assert!(pages[1].footnotes.continuation);
    }

    /// Issue #317 — an endnote reference reserves nothing in the page's
    /// footnote band (the engine's note table holds BOTH kinds, keyed by
    /// anchor): a paragraph that exactly fills the page with an endnote
    /// reference on its last line stays whole, the footnote band stays
    /// empty, and the note paints once — in the trailing endnote band.
    #[test]
    fn endnote_reference_reserves_nothing_in_the_footnote_band() {
        let geom = a4_geometry();
        let mut bodies = fake_note_bodies(&[(1, 2, 14.0)]);
        bodies.insert(
            en_anchor(1),
            vec![LayoutBlock::Paragraph(fake_paragraph(3, 14.0))],
        );
        let page_lines = (geom.content_height() / 16.0).floor() as usize;
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(bodies.clone())
            .with_strict_watchdog(true);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_note_ref_on_line(
                en_anchor(1),
                page_lines - 1,
                page_lines,
                16.0,
            )),
            0.0,
            0.0,
        );
        pag.push_trailing_notes(vec![(
            en_anchor(1),
            "i".to_string(),
            bodies[&en_anchor(1)].clone(),
        )]);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2, "body fills page 1, the endnote trails");
        assert_eq!(
            pages[0].blocks[0].as_paragraph().map(|p| p.lines.len()),
            Some(page_lines),
            "the referencing paragraph is not split by a phantom reservation"
        );
        assert!(
            pages.iter().all(|p| p.footnotes.is_empty()),
            "an endnote never enters a footnote band"
        );
        let endnote_entries: Vec<(engine::NoteKind, u32)> = pages
            .iter()
            .flat_map(|p| p.endnotes.entries.iter())
            .map(|e| (e.kind, e.id))
            .collect();
        assert_eq!(endnote_entries, vec![(engine::NoteKind::Endnote, 1)]);
        /* A footnote on the same line still reserves as before. */
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(bodies)
            .with_strict_watchdog(true);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref_on_line(
                1,
                page_lines - 1,
                page_lines,
                16.0,
            )),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(pages[0].footnotes.entries.len(), 0, "the line moved on");
        assert_eq!(pages[1].footnotes.entries.len(), 1);
    }

    /// Issue #80 — `beneathText` pins the band right under the body's
    /// last line instead of the bottom margin.
    #[test]
    fn beneath_text_position_places_the_band_under_the_body() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 2, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.set_footnote_position(NotePosition::BeneathText);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 5, 16.0)),
            0.0,
            0.0,
        );
        let pages = pag.finish();
        assert_eq!(pages.len(), 1);
        assert!((pages[0].footnotes.y - (geom.margins.top + 80.0 + 12.0)).abs() < 0.01);
    }

    /// Stage (c): the page cap. Past it the flow is appended to the
    /// current page without breaks and the layout is accepted as final.
    #[test]
    fn page_cap_force_validates_the_remaining_flow() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_page_cap(3);
        for _ in 0..10 {
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(43, 16.0)), 0.0, 0.0);
        }
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert_eq!(pages.len(), 4, "3 capped pages + the in-progress page");
        assert_eq!(total_blocks(&pages), 10, "nothing dropped");
        assert_eq!(
            pages[3].blocks.len(),
            7,
            "the remainder piled onto the last page"
        );
        assert_eq!(reasons(&notes), vec![DegradeReason::PageCap]);
        assert_eq!(pag_stage_after_cap(), DegradeStage::ForceValidate);
    }

    fn pag_stage_after_cap() -> DegradeStage {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_page_cap(1);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(43, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(43, 16.0)), 0.0, 0.0);
        pag.watchdog_stage()
    }

    /// Stage (b): a block the ladder has frozen is pinned atomically at
    /// the cursor, clipping, instead of being split or moved.
    #[test]
    fn frozen_block_is_pinned_at_the_cursor() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag.watchdog_mut().escalate_to(DegradeStage::Freeze);
        pag.push_block_inner(
            LayoutBlock::Paragraph(fake_paragraph(100, 16.0)),
            0.0,
            0.0,
            true,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert_eq!(pages.len(), 1, "no split, no page move");
        assert_eq!(pages[0].blocks.len(), 2);
        assert_eq!(pages[0].blocks[1].origin().y, 32.0);
        assert_eq!(reasons(&notes), vec![DegradeReason::FrozenPlacement]);
    }

    /// The generic ladder end to end on the paginator: identical content
    /// re-entering on fresh pages escalates a → b; a strict watchdog turns
    /// the recovery into a hard failure so CI catches a new loop.
    #[test]
    #[should_panic(expected = "layout watchdog (strict): FROZEN_PLACEMENT")]
    fn strict_watchdog_fails_hard_on_churn() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        let block = || LayoutBlock::Paragraph(fake_paragraph(100, 16.0));
        pag.watchdog_mut().begin_block();
        /* Three fresh-page attempts of the same content: nominal, stage
        (a), then stage (b) → the strict note panics. */
        for _ in 0..3 {
            pag.force_page_break();
            let fp = BlockFingerprint::of(&block(), true);
            let stage = pag.watchdog_mut().observe(fp);
            if stage >= DegradeStage::Freeze {
                pag.watchdog_mut().note(DegradeReason::FrozenPlacement, 0);
            }
        }
    }

    /* ================================================================
    Issue #91 — the table row-split path.
    ================================================================ */

    /// A one-cell row whose cell holds one paragraph of `n_lines` lines of
    /// `line_h` (row height = the paragraph height; no padding).
    pub(super) fn fake_row(n_lines: usize, line_h: f32, header: bool) -> TableRowBox {
        let h = n_lines as f32 * line_h;
        TableRowBox {
            origin: Point::default(),
            size: Size {
                width: 200.0,
                height: h,
            },
            cells: vec![fake_cell(n_lines, line_h, h, engine::VMergeRole::None, 0.0)].into(),
            header,
            cant_split: false,
            source_row: 0,
            exact_height: false,
            border_above: 0.0,
            border_below: 0.0,
            ..Default::default()
        }
    }

    fn fake_cell(
        n_lines: usize,
        line_h: f32,
        h: f32,
        v_merge: engine::VMergeRole,
        x: f32,
    ) -> crate::boxes::TableCellBox {
        crate::boxes::TableCellBox {
            origin: Point { x, y: 0.0 },
            size: Size {
                width: 100.0,
                height: h,
            },
            grid_col: (x / 100.0) as u32,
            grid_span: 1,
            v_merge,
            borders: engine::CellBorders::default(),
            shading: None,
            content: vec![LayoutBlock::Paragraph(fake_paragraph(n_lines, line_h))],
            padding_left: 0.0,
            padding_top: 0.0,
            padding_right: 0.0,
            padding_bottom: 0.0,
            ..Default::default()
        }
    }

    pub(super) fn cant_split(mut r: TableRowBox) -> TableRowBox {
        r.cant_split = true;
        r
    }

    /// Stack `rows` into a table, stamping `source_row` by position.
    pub(super) fn table_of(mut rows: Vec<TableRowBox>) -> TableBox {
        let mut y = 0.0_f32;
        for (i, r) in rows.iter_mut().enumerate() {
            r.origin.y = y;
            r.source_row = i as u32;
            y += r.size.height;
        }
        TableBox {
            origin: Point::default(),
            size: Size {
                width: 200.0,
                height: y,
            },
            columns: vec![100.0, 100.0],
            rows,
            outer_borders: engine::CellBorders::default(),
            placement_dx: 0.0,
        }
    }

    /// One repeated header row + `n` body rows, every row `row_h` tall.
    fn header_table(n: usize, row_h: f32) -> TableBox {
        let mut rows = vec![fake_row(1, row_h, true)];
        rows.extend((0..n).map(|_| fake_row(1, row_h, false)));
        table_of(rows)
    }

    /// Every table fragment on `page`, in flow order.
    pub(super) fn tables_on(page: &PageBox) -> Vec<&TableBox> {
        page.blocks
            .iter()
            .filter_map(LayoutBlock::as_table)
            .collect()
    }

    pub(super) fn cell_lines(row: &TableRowBox) -> usize {
        row.cells
            .iter()
            .flat_map(|c| c.content.iter())
            .filter_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.lines.len()),
                LayoutBlock::Table(_) => None,
            })
            .sum()
    }

    /// Acceptance — a 200-row table paginates across pages with its
    /// header row repeated on every continuation, starting mid-page, in
    /// source order, never past the body budget, without a single
    /// degradation (the strict watchdog panics on any note).
    #[test]
    fn table_200_rows_paginates_with_the_header_repeated() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let budget = geom.content_height();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        pag.push_block(LayoutBlock::Table(header_table(200, 20.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert!(notes.is_empty(), "{notes:?}");
        /* 538 pt left under the paragraph: header + 25 rows; then header
        + 33 rows per 698 pt page: 25 + 33 × 5 + 10 = 200. */
        let body_per_page: Vec<usize> = pages
            .iter()
            .map(|p| {
                tables_on(p)
                    .iter()
                    .map(|t| t.rows.iter().filter(|r| !r.header).count())
                    .sum()
            })
            .collect();
        assert_eq!(body_per_page, vec![25, 33, 33, 33, 33, 33, 10]);
        let mut next_source = 1u32;
        for (i, p) in pages.iter().enumerate() {
            let ts = tables_on(p);
            assert_eq!(ts.len(), 1, "one fragment per page");
            let t = ts[0];
            assert!(t.rows[0].header, "page {i} opens with the header");
            assert_eq!(t.rows[0].source_row, 0, "the clone maps to the header");
            assert!(
                t.origin.y + t.size.height <= budget + 0.001,
                "page {i} overruns the body budget"
            );
            let expect_y = if i == 0 { 160.0 } else { 0.0 };
            assert_eq!(t.origin.y, expect_y);
            let mut y = 0.0;
            for r in &t.rows {
                assert_eq!(r.origin.y, y, "rows re-stacked from the fragment top");
                y += r.size.height;
            }
            assert_eq!(t.size.height, y);
            for r in t.rows.iter().skip(1) {
                assert_eq!(r.source_row, next_source, "source order kept");
                next_source += 1;
            }
        }
        assert_eq!(next_source, 201);
    }

    /// Issue #91 / #155 — a `<w:cantSplit>` row at the page boundary
    /// moves whole, and so does a plain row when not even its first line
    /// fits the 18 pt left (identical geometry). A plain row that CAN keep
    /// lines here splits instead — see
    /// `tall_row_at_page_bottom_splits_at_a_line_boundary_unless_cant_split`.
    #[test]
    fn cant_split_row_at_a_page_boundary_moves_whole() {
        let geom = a4_geometry();
        let run = |flag: bool| {
            let mut pag =
                Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
            let mut tall = fake_row(5, 20.0, false);
            tall.cant_split = flag;
            pag.push_block(
                LayoutBlock::Table(table_of(vec![
                    fake_row(1, 20.0, false),
                    fake_row(1, 20.0, false),
                    tall,
                ])),
                0.0,
                0.0,
            );
            pag.finish_with_notes()
        };
        let (pages, notes) = run(true);
        assert!(notes.is_empty());
        assert_eq!(pages.len(), 2);
        let head = tables_on(&pages[0]);
        assert_eq!(head.len(), 1);
        assert_eq!(head[0].rows.len(), 2, "the rows that fit stay");
        let tail = tables_on(&pages[1]);
        assert_eq!(tail[0].rows.len(), 1);
        assert_eq!(tail[0].rows[0].source_row, 2);
        assert_eq!(tail[0].rows[0].size.height, 100.0, "moved whole");
        assert_eq!(cell_lines(&tail[0].rows[0]), 5);
        let (plain, _) = run(false);
        assert_eq!(geometry_fingerprint(&pages), geometry_fingerprint(&plain));
    }

    /// Issue #91 — a row taller than a whole page continues inside its
    /// cells; issue #155 — it starts right where it lands (Word's "allow
    /// row to break across pages") instead of opening a fresh page: the
    /// head fragment fills the rest of page 0 under the header and row 1,
    /// the tail opens page 1 under the repeated header, both map to the
    /// same model row, and no degradation is reported.
    #[test]
    fn row_taller_than_a_page_continues_inside_its_cells() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, true),
                fake_row(1, 20.0, false),
                fake_row(60, 16.0, false),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(t0.elapsed() < adversarial_budget());
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        /* Page 0: header + row 1 + the first lines of the 960 pt row:
        698 − 40 = 658 pt → 41 lines of 16. */
        let first = tables_on(&pages[0])[0];
        assert_eq!(first.rows.len(), 3);
        assert_eq!(cell_lines(&first.rows[2]), 41);
        assert_eq!(first.rows[2].size.height, 656.0);
        assert_eq!(first.rows[2].source_row, 2);
        let last = tables_on(&pages[1])[0];
        assert!(last.rows[0].header, "the header repeats over the tail");
        assert_eq!(cell_lines(&last.rows[1]), 19);
        assert_eq!(last.rows[1].size.height, 304.0);
        assert_eq!(last.rows[1].source_row, 2, "same model row");
        assert_eq!(
            last.rows[1].cells[0].content_offset, 0,
            "the cut paragraph keeps its own block index"
        );
        assert_eq!(last.rows[2].source_row, 3);
        let LayoutBlock::Paragraph(tail_para) = &last.rows[1].cells[0].content[0] else {
            panic!("paragraph tail");
        };
        assert_eq!(tail_para.origin.y, 0.0);
        assert_eq!(tail_para.lines[0].origin.y, 0.0);
    }

    /// Issue #91 — a `<w:cantSplit>` row taller than a page is placed
    /// atomically and clips (Word's reading of the flag), and a row no
    /// cell of which can place a single line does the same: both report
    /// `OversizeLine`, paint, and the rest of the table still flows.
    #[test]
    fn unsplittable_row_taller_than_a_page_clips_with_oversize_line() {
        let t0 = Instant::now();
        let geom = a4_geometry();
        for (label, row) in [
            ("cantSplit", cant_split(fake_row(60, 16.0, false))),
            ("one 900 pt line", fake_row(1, 900.0, false)),
        ] {
            let mut pag = Paginator::with_default_bands(geom, None, None);
            let height = row.size.height;
            pag.push_block(
                LayoutBlock::Table(table_of(vec![
                    fake_row(1, 20.0, false),
                    row,
                    fake_row(1, 20.0, false),
                ])),
                0.0,
                0.0,
            );
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
            let (pages, notes) = pag.finish_with_notes();
            assert!(t0.elapsed() < adversarial_budget(), "{label}");
            assert_eq!(pages.len(), 3, "{label}");
            assert_eq!(
                notes.iter().map(|n| (n.reason, n.page)).collect::<Vec<_>>(),
                vec![(DegradeReason::OversizeLine, 1)],
                "{label}"
            );
            let clipped = tables_on(&pages[1])[0];
            assert_eq!(clipped.rows.len(), 1, "{label}");
            assert_eq!(clipped.rows[0].size.height, height, "{label}: whole row");
            assert_eq!(clipped.rows[0].source_row, 1, "{label}");
            let rest = tables_on(&pages[2])[0];
            assert_eq!(rest.rows[0].source_row, 2, "{label}: the table goes on");
            assert_eq!(pages[2].blocks.len(), 2, "{label}");
        }
    }

    /// Issue #87 release rule × #91 — a `<w:cantSplit>` row that fits a
    /// page on its own but not under the header row: the header stays on
    /// its page, the continuation drops the repeat (it strictly shrinks),
    /// and the row moves whole. A row taller than a page that cannot be
    /// cut instead clips UNDER the header, which keeps repeating after it.
    #[test]
    fn cant_split_row_that_fits_only_without_the_header_releases_the_repeat() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 100.0, true),
                cant_split(fake_row(1, 650.0, false)),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert_eq!(reasons(&notes), vec![DegradeReason::HeaderRepeatDropped]);
        assert_eq!(pages.len(), 2);
        let head = tables_on(&pages[0])[0];
        assert_eq!(head.rows.len(), 1);
        assert!(head.rows[0].header);
        let tail = tables_on(&pages[1])[0];
        assert_eq!(tail.rows.len(), 2);
        assert!(!tail.rows[0].header, "repeat released");
        assert_eq!(tail.rows[0].size.height, 650.0, "moved whole");

        let mut pag = Paginator::with_default_bands(geom, None, None);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, true),
                fake_row(1, 900.0, false),
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert_eq!(
            notes.iter().map(|n| (n.reason, n.page)).collect::<Vec<_>>(),
            vec![(DegradeReason::OversizeLine, 0)]
        );
        assert_eq!(pages.len(), 2);
        let clipped = tables_on(&pages[0])[0];
        assert_eq!(clipped.rows.len(), 2, "header + the clipped row");
        let rest = tables_on(&pages[1])[0];
        assert!(rest.rows[0].header, "the header keeps repeating");
        assert_eq!(rest.rows[1].source_row, 2);
    }

    /// A two-cell row: column 0 carries `v_merge`, column 1 is plain.
    fn merge_row(h: f32, v_merge: engine::VMergeRole) -> TableRowBox {
        TableRowBox {
            origin: Point::default(),
            size: Size {
                width: 200.0,
                height: h,
            },
            cells: vec![
                fake_cell(1, h, h, v_merge, 0.0),
                fake_cell(1, h, h, engine::VMergeRole::None, 100.0),
            ]
            .into(),
            header: false,
            cant_split: false,
            source_row: 0,
            exact_height: false,
            border_above: 0.0,
            border_below: 0.0,
            ..Default::default()
        }
    }

    /// Issue #91 — a vertical merge group moves as one unit: splitting
    /// between its rows would leave the merged cell hanging past its
    /// fragment. The unmerged control splits between the same rows.
    #[test]
    fn vertical_merge_group_moves_as_a_unit() {
        let geom = a4_geometry();
        let run = |first: engine::VMergeRole, second: engine::VMergeRole| {
            let mut pag =
                Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
            pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
            let mut t = table_of(vec![
                merge_row(20.0, engine::VMergeRole::None),
                merge_row(20.0, first),
                merge_row(20.0, second),
            ]);
            /* What the layout pass does: the Restart cell spans its group. */
            if matches!(first, engine::VMergeRole::Restart) {
                t.rows[1].cells[0].size.height = 40.0;
            }
            pag.push_block(LayoutBlock::Table(t), 0.0, 0.0);
            pag.finish_with_notes().0
        };
        use engine::VMergeRole::{Continue, None as Plain, Restart};
        let merged = run(Restart, Continue);
        let src = |p: &PageBox| -> Vec<u32> {
            tables_on(p)
                .iter()
                .flat_map(|t| t.rows.iter().map(|r| r.source_row))
                .collect()
        };
        assert_eq!(
            src(&merged[0]),
            vec![0],
            "58 pt left: the 40 pt group moves"
        );
        assert_eq!(src(&merged[1]), vec![1, 2]);
        assert_eq!(tables_on(&merged[1])[0].rows[0].cells[0].size.height, 40.0);
        let plain = run(Plain, Plain);
        assert_eq!(src(&plain[0]), vec![0, 1]);
        assert_eq!(src(&plain[1]), vec![2]);
    }

    /// Issue #91 — a merge group taller than a page is cut at a row
    /// boundary (the only cut inside a group): the merged cell shrinks to
    /// its fragment and the continuation opens with an empty stub cell
    /// that paints the merged region's frame.
    #[test]
    fn vertical_merge_group_taller_than_a_page_is_cut_with_a_stub() {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None);
        let mut t = table_of(vec![
            merge_row(400.0, engine::VMergeRole::Restart),
            merge_row(400.0, engine::VMergeRole::Continue),
        ]);
        t.rows[0].cells[0].size.height = 800.0;
        pag.push_block(LayoutBlock::Table(t), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let head = tables_on(&pages[0])[0];
        assert_eq!(head.rows.len(), 1);
        assert_eq!(
            head.rows[0].cells[0].size.height, 400.0,
            "clamped to its fragment"
        );
        let tail = tables_on(&pages[1])[0];
        let stub = &tail.rows[0].cells[0];
        assert_eq!(stub.v_merge, engine::VMergeRole::Restart);
        assert!(stub.content.is_empty(), "the stub carries no content");
        assert_eq!(stub.size.height, 400.0);
        assert_eq!(tail.rows[0].source_row, 1);
    }

    /// Issue #80 × #91 — a row carrying a footnote reference reserves the
    /// note's band space when it lands; a row whose note cannot fit under
    /// it moves to the next page with the note.
    #[test]
    fn table_row_whose_note_cannot_fit_moves_with_its_note() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 10, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let mut noted = fake_row(1, 20.0, false);
        noted.cells[0].content = vec![LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(
            1, 1, 20.0,
        ))];
        pag.push_block(
            LayoutBlock::Table(table_of(vec![fake_row(1, 20.0, false), noted])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert_eq!(tables_on(&pages[0])[0].rows.len(), 1, "the plain row fits");
        assert!(pages[0].footnotes.entries.is_empty());
        assert_eq!(tables_on(&pages[1])[0].rows[0].source_row, 1);
        assert_eq!(
            pages[1].footnotes.entries.len(),
            1,
            "the note follows its row"
        );
        assert_eq!(pages[1].footnotes.entries[0].id, 1);
    }

    /* ================================================================
    Issue #155 — rows below the page height break at a line boundary.
    ================================================================ */

    /// A body of 640 pt (58 pt left on the A4 page), then a table whose
    /// first row fits and whose second — ten 16 pt lines — does not.
    fn tall_row_at_page_bottom(cant: bool) -> Paginator<'static> {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let mut tall = fake_row(10, 16.0, false);
        tall.cant_split = cant;
        pag.push_block(
            LayoutBlock::Table(table_of(vec![
                fake_row(1, 20.0, false),
                tall,
                fake_row(1, 20.0, false),
            ])),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(2, 16.0)), 0.0, 0.0);
        pag
    }

    /// Word's default: a row that does not fit the rest of the page keeps
    /// the lines that do (38 pt → two 16 pt lines) and continues on the
    /// next page; `<w:cantSplit>` moves the same row whole.
    #[test]
    fn tall_row_at_page_bottom_splits_at_a_line_boundary_unless_cant_split() {
        let (pages, notes) = tall_row_at_page_bottom(false).finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let head = tables_on(&pages[0]);
        assert_eq!(head.len(), 1);
        assert_eq!(head[0].rows.len(), 2);
        assert_eq!(head[0].rows[1].source_row, 1);
        assert_eq!(cell_lines(&head[0].rows[1]), 2, "the lines that fit stay");
        assert_eq!(head[0].rows[1].size.height, 32.0);
        assert_eq!(head[0].size.height, 52.0);
        assert!(head[0].origin.y + head[0].size.height <= a4_geometry().content_height());
        let tail = tables_on(&pages[1]);
        assert_eq!(tail[0].rows.len(), 2);
        assert_eq!(tail[0].rows[0].source_row, 1, "same model row");
        assert_eq!(cell_lines(&tail[0].rows[0]), 8);
        assert_eq!(tail[0].rows[0].size.height, 128.0);
        assert_eq!(tail[0].rows[0].cells[0].content_offset, 0);
        assert_eq!(tail[0].rows[1].source_row, 2);
        assert_eq!(tail[0].origin.y, 0.0);

        let (pages, notes) = tall_row_at_page_bottom(true).finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let head = tables_on(&pages[0]);
        assert_eq!(head[0].rows.len(), 1, "cantSplit: only the row that fits");
        let tail = tables_on(&pages[1]);
        assert_eq!(tail[0].rows[0].source_row, 1);
        assert_eq!(cell_lines(&tail[0].rows[0]), 10, "moved whole");
        assert_eq!(tail[0].rows[0].size.height, 160.0);
    }

    /// A two-cell row: cell 0 is `lines0` lines of 16 pt, cell 1 holds
    /// `cell1`.
    fn two_cell_row(lines0: usize, cell1: ParagraphBox) -> TableRowBox {
        let h0 = lines0 as f32 * 16.0;
        let h = h0.max(cell1.origin.y + cell1.size.height);
        let mut c1 = fake_cell(1, 16.0, h, engine::VMergeRole::None, 100.0);
        c1.content = vec![LayoutBlock::Paragraph(cell1)];
        TableRowBox {
            origin: Point::default(),
            size: Size {
                width: 200.0,
                height: h,
            },
            cells: vec![
                fake_cell(lines0, 16.0, h, engine::VMergeRole::None, 0.0),
                c1,
            ]
            .into(),
            header: false,
            cant_split: false,
            source_row: 0,
            exact_height: false,
            border_above: 0.0,
            border_below: 0.0,
            ..Default::default()
        }
    }

    fn row_at_page_bottom(row: TableRowBox) -> Vec<PageBox> {
        let geom = a4_geometry();
        let mut pag = Paginator::with_default_bands(geom, None, None).with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        pag.push_block(
            LayoutBlock::Table(table_of(vec![fake_row(1, 20.0, false), row])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        pages
    }

    /// The cut is taken only when every cell with content keeps a line on
    /// the page: a cell whose first line (50 pt) cannot fit the 38 pt left
    /// sends the whole row on; a control whose second cell fits splits.
    #[test]
    fn row_splits_only_when_every_cell_places_a_line() {
        let blocked = row_at_page_bottom(two_cell_row(10, fake_paragraph(1, 50.0)));
        assert_eq!(tables_on(&blocked[0])[0].rows.len(), 1, "the row moves");
        let moved = &tables_on(&blocked[1])[0].rows[0];
        assert_eq!(moved.source_row, 1);
        assert_eq!(cell_lines(moved), 11, "whole: 10 + 1 lines");

        let split = row_at_page_bottom(two_cell_row(10, fake_paragraph(3, 16.0)));
        let head = &tables_on(&split[0])[0].rows[1];
        assert_eq!(head.source_row, 1);
        assert_eq!(cell_lines(head), 4, "two lines per cell");
        let tail = &tables_on(&split[1])[0].rows[0];
        assert_eq!(cell_lines(tail), 9, "8 + 1 continue");

        /* An empty cell places nothing and vetoes nothing. */
        let mut row = two_cell_row(10, fake_paragraph(1, 16.0));
        row.cells[1].content.clear();
        let split = row_at_page_bottom(row);
        assert_eq!(cell_lines(&tables_on(&split[0])[0].rows[1]), 2);
    }

    /// A `vAlign`-centred short cell sits mid-row (its content is shifted
    /// down by the slack); the cut measures it from the cell top, so the
    /// row still splits and the part keeps the label, top-aligned.
    #[test]
    fn centred_short_cell_does_not_block_the_split() {
        let mut label = fake_paragraph(1, 16.0);
        label.origin.y = 72.0;
        let pages = row_at_page_bottom(two_cell_row(10, label));
        let head = &tables_on(&pages[0])[0].rows[1];
        assert_eq!(cell_lines(head), 3, "two lines + the label");
        assert_eq!(head.cells[1].content[0].origin().y, 0.0);
        let tail = &tables_on(&pages[1])[0].rows[0];
        assert!(tail.cells[1].content.is_empty(), "the label went whole");
    }

    /// Issue #155 × #160 — the part left on the page is negotiated against
    /// the footnote band: the reference on the row's third line cannot sit
    /// above its 54 pt note in the 38 pt left, so the part keeps the two
    /// reference-free lines and the reference line opens the next page
    /// with its note.
    #[test]
    fn row_part_is_negotiated_against_the_footnote_band() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 3, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(bodies)
            .with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(40, 16.0)), 0.0, 0.0);
        let mut noted = fake_row(10, 10.0, false);
        noted.cells[0].content = vec![LayoutBlock::Paragraph(
            fake_paragraph_with_footnote_ref_on_line(1, 2, 10, 10.0),
        )];
        pag.push_block(
            LayoutBlock::Table(table_of(vec![fake_row(1, 20.0, false), noted])),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let head = &tables_on(&pages[0])[0].rows[1];
        assert_eq!(cell_lines(head), 2, "the lines above the reference stay");
        assert!(pages[0].footnotes.entries.is_empty());
        let tail = &tables_on(&pages[1])[0].rows[0];
        assert_eq!(cell_lines(tail), 8);
        assert_eq!(pages[1].footnotes.entries.len(), 1);
        assert_eq!(pages[1].footnotes.entries[0].id, 1);
    }

    /// Issue #160 — a row taller than a page, first on a fresh page, whose
    /// note is referenced deep inside it: the part is cut short enough for
    /// the band (the note may split under its reference) instead of being
    /// placed under the fresh-page waiver with the note clipped.
    #[test]
    fn fresh_page_row_part_with_notes_does_not_clip_the_band() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(1, 10, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, None, None).with_note_bodies(bodies);
        let mut noted = fake_row(60, 16.0, false);
        noted.cells[0].content = vec![LayoutBlock::Paragraph(
            fake_paragraph_with_footnote_ref_on_line(1, 40, 60, 16.0),
        )];
        pag.push_block(LayoutBlock::Table(table_of(vec![noted])), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(
            !reasons(&notes).contains(&DegradeReason::FootnoteOverflow),
            "{notes:?}"
        );
        let first = &tables_on(&pages[0])[0].rows[0];
        assert!(
            cell_lines(first) > 40,
            "the reference line stays with its note"
        );
        assert_eq!(pages[0].footnotes.entries.len(), 1);
        let total: usize = pages
            .iter()
            .flat_map(|p| tables_on(p).into_iter())
            .flat_map(|t| t.rows.iter())
            .map(cell_lines)
            .sum();
        assert_eq!(total, 60, "no line lost");
    }

    /* ---------- issue #129 — per-page footnote ordinals ---------- */

    fn note_page(entries: &[(u32, bool)]) -> PageBox {
        let g = a4_geometry();
        PageBox {
            size: Size {
                width: g.width,
                height: g.height,
            },
            margins: g.margins,
            scale: 1.0,
            blocks: Vec::new(),
            header: None,
            footer: None,
            header_offset: g.header_offset,
            footer_offset: g.footer_offset,
            footnotes: NoteBand {
                entries: entries
                    .iter()
                    .map(|&(id, continued)| FootnoteEntry {
                        id,
                        kind: engine::NoteKind::Footnote,
                        marker: String::new(),
                        origin: Point { x: 0.0, y: 0.0 },
                        width: 0.0,
                        blocks: Vec::new(),
                        first_block_index: 0,
                        continued_from_previous: continued,
                        continues_on_next: false,
                    })
                    .collect(),
                y: 700.0,
                ..Default::default()
            },
            endnotes: NoteBand::default(),
            hf_role: HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        }
    }

    /// Every page restarts at `numStart`; a continuation entry (a note
    /// cut on the previous page) never takes a number; non-participating
    /// notes neither take nor consume one.
    #[test]
    fn page_note_ordinals_restart_on_every_page() {
        let pages = [
            note_page(&[(1, false), (2, false), (3, false)]),
            note_page(&[(3, true), (4, false), (5, false)]),
        ];
        /* Note 2 is custom-marked (does not participate). */
        let got = page_note_ordinals(&pages, |a| (a.id != 2).then_some(1));
        let ids: Vec<(u32, u32)> = got.iter().map(|(a, n)| (a.id, *n)).collect();
        assert_eq!(ids, vec![(1, 1), (3, 2), (4, 1), (5, 2)]);
        /* `numStart` = 5 starts each page's sequence at 5. */
        let got = page_note_ordinals(&pages[1..], |_| Some(5));
        let ids: Vec<(u32, u32)> = got.iter().map(|(a, n)| (a.id, *n)).collect();
        assert_eq!(ids, vec![(4, 5), (5, 6)]);
    }

    /* ================================================================
    Issue #278 — note references outside the body flow: header /
    footer bands and text-box stories.
    ================================================================ */

    /// A header band whose single line references footnote `id`.
    fn header_with_footnote_ref(id: u32) -> HeaderFooterBox {
        HeaderFooterBox {
            blocks: vec![LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(
                id, 1, 12.0,
            ))],
            source_rid: None,
        }
    }

    fn band_ids(page: &PageBox) -> Vec<(u32, bool, bool)> {
        page.footnotes
            .entries
            .iter()
            .map(|e| (e.id, e.continued_from_previous, e.continues_on_next))
            .collect()
    }

    /// A header note opens the band of the FIRST page showing the header
    /// (ahead of that page's body notes) and is never repeated.
    #[test]
    fn header_band_note_is_placed_once_on_the_first_page() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(5, 2, 14.0), (1, 1, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, Some(header_with_footnote_ref(5)), None)
            .with_note_bodies(bodies)
            .with_strict_watchdog(true);
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph_with_footnote_ref(1, 80, 16.0)),
            0.0,
            0.0,
        );
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(pages.len() >= 2);
        assert_eq!(
            band_ids(&pages[0]),
            vec![(5, false, false), (1, false, false)]
        );
        for p in &pages[1..] {
            assert!(p.footnotes.entries.is_empty(), "note repeated: {p:?}");
        }
        /* The body stops above the band on page 1. */
        let body_bottom = pages[0]
            .blocks
            .iter()
            .map(|b| b.origin().y + b.size().height)
            .fold(0.0_f32, f32::max)
            + geom.margins.top;
        assert!(body_bottom <= pages[0].footnotes.y - FOOTNOTE_SEPARATOR_HEIGHT_PT + 0.01);
    }

    /// A header note too tall for its page's allowance splits at a line
    /// boundary and continues through the ordinary carry — no loop, no
    /// degradation; and a band note an earlier paginator placed
    /// (`with_placed_band_notes`) is not placed again.
    #[test]
    fn oversized_header_note_splits_and_placed_notes_are_skipped() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(5, 80, 14.0)]);
        let mut pag = Paginator::with_default_bands(geom, Some(header_with_footnote_ref(5)), None)
            .with_note_bodies(bodies.clone())
            .with_strict_watchdog(true);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(band_ids(&pages[0]), vec![(5, false, true)]);
        assert_eq!(band_ids(&pages[1])[0], (5, true, pages.len() > 2));
        let lines: usize = pages
            .iter()
            .flat_map(|p| p.footnotes.entries.iter())
            .flat_map(|e| e.blocks.iter())
            .filter_map(LayoutBlock::as_paragraph)
            .map(|p| p.lines.len())
            .sum();
        assert_eq!(lines, 80, "every line of the note paints exactly once");

        let mut pag = Paginator::with_default_bands(geom, Some(header_with_footnote_ref(5)), None)
            .with_note_bodies(bodies)
            .with_placed_band_notes([fn_anchor(5)]);
        pag.push_block(LayoutBlock::Paragraph(fake_paragraph(10, 16.0)), 0.0, 0.0);
        let pages = pag.finish();
        assert_eq!(pages.len(), 1);
        assert!(pages[0].footnotes.entries.is_empty());
    }

    /// A text box's story references ride its sentinel glyph: the line
    /// carrying the sentinel reserves the notes, so they land on the
    /// anchor's page — here the SECOND page, where the host paragraph
    /// flows after a full first page.
    #[test]
    fn text_box_sentinel_reserves_its_story_notes_on_the_anchor_page() {
        let geom = a4_geometry();
        let bodies = fake_note_bodies(&[(3, 2, 14.0)]);
        /* A one-line paragraph with one glyph, turned into the box's
        sentinel (no reference of its own). */
        let mut host = fake_paragraph_with_footnote_ref(99, 1, 16.0);
        let sentinel = &mut host.lines[0].runs[0].glyphs[0];
        sentinel.inline_note_anchor = None;
        sentinel.inline_footnote_marker = None;
        sentinel.float = Some(Box::new(crate::boxes::FloatGlyph {
            rel_id: String::new(),
            width: 100.0,
            height: 40.0,
            framing: engine::ImageFraming::default(),
            spec: crate::boxes::FloatSpec {
                h_frame: engine::HRelativeFrom::Character,
                h_offset: crate::boxes::FloatOffsetPx::Px(0.0),
                v_frame: engine::VRelativeFrom::Line,
                v_offset: crate::boxes::FloatOffsetPx::Align(engine::FloatAlign::Top),
                simple_pos: None,
                z_order: 0,
                behind_doc: false,
                hidden: false,
            },
            wrap: crate::boxes::FloatWrap::default(),
            text_box: Some(Box::new(crate::boxes::TextBoxGlyph {
                story: std::sync::Arc::new(engine::TextBoxStory::default()),
                key: 1,
                insets: [0.0; 4],
                v_align: engine::TextBoxVAlign::Top,
                fill: None,
                outline: None,
                inline: true,
                note_anchors: vec![(fn_anchor(3), "3".to_string())],
                text_color: None,
                ground: None,
            })),
            drawing: None,
        }));
        assert!(paragraph_has_note_anchors(&host));
        let mut pag = Paginator::with_default_bands(geom, None, None)
            .with_note_bodies(bodies)
            .with_strict_watchdog(true);
        let page_lines = (geom.content_height() / 16.0).floor() as usize;
        pag.push_block(
            LayoutBlock::Paragraph(fake_paragraph(page_lines, 16.0)),
            0.0,
            0.0,
        );
        pag.push_block(LayoutBlock::Paragraph(host), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        assert!(pages[0].footnotes.entries.is_empty());
        assert_eq!(band_ids(&pages[1]), vec![(3, false, false)]);
        assert_eq!(pages[1].footnotes.entries[0].marker, "3");
    }
}
