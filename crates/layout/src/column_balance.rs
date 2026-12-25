//! Issue #1056 — text over columns of the least height that holds it.
//!
//! A section that ends on the page it stands on (a continuous break behind
//! it) has its columns balanced. That is the ordinary flow in columns
//! shorter than the page, not a second set of rules: a paragraph is cut at a
//! line, a table between its rows, a heading stays with its paragraph, a
//! border box goes on over the cut. So a paginator of its own fills the
//! columns ([`Paginator::fill_columns`]), and [`Paginator::least_columns`]
//! asks it for the height.

use super::*;

/// How much lower than an arrangement the next one is tried: less than any
/// line is high.
const HEIGHT_STEP: f32 = 1.0 / 64.0;

/// How often the height is raised at most: the first time by this part of the
/// room or more, then by twice as much each time, so it reaches the room.
const MAX_RAISES: usize = 8;
const FIRST_RAISE: f32 = 1.0 / 64.0;

/// How often it is lowered again at most, each time by one arrangement.
const MAX_LOWERINGS: usize = 64;

/// Text to set into columns.
pub(super) struct ColumnText {
    pub columns: ColumnLayout,
    /// In flow order; the gaps between them are the ones they carry.
    pub blocks: Vec<LayoutBlock>,
    /// How far below the top of the first column the first block starts.
    pub lead: f32,
    /// The block in front of the first one when the columns open behind a
    /// break: a border box may go on over it.
    pub front: Option<LayoutBlock>,
    /// The body's text: a paragraph is laid out again for a column of another
    /// width ([`ColumnReflow`]).
    pub refit: bool,
    /// Issue #1056 — references whose notes have no room: the columns end in
    /// front of the first one.
    pub refused: HashSet<NoteAnchor>,
    /// Issue #1275 — the columns stand below other text of their page.
    pub lower: bool,
}

impl ColumnText {
    /// The height of each column if the text filled them all evenly. In
    /// columns of different widths (issue #460) by AREA: a narrow one holds
    /// less of it.
    fn even_share(&self) -> f32 {
        let widths: f32 = self.columns.bands().iter().map(|b| b.width).sum();
        let laid = |b: &LayoutBlock| match b {
            LayoutBlock::Paragraph(p) if !self.columns.is_uniform() => p.size.width,
            _ => self.columns.column(b.column_in(&self.columns)).width,
        };
        let area = |b: &LayoutBlock| b.size().height * laid(b);
        if widths > 0.0 {
            self.blocks.iter().map(area).sum::<f32>() / widths
        } else {
            0.0
        }
    }
}

/// A [`ColumnText`] in columns of one height.
pub(super) struct FilledColumns {
    /// What stands in them, measured from their top.
    pub blocks: Vec<LayoutBlock>,
    /// What had no room any more, in one column.
    pub rest: Vec<LayoutBlock>,
    /// How deep they must reach for it: the deepest bottom edge of a block
    /// without the space a page may end in ([`LayoutBlock::needs`]).
    pub bottom: f32,
    /// Lines, rows and paragraphs that belong together stand together.
    kept: bool,
}

impl FilledColumns {
    fn hold_all(&self, height: f32, keep: bool) -> bool {
        self.rest.is_empty() && at_most(self.bottom, height) && (self.kept || !keep)
    }
}

/// The bottom edge of the deepest of `blocks`.
pub(super) fn deepest_bottom(blocks: &[LayoutBlock]) -> f32 {
    blocks
        .iter()
        .map(|b| b.origin().y + b.depth())
        .fold(0.0, f32::max)
}

#[cfg(test)]
thread_local! {
    /// How many lines and rows the tests had [`Paginator::fill_columns`] set.
    pub(super) static LINES_SET: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'r> Paginator<'r> {
    /// `text` in columns `height` high.
    pub(super) fn fill_columns(&self, text: &ColumnText, height: f32) -> FilledColumns {
        #[cfg(test)]
        LINES_SET.with(|n| {
            let lines = text.blocks.iter().map(|b| match b {
                LayoutBlock::Paragraph(p) => p.lines.len(),
                LayoutBlock::Table(t) => t.rows.len(),
            });
            n.set(n.get() + lines.sum::<usize>());
        });
        let right = text.columns.bands().iter().map(engine::ColumnBand::right);
        let geometry = PageGeometry {
            width: right.fold(0.0, f32::max),
            height,
            margins: Margins::uniform(0.0),
            header_offset: 0.0,
            footer_offset: 0.0,
            exact: Default::default(),
        };
        let bands = HeaderBands::default;
        let mut flow = Paginator::new(geometry, bands(), bands(), false, false)
            .with_scale(self.scale)
            .with_gap_rule(self.gap_rule)
            .with_fields_frozen(true)
            /* Behind the first page break the rest is only collected. */
            .with_page_cap(1);
        flow.reflow = self.reflow.filter(|_| text.refit);
        flow.columns = text.columns.clone();
        flow.watchdog
            .set_walk_threshold(text.columns.count() as u32 + 1);
        flow.opens_column = text.front.is_some();
        flow.stands_lower = text.lower;
        flow.front = text.front.clone();
        flow.keeps_cut_blocks = false;
        flow.refused.clone_from(&text.refused);
        flow.cur_y = text.lead;
        for (i, block) in text.blocks.iter().enumerate() {
            let (before, after) = stored_gaps(block);
            flow.watchdog.begin_block();
            let before = if i == 0 { 0.0 } else { before };
            flow.push_block_inner(block.clone(), before, after, true);
        }
        let kept = flow.watchdog.notes().is_empty();
        let last = std::mem::take(&mut flow.cur_blocks);
        let (blocks, rest) = match flow.pages.pop() {
            Some(page) => (page.blocks, last),
            None => (last, Vec::new()),
        };
        let needs = |b: &LayoutBlock| b.origin().y + b.needs();
        FilledColumns {
            bottom: blocks.iter().map(needs).fold(0.0, f32::max),
            blocks,
            rest,
            kept,
        }
    }

    /// `text` in columns of the least height that holds all of it, the first
    /// ones filled first; `None` when `room` is not enough. Where a paragraph
    /// can neither be cut nor kept whole in that room, it is cut as on a
    /// page.
    ///
    /// Bounded: up in at most [`MAX_RAISES`] steps that reach `room`, then
    /// down in at most [`MAX_LOWERINGS`], each at least one arrangement lower.
    pub(super) fn least_columns(&self, text: &ColumnText, room: f32) -> Option<FilledColumns> {
        [true, false]
            .into_iter()
            .find_map(|keep| self.least_columns_that(text, room, keep))
    }

    fn least_columns_that(
        &self,
        text: &ColumnText,
        room: f32,
        keep: bool,
    ) -> Option<FilledColumns> {
        let share = |height: f32| height / text.columns.count() as f32;
        let mut height = text.even_share().min(room);
        let mut too_low = 0.0;
        let mut found = self.fill_columns(text, height);
        let mut raise = room * FIRST_RAISE;
        for _ in 0..MAX_RAISES {
            if found.hold_all(height, keep) || height >= room {
                break;
            }
            too_low = height;
            height = (height + share(deepest_bottom(&found.rest)).max(raise)).min(room);
            raise *= 2.0;
            found = self.fill_columns(text, height);
        }
        if !found.hold_all(height, keep) {
            return None;
        }
        for _ in 0..MAX_LOWERINGS {
            let lower = found.bottom - HEIGHT_STEP;
            if lower <= too_low {
                break;
            }
            let next = self.fill_columns(text, lower);
            if !next.hold_all(lower, keep) {
                break;
            }
            found = next;
        }
        Some(found)
    }

    /// L2.3 (#8), issue #1056 — the active section ends on this page: its
    /// columns get the least height that holds its text here. Called at a
    /// continuous section break before the next section's columns take over;
    /// that section starts below the deepest column, and below the endnotes
    /// under it (issue #1183).
    pub fn balance_current_section_columns(&mut self) {
        self.even_out_columns();
        self.end_section_here();
    }

    /// The columns of the active section on this page, with the cursor below
    /// the deepest.
    ///
    /// * The text is taken as it came to the page: a paragraph or a table the
    ///   flow cut between two of these columns is whole again.
    /// * The first paragraph keeps its space-before in the first column; one
    ///   that opens another column goes without its own on top of a page
    ///   (issue #1003), and stands as far below the paragraph in front of it
    ///   where the columns open further down (issue #1275).
    /// * No column passes the room the page has above the notes and the footer
    ///   (issue #669). When nothing fits (a line taller than that), the
    ///   flow's placement stands, noted as `ColumnBalanceFallback`.
    /// * Text that has no room above its notes goes on on the next page, and
    ///   the section ends there ([`Self::fill_columns_again`]).
    /// * No text crosses a column break (issue #871): the flow's placement
    ///   stands then too.
    pub(super) fn even_out_columns(&mut self) {
        /* Endnotes below them: they are evened out. */
        if !self.columns.is_multi() || self.ends_in_endnotes() {
            return;
        }
        while self.cur_blocks.len() > self.cur_section_start_idx {
            if self.column_broken {
                self.keep_flow_columns();
                return;
            }
            let set = self.section_columns().and_then(|(text, top)| {
                /* The flow added the same heights in another order. */
                let room = self.text_foot() - top + BALANCE_ROOM_EPSILON;
                Some((self.least_columns(&text, room)?, top))
            });
            if let Some((set, top)) = set {
                self.set_cut_notes_again(&set.blocks, top + set.bottom);
                self.stand_in_columns(set.blocks, top);
                self.keep_footer_room_again();
                return;
            }
            /* Each page takes some of the text. */
            if self.has_columns_above_notes()
                && self.fill_columns_again()
                && !self.moved_on.is_empty()
            {
                self.flush_page();
                self.flow(Vec::new());
                continue;
            }
            let page = self.cur_page_index();
            self.watchdog
                .note(DegradeReason::ColumnBalanceFallback, page);
            self.keep_flow_columns();
            return;
        }
    }

    /// What there is to fill the columns of the active section on this page
    /// with, and where they open. `None`: a column break put text where it
    /// stands, or a block is too long to be kept whole.
    pub(super) fn section_columns(&self) -> Option<(ColumnText, f32)> {
        let start = self.cur_section_start_idx;
        let first = self.cur_blocks.get(start).filter(|_| !self.column_broken)?;
        /* Issue #648 — a first block that continued the border box of the
        section above it: that box closes, the section starts below it. */
        let joined = para_border::join_of(first) != BorderJoin::None;
        let above = self.cur_blocks[..start].last().filter(|_| joined);
        let first_top = first.origin().y + above.map_or(0.0, para_border::closing_delta);
        let top = self.column_top().min(first_top);
        let front = self.pages.last().and_then(|p| p.blocks.last());
        let text = ColumnText {
            columns: self.columns.clone(),
            blocks: self.section_text()?,
            lead: first_top - top,
            front: front.filter(|_| start == 0).cloned(),
            refit: true,
            refused: HashSet::new(),
            lower: self.opens_lower(),
        };
        Some((text, top))
    }

    /// Put `blocks`, the columns of [`Self::section_columns`] filled anew, on
    /// the page, with the cursor below the deepest.
    pub(super) fn stand_in_columns(&mut self, blocks: Vec<LayoutBlock>, top: f32) {
        let start = self.cur_section_start_idx;
        let first = self.cur_blocks.get(start);
        let joined = first.is_some_and(|b| para_border::join_of(b) != BorderJoin::None);
        self.cur_blocks.truncate(start);
        if joined && let Some(above) = self.cur_blocks.last_mut() {
            para_border::close_below(above);
        }
        self.cur_column_start_idx = self.cur_column_start_idx.min(start);
        for mut block in blocks {
            let Point { x, y } = block.origin();
            block.set_origin(Point { x, y: y + top });
            self.cur_blocks.push(block);
        }
        /* The cuts were in the text that stood there before. */
        self.cur_cuts.clear();
        self.cur_y = top;
        self.keep_flow_columns();
    }

    /// The active section's text on the page being filled, as it came to it.
    fn section_text(&self) -> Option<Vec<LayoutBlock>> {
        let mut text = Vec::new();
        let mut next = self.cur_section_start_idx;
        for cut in &self.cur_cuts {
            if cut.first >= next {
                text.extend_from_slice(&self.cur_blocks[next..cut.first]);
                text.push(cut.whole.clone()?);
                next = cut.end;
            }
        }
        /* What stands behind a cut that goes on are its other parts. */
        if !self.cut_goes_on {
            text.extend_from_slice(&self.cur_blocks[next..]);
        }
        Some(text)
    }
}
