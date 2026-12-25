//! Issue #922 — the state of a flow between two blocks.
//!
//! A [`FlowPoint`] is everything a [`Paginator`] goes on from, its finished
//! pages aside. A caller that lays a changed document out again starts from
//! one in front of the change ([`Paginator::resumed`]) and is done as soon as
//! it stands where the last layout stood ([`FlowPoint::is_where`]): the same
//! blocks behind it make the same pages.
//!
//! Every field of the paginator is named here once per function, so a new one
//! does not compile until it is part of the state.

use super::*;

/// Where a flow stands between two blocks.
#[derive(Clone)]
pub struct FlowPoint {
    /// A paginator without its pages.
    state: Box<Paginator<'static>>,
    /// How many it had finished, and how high they are together.
    finished: usize,
}

impl<'r> Paginator<'r> {
    /// Nothing that is placed from here on changes a finished page. (The
    /// first block of a page may still: a border box that goes on across the
    /// break is cut on both sides, #823.)
    pub fn pages_are_final(&self) -> bool {
        !self.opens_column
    }

    /// Where the flow stands now.
    pub fn flow_point(&self) -> FlowPoint {
        let Self {
            geometry,
            headers,
            footers,
            title_pg,
            next_geometry,
            next_bands,
            page_align,
            even_and_odd_headers,
            mirror_margins,
            scale,
            section_first_page_pending,
            column_spec,
            column_scale,
            column_rtl,
            note_spec,
            columns,
            cur_regions,
            reflow: _,
            cur_column_index,
            opens_column,
            stands_lower,
            cur_blocks,
            cur_section_start_idx,
            cur_section_top,
            cur_y,
            cur_below,
            cur_column_start_idx,
            gap_rule,
            cur_follows_break,
            column_broken,
            cur_cuts,
            cut_goes_on,
            keeps_cut_blocks,
            /* A point is between two blocks: nothing waits. */
            moved_on: _,
            /* Text that is tried out makes no points. */
            refused: _,
            front,
            page_break_before_gap,
            pages,
            pages_height,
            pages_kept: _,
            note_bodies,
            continuation_notice,
            next_notes,
            note_separators,
            footnote_position,
            cur_notes,
            cur_footnote_height,
            footnote_carry,
            cur_endnotes,
            page_num,
            doc_page_offset,
            numbered_from,
            next_page_num,
            number_in_front,
            field_env,
            fields_frozen,
            watchdog,
            fingerprint_base,
            /* A point is at the top of a block: no table is in the flow. */
            rest: _,
            beside,
            page_cap,
            capped,
            band_notes_seeded,
            note_once,
            footer_notes,
            footer_room,
            band_notes_placed,
            /* Asked for again. */
            band_objects: _,
        } = self;
        FlowPoint {
            finished: pages.len(),
            state: Box::new(Paginator {
                geometry: *geometry,
                headers: Arc::clone(headers),
                footers: Arc::clone(footers),
                title_pg: *title_pg,
                next_geometry: *next_geometry,
                next_bands: next_bands.clone(),
                page_align: *page_align,
                even_and_odd_headers: *even_and_odd_headers,
                mirror_margins: *mirror_margins,
                scale: *scale,
                section_first_page_pending: *section_first_page_pending,
                column_spec: column_spec.clone(),
                column_scale: *column_scale,
                column_rtl: *column_rtl,
                note_spec: note_spec.clone(),
                columns: columns.clone(),
                cur_regions: cur_regions.clone(),
                reflow: None,
                cur_column_index: *cur_column_index,
                opens_column: *opens_column,
                stands_lower: *stands_lower,
                cur_blocks: cur_blocks.clone(),
                cur_section_start_idx: *cur_section_start_idx,
                cur_section_top: *cur_section_top,
                cur_y: *cur_y,
                cur_below: *cur_below,
                cur_column_start_idx: *cur_column_start_idx,
                gap_rule: *gap_rule,
                cur_follows_break: *cur_follows_break,
                column_broken: *column_broken,
                cur_cuts: cur_cuts.clone(),
                cut_goes_on: *cut_goes_on,
                keeps_cut_blocks: *keeps_cut_blocks,
                moved_on: Default::default(),
                refused: Default::default(),
                front: front.clone(),
                page_break_before_gap: *page_break_before_gap,
                pages: Vec::new(),
                pages_height: *pages_height,
                pages_kept: 0,
                note_bodies: Arc::clone(note_bodies),
                continuation_notice: continuation_notice.clone(),
                next_notes: next_notes.clone(),
                note_separators: *note_separators,
                footnote_position: *footnote_position,
                cur_notes: cur_notes.clone(),
                cur_footnote_height: *cur_footnote_height,
                footnote_carry: footnote_carry.clone(),
                cur_endnotes: cur_endnotes.clone(),
                page_num: *page_num,
                doc_page_offset: *doc_page_offset,
                numbered_from: *numbered_from,
                next_page_num: *next_page_num,
                number_in_front: *number_in_front,
                field_env: field_env.clone(),
                fields_frozen: *fields_frozen,
                watchdog: watchdog.clone(),
                fingerprint_base: *fingerprint_base,
                rest: Default::default(),
                beside: beside.clone(),
                page_cap: *page_cap,
                capped: *capped,
                band_notes_seeded: *band_notes_seeded,
                note_once: Arc::clone(note_once),
                footer_notes: footer_notes.clone(),
                footer_room: *footer_room,
                band_notes_placed: band_notes_placed.clone(),
                band_objects: None,
            }),
        }
    }

    /// The flow that stood at `point` behind `pages`, its finished pages.
    pub fn resumed(
        point: &FlowPoint,
        pages: Vec<PageBox>,
        reflow: Option<&'r dyn ColumnReflow>,
    ) -> Self {
        debug_assert_eq!(pages.len(), point.finished);
        let state: Paginator<'static> = (*point.state).clone();
        Paginator {
            pages_kept: pages.len(),
            pages,
            reflow,
            ..state
        }
    }

    /// The finished pages alone: what is on the page being filled is dropped.
    pub fn into_finished(self) -> Vec<PageBox> {
        self.pages
    }

    /// The notes recorded since the last time.
    pub fn take_notes(&mut self) -> Vec<LayoutDegradation> {
        self.watchdog.take_notes()
    }
}

/// The same table, or an equal one laid out anew.
fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

fn same_notice(a: &Option<Arc<NoteBody>>, b: &Option<Arc<NoteBody>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl FlowPoint {
    /// How many pages the flow had finished.
    pub fn finished(&self) -> usize {
        self.finished
    }

    /// The blocks on the page being filled.
    pub fn blocks(&self) -> &[LayoutBlock] {
        &self.state.cur_blocks
    }

    /// Issue #185 — the tables beside the text of that page.
    pub fn tables_beside(&self) -> impl Iterator<Item = &TableBox> {
        self.state.beside.iter().map(|(_, side)| &side.table)
    }

    /// The laid-out notes the flow takes from: on the page being filled, where
    /// it has taken some already, and on the next one.
    pub fn note_tables_mut(
        &mut self,
    ) -> impl Iterator<Item = &mut Arc<HashMap<NoteAnchor, NoteBody>>> {
        let Paginator {
            note_bodies,
            next_notes,
            ..
        } = &mut *self.state;
        let next = next_notes.as_mut().map(|(bodies, _)| bodies);
        std::iter::once(note_bodies).chain(next)
    }

    /// The headers (`true`) and the footers of the pages from here on, each
    /// with the geometry of those pages: of the page being filled, and of the
    /// ones behind it when a section began on it.
    pub fn bands_mut(
        &mut self,
    ) -> impl Iterator<Item = (PageGeometry, bool, &mut Arc<HeaderBands>)> {
        let Paginator {
            geometry,
            next_geometry,
            headers,
            footers,
            next_bands,
            ..
        } = &mut *self.state;
        let next = next_geometry.unwrap_or(*geometry);
        let behind = next_bands
            .iter_mut()
            .flat_map(move |(headers, footers, _)| [(next, true, headers), (next, false, footers)]);
        [(*geometry, true, headers), (*geometry, false, footers)]
            .into_iter()
            .chain(behind)
    }

    /// The point of the same flow in a document whose paragraphs from here on
    /// have ids that are larger by `by`.
    pub fn renumber(&mut self, by: i64) {
        let Paginator {
            cur_blocks,
            cur_cuts,
            front,
            beside,
            ..
        } = &mut *self.state;
        for (anchor, side) in beside {
            *anchor = (i64::from(*anchor) + by) as u32;
            renumber_table(&mut side.table, by);
        }
        let cut = cur_cuts.iter_mut().filter_map(|cut| cut.whole.as_mut());
        for block in cur_blocks.iter_mut().chain(cut).chain(front) {
            renumber_paragraphs(block, by);
        }
    }

    /// Whether two flows stand at the same place: from here on equal blocks
    /// make equal pages.
    ///
    /// Not part of it: the pages themselves (their number is), the notes
    /// about them, the churn counters (every block starts them anew), the
    /// times of the file (issue #1068: every save moves one. Who has a field
    /// that shows it does not ask here, but lays out every page).
    pub fn is_where(&self, other: &Self) -> bool {
        let Self {
            state: a,
            finished: finished_a,
        } = self;
        let Self {
            state: b,
            finished: finished_b,
        } = other;
        let Paginator {
            geometry,
            headers,
            footers,
            title_pg,
            next_geometry,
            next_bands,
            page_align,
            even_and_odd_headers,
            mirror_margins,
            scale,
            section_first_page_pending,
            column_spec,
            column_scale,
            column_rtl,
            note_spec,
            columns,
            cur_regions,
            reflow: _,
            cur_column_index,
            opens_column,
            stands_lower,
            cur_blocks,
            cur_section_start_idx,
            cur_section_top,
            cur_y,
            cur_below,
            cur_column_start_idx,
            gap_rule,
            cur_follows_break,
            column_broken,
            cur_cuts,
            cut_goes_on,
            keeps_cut_blocks,
            moved_on: _,
            refused: _,
            front,
            page_break_before_gap,
            pages: _,
            pages_height,
            pages_kept: _,
            note_bodies,
            continuation_notice,
            next_notes,
            note_separators,
            footnote_position,
            cur_notes,
            cur_footnote_height,
            footnote_carry,
            cur_endnotes,
            page_num,
            doc_page_offset,
            numbered_from,
            next_page_num,
            number_in_front,
            field_env,
            fields_frozen,
            watchdog: _,
            fingerprint_base,
            rest: _,
            beside,
            page_cap,
            capped,
            band_notes_seeded,
            note_once,
            footer_notes,
            footer_room,
            band_notes_placed,
            band_objects: _,
        } = &**a;
        finished_a == finished_b
            && pages_height.to_bits() == b.pages_height.to_bits()
            && *cur_y == b.cur_y
            && *cur_below == b.cur_below
            && *cur_column_index == b.cur_column_index
            && *cur_column_start_idx == b.cur_column_start_idx
            && *cur_section_start_idx == b.cur_section_start_idx
            && *cur_section_top == b.cur_section_top
            && *opens_column == b.opens_column
            && *stands_lower == b.stands_lower
            && *cur_follows_break == b.cur_follows_break
            && *column_broken == b.column_broken
            && *cut_goes_on == b.cut_goes_on
            && *keeps_cut_blocks == b.keeps_cut_blocks
            && *note_separators == b.note_separators
            && *cur_footnote_height == b.cur_footnote_height
            && *geometry == b.geometry
            && *title_pg == b.title_pg
            && *next_geometry == b.next_geometry
            && *page_align == b.page_align
            && *even_and_odd_headers == b.even_and_odd_headers
            && *mirror_margins == b.mirror_margins
            && *scale == b.scale
            && *section_first_page_pending == b.section_first_page_pending
            && *column_spec == b.column_spec
            && *column_scale == b.column_scale
            && *column_rtl == b.column_rtl
            && *note_spec == b.note_spec
            && *columns == b.columns
            && *cur_regions == b.cur_regions
            && *gap_rule == b.gap_rule
            && *page_break_before_gap == b.page_break_before_gap
            && *footnote_position == b.footnote_position
            && *page_num == b.page_num
            && *doc_page_offset == b.doc_page_offset
            && *numbered_from == b.numbered_from
            && *next_page_num == b.next_page_num
            && *number_in_front == b.number_in_front
            && *fields_frozen == b.fields_frozen
            && *fingerprint_base == b.fingerprint_base
            && *page_cap == b.page_cap
            && *capped == b.capped
            && *band_notes_seeded == b.band_notes_seeded
            && *footer_notes == b.footer_notes
            && *footer_room == b.footer_room
            && same(note_once, &b.note_once)
            && field_env.same_but_for_the_file(&b.field_env)
            && *band_notes_placed == b.band_notes_placed
            && *cur_notes == b.cur_notes
            && *footnote_carry == b.footnote_carry
            && *cur_endnotes == b.cur_endnotes
            && *cur_blocks == b.cur_blocks
            && *beside == b.beside
            && *cur_cuts == b.cur_cuts
            && *front == b.front
            && same(headers, &b.headers)
            && same(footers, &b.footers)
            && same(note_bodies, &b.note_bodies)
            && match (next_bands, &b.next_bands) {
                (Some((header, footer, title)), Some((h, f, t))) => {
                    title == t && same(header, h) && same(footer, f)
                }
                (None, None) => true,
                _ => false,
            }
            && same_notice(continuation_notice, &b.continuation_notice)
            && match (next_notes, &b.next_notes) {
                (Some((bodies, notice)), Some((others, other))) => {
                    same(bodies, others) && same_notice(notice, other)
                }
                (None, None) => true,
                _ => false,
            }
    }
}

/// Give every paragraph of `block` that has an id the one `by` further on.
/// Those of a table count from their row's.
pub fn renumber_paragraphs(block: &mut LayoutBlock, by: i64) {
    let moved = |id: u32| (i64::from(id) + by) as u32;
    match block {
        LayoutBlock::Paragraph(p) if p.source_paragraph_id != ParagraphBox::NO_SOURCE_ID => {
            p.source_paragraph_id = moved(p.source_paragraph_id);
        }
        LayoutBlock::Paragraph(_) => {}
        LayoutBlock::Table(t) => renumber_table(t, by),
    }
}

fn renumber_table(t: &mut TableBox, by: i64) {
    for row in &mut t.rows {
        row.first_paragraph = (i64::from(row.first_paragraph) + by) as u32;
    }
}
