//! Layout self-defense (issue #87) — pagination watchdog, staged
//! degradation, verified fast paths.
//!
//! Doctrine: **an imperfect layout that terminates beats a perfect one
//! that hangs.** Every convergence loop in the layout pipeline is bounded
//! by construction (monotone progress) *and* backstopped by a watchdog
//! that counts churn rounds — placement attempts that re-place the same
//! content on a fresh page without consuming any of it — and escalates
//! through fixed stages once churn crosses a threshold:
//!
//! 1. [`DegradeStage::DropOptional`] — optional constraints (keep-with-next
//!    chains, repeated table header rows) are released and the block is
//!    retried.
//! 2. [`DegradeStage::Freeze`] — the churning block is pinned atomically
//!    at the cursor: no more column advances or page moves, the overflow
//!    clips.
//! 3. [`DegradeStage::ForceValidate`] — document level: the page cap was
//!    hit, the remaining flow is appended without further page breaks and
//!    the current state is accepted as the final layout.
//!
//! The counter is keyed by a content fingerprint, so a strictly smaller
//! re-push (a paragraph tail, a table continuation) starts a fresh
//! counter — only genuine churn escalates. The window is one top-level
//! block: [`Watchdog::begin_block`] resets both counter and stage.
//! Deviation from the reference doctrine, deliberately: the stage never
//! backs off *inside* a block. A churn round here is a proof of
//! non-progress (same content, fresh page), not a heuristic window, so
//! there is nothing to be gained from un-escalating mid-block.
//!
//! Every degradation is recorded as a [`LayoutDegradation`] note. The
//! engine forwards the notes on `Event::Painted` (`layout_degraded`) so
//! telemetry and QA can see that a paint was laid out degraded instead of
//! silently trusting the pixels.
//!
//! The second half of the module is the **verified fast path**:
//! [`verify_prefix`] checks that an incremental (viewport-culled) band is
//! a geometric prefix of a deeper band of the same document. The engine
//! runs it whenever a lazy `ExpandLayout` extends a band and demotes to a
//! full reflow on mismatch — a stale-layout bug becomes a perf blip, not
//! corruption. [`geometry_fingerprint`] is the companion: a stable hash
//! of a page list's geometry that the regression tests pin so a pure
//! self-defense refactor is provably output-identical on the nominal
//! path.

use crate::boxes::{
    FootnoteEntry, LayoutBlock, NoteBand, PageBox, ParagraphBox, TableBox, TextBoxFrame,
};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};

/// Escalation ladder. Ordered: a later stage is a stronger response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum DegradeStage {
    /// No churn observed — every constraint is honoured.
    #[default]
    Nominal,
    /// Stage (a): optional constraints released (keep-with-next, header
    /// repeat), the block is retried.
    DropOptional,
    /// Stage (b): the block is pinned atomically where the cursor is.
    Freeze,
    /// Stage (c): the document-level cap — accept the current state.
    ForceValidate,
}

/// Why a layout was degraded. Mirrors `bridge::LayoutDegradeReason`
/// one-to-one; the engine maps between them at the bridge boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DegradeReason {
    /// A single line (or an atomic table) taller than the page budget was
    /// placed on a fresh page and clips past the bottom margin.
    OversizeLine,
    /// A keep-with-next chain could not move to the next page (already at
    /// a page top, or stage (a) in force); the constraint was released.
    KeepChainDropped,
    /// Issue #180 — a `<w:keepLines>` paragraph could not move whole to
    /// the next page/column (already at a page top, or stage (a) in
    /// force); the constraint was released and it split where it stood.
    /// Distinct from [`Self::KeepChainDropped`] (a keep-*next* chain)
    /// even though both are `keep_adjusted_split`'s stage-(a) response.
    KeepLinesDropped,
    /// Issue #180 — a widow/orphan-controlled paragraph's split could not
    /// be adjusted to avoid leaving a single line on either side
    /// (unsatisfiable, or stage (a) in force); the constraint was
    /// released and the plain split stood. Distinct from
    /// [`Self::KeepChainDropped`] / [`Self::KeepLinesDropped`].
    WidowControlDropped,
    /// Repeated table header rows left no room for a body row on a
    /// continuation page; the repeat was suppressed for that page.
    HeaderRepeatDropped,
    /// A footnote band left no body budget on a fresh page; the block was
    /// placed atomically over the band instead of being bounced forever.
    FootnoteOverflow,
    /// Stage (b): the block churned and was pinned at the cursor.
    FrozenPlacement,
    /// Stage (c): the page cap was hit; the remaining flow was appended
    /// without further page breaks.
    PageCap,
    /// An incremental band failed its prefix invariant against the
    /// previous band; the engine demoted to a full reflow.
    FastPathMismatch,
    /// A paragraph layout-cache entry failed its post-conditions and was
    /// re-laid from scratch.
    CacheMismatch,
    /// The autofit shrink solver hit its iteration cap; column floors were
    /// used as-is.
    AutofitCap,
    /// Issue #82 — the anchor of a floating object the wrap loop held in
    /// place left the page; its text cutouts were dropped and it paints in
    /// front of the text where it landed.
    WrapObjectFrozen,
    /// Issue #82 — the anchor → position → wrap → reflow loop did not reach
    /// a fixpoint: a floating object kept moving its own anchor and was held
    /// where it had been highest (text keeps clear of it there), or the pass
    /// cap was hit and the current pages were accepted.
    WrapOscillation,
    /// Issue #82 — a tight / through wrap object carried no usable
    /// `<wp:wrapPolygon>`; its bounding box was used (square wrap).
    WrapPolygonFallback,
    /// Issue #81 — a page-reference post-pass (TOC page numbers) did not
    /// reach a fixed point within its re-run budget: stamping the numbers
    /// kept moving the headings. The last observed numbers were accepted.
    PageRefCap,
    /// Issue #129 — the per-page footnote renumbering post-pass
    /// (`<w:numRestart w:val="eachPage"/>`) did not reach a fixed point
    /// within its one re-run: the restarted labels' widths kept moving
    /// references across pages. The last pass's labels were kept, so a
    /// reference may show an ordinal counted against a neighbouring page.
    NoteRestartCap,
    /// Issue #141 — an in-front body float reached into the page's
    /// footnote band and was too tall to be lifted clear of it (taller
    /// than the room between the body top and the band): it was pinned
    /// at the body top and paints over the band.
    FloatClampedByNotes,
    /// Issue #318 — a table nested past the layout's nesting cap
    /// (`MAX_TABLE_LAYOUT_DEPTH` in the engine) was flattened: its
    /// paragraphs were stacked, in document order, in the cell holding
    /// it instead of being laid out as a grid. Bounds the cost of a
    /// pathologically deep (hostile or corrupt) nesting — a paint, never
    /// a hang.
    NestingCapped,
    /// Issue #379 — a table layout-cache entry (the per-call nested-table
    /// memo, or the content-keyed cache that survives between paints)
    /// failed its post-conditions and the table was re-laid from scratch.
    /// Distinct from [`DegradeReason::CacheMismatch`] (the paragraph LRU)
    /// so telemetry tells the two cache tiers apart.
    TableCacheMismatch,
    /// Issue #347 — the paragraph float-wrap composer hit its defensive
    /// band cap (`layout_paragraph_wrapped`): the rest of the paragraph
    /// was composed ignoring its float cutouts, so it may run under /
    /// over an object it should have wrapped around. Unreachable for any
    /// finite plan (every band consumes text or passes a cutout edge),
    /// so a note means the termination argument broke.
    FloatWrapCapped,
    /// Issue #669 — the continuous-section column balance found no
    /// arrangement of the section's blocks whose columns all end on the
    /// page (a block taller than the page's room, already clipped by the
    /// flow): the flow's own (unbalanced) placement was kept. Issue #1056 —
    /// likewise when a page's columns could not be filled again above the
    /// notes that came with a later one.
    ColumnBalanceFallback,
    /// Issue #1020 — the dashed, wavy and striped borders of a page need
    /// more pieces than [`crate::PatternBudget::PAGE`] (a crafted table with
    /// thousands of rows): the rest of them were drawn as solid lines. The
    /// painter's note, not the paginator's.
    BorderPatternCapped,
    /// Issue #1159 — a justified line asks for more Kashida strokes than a
    /// line may hold (Arabic text at a character scale of a few percent):
    /// the room they were to fill stays white.
    KashidaCapped,
}

impl DegradeReason {
    /// Stable wire-friendly name (SCREAMING_SNAKE_CASE, matching the
    /// bridge enum's serde rename).
    pub fn as_str(self) -> &'static str {
        match self {
            DegradeReason::OversizeLine => "OVERSIZE_LINE",
            DegradeReason::KeepChainDropped => "KEEP_CHAIN_DROPPED",
            DegradeReason::KeepLinesDropped => "KEEP_LINES_DROPPED",
            DegradeReason::WidowControlDropped => "WIDOW_CONTROL_DROPPED",
            DegradeReason::HeaderRepeatDropped => "HEADER_REPEAT_DROPPED",
            DegradeReason::FootnoteOverflow => "FOOTNOTE_OVERFLOW",
            DegradeReason::FrozenPlacement => "FROZEN_PLACEMENT",
            DegradeReason::PageCap => "PAGE_CAP",
            DegradeReason::FastPathMismatch => "FAST_PATH_MISMATCH",
            DegradeReason::CacheMismatch => "CACHE_MISMATCH",
            DegradeReason::AutofitCap => "AUTOFIT_CAP",
            DegradeReason::WrapObjectFrozen => "WRAP_OBJECT_FROZEN",
            DegradeReason::WrapOscillation => "WRAP_OSCILLATION",
            DegradeReason::WrapPolygonFallback => "WRAP_POLYGON_FALLBACK",
            DegradeReason::PageRefCap => "PAGE_REF_CAP",
            DegradeReason::NoteRestartCap => "NOTE_RESTART_CAP",
            DegradeReason::FloatClampedByNotes => "FLOAT_CLAMPED_BY_NOTES",
            DegradeReason::NestingCapped => "NESTING_CAPPED",
            DegradeReason::TableCacheMismatch => "TABLE_CACHE_MISMATCH",
            DegradeReason::FloatWrapCapped => "FLOAT_WRAP_CAPPED",
            DegradeReason::ColumnBalanceFallback => "COLUMN_BALANCE_FALLBACK",
            DegradeReason::BorderPatternCapped => "BORDER_PATTERN_CAPPED",
            DegradeReason::KashidaCapped => "KASHIDA_CAPPED",
        }
    }
}

/// One degradation note. `page` is the 0-based index of the page being
/// filled when the degradation was applied (for document-level reasons,
/// the page count at that moment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutDegradation {
    pub reason: DegradeReason,
    pub page: u32,
}

/// Issue #81 — outcome of [`converge_page_refs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRefConvergence<T> {
    /// The page references to stamp: the fixed point, or — when the cap
    /// was hit — the last observation.
    pub refs: T,
    /// Layout rounds run (each round = stamp + full pagination).
    pub rounds: u32,
    /// `Some(PageRefCap)` when the re-run budget ran out before a fixed
    /// point; `page` carries the round count.
    pub degraded: Option<LayoutDegradation>,
}

/// Issue #81 — the bounded fixed point behind page-reference post-passes
/// (a TOC's page numbers). `stamp_and_measure(prev)` stamps `prev` into
/// the document (`None` = the caller's initial guess), paginates, and
/// returns the page references it OBSERVES. Stamping can move the very
/// headings being referenced (a TOC whose height changes shifts the
/// body), so the observation is fed back until it stops changing:
///
/// - round 0 measures the initial stamp; round 1 stamps that
///   observation and re-measures. Equal ⇒ converged.
/// - Each further disagreement spends one re-run from `max_reruns`.
///   When the budget is exhausted the last observation is accepted and a
///   [`DegradeReason::PageRefCap`] note is returned — an imperfect TOC
///   that terminates beats one that hangs (render.md self-defense).
///
/// Termination is by construction: at most `2 + max_reruns` calls.
pub fn converge_page_refs<T: PartialEq + Clone>(
    max_reruns: u32,
    mut stamp_and_measure: impl FnMut(Option<&T>) -> T,
) -> PageRefConvergence<T> {
    let mut observed = stamp_and_measure(None);
    let mut rounds = 1;
    let mut reruns = 0;
    loop {
        let next = stamp_and_measure(Some(&observed));
        rounds += 1;
        if next == observed {
            return PageRefConvergence {
                refs: observed,
                rounds,
                degraded: None,
            };
        }
        if reruns >= max_reruns {
            return PageRefConvergence {
                refs: next,
                rounds,
                degraded: Some(LayoutDegradation {
                    reason: DegradeReason::PageRefCap,
                    page: rounds,
                }),
            };
        }
        reruns += 1;
        observed = next;
    }
}

/// Issue #129 — the bounded fixed point behind a post-pagination
/// relabelling pass whose labels are themselves a layout input (per-page
/// footnote numbers: a restarted "1" is narrower than a continuous "10",
/// which can pull a reference back onto the previous page).
///
/// `lay_out_and_observe(stamp)` lays the document out with `stamp`
/// applied and returns the labels the resulting pages CALL FOR. Unlike
/// [`converge_page_refs`] the initial stamp is a real, paintable guess
/// (the document-order labels), so a document whose guess already
/// agrees with its pages costs exactly one layout.
///
/// - pass 1 lays out `initial`; agreement ⇒ done;
/// - pass 2 lays out the observation; agreement ⇒ done;
/// - each further disagreement spends one re-run from `max_reruns`; when
///   the budget is spent the LAST STAMP is kept (it is what the last
///   layout painted, so the caller's pages and labels agree with each
///   other) and a `reason` note is returned.
///
/// `refs` is always the stamp of the final call — the caller keeps that
/// call's pages. Termination by construction: at most `2 + max_reruns`
/// calls.
pub fn converge_stamped<T: PartialEq + Clone>(
    initial: T,
    max_reruns: u32,
    reason: DegradeReason,
    mut lay_out_and_observe: impl FnMut(&T) -> T,
) -> PageRefConvergence<T> {
    let mut stamp = initial;
    let mut rounds = 0;
    loop {
        let observed = lay_out_and_observe(&stamp);
        rounds += 1;
        if observed == stamp {
            return PageRefConvergence {
                refs: stamp,
                rounds,
                degraded: None,
            };
        }
        if rounds >= 2 + max_reruns {
            return PageRefConvergence {
                refs: stamp,
                rounds,
                degraded: Some(LayoutDegradation {
                    reason,
                    page: rounds,
                }),
            };
        }
        stamp = observed;
    }
}

/// Content fingerprint of one placement attempt — what "progress" is
/// measured against. `units` is the block's consumable content count
/// (lines for a paragraph; rows plus cell lines for a table); `fresh` records whether
/// the attempt started on an empty page. A re-push that consumed nothing
/// has the same `units`; the same content attempted twice on a fresh
/// page is a proof of non-progress, because a fresh page is the most
/// room the paginator can ever offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockFingerprint {
    pub units: u64,
    pub is_table: bool,
    pub fresh: bool,
}

impl BlockFingerprint {
    pub fn of(block: &LayoutBlock, fresh: bool) -> Self {
        match block {
            /* Issue #1360 — around the objects of the next page's header the
            rest of a paragraph may have as many lines as on this one: where
            it begins tells the two apart. */
            LayoutBlock::Paragraph(p) => {
                let cut = p.flow.bands == crate::BesideBands::Cut;
                let from = p
                    .lines
                    .first()
                    .filter(|_| cut)
                    .map_or(0, |l| l.source_start);
                Self {
                    units: p.lines.len() as u64 + (u64::from(from) << 32),
                    is_table: false,
                    fresh,
                }
            }
            /* Issue #91 — rows AND cell lines: a row continued inside
            its cells keeps its row count but strictly loses lines. */
            LayoutBlock::Table(t) => Self {
                units: crate::table_split::table_progress_units(&t.rows),
                is_table: true,
                fresh,
            },
        }
    }
}

/// Churn counter + escalation ladder for one flow. See the module docs
/// for the doctrine.
#[derive(Debug, Clone)]
pub struct Watchdog {
    /// Churn rounds a *fresh-page* fingerprint may accumulate before
    /// stage (a). Rounds beyond it step one stage each.
    fresh_threshold: u32,
    /// Churn rounds a *non-fresh* fingerprint may accumulate before
    /// stage (a). The nominal column walk re-pushes identical content
    /// once per remaining column, so callers set this to the column
    /// count plus a margin.
    walk_threshold: u32,
    /// Per-fingerprint round counters for the current block. Issue #666
    /// — a block spanning P pages leaves one fingerprint per page (each
    /// tail is smaller), so this is a map: a linear scan made a long
    /// block's pagination O(P²).
    attempts: HashMap<BlockFingerprint, u32>,
    stage: DegradeStage,
    notes: Vec<LayoutDegradation>,
    /// Test-only switch: every note becomes a hard failure so CI catches
    /// a new loop instead of a silent recovery masking it.
    strict: bool,
}

impl Watchdog {
    /// Default fresh-page churn threshold. One identical fresh-page
    /// attempt is already a proof of non-progress; the second such round
    /// escalates.
    pub const DEFAULT_FRESH_THRESHOLD: u32 = 1;
    /// Default non-fresh churn threshold: a single-column walk plus a
    /// margin of one.
    pub const DEFAULT_WALK_THRESHOLD: u32 = 2;

    pub fn new(fresh_threshold: u32, walk_threshold: u32) -> Self {
        Self {
            fresh_threshold: fresh_threshold.max(1),
            walk_threshold: walk_threshold.max(1),
            attempts: HashMap::new(),
            stage: DegradeStage::Nominal,
            notes: Vec::new(),
            strict: false,
        }
    }

    /// Test-only: turn silent recoveries into panics.
    pub fn strict(mut self, on: bool) -> Self {
        self.strict = on;
        self
    }

    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// Re-tune the non-fresh threshold (the paginator does this when a
    /// section's column count changes).
    pub fn set_walk_threshold(&mut self, t: u32) {
        self.walk_threshold = t.max(1);
    }

    pub fn stage(&self) -> DegradeStage {
        self.stage
    }

    /// Rounds accumulated by `fp` in the current block (0 = first attempt
    /// or never seen).
    pub fn rounds(&self, fp: BlockFingerprint) -> u32 {
        self.attempts.get(&fp).copied().unwrap_or(0)
    }

    /// A new top-level block enters the flow: forget churn state. Notes
    /// are kept — they describe the whole flow.
    pub fn begin_block(&mut self) {
        self.attempts.clear();
        self.stage = DegradeStage::Nominal;
    }

    /// Feed one placement attempt. Returns the stage in force for it.
    pub fn observe(&mut self, fp: BlockFingerprint) -> DegradeStage {
        let rounds = match self.attempts.entry(fp) {
            Entry::Occupied(mut r) => {
                *r.get_mut() += 1;
                *r.get()
            }
            Entry::Vacant(v) => *v.insert(0),
        };
        let threshold = if fp.fresh {
            self.fresh_threshold
        } else {
            self.walk_threshold
        };
        if rounds >= threshold {
            let target = if rounds - threshold == 0 {
                DegradeStage::DropOptional
            } else {
                DegradeStage::Freeze
            };
            if target > self.stage {
                self.stage = target;
            }
        }
        self.stage
    }

    /// Force the ladder to at least `stage` (the document-level cap, or a
    /// test that wants to exercise a branch directly).
    pub fn escalate_to(&mut self, stage: DegradeStage) {
        if stage > self.stage {
            self.stage = stage;
        }
    }

    /// Record a degradation. Panics in strict mode.
    pub fn note(&mut self, reason: DegradeReason, page: u32) {
        assert!(
            !self.strict,
            "layout watchdog (strict): {} on page {page}",
            reason.as_str()
        );
        self.notes.push(LayoutDegradation { reason, page });
    }

    pub fn notes(&self) -> &[LayoutDegradation] {
        &self.notes
    }

    pub fn take_notes(&mut self) -> Vec<LayoutDegradation> {
        std::mem::take(&mut self.notes)
    }
}

impl Default for Watchdog {
    fn default() -> Self {
        Self::new(Self::DEFAULT_FRESH_THRESHOLD, Self::DEFAULT_WALK_THRESHOLD)
    }
}

/* ===================================================================
Verified fast paths
==================================================================== */

/// Why an incremental band was rejected against its reference band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FastPathMismatch {
    /// The shorter band has pages the longer one lacks — impossible for
    /// a prefix; reported defensively.
    PageCount { shorter: usize, longer: usize },
    /// Page `page` differs in size or margins.
    PageGeometry { page: usize },
    /// A fully-committed page differs in block count.
    BlockCount {
        page: usize,
        shorter: usize,
        longer: usize,
    },
    /// Block `block` on page `page` differs in origin, size or content
    /// count.
    BlockGeometry { page: usize, block: usize },
    /// The shorter band's last page ends at a different position than
    /// the longer band's same page (its blocks are not a prefix).
    EndPosition { page: usize },
}

/// Verify that `shorter` is a geometric prefix of `longer`: every page of
/// `shorter` except its last matches the same page of `longer` exactly
/// (size, margins, block count, per-block origin + size + content count);
/// the last page's blocks are a prefix of the longer band's same page.
///
/// Both inputs are real layouts of the same document at the same inputs,
/// so equality is exact (bit-identical `f32`s) — the layout is
/// deterministic; any difference is a bug, never rounding.
pub fn verify_prefix(shorter: &[PageBox], longer: &[PageBox]) -> Result<(), FastPathMismatch> {
    if shorter.len() > longer.len() {
        return Err(FastPathMismatch::PageCount {
            shorter: shorter.len(),
            longer: longer.len(),
        });
    }
    let last = shorter.len().saturating_sub(1);
    for (page, (s, l)) in shorter.iter().zip(longer.iter()).enumerate() {
        if s.size != l.size || !margins_eq(&s.margins, &l.margins) {
            return Err(FastPathMismatch::PageGeometry { page });
        }
        let is_last = page == last;
        if !is_last && s.blocks.len() != l.blocks.len() {
            return Err(FastPathMismatch::BlockCount {
                page,
                shorter: s.blocks.len(),
                longer: l.blocks.len(),
            });
        }
        if is_last && s.blocks.len() > l.blocks.len() {
            return Err(FastPathMismatch::EndPosition { page });
        }
        for (block, (sb, lb)) in s.blocks.iter().zip(l.blocks.iter()).enumerate() {
            if !block_geometry_eq(sb, lb) {
                return Err(FastPathMismatch::BlockGeometry { page, block });
            }
        }
    }
    Ok(())
}

/// Issue #93 — [`verify_prefix`] for a band whose pages from `open_from`
/// on are PROVISIONAL: laid out before a pass that only runs once more
/// content arrives (a continuous section's column balance). Pages before
/// `open_from` must match exactly — all of them complete, block counts
/// included; provisional pages only have to exist in `longer` with the
/// same page geometry. `None` (or an index past the band) is
/// [`verify_prefix`].
pub fn verify_prefix_open(
    shorter: &[PageBox],
    longer: &[PageBox],
    open_from: Option<usize>,
) -> Result<(), FastPathMismatch> {
    let Some(open) = open_from.filter(|&o| o < shorter.len()) else {
        return verify_prefix(shorter, longer);
    };
    if shorter.len() > longer.len() {
        return Err(FastPathMismatch::PageCount {
            shorter: shorter.len(),
            longer: longer.len(),
        });
    }
    /* Every stable page is complete: verify it against `longer` with the
    provisional tail cut off, then demand equal block counts on the last
    stable page too (`verify_prefix` treats its last page as partial). */
    verify_prefix(&shorter[..open], longer)?;
    if let Some(last) = open.checked_sub(1)
        && shorter[last].blocks.len() != longer[last].blocks.len()
    {
        return Err(FastPathMismatch::BlockCount {
            page: last,
            shorter: shorter[last].blocks.len(),
            longer: longer[last].blocks.len(),
        });
    }
    for page in open..shorter.len() {
        let (s, l) = (&shorter[page], &longer[page]);
        if s.size != l.size || !margins_eq(&s.margins, &l.margins) {
            return Err(FastPathMismatch::PageGeometry { page });
        }
    }
    Ok(())
}

fn margins_eq(a: &crate::page::Margins, b: &crate::page::Margins) -> bool {
    a.top == b.top && a.right == b.right && a.bottom == b.bottom && a.left == b.left
}

fn block_geometry_eq(a: &LayoutBlock, b: &LayoutBlock) -> bool {
    match (a, b) {
        (LayoutBlock::Paragraph(p), LayoutBlock::Paragraph(q)) => {
            p.origin == q.origin && p.size == q.size && p.lines.len() == q.lines.len()
        }
        (LayoutBlock::Table(s), LayoutBlock::Table(t)) => {
            s.origin == t.origin && s.size == t.size && s.rows.len() == t.rows.len()
        }
        _ => false,
    }
}

/// Issue #191 — a picture's crop, rotation and flips join ONLY when it has
/// any, so every earlier pinned value is unchanged. Issue #934 — the washout
/// moves nothing: it is no part of the geometry.
fn hash_framing(h: &mut impl Hasher, framing: &engine::ImageFraming) {
    let engine::ImageFraming {
        crop,
        rotation,
        flip_h,
        flip_v,
        washout: _,
    } = framing;
    if !crop.is_none() || !framing.is_upright() {
        0x191_u16.hash(h);
        (crop, rotation, flip_h, flip_v).hash(h);
    }
}

/// Issue #83 — a text box pins its laid-out story. Issue #165 — nested
/// boxes join ONLY when present (a leading tag, then each nested box's
/// geometry and frame, recursively), so every pre-#165 value holds.
fn hash_text_box_frame(h: &mut std::collections::hash_map::DefaultHasher, tb: &TextBoxFrame) {
    0x7b_u8.hash(h);
    (tb.blocks.len() as u64).hash(h);
    for b in &tb.blocks {
        hash_block(h, b);
    }
    if !tb.floats.is_empty() {
        0xa5_u8.hash(h);
        (tb.floats.len() as u64).hash(h);
        for f in &tb.floats {
            hash_f32(h, f.origin.x);
            hash_f32(h, f.origin.y);
            hash_f32(h, f.size.width);
            hash_f32(h, f.size.height);
            f.at.hash(h);
            f.z_order.hash(h);
            f.behind_doc.hash(h);
            hash_framing(h, &f.framing);
            if let Some(inner) = f.text_box.as_deref() {
                hash_text_box_frame(h, inner);
            }
        }
    }
}

/* ===================================================================
Geometry fingerprint — the regression anchor for "output-identical"
==================================================================== */

/// A stable hash of every geometric fact in `pages`: page size / margins /
/// number, block origins + sizes, line origins / baselines / heights /
/// widths / source starts, run source ranges + glyph advances, table rows
/// and cells (recursively), footnote bands and header / footer content
/// heights. Two page lists with equal fingerprints paint identically.
///
/// `DefaultHasher::new()` uses fixed SipHash keys, so the value is stable
/// across runs and machines for one Rust release — the tests pin the
/// values recorded on the pre-watchdog paginator.
pub fn geometry_fingerprint(pages: &[PageBox]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (pages.len() as u64).hash(&mut h);
    for page in pages {
        hash_f32(&mut h, page.size.width);
        hash_f32(&mut h, page.size.height);
        hash_f32(&mut h, page.margins.top);
        hash_f32(&mut h, page.margins.right);
        hash_f32(&mut h, page.margins.bottom);
        hash_f32(&mut h, page.margins.left);
        hash_f32(&mut h, page.header_offset);
        hash_f32(&mut h, page.footer_offset);
        page.page_number.hash(&mut h);
        hash_f32(
            &mut h,
            page.header.as_ref().map_or(-1.0, |b| b.content_height()),
        );
        hash_f32(
            &mut h,
            page.footer.as_ref().map_or(-1.0, |b| b.content_height()),
        );
        (page.blocks.len() as u64).hash(&mut h);
        for b in &page.blocks {
            hash_block(&mut h, b);
        }
        (page.footnotes.entries.len() as u64).hash(&mut h);
        /* Issue #80 — band placement + entry geometry are pinned only
        when a band exists, so note-free documents keep their pre-#80
        fingerprints bit-for-bit. */
        hash_note_band(&mut h, &page.footnotes);
        if !page.endnotes.is_empty() {
            (page.endnotes.entries.len() as u64).hash(&mut h);
            hash_note_band(&mut h, &page.endnotes);
        }
        /* Issue #69 — floating objects join the fingerprint ONLY when
        present, so every pre-#69 pinned value (documents without floats)
        is unchanged by construction. */
        if !page.floats.is_empty() {
            (page.floats.len() as u64).hash(&mut h);
            for f in &page.floats {
                hash_f32(&mut h, f.origin.x);
                hash_f32(&mut h, f.origin.y);
                hash_f32(&mut h, f.size.width);
                hash_f32(&mut h, f.size.height);
                f.rel_id.hash(&mut h);
                f.at.hash(&mut h);
                f.z_order.hash(&mut h);
                f.behind_doc.hash(&mut h);
                hash_framing(&mut h, &f.framing);
                /* Issue #83 — a text box pins its laid-out story; a
                picture hashes nothing more, so pre-#83 values hold. */
                if let Some(tb) = f.text_box.as_deref() {
                    hash_text_box_frame(&mut h, tb);
                }
                /* Issue #856 — and a drawing its content key. */
                if let Some(d) = f.drawing.as_deref() {
                    d.key.hash(&mut h);
                }
            }
        }
        /* Issue #935 — what lies over the page colour, like a drawing. */
        if let Some(fill) = &page.decor.fill {
            (0x935_u64, fill.key).hash(&mut h);
        }
        /* Issue #328 — page borders and line numbers join ONLY when
        present, so every earlier pinned value is unchanged. */
        if !page.decor.is_empty() {
            0x328_u64.hash(&mut h);
            if let Some(b) = &page.decor.borders {
                hash_f32(&mut h, b.origin.x);
                hash_f32(&mut h, b.origin.y);
                hash_f32(&mut h, b.size.width);
                hash_f32(&mut h, b.size.height);
                b.behind.hash(&mut h);
                for e in [&b.edges.top, &b.edges.left, &b.edges.bottom, &b.edges.right] {
                    e.as_ref().map(|s| s.size_eighth_pt).hash(&mut h);
                }
            }
            (page.decor.line_numbers.len() as u64).hash(&mut h);
            for n in &page.decor.line_numbers {
                n.text.hash(&mut h);
                hash_f32(&mut h, n.line.origin.x);
                hash_f32(&mut h, n.line.origin.y);
                hash_f32(&mut h, n.line.baseline);
                hash_f32(&mut h, n.line.width);
            }
        }
        /* Issue #460 — the column geometry is already in the blocks'
        origins; only a `w:sep` line adds paint, and it joins ONLY when
        present, so every earlier pinned value is unchanged. */
        let rules: Vec<(f32, f32, f32)> = page
            .decor
            .columns
            .iter()
            .flat_map(|r| r.separator_rules())
            .collect();
        if !rules.is_empty() {
            0x460_u64.hash(&mut h);
            for (x, y0, y1) in rules {
                hash_f32(&mut h, x);
                hash_f32(&mut h, y0);
                hash_f32(&mut h, y1);
            }
        }
    }
    h.finish()
}

fn hash_note_band(h: &mut impl Hasher, band: &NoteBand) {
    if band.is_empty() {
        return;
    }
    hash_f32(h, band.y);
    band.continuation.hash(h);
    for f in &band.entries {
        hash_note_entry(h, f);
    }
    /* Issue #722 — nothing for a band as wide as its text. */
    for region in &band.columns {
        0x722_u64.hash(h);
        region.first_block.hash(h);
        for (x, y0, y1) in region.separator_rules() {
            hash_f32(h, x);
            hash_f32(h, y0);
            hash_f32(h, y1);
        }
    }
    /* Issue #1183 — nothing for a band without text in between. */
    for (entry, _) in &band.reopened {
        0x1183_u64.hash(h);
        entry.hash(h);
    }
}

fn hash_note_entry(h: &mut impl Hasher, f: &FootnoteEntry) {
    f.id.hash(h);
    f.first_block_index.hash(h);
    f.marker.hash(h);
    (f.kind == engine::NoteKind::Endnote).hash(h);
    hash_f32(h, f.origin.x);
    hash_f32(h, f.origin.y);
    f.continued_from_previous.hash(h);
    f.continues_on_next.hash(h);
    (f.blocks.len() as u64).hash(h);
    for b in &f.blocks {
        hash_block(h, b);
    }
}

fn hash_f32(h: &mut impl Hasher, v: f32) {
    v.to_bits().hash(h);
}

fn hash_block(h: &mut impl Hasher, b: &LayoutBlock) {
    hash_block_from(h, b, 0);
}

/// `first` is what the numbers of its paragraphs count from
/// ([`crate::TableRowBox::first_paragraph`]).
fn hash_block_from(h: &mut impl Hasher, b: &LayoutBlock, first: u32) {
    match b {
        LayoutBlock::Paragraph(p) => {
            0u8.hash(h);
            hash_paragraph(h, p, first);
        }
        LayoutBlock::Table(t) => {
            1u8.hash(h);
            hash_table(h, t, first);
        }
    }
}

fn hash_runs(h: &mut impl Hasher, runs: &[crate::VisualRun]) {
    (runs.len() as u64).hash(h);
    for r in runs {
        r.source_range.start.hash(h);
        r.source_range.end.hash(h);
        (r.glyphs.len() as u64).hash(h);
        for g in &r.glyphs {
            g.id.hash(h);
            g.cluster.hash(h);
            hash_f32(h, g.x_advance);
            /* Issues #191 / #856 — only a framed picture or a drawing
            adds anything. */
            match &g.inline_picture {
                Some(crate::InlinePicture::Framed(p)) => {
                    hash_f32(h, p.frame.size.width);
                    hash_f32(h, p.frame.size.height);
                    hash_framing(h, &p.frame.framing);
                    if let Some(d) = &p.drawn {
                        d.key.hash(h);
                    }
                }
                Some(crate::InlinePicture::Drawing(d)) => d.key.hash(h),
                Some(crate::InlinePicture::Media(_)) | None => {}
            }
            hash_f32(h, g.x_offset);
            hash_f32(h, g.y_offset);
        }
    }
}

fn hash_paragraph(h: &mut impl Hasher, p: &ParagraphBox, first: u32) {
    hash_f32(h, p.origin.x);
    hash_f32(h, p.origin.y);
    hash_f32(h, p.size.width);
    hash_f32(h, p.size.height);
    first.wrapping_add(p.source_paragraph_id).hash(h);
    p.marker.is_some().hash(h);
    if let Some(m) = &p.marker {
        hash_f32(h, m.line.origin.x);
        hash_f32(h, m.line.origin.y);
        hash_f32(h, m.line.width);
    }
    (p.lines.len() as u64).hash(h);
    for l in &p.lines {
        hash_f32(h, l.origin.x);
        hash_f32(h, l.origin.y);
        hash_f32(h, l.baseline);
        hash_f32(h, l.height);
        hash_f32(h, l.width);
        l.source_start.hash(h);
        /* Issue #82 — line segments join the fingerprint ONLY when a
        float cut the band, so every float-free pinned value is unchanged
        by construction. */
        if !l.segments.is_empty() {
            (l.segments.len() as u64).hash(h);
            for s in &l.segments {
                hash_f32(h, s.x0);
                hash_f32(h, s.x1);
            }
            l.segment.hash(h);
        }
        /* The part of the height a page may end in joins ONLY when there is
        one, so single-spaced pinned values are unchanged. */
        if l.spare != 0.0 {
            hash_f32(h, l.spare);
        }
        /* Issues #335 / #326 — the break-hyphen flag joins the
        fingerprint ONLY when set, so every unhyphenated pinned value is
        unchanged by construction (the drawn glyph itself is hashed with
        the run's glyphs below). */
        if !l.hyphen.is_none() {
            0x2d_u8.hash(h);
            l.hyphen.hash(h);
        }
        hash_runs(h, &l.runs);
        /* Issue #1189 — nothing for a line without small text over a word. */
        for guide in l.runs.guides() {
            0x1189_u64.hash(h);
            guide.word.hash(h);
            hash_f32(h, guide.line.origin.x);
            hash_f32(h, guide.line.origin.y);
            hash_runs(h, &guide.line.runs);
        }
    }
    (p.page_break_after_line.len() as u64).hash(h);
    for i in &p.page_break_after_line {
        (*i as u64).hash(h);
    }
    (p.fields.len() as u64).hash(h);
    for f in &p.fields {
        f.evaluated_text.hash(h);
    }
}

fn hash_table(h: &mut impl Hasher, t: &TableBox, first: u32) {
    hash_f32(h, t.origin.x);
    hash_f32(h, t.origin.y);
    hash_f32(h, t.size.width);
    hash_f32(h, t.size.height);
    (t.columns.len() as u64).hash(h);
    for c in &t.columns {
        hash_f32(h, *c);
    }
    (t.rows.len() as u64).hash(h);
    for r in &t.rows {
        hash_f32(h, r.origin.x);
        hash_f32(h, r.origin.y);
        hash_f32(h, r.size.width);
        hash_f32(h, r.size.height);
        r.header.hash(h);
        (r.cells.len() as u64).hash(h);
        for c in &r.cells {
            hash_f32(h, c.origin.x);
            hash_f32(h, c.origin.y);
            hash_f32(h, c.size.width);
            hash_f32(h, c.size.height);
            /* Issue #1061 — nothing for upright text: every value from before
            holds. */
            if let Some(turn) = c.turn {
                turn.way.hash(h);
                hash_f32(h, turn.length);
            }
            (c.content.len() as u64).hash(h);
            for b in &c.content {
                hash_block_from(h, b, first.wrapping_add(r.first_paragraph));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{LineBox, Point, Size};
    use crate::page::Margins;
    use text_pipeline::{Alignment, ShapingDirection};

    fn fp(units: u64, fresh: bool) -> BlockFingerprint {
        BlockFingerprint {
            units,
            is_table: false,
            fresh,
        }
    }

    #[test]
    fn first_attempt_is_nominal_and_progress_starts_a_fresh_counter() {
        let mut w = Watchdog::default();
        assert_eq!(w.observe(fp(10, true)), DegradeStage::Nominal);
        /* A smaller tail is progress: its own counter starts at zero. */
        assert_eq!(w.observe(fp(6, true)), DegradeStage::Nominal);
        assert_eq!(w.observe(fp(3, true)), DegradeStage::Nominal);
        assert_eq!(w.rounds(fp(10, true)), 0);
        assert_eq!(w.stage(), DegradeStage::Nominal);
    }

    #[test]
    fn fresh_page_churn_escalates_drop_then_freeze() {
        let mut w = Watchdog::default();
        assert_eq!(w.observe(fp(10, true)), DegradeStage::Nominal);
        /* Same content on a fresh page again — proof of non-progress. */
        assert_eq!(w.observe(fp(10, true)), DegradeStage::DropOptional);
        assert_eq!(w.observe(fp(10, true)), DegradeStage::Freeze);
        /* The ladder is monotone within a block. */
        assert_eq!(w.observe(fp(10, true)), DegradeStage::Freeze);
        assert_eq!(w.rounds(fp(10, true)), 3);
    }

    #[test]
    fn column_walk_tolerates_walk_threshold_rounds() {
        /* A 3-column section re-pushes identical content up to three
        times on non-fresh columns before a fresh page — nominal. */
        let mut w = Watchdog::new(1, 4);
        for _ in 0..4 {
            assert_eq!(w.observe(fp(10, false)), DegradeStage::Nominal);
        }
        assert_eq!(w.observe(fp(10, false)), DegradeStage::DropOptional);
        assert_eq!(w.observe(fp(10, false)), DegradeStage::Freeze);
    }

    #[test]
    fn begin_block_resets_counter_and_stage_but_keeps_notes() {
        let mut w = Watchdog::default();
        w.observe(fp(10, true));
        w.observe(fp(10, true));
        w.observe(fp(10, true));
        w.note(DegradeReason::FrozenPlacement, 4);
        assert_eq!(w.stage(), DegradeStage::Freeze);
        w.begin_block();
        assert_eq!(w.stage(), DegradeStage::Nominal);
        assert_eq!(w.rounds(fp(10, true)), 0);
        assert_eq!(
            w.notes(),
            &[LayoutDegradation {
                reason: DegradeReason::FrozenPlacement,
                page: 4
            }]
        );
        assert_eq!(w.take_notes().len(), 1);
        assert!(w.notes().is_empty());
    }

    /// Issue #87 acceptance — "wrap-oscillation": an object that moves
    /// text which moves the object back. Modelled on the primitive (no
    /// wrap objects exist yet — #82 feeds this same watchdog): two
    /// fingerprints alternating forever must escalate to `Freeze` within
    /// a bounded number of rounds instead of oscillating.
    #[test]
    fn wrap_oscillation_pattern_is_frozen_within_bounded_rounds() {
        let mut w = Watchdog::default();
        let a = fp(7, true);
        let b = fp(9, true);
        let mut rounds = 0;
        let stage = loop {
            rounds += 1;
            let s = w.observe(if rounds % 2 == 0 { a } else { b });
            if s >= DegradeStage::Freeze || rounds > 1000 {
                break s;
            }
        };
        assert_eq!(stage, DegradeStage::Freeze);
        assert!(
            rounds <= 6,
            "alternating A/B churn must freeze within 6 rounds, took {rounds}"
        );
    }

    #[test]
    fn escalate_to_never_lowers_the_stage() {
        let mut w = Watchdog::default();
        w.escalate_to(DegradeStage::Freeze);
        w.escalate_to(DegradeStage::DropOptional);
        assert_eq!(w.stage(), DegradeStage::Freeze);
        w.escalate_to(DegradeStage::ForceValidate);
        assert_eq!(w.stage(), DegradeStage::ForceValidate);
    }

    #[test]
    #[should_panic(expected = "layout watchdog (strict): OVERSIZE_LINE on page 2")]
    fn strict_mode_turns_a_note_into_a_hard_failure() {
        let mut w = Watchdog::default().strict(true);
        w.note(DegradeReason::OversizeLine, 2);
    }

    #[test]
    fn reason_names_are_screaming_snake_case() {
        assert_eq!(
            DegradeReason::KeepChainDropped.as_str(),
            "KEEP_CHAIN_DROPPED"
        );
        assert_eq!(
            DegradeReason::FastPathMismatch.as_str(),
            "FAST_PATH_MISMATCH"
        );
    }

    /* ---------- verify_prefix ---------- */

    fn para(y: f32, h: f32, lines: usize) -> LayoutBlock {
        LayoutBlock::Paragraph(ParagraphBox {
            origin: Point { x: 0.0, y },
            size: Size {
                width: 100.0,
                height: h,
            },
            lines: (0..lines)
                .map(|i| LineBox {
                    origin: Point {
                        x: 0.0,
                        y: i as f32 * 10.0,
                    },
                    baseline: 8.0,
                    height: 10.0,
                    spare: 0.0,
                    width: 100.0,
                    runs: Default::default(),
                    alignment: Alignment::Start,
                    source_start: 0,
                    segments: Vec::new(),
                    segment: 0,
                    hyphen: crate::boxes::LineHyphen::None,
                })
                .collect(),
            direction: ShapingDirection::Ltr,
            marker: None,
            source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
            fields: Vec::new(),
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: crate::boxes::ParaFlow::default(),
            review_mark: None,
            source: None,
        })
    }

    fn page(blocks: Vec<LayoutBlock>) -> PageBox {
        PageBox {
            size: Size {
                width: 500.0,
                height: 800.0,
            },
            margins: Margins::uniform(50.0),
            scale: 1.0,
            blocks,
            header: None,
            footer: None,
            header_offset: 20.0,
            footer_offset: 20.0,
            footnotes: NoteBand::default(),
            endnotes: NoteBand::default(),
            hf_role: crate::boxes::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        }
    }

    /// Issue #93 — a band whose last page waits on a pending column
    /// balance: the provisional page may differ (its blocks move between
    /// columns once balanced) but must exist with the same geometry; the
    /// stable pages before it are checked complete.
    #[test]
    fn provisional_pages_are_excluded_from_the_verified_prefix() {
        let mut moved = para(0.0, 40.0, 4);
        moved.set_origin(Point { x: 220.0, y: 0.0 });
        let shallow = vec![
            page(vec![para(0.0, 30.0, 3)]),
            page(vec![para(0.0, 20.0, 2), para(20.0, 40.0, 4)]),
        ];
        let balanced = vec![
            page(vec![para(0.0, 30.0, 3)]),
            page(vec![para(0.0, 20.0, 2), moved]),
            page(vec![para(0.0, 10.0, 1)]),
        ];
        assert_eq!(
            verify_prefix(&shallow, &balanced),
            Err(FastPathMismatch::BlockGeometry { page: 1, block: 1 }),
            "without the exclusion the balance reads as a mismatch"
        );
        assert_eq!(verify_prefix_open(&shallow, &balanced, Some(1)), Ok(()));
        assert!(verify_prefix_open(&shallow, &balanced, None).is_err());
        /* A stable page must still match, and match COMPLETELY. */
        let mut grew = balanced.clone();
        grew[0].blocks.push(para(30.0, 10.0, 1));
        assert_eq!(
            verify_prefix_open(&shallow, &grew, Some(1)),
            Err(FastPathMismatch::BlockCount {
                page: 0,
                shorter: 1,
                longer: 2
            })
        );
        /* A provisional page still has to exist with the same geometry. */
        let mut other = balanced.clone();
        other[1].size.width = 400.0;
        assert_eq!(
            verify_prefix_open(&shallow, &other, Some(1)),
            Err(FastPathMismatch::PageGeometry { page: 1 })
        );
        assert!(verify_prefix_open(&shallow, &balanced[..1], Some(1)).is_err());
    }

    #[test]
    fn identical_bands_verify() {
        let a = vec![page(vec![para(0.0, 30.0, 3), para(30.0, 20.0, 2)])];
        let b = a.clone();
        assert_eq!(verify_prefix(&a, &b), Ok(()));
        assert_eq!(geometry_fingerprint(&a), geometry_fingerprint(&b));
    }

    #[test]
    fn shallower_band_is_a_prefix_of_the_deeper_one() {
        let shallow = vec![
            page(vec![para(0.0, 30.0, 3)]),
            page(vec![para(0.0, 20.0, 2)]),
        ];
        let deep = vec![
            page(vec![para(0.0, 30.0, 3)]),
            page(vec![para(0.0, 20.0, 2), para(20.0, 40.0, 4)]),
            page(vec![para(0.0, 10.0, 1)]),
        ];
        assert_eq!(verify_prefix(&shallow, &deep), Ok(()));
    }

    #[test]
    fn committed_page_block_count_mismatch_is_rejected() {
        let shallow = vec![page(vec![para(0.0, 30.0, 3)]), page(vec![])];
        let deep = vec![
            page(vec![para(0.0, 30.0, 3), para(30.0, 5.0, 1)]),
            page(vec![]),
        ];
        assert_eq!(
            verify_prefix(&shallow, &deep),
            Err(FastPathMismatch::BlockCount {
                page: 0,
                shorter: 1,
                longer: 2
            })
        );
    }

    #[test]
    fn block_geometry_drift_is_rejected() {
        let shallow = vec![page(vec![para(0.0, 30.0, 3)])];
        let deep = vec![page(vec![para(1.0, 30.0, 3)])];
        assert_eq!(
            verify_prefix(&shallow, &deep),
            Err(FastPathMismatch::BlockGeometry { page: 0, block: 0 })
        );
        assert_ne!(geometry_fingerprint(&shallow), geometry_fingerprint(&deep));
    }

    #[test]
    fn page_geometry_and_page_count_are_checked() {
        let mut other = page(vec![]);
        other.size.height = 900.0;
        assert_eq!(
            verify_prefix(&[page(vec![])], &[other]),
            Err(FastPathMismatch::PageGeometry { page: 0 })
        );
        assert_eq!(
            verify_prefix(&[page(vec![]), page(vec![])], &[page(vec![])]),
            Err(FastPathMismatch::PageCount {
                shorter: 2,
                longer: 1
            })
        );
        /* The shorter band's last page holding MORE blocks than the
        deeper band's same page is not a prefix either. */
        assert_eq!(
            verify_prefix(
                &[page(vec![para(0.0, 30.0, 3), para(30.0, 5.0, 1)])],
                &[page(vec![para(0.0, 30.0, 3)])]
            ),
            Err(FastPathMismatch::EndPosition { page: 0 })
        );
    }

    /* ---------- issue #81 — page-reference post-pass ---------- */

    #[test]
    fn page_refs_converge_in_two_rounds_when_stamping_is_neutral() {
        let mut calls = 0;
        let out = converge_page_refs(1, |_prev: Option<&Vec<u32>>| {
            calls += 1;
            vec![1, 3, 5]
        });
        assert_eq!(out.refs, vec![1, 3, 5]);
        assert_eq!(out.rounds, 2);
        assert_eq!(calls, 2);
        assert!(out.degraded.is_none());
    }

    #[test]
    fn page_refs_rerun_once_when_the_stamp_moves_the_headings() {
        /* The placeholder stamp (None) observes page 2; stamping 2 grows
        the TOC and the heading lands on 3; stamping 3 is stable. */
        let out = converge_page_refs(1, |prev: Option<&u32>| match prev {
            None => 2,
            Some(_) => 3,
        });
        assert_eq!(out.refs, 3);
        assert_eq!(out.rounds, 3);
        assert!(out.degraded.is_none());
    }

    #[test]
    fn oscillating_page_refs_hit_the_cap_and_terminate() {
        /* Stamping n observes n + 1 forever — a pathological document
        whose TOC height flips the heading page on every stamp. */
        let mut calls = 0u32;
        let out = converge_page_refs(1, |prev: Option<&u32>| {
            calls += 1;
            prev.map_or(1, |p| p + 1)
        });
        assert_eq!(calls, 3, "2 + max_reruns rounds, never more");
        assert_eq!(out.refs, 3);
        let d = out.degraded.expect("cap note");
        assert_eq!(d.reason, DegradeReason::PageRefCap);
        assert_eq!(d.reason.as_str(), "PAGE_REF_CAP");
    }

    /* ---------- issue #129 — per-page note relabelling ---------- */

    #[test]
    fn stamped_labels_that_already_agree_cost_one_layout() {
        let mut calls = 0;
        let out = converge_stamped(vec![1, 2], 1, DegradeReason::NoteRestartCap, |s| {
            calls += 1;
            s.clone()
        });
        assert_eq!((calls, out.rounds, out.refs), (1, 1, vec![1, 2]));
        assert!(out.degraded.is_none());
    }

    #[test]
    fn stamped_labels_converge_on_the_second_layout() {
        /* Document order says [1, 2]; the pages call for [1, 1] (a
        restart), and laying out [1, 1] still calls for [1, 1]. */
        let out = converge_stamped(vec![1, 2], 1, DegradeReason::NoteRestartCap, |_| vec![1, 1]);
        assert_eq!((out.rounds, out.refs), (2, vec![1, 1]));
        assert!(out.degraded.is_none());
    }

    #[test]
    fn oscillating_stamped_labels_rerun_once_then_keep_the_last_stamp() {
        /* Every stamp moves a reference: n calls for n + 1 forever. */
        let mut calls = 0u32;
        let out = converge_stamped(0u32, 1, DegradeReason::NoteRestartCap, |s| {
            calls += 1;
            s + 1
        });
        assert_eq!(calls, 3, "2 + max_reruns layouts, never more");
        assert_eq!(out.refs, 2, "the stamp the last layout painted");
        let d = out.degraded.expect("cap note");
        assert_eq!(d.reason, DegradeReason::NoteRestartCap);
        assert_eq!(d.reason.as_str(), "NOTE_RESTART_CAP");
    }
}
