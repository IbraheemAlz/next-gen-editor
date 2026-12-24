//! Issues #462 / #65 — navigation that reaches past the lazily laid-out
//! band expands the band SYNCHRONOUSLY, inside the command that needs
//! it, before the move or the hit resolves.
//!
//! Lazy pagination (`LazyLayoutState` + `Command::ExpandLayout`) lays out
//! only the viewport band plus a runway; the shell's scroll asks for more.
//! A burst of ArrowDown presses outruns that scroll, so the caret used to
//! park on the band's last line (#462), and a click on a page past the
//! band guessed the missing page tops from A4 and could clamp onto the
//! wrong page (#65). Both now go through [`Engine::lazy_nav_expand_until`]:
//! raise `min_target_y`, rebuild the band through
//! `ensure_layout_snapshot` — so every growth is the verified fast path of
//! `.claude/rules/render.md` (`verify_prefix_open`, the keep-with-next cull
//! deferral and provisional pages all apply unchanged) — and repeat with a
//! geometrically growing target until the predicate holds or the layout is
//! full. Bounded twice (`.claude/rules/render.md`, issue #87 / #499): by
//! construction — every round must grow the band (more pages or fewer
//! unlaid blocks); a round that does not means no deeper target can (the
//! cull's running height sits above the band, e.g. an oversize line), and
//! the loop falls back to ONE target-less full layout, noted as
//! `NavExpansionStalled` — and by the round cap, which takes the same
//! fallback. A target-less build never culls, so the fallback always
//! ends the loop; a hard iteration cap backstops even that. The reply of
//! the command is then built over the grown band, so it already carries
//! the final caret and geometry — one round-trip, no shell retry.

use super::*;

/// Settled pages the band must hold BELOW the caret's page: the next line
/// a vertical step can reach is at most one page away (a block's lines
/// are all laid once its last page is, and the following block starts on
/// that page or the next).
const NAV_PAGES_AHEAD: usize = 1;

/// Expansion rounds before the backstop full layout. Each round but the one
/// that aims at a block's place ([`Aim::Block`]) at least doubles the target, so
/// 24 rounds span far more than any real document
/// (the cold-open band × 2^24); a full layout always ends the loop sooner.
const MAX_EXPAND_ROUNDS: u32 = 24;

/// Issue #499 — the hard cap on builds inside one expansion: every band
/// round plus the one target-less fallback. Unreachable while the
/// fallback is target-less (it never culls); hitting it keeps the band
/// as it is (navigation then resolves on the nearest laid line) and
/// notes `NavExpansionStalled` — never a hang.
const MAX_EXPAND_BUILDS: u32 = MAX_EXPAND_ROUNDS + 2;

/// Ceiling of a band's cull target (layout pt at scale 1), so the
/// doubling and `× scale` stay finite. Reaching it does NOT make the band
/// a full layout (issue #499: the cull compares the paginator's running
/// height, which an oversize line can push past any target) — the
/// target-less fallback of [`Engine::lazy_nav_expand_until`] does.
const MAX_BAND_TARGET_PT: f32 = 1.0e30;

/// Where a `PageDown` / `PageUp` lands: the caret, the column it carries
/// (`SelectionState::ideal_x`) and the line it is drawn on.
type PageStep = (BridgeLogicalPos, Option<f32>, LineHint);

/// Issue #1032 — the depth a run of `PageDown` / `PageUp` presses aims at. A
/// step lands on the line at its depth, not at the same place of it, so steps
/// from line to line drifted: two down and two up ended two lines off. The
/// run counts its steps from the line it began on; as many up as down meet it
/// again. Any other key or click ends it (`apply`), and so does whatever
/// moves the line the caret is on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageRun {
    from: f32,
    steps: i32,
    /// One step; another height of the view starts from where the run is.
    step: f32,
    /// Where the line it landed on begins.
    line: f32,
}

impl PageRun {
    fn at(line: f32) -> Self {
        Self {
            from: line,
            steps: 0,
            step: 0.0,
            line,
        }
    }

    fn depth(&self) -> f32 {
        self.from + self.steps as f32 * self.step
    }

    /// One more `step`, `down` or up: the depth it aims at.
    fn go(&mut self, step: f32, down: bool) -> f32 {
        if self.step != step {
            (self.from, self.steps, self.step) = (self.depth(), 0, step);
        }
        self.steps = self.steps.saturating_add(if down { 1 } else { -1 });
        self.depth()
    }
}

/// Issue #1451 — what a command does about the end of the selection it leaves
/// when that is behind the pages laid out so far. The pages always go as far as
/// a caret; the end of a selection may be where nobody went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FarEnd {
    /// It stays off the pages: Ctrl+A, and what is done to all of the text then.
    #[default]
    Stays,
    /// The pages are laid out down to it.
    Reached,
    /// The same, unless the selection begins on a page that is laid out: an Undo
    /// that selects long text again shows where it begins.
    ReachedWithStart,
}

impl FarEnd {
    /// `was_off`: the selection the command starts from ends there already.
    pub(crate) fn of(kind: bridge::CommandKind, was_off: bool) -> Self {
        use bridge::CommandKind::{Redo, Undo};
        let meta = kind.meta();
        match kind {
            _ if was_off && meta.mutates_doc => Self::Stays,
            Undo | Redo => Self::ReachedWithStart,
            _ if meta.mutates_doc || meta.reveals_caret => Self::Reached,
            _ => Self::Stays,
        }
    }
}

/// `PageDown` and `PageUp`, with Shift too: the keys of a [`PageRun`].
pub(crate) fn is_page_key(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::MoveCaret {
            direction: MoveDirection::PageDown | MoveDirection::PageUp,
            ..
        }
    )
}

/// What one expansion round lays out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NavBuild {
    /// A viewport-culled band at `min_target_y`.
    Band,
    /// A full layout: no cull target at all.
    Full,
}

/// What a growth of the band aims at ([`Engine::lazy_nav_expand_until`]). A
/// round that falls short is followed by one twice as deep.
#[derive(Clone, Copy)]
enum Aim {
    /// So deep, in layout pt at scale 1.
    Depth(f32),
    /// Issue #1451 — a top-level block, however far behind the band: as soon as
    /// a round is deep enough for it, the place it stands at if the text up to
    /// there is as tall as the text of the band. Twice as deep would lay out up
    /// to as many pages behind it as there are in front.
    Block(u32),
    /// The whole document (`Ctrl+End`).
    End,
}

/// Height of a laid band in device px (inter-page gaps included).
fn band_height_px(s: &LayoutSnapshot, gap: f32) -> f32 {
    if s.pages.is_empty() {
        return 0.0;
    }
    s.pages.iter().map(|p| p.size.height + gap).sum::<f32>() - gap
}

/// Bottom edge (device px from the document top) of band page `k`.
fn page_bottom_px(s: &LayoutSnapshot, k: usize, gap: f32) -> f32 {
    s.pages
        .iter()
        .take(k + 1)
        .map(|p| p.size.height + gap)
        .sum::<f32>()
        - gap
}

/// The top-level body block an engine path starts in.
pub(crate) fn top_block_of(path: &EngineBlockPath) -> Option<u32> {
    match path.steps.first() {
        Some(engine::PathStep::Block(i)) => Some(*i),
        _ => None,
    }
}

/// Pages of the band that are final: everything before the first
/// provisional page (issue #93 / #181 — a pending column balance or note
/// continuation that a longer band rewrites).
fn settled_pages(s: &LayoutSnapshot) -> usize {
    s.info
        .open_from_page
        .map_or(s.pages.len(), |o| o.min(s.pages.len()))
}

/// Pages of the band that are final AND complete: a culled band's last
/// page is the one the cull stopped in, so it holds only part of what a
/// longer band puts there.
fn complete_pages(s: &LayoutSnapshot) -> usize {
    if s.info.is_full_layout {
        s.pages.len()
    } else {
        settled_pages(s).min(s.pages.len().saturating_sub(1))
    }
}

/// The last band page holding (part of) top-level block `block`.
pub(crate) fn last_page_of_block(s: &LayoutSnapshot, block: u32) -> Option<usize> {
    s.page_paths
        .iter()
        .rposition(|paths| paths.iter().any(|p| top_block_of(p) == Some(block)))
}

/// The last band page a note or a text box of the body stands on.
fn last_page_of_story(s: &LayoutSnapshot, story: &StoryTarget) -> Option<usize> {
    let mut pages = s.pages.iter().zip(&s.page_paths);
    pages.rposition(|(page, paths)| story.is_on(page, paths))
}

/// How deep, in device px, top-level block `block` ends: its last page's bottom
/// edge, or, behind the band, the place [`Aim::Block`] takes it to stand at.
fn block_depth_px(s: &LayoutSnapshot, block: u32, gap: f32) -> f32 {
    if let Some(k) = last_page_of_block(s, block) {
        return page_bottom_px(s, k, gap);
    }
    let last = s.facts.iter().rev().find_map(|f| f.blocks);
    let laid = last.map_or(1.0, |(_, last)| last as f32 + 1.0);
    band_height_px(s, gap) * ((block as f32 + 1.0) / laid).max(1.0)
}

/// Whether the band covers a caret inside top-level block `block`: the
/// block's last page plus [`NAV_PAGES_AHEAD`] page(s) below it are laid
/// and settled.
fn band_covers_block(s: &LayoutSnapshot, block: u32) -> bool {
    last_page_of_block(s, block).is_some_and(|k| k + NAV_PAGES_AHEAD < settled_pages(s))
}

/// Whether the text of top-level block `block` goes on behind the pages of the
/// band that are final. Asked at every key: it looks at the last page, not for
/// the block. One that shows on no page (a hidden paragraph) is not behind them.
fn goes_on_behind(s: &LayoutSnapshot, block: u32) -> bool {
    let (laid, open) = s.facts.split_at(settled_pages(s));
    let last = laid.iter().rev().find_map(|f| f.blocks);
    let next = open.iter().find_map(|f| f.blocks);
    last.is_none_or(|(_, last)| last < block) || next.is_some_and(|(first, _)| first <= block)
}

/// How far a line is from the depth `y`; `0.0` when `y` is on it.
pub(crate) fn depth_dist(l: &LineGeom, y: f32) -> f32 {
    let (top, bottom) = (l.top(), l.bottom());
    if y >= top && y < bottom {
        0.0
    } else {
        (top - y).abs().min((bottom - y).abs())
    }
}

/// The line a step to the depth `y` lands on from the line at the depth
/// `from`, `down` or up: the line at that depth in the column under the ideal
/// x, else the nearest by depth; ties (same-row table cells) by distance to
/// the ideal x.
pub(crate) fn line_at_depth(
    geom: &[LineGeom],
    y: f32,
    from: f32,
    ideal: f32,
    down: bool,
) -> Option<&LineGeom> {
    let everywhere = vec![true; geom.len()];
    reachable_line_at_depth(geom, y, from, ideal, down)
        .or_else(|| nearest_at_depth(geom, &everywhere, y, from, ideal, down))
}

/// [`line_at_depth`] among the lines the ideal x reaches ([`reachable_at_x`])
/// in the page column under it.
pub(crate) fn reachable_line_at_depth(
    geom: &[LineGeom],
    y: f32,
    from: f32,
    ideal: f32,
    down: bool,
) -> Option<&LineGeom> {
    let under = line_columns::ColumnsUnder::new(ideal, geom);
    let tables = line_columns::TablesBeside::of(geom);
    let mut among = reachable_at_x(geom, |l| under.x_in(l));
    among.iter_mut().zip(geom).for_each(|(a, l)| {
        let x = under.x_in(l);
        *a &= under.hold(l) && l.column.lies_under(x) && !tables.part_from(l, x);
    });
    nearest_at_depth(geom, &among, y, from, ideal, down)
}

fn nearest_at_depth<'a>(
    geom: &'a [LineGeom],
    among: &[bool],
    y: f32,
    from: f32,
    ideal: f32,
    down: bool,
) -> Option<&'a LineGeom> {
    let beyond = |l: &LineGeom| {
        let ahead = if down {
            l.top() > from + 0.5
        } else {
            l.top() + 0.5 < from
        };
        /* Issue #255 — not into text nobody sees. */
        ahead && l.cut_by.is_none()
    };
    let by = |a: f32, b: f32| a.partial_cmp(&b).unwrap_or(core::cmp::Ordering::Equal);
    geom.iter()
        .zip(among)
        .filter(|(l, among)| **among && beyond(l))
        .map(|(l, _)| l)
        .min_by(|a, b| {
            by(depth_dist(a, y), depth_dist(b, y))
                .then_with(|| by(x_distance_to_line(a, ideal), x_distance_to_line(b, ideal)))
                /* A line that begins at `y`, not the end of the one above. */
                .then_with(|| by((a.top() - y).abs(), (b.top() - y).abs()))
        })
}

impl Engine {
    /// Lazy navigation runs for the BODY story under a cached layout
    /// config. Header / footer / note / text-box stories lay out their
    /// own geometry (the page they live on is already painted).
    fn lazy_nav_active(&self) -> bool {
        self.layout_cfg.is_some() && matches!(self.active_story, StoryTarget::Body)
    }

    /// Grow the laid band until `covered` holds for it (or every block is
    /// laid). `aim` gives the first round's cull target in layout pt at
    /// scale 1; it is floored at one `LAYOUT_BUFFER_PT` past both the
    /// band's end and the current target, so a round is never a no-op bump
    /// (the #65 retry was one whenever its A4 guess fell short of the
    /// existing target). Later rounds double the target. Returns whether
    /// `min_target_y` moved — the caller then repaints so the new pages
    /// reach the shell.
    ///
    /// Issue #499 — bounded BY CONSTRUCTION, not by the target: the floor
    /// puts the cull budget past the band's end, so a band whose content
    /// stays inside its pages always grows. A round that leaves the band
    /// exactly as it was (same pages, same unlaid blocks) proves the cull's
    /// running height sits above any target (an oversize line's cursor
    /// runs far past its page — the #499 input set a 1e33 pt font), so
    /// raising the target again could never help: the loop falls back to
    /// one target-less full layout (`NavBuild::Full`, which never culls)
    /// and notes `NavExpansionStalled` on it. The round cap takes the same
    /// fallback, and [`MAX_EXPAND_BUILDS`] backstops the whole loop.
    ///
    /// After a round that ends in a FULL layout, `min_target_y` is lowered
    /// back to the real document height (never below where it started):
    /// it stays the honest high-water mark of how deep the session went,
    /// exactly as if the user had scrolled there, and the full snapshot
    /// keeps serving every target (`ensure_layout_snapshot` short-circuits
    /// on `is_full_layout`), so lowering it costs no rebuild.
    fn lazy_nav_expand_until(
        &mut self,
        aim: Aim,
        covered: impl Fn(&LayoutSnapshot) -> bool,
    ) -> Result<bool, Box<Event>> {
        let scale = self.scale().max(f32::MIN_POSITIVE);
        let gap = render::scene::PAGE_GAP_PT * scale;
        let start = self.lazy_layout.min_target_y;
        let (mut build, mut want, mut block) = match aim {
            Aim::Depth(first) => (NavBuild::Band, first, None),
            Aim::Block(block) => (NavBuild::Band, 2.0 * start, Some(block)),
            Aim::End => (NavBuild::Full, MAX_BAND_TARGET_PT, None),
        };
        let mut rounds = 0u32;
        let mut builds = 0u32;
        let mut stalled = false;
        /* The band's progress mark after the previous round. */
        let mut last_mark: Option<(usize, u32)> = None;
        loop {
            builds += 1;
            let target = match build {
                NavBuild::Band => Some(self.lazy_layout.min_target_y * scale),
                NavBuild::Full => None,
            };
            self.ensure_layout_snapshot(scale, false, target)?;
            let (done, full, band_pt, mark, depth) = {
                let snap = self.layout_snapshot.borrow();
                let s = snap
                    .as_ref()
                    .expect("ensure_layout_snapshot populated the memo");
                let full = s.info.is_full_layout;
                (
                    full || covered(s),
                    full,
                    band_height_px(s, gap) / scale,
                    (s.pages.len(), s.info.remaining_blocks),
                    block.map(|b| block_depth_px(s, b, gap) / scale + LAYOUT_BUFFER_PT),
                )
            };
            let capped = !done && builds >= MAX_EXPAND_BUILDS;
            if stalled || capped {
                self.note_nav_expansion_stalled();
            }
            if done || capped {
                if full {
                    let floor = band_pt.max(start);
                    if build == NavBuild::Full || self.lazy_layout.min_target_y > floor {
                        self.lazy_layout.min_target_y = floor;
                    }
                }
                return Ok(self.lazy_layout.min_target_y != start);
            }
            rounds += 1;
            /* By construction: the floor below put this round's budget
            past the previous band's end, so an unchanged band is a proof
            that no target grows it. */
            stalled = last_mark == Some(mark);
            last_mark = Some(mark);
            if stalled || rounds > MAX_EXPAND_ROUNDS {
                build = NavBuild::Full;
                continue;
            }
            if let Some(depth) = depth.filter(|&depth| depth < want) {
                (want, block) = (depth, None);
            }
            let floor = band_pt.max(self.lazy_layout.min_target_y) + LAYOUT_BUFFER_PT;
            self.lazy_layout.min_target_y = want.max(floor).min(MAX_BAND_TARGET_PT);
            want = (2.0 * self.lazy_layout.min_target_y).min(MAX_BAND_TARGET_PT);
        }
    }

    /// Issue #499 — record a stalled navigation expansion on the laid
    /// snapshot, so the next `Painted` carries it (`layout_degraded`) like
    /// every other layout self-defense note.
    fn note_nav_expansion_stalled(&self) {
        if let Some(s) = self.layout_snapshot.borrow_mut().as_mut() {
            let note = LayoutDegraded {
                reason: LayoutDegradeReason::NavExpansionStalled,
                page: None,
            };
            if !s.info.degradations.contains(&note) {
                s.info.degradations.push(note);
            }
        }
    }

    /// Issue #462 — make the band cover a caret at `pos`: its block's last
    /// page plus [`NAV_PAGES_AHEAD`] settled page(s) below it. It aims one
    /// `LAYOUT_BUFFER_PT` past the bottom of the caret's page, so a walk
    /// down the document re-expands about once per buffer of travel, not
    /// once per line.
    pub(crate) fn lazy_nav_reach_pos(
        &mut self,
        pos: &BridgeLogicalPos,
    ) -> Result<bool, Box<Event>> {
        if !self.lazy_nav_active() {
            return Ok(false);
        }
        let Some(BridgePathStep::Block { idx: block }) = pos.path.steps.first().cloned() else {
            return Ok(false);
        };
        self.lay_out_to_block(block)
    }

    /// Issue #1451 — lay out down to the caret, or the end of a selection, that
    /// an answer is about to place. An edit can leave it behind the pages laid
    /// out so far (a long paste, page breaks in a row, an Undo, other paper): it
    /// is on no page then, and nobody scrolls to a place that is not there.
    /// Every answer that says where the selection is comes through here
    /// (`selection_reply`), so no command has to think of it. A caret on the
    /// pages costs a look at the last one.
    pub(crate) fn lay_out_to_selection(&mut self, sel: &SelectionState) -> Result<(), Box<Event>> {
        /* A replay has no pages. */
        if self.layout_cfg.is_none() {
            return Ok(());
        }
        if std::env::var_os("TRY_WITHOUT").is_some() {
            return Ok(());
        } // TEMPORARY
        self.ensure_layout_snapshot(self.scale(), false, self.band_target())?;
        let behind = self.is_behind_pages(&sel.caret);
        let goes = match self.lazy_layout.far_end {
            _ if sel.anchor == sel.caret => true,
            FarEnd::Stays => false,
            FarEnd::Reached => true,
            FarEnd::ReachedWithStart => self.is_behind_pages(&sel.anchor),
        };
        self.lazy_layout.ends_off_pages = behind && !goes;
        if !behind || !goes {
            return Ok(());
        }
        let story = self.active_story.clone();
        let laid_out = self.lazy_layout.min_target_y;
        if story == StoryTarget::Body {
            self.lazy_nav_reach_pos(&self.settled_pos(&sel.caret))?;
        } else if let Some(band) = story.band() {
            self.lazy_nav_reach_page(band.page)?;
        } else {
            self.lazy_nav_reach_shown(|s| last_page_of_story(s, &story))?;
        }
        if self.lazy_layout.min_target_y != laid_out {
            self.maybe_repaint_result()?;
        }
        Ok(())
    }

    /// Whether the line of `pos`, a place in the open story, is behind the pages
    /// laid out so far, or on one that is not final.
    fn is_behind_pages(&self, pos: &BridgeLogicalPos) -> bool {
        let snap = self.layout_snapshot.borrow();
        let Some(s) = snap.as_ref().filter(|s| !s.info.is_full_layout) else {
            return false;
        };
        if let Some(band) = self.active_story.band() {
            return band.page as usize >= s.pages.len();
        }
        if self.story_active() {
            return last_page_of_story(s, &self.active_story).is_none_or(|k| k >= settled_pages(s));
        }
        match pos.path.steps.first() {
            Some(&BridgePathStep::Block { idx }) => goes_on_behind(s, idx),
            _ => false,
        }
    }

    /// [`Self::lazy_nav_reach_pos`] for a body block, whichever story is
    /// being edited: the page a story hangs on (issue #866).
    pub(crate) fn lay_out_to_block(&mut self, block: u32) -> Result<bool, Box<Event>> {
        self.lazy_nav_expand_until(Aim::Block(block), |s| band_covers_block(s, block))
    }

    /// Issue #845 — make the band reach whatever `shown` finds in it (it
    /// answers the band page showing the thing), with
    /// [`NAV_PAGES_AHEAD`] settled page(s) below. Answers that page; `None`
    /// when the whole document is laid and no page shows it. Works for any
    /// story: a header, a note and a text box are on body pages.
    pub(crate) fn lazy_nav_reach_shown(
        &mut self,
        shown: impl Fn(&LayoutSnapshot) -> Option<usize>,
    ) -> Result<Option<usize>, Box<Event>> {
        let covered = |s: &LayoutSnapshot| {
            shown(s)
                .is_some_and(|k| s.info.is_full_layout || k + NAV_PAGES_AHEAD < settled_pages(s))
        };
        self.lazy_nav_expand_until(Aim::Depth(self.lazy_layout.min_target_y), covered)?;
        Ok(self.layout_snapshot.borrow().as_ref().and_then(shown))
    }

    /// Issue #462 — `Ctrl+End`: lay out the whole document (one full
    /// layout; the paginator's own page-count / watchdog bounds apply).
    fn lazy_nav_reach_end(&mut self) -> Result<bool, Box<Event>> {
        if !self.lazy_nav_active() {
            return Ok(false);
        }
        self.lay_out_to_end()
    }

    /// Lay out the whole document, whichever story is being edited.
    pub(crate) fn lay_out_to_end(&mut self) -> Result<bool, Box<Event>> {
        self.lazy_nav_expand_until(Aim::End, |_| false)
    }

    /// Issue #501 — scroll-driven growth through the same routine. A paint
    /// (`RequestPaint`, and `ExpandLayout`, which paints) asks for the band
    /// to reach `min_target_y` — the high-water mark `SetViewport` /
    /// `ExpandLayout` raise. The paginator's cull normally satisfies that
    /// in the one build the paint makes anyway; when it cannot (a running
    /// height that passes every target) the band did not grow and nothing
    /// said so. Here the band is checked first and, only when it falls
    /// short, grown by [`Self::lazy_nav_expand_until`] — its progress
    /// bound, full-layout fallback and `NavExpansionStalled` note apply
    /// unchanged. Returns whether `min_target_y` moved.
    pub(crate) fn lazy_expand_to_viewport(&mut self) -> Result<bool, Box<Event>> {
        if !self.lazy_nav_active() {
            return Ok(false);
        }
        let scale = self.scale().max(f32::MIN_POSITIVE);
        let gap = render::scene::PAGE_GAP_PT * scale;
        let want_pt = self.lazy_layout.min_target_y;
        /* The same build `render_document` makes next (composition
        included), so the common path costs a cache hit. */
        self.ensure_layout_snapshot(scale, true, Some(want_pt * scale))?;
        let reaches = |s: &LayoutSnapshot| band_height_px(s, gap) / scale >= want_pt;
        {
            let snap = self.layout_snapshot.borrow();
            let s = snap
                .as_ref()
                .expect("ensure_layout_snapshot populated the memo");
            if s.info.is_full_layout || reaches(s) {
                return Ok(false);
            }
        }
        self.lazy_nav_expand_until(Aim::Depth(want_pt), reaches)
    }

    /// Issue #65 — make the band reach body page `page_idx` (0-based). The
    /// first round estimates the missing pages from the TALLEST section's
    /// real page height (never an A4 constant), and the loop keeps growing
    /// until the page is laid and complete or the layout is full, so a
    /// taller-than-estimated page can no longer leave the click on the
    /// previous page.
    /// On return the layout snapshot is populated (the caller borrows it).
    pub(crate) fn lazy_nav_reach_page(&mut self, page_idx: u32) -> Result<bool, Box<Event>> {
        let want_pages = page_idx as usize + 1;
        let scale = self.scale().max(f32::MIN_POSITIVE);
        let gap = render::scene::PAGE_GAP_PT * scale;
        self.ensure_layout_snapshot(scale, false, Some(self.lazy_layout.min_target_y * scale))?;
        let page_pt = self.tallest_section_page_pt() + render::scene::PAGE_GAP_PT;
        let first = {
            let snap = self.layout_snapshot.borrow();
            let s = snap
                .as_ref()
                .expect("ensure_layout_snapshot populated the memo");
            if complete_pages(s) >= want_pages {
                return Ok(false);
            }
            /* At least one page: a clicked page that is the partial last
            one needs the band to run past it. */
            let missing = want_pages.saturating_sub(s.pages.len()).max(1);
            band_height_px(s, gap) / scale + missing as f32 * page_pt
        };
        /* The clicked page must be COMPLETE (not the page the cull
        stopped in), or a click low on it would resolve onto the last
        laid line above. */
        self.lazy_nav_expand_until(Aim::Depth(first), |s| complete_pages(s) >= want_pages)
    }

    /// The tallest page (layout pt) any section of the document uses.
    fn tallest_section_page_pt(&self) -> f32 {
        let tallest = self.with_cached_sections(|sections| {
            sections
                .iter()
                .map(|s| s.geometry.height.max(s.geometry.width))
                .fold(0.0f32, f32::max)
        });
        if tallest.is_finite() && tallest > 0.0 {
            tallest
        } else {
            engine::PageGeometry::a4().height
        }
    }

    /// Issue #462 — `Command::MoveCaret` over a band that reaches the
    /// move's target. Before the move, the band is grown to cover the
    /// caret's page and the settled page below it (`Ctrl+End`: the whole
    /// document), so a vertical walk always finds the next line
    /// (`PageDown` grows it further inside [`Self::page_step`]); after it,
    /// the same rule is applied to the NEW caret. When the band grew the
    /// document is repainted (the worker's `paint_geometry_seq` broadcast
    /// then carries the new pages to the shell) and, if it grew after the
    /// move, the reply is rebuilt over the grown band so the caret rect is
    /// exact. Shift-extension takes the same path (`extend`).
    pub(crate) fn do_move_caret_reaching(
        &mut self,
        direction: MoveDirection,
        extend: bool,
    ) -> Event {
        let start = self.lazy_layout.min_target_y;
        let pre = match direction {
            MoveDirection::DocEnd => self.lazy_nav_reach_end(),
            _ => match self.selection.as_ref().map(|s| s.caret.clone()) {
                Some(caret) => self.lazy_nav_reach_pos(&caret),
                None => Ok(false),
            },
        };
        if let Err(e) = pre {
            return *e;
        }
        let evt = self.do_move_caret(direction, extend);
        let grew_after = if matches!(evt, Event::SelectionChanged { .. }) {
            match self.selection.as_ref().map(|s| s.caret.clone()) {
                Some(caret) => match self.lazy_nav_reach_pos(&caret) {
                    Ok(g) => g,
                    Err(e) => return *e,
                },
                None => false,
            }
        } else {
            false
        };
        let grew = self.lazy_layout.min_target_y != start;
        if grew && let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        if grew_after {
            return self.selection_changed();
        }
        evt
    }

    /// Issue #462 — the `PageDown` / `PageUp` target: the line one
    /// viewport height (`LazyLayoutState::viewport_h`, the shell's last
    /// `SetViewport`) below / above the caret's line, snapped to the
    /// carried ideal-x column like `Down` / `Up`. `PageDown` first grows
    /// the band until its settled pages reach that depth, so the target
    /// line is laid before it is chosen. Past the document's end / start
    /// the last / first line is the target (Word parity). Epic #555 — the
    /// caret's line is the one [`caret_line`] resolves (its line hint), a
    /// target inside a table is a line of the cell under the ideal x
    /// ([`reachable_at_x`]), and the answer carries the [`LineHint`] that
    /// keeps the caret on the line it landed on.
    pub(crate) fn page_step(
        &mut self,
        sel: &SelectionState,
        down: bool,
    ) -> Result<PageStep, Box<Event>> {
        /* Issue #569 — in a header / footer they walk the part's page
        instances instead (clean-room cursor memo §5). */
        if let Some(step) = self.band_page_step(sel, down)? {
            return Ok(step);
        }
        let scale = self.scale().max(f32::MIN_POSITIVE);
        let gap = render::scene::PAGE_GAP_PT * scale;
        let caret = &sel.caret;
        let hint = self.caret_line_hint;
        let (cur_y, cur_h, ideal, column) = {
            let geom = self.geometry_at_caret(caret)?;
            let Some(cur) = caret_line(&geom, caret, hint) else {
                return Ok((caret.clone(), sel.ideal_x, hint));
            };
            /* Issue #1061 — the column of turned text is its own. */
            let ideal = sel
                .ideal_x
                .filter(|_| cur.turn.is_none())
                .unwrap_or_else(|| {
                    cur.page_x(self.caret_x_on(cur, cut_lines::drawn_at(cur, caret)))
                });
            (cur.top(), cur.height, ideal, cur.column)
        };
        let step = (self.lazy_layout.viewport_h * scale).max(cur_h);
        let run = self.lazy_layout.page_run.filter(|r| r.line == cur_y);
        let mut run = run.unwrap_or_else(|| PageRun::at(cur_y));
        let target_y = run.go(step, down);
        if down && self.lazy_nav_active() {
            /* Settled pages down to one line past the target depth. */
            let need = target_y + cur_h;
            self.lazy_nav_expand_until(Aim::Depth(need / scale + LAYOUT_BUFFER_PT), |s| {
                let complete = complete_pages(s);
                complete > 0 && page_bottom_px(s, complete - 1, gap) >= need
            })?;
        }
        let geom = self.geometry_at_depth(target_y, cur_y, ideal, down)?;
        let line = line_at_depth(&geom, target_y, cur_y, ideal, down)
            .or_else(|| line_columns::end_of_flow(&geom, &column, down));
        Ok(match line {
            Some(line) => {
                /* Past the last (first) line there is nothing to come back
                from: the next step starts at the line it stopped on. */
                self.lazy_layout.page_run = Some(match self.is_past_the_text(target_y, down)? {
                    true => PageRun::at(line.top()),
                    false => PageRun {
                        line: line.top(),
                        ..run
                    },
                });
                let at = line.landing_x(ideal, down);
                let offset = nearest_slot_by_x(&line.slots, at).map_or(line.start_byte, |s| s.byte);
                (
                    BridgeLogicalPos {
                        path: line.path.clone(),
                        offset,
                    },
                    Some(ideal).filter(|_| line.turn.is_none()),
                    LineHint::for_line(line, offset),
                )
            }
            None => (caret.clone(), Some(ideal), hint),
        })
    }

    /// Issue #569 (clean-room cursor memo §5: "In header editing they walk
    /// the part instances page by page") — `PageDown` / `PageUp` while a
    /// header or footer is edited. The story's geometry is ONE page's band
    /// (`story_geometry`), so the viewport step never found a line and the
    /// caret stayed. The story re-anchors on the nearest page below / above
    /// that shows the SAME part (its next / previous instance — a page
    /// showing another part, a different first page or the other parity of
    /// an even / odd pair, is passed over), as the band click re-anchors,
    /// without its entry caret: the caret keeps its line of the part, and
    /// the sticky x (kept, like every vertical move) picks the stop on that
    /// line of the new instance — a page field may lay it out differently
    /// there. With no further instance the caret stays. `PageDown` grows
    /// the lazy band page by page until the next instance is laid (or the
    /// document ends). `None` outside a header / footer: notes and text
    /// boxes keep the viewport step.
    fn band_page_step(
        &mut self,
        sel: &SelectionState,
        down: bool,
    ) -> Result<Option<PageStep>, Box<Event>> {
        let (rid, from, is_header) = match &self.active_story {
            StoryTarget::Header { rid, page, .. } => (rid.clone(), *page, true),
            StoryTarget::Footer { rid, page, .. } => (rid.clone(), *page, false),
            StoryTarget::Body | StoryTarget::Note { .. } | StoryTarget::TextBox { .. } => {
                return Ok(None);
            }
        };
        let caret = &sel.caret;
        let hint = self.caret_line_hint;
        /* The caret's line (index into the band's lines) and the column. */
        let (line_idx, ideal) = {
            let geom = self.document_geometry()?;
            match caret_line(&geom, caret, hint) {
                Some(cur) => (
                    geom.iter().position(|l| core::ptr::eq(l, cur)),
                    sel.ideal_x
                        .unwrap_or_else(|| self.caret_x_on(cur, cut_lines::drawn_at(cur, caret))),
                ),
                None => (None, sel.ideal_x.unwrap_or(0.0)),
            }
        };
        let Some(target) = self.page_showing_part(from, &rid, is_header, down)? else {
            return Ok(Some((caret.clone(), Some(ideal), hint)));
        };
        let section_block = self.page_section_block(target);
        let role = self.page_hf_role(target);
        match &mut self.active_story {
            StoryTarget::Header {
                page,
                section_block: block,
                role: slot,
                ..
            }
            | StoryTarget::Footer {
                page,
                section_block: block,
                role: slot,
                ..
            } => {
                *page = target;
                *block = section_block;
                *slot = role;
            }
            StoryTarget::Body | StoryTarget::Note { .. } | StoryTarget::TextBox { .. } => {}
        }
        /* The anchor page is a layout input (the #43 reshape leaves the
        edited band as source text): repaint at the new instance. */
        self.maybe_repaint_result()?;
        let geom = self.document_geometry()?;
        let line = line_idx
            .and_then(|i| geom.get(i))
            .filter(|l| l.path == caret.path)
            .or_else(|| caret_line(&geom, caret, hint));
        Ok(Some(match line {
            Some(line) => {
                let offset =
                    nearest_slot_by_x(&line.slots, ideal).map_or(line.start_byte, |s| s.byte);
                (
                    BridgeLogicalPos {
                        path: line.path.clone(),
                        offset,
                    },
                    Some(ideal),
                    LineHint::for_line(line, offset),
                )
            }
            None => (caret.clone(), Some(ideal), hint),
        }))
    }

    /// Issue #569 — the nearest page after (`down`) / before `from` whose
    /// header (`is_header`) / footer band was laid from part `rid`, growing
    /// the lazy band one page at a time on the way down. `None` past the
    /// document's first / last page.
    fn page_showing_part(
        &mut self,
        from: u32,
        rid: &str,
        is_header: bool,
        down: bool,
    ) -> Result<Option<u32>, Box<Event>> {
        let mut k = from;
        loop {
            let next = if down {
                k.checked_add(1)
            } else {
                k.checked_sub(1)
            };
            let Some(next) = next else {
                return Ok(None);
            };
            k = next;
            if down {
                self.lazy_nav_reach_page(k)?;
            }
            let snap = self.layout_snapshot.borrow();
            let Some(page) = snap.as_ref().and_then(|s| s.pages.get(k as usize)) else {
                return Ok(None);
            };
            let band = if is_header {
                &page.header
            } else {
                &page.footer
            };
            if band.as_ref().and_then(|b| b.source_rid.as_deref()) == Some(rid) {
                return Ok(Some(k));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::test_engine_with_doc;

    /// `lines` one-line paragraphs ("Line N"), like the #462 report's
    /// 90-line plain-text document.
    fn lines_doc(lines: usize) -> DocumentTree {
        let mut d = DocumentTree::from_text("Line 1");
        for i in 2..=lines {
            d.blocks
                .push_back(engine::Block::Paragraph(engine::Paragraph {
                    text: format!("Line {i}"),
                    ..Default::default()
                }));
        }
        d
    }

    /// Wrapping prose, many pages long.
    fn prose(paragraphs: usize) -> DocumentTree {
        let mut d = DocumentTree::from_text("Opening paragraph of a long document.");
        for i in 1..paragraphs {
            d.blocks.push_back(engine::Block::Paragraph(engine::Paragraph {
                text: format!(
                    "Paragraph {i}: sphinx of black quartz, judge my vow; pack my box with five dozen liquor jugs."
                ),
                ..Default::default()
            }));
        }
        d
    }

    /// A small viewport keeps the lazy runway at its floor, so the band is
    /// as short as the shell can make it.
    fn small_band(engine: &mut Engine) {
        engine.lazy_layout = LazyLayoutState {
            viewport_h: 100.0,
            ..LazyLayoutState::default()
        };
        engine.invalidate_layout_snapshot();
    }

    fn caret_block(engine: &Engine) -> u32 {
        match engine
            .selection
            .as_ref()
            .expect("selection")
            .caret
            .path
            .steps
            .first()
        {
            Some(BridgePathStep::Block { idx }) => *idx,
            other => panic!("caret not in a body block: {other:?}"),
        }
    }

    fn snapshot_pages(engine: &Engine) -> (usize, bool) {
        let snap = engine.layout_snapshot.borrow();
        let s = snap.as_ref().expect("snapshot");
        (s.pages.len(), s.info.is_full_layout)
    }

    fn move_via_dispatch(engine: &mut Engine, direction: MoveDirection, extend: bool) -> Event {
        engine.do_move_caret_reaching(direction, extend)
    }

    /// The document's line pitch in points, measured through the engine:
    /// the caret-rect distance between two consecutive `Down` presses on a
    /// short throwaway document. The pitch is font-derived (issue #475),
    /// so a test that counts lines per viewport reads it instead of
    /// hard-coding a number.
    fn measured_line_pitch_pt() -> f32 {
        let mut engine = test_engine_with_doc(lines_doc(4));
        let mut ys = Vec::new();
        for _ in 0..3 {
            let Event::SelectionChanged { caret, .. } =
                move_via_dispatch(&mut engine, MoveDirection::Down, false)
            else {
                panic!("Down answers SelectionChanged");
            };
            ys.push(caret.y);
        }
        (ys[2] - ys[1]) / engine.scale()
    }

    /// Acceptance (#462): a run of ArrowDown never stops at the band's
    /// edge — 600 steps on a 900-line document land on line 601, and the
    /// band grew synchronously (no `ExpandLayout`, no viewport change).
    #[test]
    fn arrow_down_run_crosses_the_lazy_band_edge() {
        let mut engine = test_engine_with_doc(lines_doc(900));
        small_band(&mut engine);
        engine
            .ensure_layout_snapshot(
                engine.scale(),
                false,
                Some(INITIAL_COLD_OPEN_BUDGET_PT * engine.scale()),
            )
            .expect("cold band");
        let (cold_pages, cold_full) = snapshot_pages(&engine);
        assert!(
            !cold_full,
            "the cold band must be culled for this test to mean anything"
        );
        for i in 0..600 {
            let evt = move_via_dispatch(&mut engine, MoveDirection::Down, false);
            assert!(
                matches!(evt, Event::SelectionChanged { .. }),
                "step {i}: {evt:?}"
            );
        }
        assert_eq!(
            caret_block(&engine),
            600,
            "600 × Down from line 1 lands on line 601"
        );
        let (pages, _) = snapshot_pages(&engine);
        assert!(
            pages > cold_pages,
            "the band grew past the cold band ({cold_pages} → {pages})"
        );
        let snap = engine.layout_snapshot.borrow();
        assert!(
            snap.as_ref()
                .expect("snapshot")
                .info
                .degradations
                .is_empty(),
            "every growth verified as a prefix: {:?}",
            snap.as_ref().expect("snapshot").info.degradations
        );
    }

    /// The pre-#462 engine parks the caret on the band's last line: the
    /// bare `do_move_caret` (no reach) stops short on the same document.
    #[test]
    fn bare_move_without_reach_stops_at_the_band_edge() {
        let mut engine = test_engine_with_doc(lines_doc(900));
        small_band(&mut engine);
        for _ in 0..600 {
            engine.do_move_caret(MoveDirection::Down, false);
        }
        assert!(caret_block(&engine) < 600, "the bare walk is band-bounded");
    }

    /// The reply of a move that crossed the band edge carries a caret rect
    /// on the caret's real line (not the page-margin fallback).
    #[test]
    fn reply_caret_rect_is_exact_after_growth() {
        let mut engine = test_engine_with_doc(lines_doc(400));
        small_band(&mut engine);
        let mut last_y = -1.0f32;
        for _ in 0..300 {
            let evt = move_via_dispatch(&mut engine, MoveDirection::Down, false);
            let Event::SelectionChanged { caret, .. } = evt else {
                panic!("{evt:?}");
            };
            assert!(
                caret.y > last_y,
                "every Down moves the caret rect down ({} → {})",
                last_y,
                caret.y
            );
            last_y = caret.y;
        }
    }

    /// Shift+Down extends across the edge too: the anchor stays put.
    #[test]
    fn shift_arrow_down_extends_across_the_band_edge() {
        let mut engine = test_engine_with_doc(lines_doc(900));
        small_band(&mut engine);
        for _ in 0..500 {
            move_via_dispatch(&mut engine, MoveDirection::Down, true);
        }
        let sel = engine.selection.clone().expect("selection");
        assert_eq!(sel.anchor, bpos_top(0, 0));
        assert_eq!(caret_block(&engine), 500);
    }

    /// Ctrl+End lays out the whole document and lands on the last line
    /// with an exact caret rect inside the last page; Ctrl+Home returns.
    /// `min_target_y` ends at the real document height (an honest
    /// high-water mark), and later geometry queries reuse the full band.
    #[test]
    fn ctrl_end_reaches_the_last_page_and_ctrl_home_returns() {
        let mut engine = test_engine_with_doc(prose(1200));
        small_band(&mut engine);
        let evt = move_via_dispatch(&mut engine, MoveDirection::DocEnd, false);
        let Event::SelectionChanged { caret, .. } = evt else {
            panic!("{evt:?}");
        };
        assert_eq!(caret_block(&engine), 1199);
        let scale = engine.scale();
        let gap = render::scene::PAGE_GAP_PT * scale;
        let (last_top, band_pt) = {
            let snap = engine.layout_snapshot.borrow();
            let s = snap.as_ref().expect("snapshot");
            assert!(s.info.is_full_layout, "Ctrl+End lays out every block");
            assert!(
                s.pages.len() > 20,
                "a long document: {} pages",
                s.pages.len()
            );
            let last = s.pages.len() - 1;
            let top = if last == 0 {
                0.0
            } else {
                page_bottom_px(s, last - 1, gap) + gap
            };
            (top, band_height_px(s, gap) / scale)
        };
        assert!(
            caret.y >= last_top,
            "caret rect y {} lies on the last page (top {last_top})",
            caret.y
        );
        assert!(
            (engine.lazy_layout.min_target_y - band_pt).abs() < 1.0,
            "min_target_y settles at the document height ({} vs {band_pt})",
            engine.lazy_layout.min_target_y
        );
        let evt = move_via_dispatch(&mut engine, MoveDirection::DocHome, true);
        let Event::SelectionChanged { caret, .. } = evt else {
            panic!("{evt:?}");
        };
        assert_eq!(caret_block(&engine), 0);
        assert!(caret.y < last_top);
    }

    /// `PageDown` moves one viewport height per press, crossing the band
    /// edge synchronously; `PageUp` comes back the same way; the ends of
    /// the document clamp to the last / first line.
    #[test]
    fn page_down_and_up_step_one_viewport_through_the_band() {
        let mut engine = test_engine_with_doc(lines_doc(900));
        small_band(&mut engine);
        /* A 520 pt viewport: `520 / pitch` lines per press (the pitch is
        font-derived since #475), less what a page break spends on margins
        + the page gap. */
        engine.lazy_layout.viewport_h = 520.0;
        let pitch = measured_line_pitch_pt();
        assert!((10.0..=40.0).contains(&pitch), "a plausible pitch: {pitch}");
        let per_press = (520.0 / pitch).ceil() as u32 + 1;
        let mut blocks = vec![caret_block(&engine)];
        for _ in 0..30 {
            let evt = move_via_dispatch(&mut engine, MoveDirection::PageDown, false);
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
            blocks.push(caret_block(&engine));
        }
        for w in blocks.windows(2) {
            let d = w[1] - w[0];
            assert!(
                (8..=per_press).contains(&d),
                "a press moves ~one viewport ({per_press} lines at {pitch} pt): {blocks:?}"
            );
        }
        assert!(
            caret_block(&engine) >= 300,
            "30 presses go deep: {blocks:?}"
        );
        let deep = caret_block(&engine);
        for _ in 0..5 {
            move_via_dispatch(&mut engine, MoveDirection::PageUp, true);
        }
        let back = caret_block(&engine);
        assert!(
            (40..=5 * per_press).contains(&(deep - back)),
            "{deep} → {back} ({per_press} lines per press)"
        );
        assert_eq!(
            engine.selection.as_ref().unwrap().anchor.path,
            bpos_top(deep, 0).path,
            "Shift+PageUp extends"
        );
        for _ in 0..60 {
            move_via_dispatch(&mut engine, MoveDirection::PageDown, false);
        }
        assert_eq!(
            caret_block(&engine),
            899,
            "PageDown past the end lands on the last line"
        );
        for _ in 0..80 {
            move_via_dispatch(&mut engine, MoveDirection::PageUp, false);
        }
        assert_eq!(
            caret_block(&engine),
            0,
            "PageUp past the start lands on the first line"
        );
    }

    /// ISO A3 portrait with Word's stock 1-inch margins.
    fn a3() -> engine::PageGeometry {
        engine::PageGeometry::from_twips(16838, 23811, 1440, 1440, 1440, 1440, 720, 720)
    }

    /// US Legal portrait.
    fn legal() -> engine::PageGeometry {
        engine::PageGeometry::from_twips(12240, 20160, 1440, 1440, 1440, 1440, 720, 720)
    }

    fn tall_page_engine(geometry: engine::PageGeometry, paragraphs: usize) -> Engine {
        let mut doc = prose(paragraphs);
        doc.body_section.geometry = geometry;
        let mut engine = test_engine_with_doc(doc);
        small_band(&mut engine);
        engine
    }

    /// The top-level blocks the full layout puts on page `idx`.
    fn blocks_on_page(engine: &Engine, idx: usize) -> Vec<u32> {
        let (_, _, paths, _) = engine
            .build_pages(engine.scale(), false, None)
            .expect("reference layout");
        paths[idx].iter().filter_map(top_block_of).collect()
    }

    /// Acceptance (#65): a click on a page past the stale band of a
    /// taller-than-A4 document resolves on THAT page, never the last laid
    /// one — A3 and US Legal.
    #[test]
    fn hit_test_beyond_band_lands_on_the_clicked_tall_page() {
        for (name, geometry, paragraphs, page_idx) in
            [("A3", a3(), 900usize, 7u32), ("Legal", legal(), 900, 11)]
        {
            let mut engine = tall_page_engine(geometry, paragraphs);
            let scale = engine.scale();
            engine
                .ensure_layout_snapshot(scale, false, Some(engine.lazy_layout.min_target_y * scale))
                .expect("cold band");
            let (cold_pages, cold_full) = snapshot_pages(&engine);
            assert!(
                !cold_full && cold_pages <= page_idx as usize,
                "{name}: page {page_idx} is beyond the band ({cold_pages} laid)"
            );
            let expected = blocks_on_page(&engine, page_idx as usize);
            assert!(
                !expected.is_empty(),
                "{name}: page {page_idx} exists in the full layout"
            );
            /* A point a little below the top margin of the page. */
            let at = BridgePoint {
                x: geometry.margin_left * scale + 20.0,
                y: (geometry.margin_top + 30.0) * scale,
            };
            let evt = engine.do_hit_test_in_page(page_idx, at);
            let Event::HitResult { pos, .. } = evt else {
                panic!("{name}: {evt:?}");
            };
            let Some(BridgePathStep::Block { idx }) = pos.path.steps.first().cloned() else {
                panic!("{name}: hit outside the body: {pos:?}");
            };
            assert!(
                expected.contains(&idx),
                "{name}: the hit lands on block {idx}, not on page {page_idx}'s blocks {expected:?}"
            );
            let (pages, _) = snapshot_pages(&engine);
            assert!(
                pages > page_idx as usize,
                "{name}: the band grew to the clicked page"
            );
        }
    }

    /// The first-round estimate uses the section's real page height.
    #[test]
    fn tallest_section_page_reads_the_real_geometry() {
        let engine = tall_page_engine(a3(), 4);
        assert!((engine.tallest_section_page_pt() - a3().height).abs() < 0.01);
        let engine = test_engine_with_doc(lines_doc(4));
        assert!(
            (engine.tallest_section_page_pt() - engine::PageGeometry::a4().height).abs() < 0.01
        );
    }

    /// Issue #499 — a document the cull can never grow past: block 1 is
    /// laid at a 1e33 pt font (the fuzz input's `ApplyFormatting`), so the
    /// paginator's running height behind it sits above ANY finite cull
    /// target while the band itself stays two pages tall. Blocks after it
    /// are never laid by a band.
    fn stalled_band_doc() -> DocumentTree {
        let mut d = DocumentTree::from_text("Opening paragraph.");
        d.blocks
            .push_back(engine::Block::Paragraph(engine::Paragraph {
                text: "Huge".to_string(),
                spans: vec![engine::StyleRun {
                    start: 0,
                    end: 4,
                    style: engine::SpanStyle {
                        font_size: Some(1.0e33),
                        ..Default::default()
                    },
                }],
                ..Default::default()
            }));
        for i in 0..6 {
            d.blocks
                .push_back(engine::Block::Paragraph(engine::Paragraph {
                    text: format!("Tail paragraph {i}."),
                    ..Default::default()
                }));
        }
        d
    }

    /// The #499 engine over [`stalled_band_doc`], caret collapsed inside
    /// the LAST block (which no band reaches).
    fn stalled_band_engine() -> Engine {
        let mut engine = test_engine_with_doc(stalled_band_doc());
        small_band(&mut engine);
        let last = engine.undo.current().blocks.len() as u32 - 1;
        engine.selection = Some(SelectionState {
            anchor: bpos_top(last, 3),
            caret: bpos_top(last, 3),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        let scale = engine.scale();
        engine
            .ensure_layout_snapshot(scale, false, Some(engine.lazy_layout.min_target_y * scale))
            .expect("cold band");
        engine
    }

    fn noted_stall(engine: &Engine) -> bool {
        let snap = engine.layout_snapshot.borrow();
        snap.as_ref()
            .expect("snapshot")
            .info
            .degradations
            .iter()
            .any(|d| d.reason == LayoutDegradeReason::NavExpansionStalled)
    }

    /// Acceptance (#499): the band really is stuck — a cull target far
    /// past the document's laid height still culls behind the oversize
    /// paragraph — so only a target-less build can lay the tail.
    #[test]
    fn the_stalled_band_culls_at_any_finite_target() {
        /* Issue #501 - the cull clamp makes this unreachable from a line;
        switch it off to keep the #499 backstop under test. */
        let _unclamped = crate::CullClampOff::on();
        let engine = stalled_band_engine();
        let scale = engine.scale();
        let (pages, full) = snapshot_pages(&engine);
        assert!(!full, "the cold band is culled");
        engine
            .ensure_layout_snapshot(scale, false, Some(MAX_BAND_TARGET_PT * scale))
            .expect("deep band");
        assert_eq!(
            snapshot_pages(&engine),
            (pages, false),
            "a 1e30 pt target lays nothing more: the cull compares the running height"
        );
    }

    /// Acceptance (#499): `MoveCaret { Left, extend: true }` with the caret
    /// past a band that cannot grow returns (it used to raise the cull
    /// target forever), falls back to ONE full layout, notes
    /// `NavExpansionStalled` on it and extends the selection by one
    /// character.
    #[test]
    fn shift_left_past_a_stalled_band_falls_back_to_a_full_layout() {
        let _unclamped = crate::CullClampOff::on();
        let mut engine = stalled_band_engine();
        let last = engine.undo.current().blocks.len() as u32 - 1;
        let evt = move_via_dispatch(&mut engine, MoveDirection::Left, true);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        let (_, full) = snapshot_pages(&engine);
        assert!(full, "the fallback is a full layout");
        assert!(noted_stall(&engine), "the stall is reported, never silent");
        let sel = engine.selection.as_ref().expect("selection");
        assert_eq!(sel.anchor, bpos_top(last, 3), "extend keeps the anchor");
        assert_eq!(sel.caret.path, bpos_top(last, 0).path);
        assert!(
            sel.caret.offset < 3,
            "the caret stepped left: {:?}",
            sel.caret
        );
        assert!(
            engine.lazy_layout.min_target_y.is_finite()
                && engine.lazy_layout.min_target_y < MAX_BAND_TARGET_PT,
            "the high-water mark is the real height, not the backstop target"
        );
    }

    /// Issue #499 — every other expansion over the same document ends too:
    /// `Ctrl+End` (a direct target-less build), `PageDown` and a hit-test
    /// past the band (`lazy_nav_reach_page`).
    #[test]
    fn every_expansion_over_a_stalled_band_terminates() {
        let _unclamped = crate::CullClampOff::on();
        let mut engine = stalled_band_engine();
        let evt = move_via_dispatch(&mut engine, MoveDirection::DocEnd, false);
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        assert!(snapshot_pages(&engine).1, "Ctrl+End lays out every block");
        assert_eq!(
            caret_block(&engine) as usize,
            engine.undo.current().blocks.len() - 1
        );

        let mut engine = stalled_band_engine();
        engine.selection = Some(SelectionState {
            anchor: bpos_top(0, 0),
            caret: bpos_top(0, 0),
            ideal_x: None,
            kind: SelectionKind::Linear,
        });
        for _ in 0..4 {
            let evt = move_via_dispatch(&mut engine, MoveDirection::PageDown, false);
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        }

        let mut engine = stalled_band_engine();
        let (pages, _) = snapshot_pages(&engine);
        engine
            .lazy_nav_reach_page(pages as u32 + 3)
            .expect("reach a page past the band");
    }

    /// Issue #499 — the smoke sweep's input #3196 in its command shape
    /// (the `repro_499_nav_expansion_stalled` corpus seed), driven through
    /// the real dispatcher: a 1e33 pt font, a table after it, a
    /// word-delete, then `MoveCaret { Left, extend: true }`. Before the
    /// move the band is provably stuck (a 1e30 pt target lays nothing
    /// more — the pre-#499 loop's backstop round repeated forever); the
    /// move returns, over one full layout noted `NavExpansionStalled`,
    /// and the move's repaint carries the note.
    #[cfg(feature = "fuzz-native")]
    #[test]
    fn repro_499_shift_left_after_an_oversize_font_and_a_table_returns() {
        /* Issue #501 - the 1e33 pt size can no longer arrive by command
        (ApplyFormatting refuses past 1638 pt) and the cull clamp keeps a
        finite target working; a restored snapshot can still carry the
        size, so the model gets it directly below and the unclamped cull
        stands in for the pre-#501 one. */
        let _unclamped = crate::CullClampOff::on();
        let mut engine = Engine::new_headless(DocumentTree::from_text(""));
        let size = TextAttrsPatch {
            bold: None,
            italic: None,
            underline: None,
            strike: None,
            font_family: None,
            font_size: Some(engine::MAX_FONT_SIZE_PT),
            color: None,
            bg_color: None,
            script: None,
            language: None,
            caps: None,
            small_caps: None,
            font_slot: None,
            effects: None,
        };
        for cmd in [
            Command::InsertText {
                at: None,
                text: "Huge".to_string(),
            },
            Command::SelectAll,
            Command::ApplyFormatting {
                range: None,
                attrs: size,
            },
            Command::InsertTable {
                at: bridge::BlockPath::top(1),
                rows: 5,
                cols: 4,
            },
            Command::DeleteAtCaret {
                forward: false,
                by_word: true,
            },
        ] {
            let evt = engine.apply_sync(cmd);
            assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        }
        let mut doc = engine.undo.current().clone();
        if let Some(p) = doc.blocks.get_mut(0).and_then(|b| b.as_paragraph_mut()) {
            for run in &mut p.spans {
                run.style.font_size = Some(1.095_157_5e33);
                run.style.font_size_cs = Some(1.095_157_5e33);
            }
        }
        engine.undo.replace_current(doc);
        engine.invalidate_layout_snapshot();
        let scale = engine.scale();
        engine
            .ensure_layout_snapshot(scale, false, Some(MAX_BAND_TARGET_PT * scale))
            .expect("deep band");
        assert!(
            !snapshot_pages(&engine).1,
            "the band is stuck: a 1e30 pt target still culls behind the oversize line"
        );
        let evt = engine.apply_sync(Command::MoveCaret {
            direction: MoveDirection::Left,
            extend: true,
        });
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        assert!(snapshot_pages(&engine).1, "fell back to one full layout");
        assert!(noted_stall(&engine), "the stall is reported, never silent");
        assert!(engine.selection_is_valid());
        /* The move repainted over the grown band: its paint carries it. */
        assert!(
            engine
                .last_paint_dims
                .layout_degraded
                .iter()
                .any(|d| d.reason == LayoutDegradeReason::NavExpansionStalled),
            "{:?}",
            engine.last_paint_dims.layout_degraded
        );
    }

    /// Manual timing harness (#462 acceptance: a 500-page document must
    /// still answer Ctrl+End). Run with:
    /// `cargo test -p engine-wasm --release --lib time_ctrl_end_500p -- --ignored --nocapture`
    #[test]
    #[ignore = "manual timing harness, not a correctness gate"]
    fn time_ctrl_end_500p() {
        use std::time::Instant;
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/perf/500p.docx");
        let bytes = std::fs::read(path).expect("read 500p.docx fixture");
        let archive = format_docx::read_docx(&bytes).expect("parse 500p.docx");
        let blocks = archive.document.blocks.len();
        {
            /* Reference: one raw full layout on a fresh engine (cold caches). */
            let fresh = test_engine_with_doc(archive.document.clone());
            let t = Instant::now();
            let (pages, ..) = fresh.build_pages(fresh.scale(), false, None).expect("full");
            eprintln!(
                "raw full build_pages: {:?}  ({} pages)",
                t.elapsed(),
                pages.len()
            );
        }
        let mut engine = test_engine_with_doc(archive.document);
        let scale = engine.scale();
        let t = Instant::now();
        engine
            .ensure_layout_snapshot(scale, false, Some(engine.lazy_layout.min_target_y * scale))
            .expect("cold band");
        eprintln!(
            "cold band:            {:?}  ({} pages)",
            t.elapsed(),
            snapshot_pages(&engine).0
        );
        let t = Instant::now();
        let evt = engine.do_move_caret_reaching(MoveDirection::DocEnd, false);
        let ctrl_end = t.elapsed();
        assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
        let (pages, full) = snapshot_pages(&engine);
        eprintln!(
            "Ctrl+End:             {ctrl_end:?}  ({pages} pages, full={full}, {blocks} blocks)"
        );
        assert!(full);
        assert_eq!(caret_block(&engine) as usize, blocks - 1);
        let t = Instant::now();
        engine.do_move_caret_reaching(MoveDirection::Up, false);
        eprintln!("ArrowUp after it:     {:?}", t.elapsed());
        let t = Instant::now();
        engine.do_move_caret_reaching(MoveDirection::DocHome, false);
        eprintln!("Ctrl+Home after it:   {:?}", t.elapsed());
    }
}
