//! Issue #922 — line geometry of the pages a question is about.
//!
//! The caret, a click, an arrow key and a selection are all answered from the
//! laid-out lines ([`LineGeom`]). Every one of them is about a page or two,
//! so only those are flattened; the answer is the one the whole document's
//! lines give. Two rules make it so:
//!
//! - A window holds the paragraphs and table rows on the pages asked for
//!   whole ([`LayoutSnapshot::whole`]).
//! - A search for the nearest line asks for every page that could hold a
//!   nearer one than it has found ([`Engine::geometry_around`]).
//!
//! The other stories (a header, a note, a text box) are a page's worth of
//! lines, so they are read whole.

use super::*;
use lazy_nav::{depth_dist, reachable_line_at_depth};
use line_columns::{BesideText, LineColumn, Standing};
use std::ops::Range;

/// Lines whose distances differ by less than this count as equally far
/// ([`next_line`] lets the sticky x decide between them).
const EQUALLY_FAR_PX: f32 = 1.0;

#[cfg(test)]
thread_local! {
    /// How many pages were flattened into lines, one read twice counted twice.
    pub(super) static PAGES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Engine {
    /// The caret stops of every line of the active story.
    pub(super) fn document_geometry(&self) -> Result<Vec<LineGeom>, Box<Event>> {
        self.geometry_of(|_| None)
    }

    /// The caret stops of the lines of the pages `pick` names, of all the
    /// pages when it names none.
    fn geometry_of(
        &self,
        pick: impl FnOnce(&LayoutSnapshot) -> Option<Range<usize>>,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        let display = match self.story_lines(false)? {
            Some(lines) => lines,
            None => self.body_lines(pick)?,
        };
        Ok(self.caret_stops(display))
    }

    /// The lines around the text an IME composes, on the page as it looks
    /// while composing. The offsets are those of `shown`, the document of that
    /// page.
    pub(super) fn geometry_composing(&self, shown: &Composed) -> Result<Vec<LineGeom>, Box<Event>> {
        let display = match self.story_lines(true)? {
            Some(lines) => lines,
            None => self.lines_of_pages(true, |s| s.pages_at(&shown.start.path))?,
        };
        Ok(self.caret_stops_in(display, &shown.tree))
    }

    /// The lines around `caret`, its paragraph's among them. All lines when
    /// it is on no page.
    pub(super) fn geometry_at_caret(
        &self,
        caret: &BridgeLogicalPos,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        self.geometry_of(|s| s.pages_at(&caret.path))
    }

    /// The lines `sel` is drawn on, its caret's among them.
    pub(super) fn geometry_of_selection(
        &self,
        sel: &SelectionState,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        if sel.anchor == sel.caret {
            return self.geometry_at_caret(&sel.caret);
        }
        let (start, end) = match &sel.kind {
            SelectionKind::Linear
            | SelectionKind::Object { .. }
            | SelectionKind::Equation { .. } => {
                let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
                (start.path, end.path)
            }
            /* The rectangle has rows its corners are not in: a merged cell's. */
            SelectionKind::TableCells {
                table_path,
                from_row,
                to_row,
                ..
            } => {
                let row = |&row: &u32| {
                    let mut path = table_path.clone();
                    path.steps.push(BridgePathStep::Cell { row, col: 0 });
                    path
                };
                (row(from_row), row(to_row))
            }
        };
        self.geometry_of(|s| s.pages_of(&start, &end))
    }

    /// The lines the pointer at `y` can be nearest to ([`nearest_line`]).
    pub(super) fn geometry_at_point(
        &self,
        BridgePoint { x, y }: BridgePoint,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        self.geometry_around(
            |(top, bottom)| Some(interval_dist(y, top, bottom)),
            |lines| nearest_line(lines, x, y).map(|l| l.distance((x, y), false)[0]),
        )
    }

    /// The lines an Up / Down press from the line `caret` is on can land on
    /// ([`vertical_target`]).
    pub(super) fn geometry_beside_caret(
        &self,
        caret: &BridgeLogicalPos,
        ideal_x: Option<f32>,
        going_up: bool,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        let hint = self.caret_line_hint;
        let around = self.geometry_at_caret(caret)?;
        let Some(cur) = caret_line(&around, caret, hint) else {
            return self.document_geometry();
        };
        /* Issue #1061 — the lines beside turned text stand on its page. */
        if cur.turn.is_some() {
            return Ok(around);
        }
        let stands = self.standing(cur, caret, ideal_x);
        let from = cur.y_top;
        self.geometry_around(
            /* The caret's own page is always among them. */
            |(top, bottom)| match going_up {
                true => (top <= from).then(|| (from - bottom).max(0.0)),
                false => (bottom >= from).then(|| (top - from).max(0.0)),
            },
            |lines| {
                let cur = caret_line(lines, caret, hint)?;
                /* Not the way out of a table: it looks at both sides. */
                let to = next_line(lines, cur, &stands, going_up)?;
                /* The columns of the caret's page come before any other
                page, wherever on it they end. */
                Some(match to.column.page() == cur.column.page() {
                    true => 0.0,
                    false => (to.top() - from).abs(),
                })
            },
        )
    }

    /// Where `caret` stands on `line`, its own; `ideal_x` is the place it
    /// remembers there.
    pub(super) fn standing(
        &self,
        line: &LineGeom,
        caret: &BridgeLogicalPos,
        ideal_x: Option<f32>,
    ) -> Standing {
        Standing {
            column: line.column,
            remembered: ideal_x,
            drawn: self.caret_x_on(line, cut_lines::drawn_at(line, caret)),
        }
    }

    /// The lines a step to depth `y` can land on, below the depth `from` or
    /// above it ([`lazy_nav::line_at_depth`]).
    pub(super) fn geometry_at_depth(
        &self,
        y: f32,
        from: f32,
        ideal: f32,
        down: bool,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        self.geometry_around(
            |(top, bottom)| {
                let beyond = if down { bottom > from } else { top < from };
                beyond.then(|| interval_dist(y, top, bottom))
            },
            |lines| reachable_line_at_depth(lines, y, from, ideal, down).map(|l| depth_dist(l, y)),
        )
    }

    /// Whether no line reaches down (up) to the depth `y`: all of them end
    /// above it, or begin below it.
    pub(super) fn is_past_the_text(&self, y: f32, down: bool) -> Result<bool, Box<Event>> {
        let misses = |(top, bottom): (f32, f32)| if down { bottom <= y } else { top > y };
        if let Some(lines) = self.story_lines(false)? {
            let reach = |l: &LineGeom| (l.top(), l.bottom());
            return Ok(lines.iter().map(reach).all(misses));
        }
        self.ensure_layout_snapshot(self.scale(), false, self.band_target())?;
        let gap = render::scene::PAGE_GAP_PT * self.scale();
        let snap = self.layout_snapshot.borrow();
        let snap = snap.as_ref().expect("ensure_layout_snapshot filled it");
        let with_lines = |(top, bottom): &(f32, f32)| top <= bottom;
        Ok(snap.reaches(gap).filter(with_lines).all(misses))
    }

    /// What `find` finds among the body lines of page `idx` and of the pages
    /// around it, more of them until it finds something. `find` is told which
    /// pages the lines are on and how many of the lines are in front of page
    /// `idx`.
    pub(super) fn find_near_page<T>(
        &self,
        idx: usize,
        find: impl Fn(&LayoutSnapshot, &Range<usize>, &[LineGeom], usize) -> Option<T>,
    ) -> Result<Option<T>, Box<Event>> {
        let mut around = 0usize;
        loop {
            let mut pages = 0..0;
            let lines = self.body_lines(|s| {
                let last = s.pages.len().saturating_sub(1);
                let idx = idx.min(last);
                pages = s.whole(idx.saturating_sub(around)..(idx + around).min(last) + 1);
                Some(pages.clone())
            })?;
            let in_front = self
                .body_lines(|_| Some(pages.start..idx.min(pages.end)))?
                .len();
            let lines = self.caret_stops(lines);
            let snap = self.layout_snapshot.borrow();
            let snap = snap.as_ref().expect("body_lines filled it");
            let found = find(snap, &pages, &lines, in_front);
            if found.is_some() || (pages.start == 0 && pages.end >= snap.pages.len()) {
                return Ok(found);
            }
            around = around * 2 + 1;
        }
    }

    /// The lines of every page that can hold a line as near as the nearest
    /// one. `far` says how far the lines between two depths are at least,
    /// `None` when they are not looked for; `nearest` how far the nearest of
    /// some lines is, `None` when it is not among them.
    fn geometry_around(
        &self,
        far: impl Fn((f32, f32)) -> Option<f32>,
        nearest: impl Fn(&[LineGeom]) -> Option<f32>,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        if let Some(lines) = self.story_lines(false)? {
            return Ok(self.caret_stops(lines));
        }
        self.ensure_layout_snapshot(self.scale(), false, self.band_target())?;
        let gap = render::scene::PAGE_GAP_PT * self.scale();
        let bounds: Vec<Option<f32>> = {
            let snap = self.layout_snapshot.borrow();
            let snap = snap.as_ref().expect("ensure_layout_snapshot filled it");
            snap.reaches(gap)
                .map(|(top, bottom)| (top <= bottom).then(|| far((top, bottom)))?)
                .collect()
        };
        let at_least = |i: &usize| bounds[*i];
        let mut limit = (0..bounds.len())
            .filter_map(|i| at_least(&i))
            .fold(f32::INFINITY, f32::min);
        loop {
            /* Pages are stacked: the ones near enough stand together. */
            let near = |i: &usize| at_least(i).is_some_and(|d| d <= limit);
            let first = (0..bounds.len()).find(near).unwrap_or(0);
            let last = (0..bounds.len()).rev().find(near);
            let pages = first..last.map_or(bounds.len(), |last| last + 1);
            let lines = self.geometry_of(|s| Some(s.whole(pages.clone())))?;
            /* Issue #1251 - the pages the lines hold besides `pages` are there
            for the rest of a row. Other rows on them are cut, and which cell
            of a cut row is the nearest nobody knows: they count as pages
            nobody has looked at. */
            let outside = (0..bounds.len())
                .filter(|i| !pages.contains(i))
                .filter_map(|i| at_least(&i))
                .fold(f32::INFINITY, f32::min);
            let found = nearest(&lines).map(|d| d + EQUALLY_FAR_PX);
            if outside == f32::INFINITY || found.is_some_and(|d| d < outside) {
                return Ok(lines);
            }
            /* Twice as far each time, so a long stretch without a line is no
            long walk. */
            limit = found.unwrap_or(outside).max(limit * 2.0);
        }
    }

    /// How deep the band has to be laid out for the lines a caret or a click
    /// asks for. Audit gap C.H1 — the high-water mark of any caret motion or
    /// scroll so far; the pointer commands and the keyboard navigation raise
    /// it before they ask.
    pub(super) fn band_target(&self) -> Option<f32> {
        Some(self.lazy_layout.min_target_y * self.scale())
    }

    /// The lines of the pages `pick` names in the BODY, whatever story is
    /// active, in display offsets (see [`Self::caret_stops`]). They run on
    /// committed document offsets, which `self.selection` is expressed in too.
    pub(super) fn body_lines(
        &self,
        pick: impl FnOnce(&LayoutSnapshot) -> Option<Range<usize>>,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        self.lines_of_pages(false, pick)
    }

    /// [`Self::body_lines`], or (`composing`) those of the page with what an
    /// IME is composing.
    fn lines_of_pages(
        &self,
        composing: bool,
        pick: impl FnOnce(&LayoutSnapshot) -> Option<Range<usize>>,
    ) -> Result<Vec<LineGeom>, Box<Event>> {
        self.ensure_layout_snapshot(self.scale(), composing, self.band_target())?;
        let snap = self.layout_snapshot.borrow();
        let snap = snap.as_ref().expect("ensure_layout_snapshot filled it");
        let gap = render::scene::PAGE_GAP_PT * self.scale();
        let pages = pick(snap).unwrap_or(0..snap.pages.len());
        let mut lines: Vec<LineGeom> = Vec::new();
        let mut page_top = 0.0_f32;
        for (i, page) in snap.pages.iter().enumerate().take(pages.end) {
            if i >= pages.start {
                let paths = snap.page_paths.get(i).map_or(&[][..], Vec::as_slice);
                self.page_lines((i, page), paths, page_top, &mut lines);
            }
            page_top += page.size.height + gap;
        }
        Ok(lines)
    }

    /// The body lines of `page`, the `idx`-th, whose top edge is at `page_top`.
    fn page_lines(
        &self,
        (idx, page): (usize, &PageBox),
        paths: &[EngineBlockPath],
        page_top: f32,
        out: &mut Vec<LineGeom>,
    ) {
        #[cfg(test)]
        PAGES_READ.set(PAGES_READ.get() + 1);
        let content_x = page.margins.left;
        let content_y = page_top + page.margins.top;
        /* Issue #572 — the spacing each block owns (memo §2). */
        let claims = page_hit_claims(page);
        for (i, (layout_block, path)) in page.blocks.iter().zip(paths).enumerate() {
            let first = out.len();
            let column = page.column_of(i);
            match layout_block {
                LayoutBlock::Paragraph(para_box) => {
                    /* The hit rectangle is the paragraph's COLUMN —
                    issue #460: THE column band the page's column
                    regions give block `i` (`PageBox::column_of`,
                    the paginator's own `ColumnLayout`), the page's
                    text area when the section has one column. Two
                    columns' lines share `y_top`; with a page-wide
                    rectangle the first-emitted column took every
                    click (memo §2: the column by x, split at the
                    middle of the gap). */
                    let band = column.band;
                    collect_paragraph_line_geom(
                        para_box,
                        &LineFrame {
                            x: content_x,
                            y: content_y,
                            left: content_x + band.x,
                            width: band.width,
                            claim: claims.get(i).copied().unwrap_or(NO_CLAIM),
                            cells: &[],
                            blanks: &[],
                        },
                        &engine_to_bridge_path(path.clone()),
                        &self.fonts,
                        out,
                    );
                }
                LayoutBlock::Table(table_box) => {
                    collect_table_line_geom(
                        table_box,
                        path.last_block_index().unwrap_or(0),
                        (
                            content_x + table_box.origin.x,
                            content_y + table_box.origin.y,
                        ),
                        TableLines::of(&self.fonts),
                        out,
                    );
                }
            }
            let mut column = LineColumn::new(idx, column, content_x);
            column.beside = BesideText::of(page, i, (content_x, content_y));
            for line in &mut out[first..] {
                line.column = column;
            }
        }
    }

    /// The lines of the active story in display offsets, `None` for the body.
    /// Phase 3 (#39) — in story mode every reader of line geometry (hit-test,
    /// caret rect, selection rects, arrow walks) sees the band's lines instead
    /// of the body's; combined with `with_selection_doc` this is the whole
    /// read-side adapter. `composing`: of the page with what an IME is
    /// composing.
    fn story_lines(&self, composing: bool) -> Result<Option<Vec<LineGeom>>, Box<Event>> {
        if matches!(self.active_story, StoryTarget::Body) {
            return Ok(None);
        }
        self.ensure_layout_snapshot(self.scale(), composing, self.band_target())?;
        let snap = self.layout_snapshot.borrow();
        let snap = snap.as_ref().expect("ensure_layout_snapshot filled it");
        Ok(match &self.active_story {
            StoryTarget::Header { page, .. } => Some(self.story_geometry(snap, *page, true)),
            StoryTarget::Footer { page, .. } => Some(self.story_geometry(snap, *page, false)),
            StoryTarget::Note { kind, id, .. } => Some(self.note_geometry(snap, *kind, *id)),
            StoryTarget::TextBox {
                host, at, inner, ..
            } => Some(self.text_box_geometry(snap, host, *at, inner.as_ref())),
            StoryTarget::Body => None,
        })
    }

    /// Laid-out lines as the caret meets them. Epic #555 row 2 — shaping
    /// stops become caret stops: one per grapheme cluster, never inside one
    /// (display offsets, so a code-view paragraph is skipped inside).
    fn caret_stops(&self, lines: Vec<LineGeom>) -> Vec<LineGeom> {
        self.with_selection_doc(|doc| self.caret_stops_in(lines, doc))
    }

    /// [`Self::caret_stops`] of lines that were laid out from `doc`.
    ///
    /// Issue #77 — while the field-code view is on, the layout (hence every
    /// `LineGeom` the display walk produces) is expressed in the derived code
    /// text, while the selection, every command and every event stay in SOURCE
    /// offsets. Translate the geometry ONCE, here, so no consumer knows about
    /// the view: slots strictly inside a `{ … }` span are dropped (the
    /// atomic-field invariant makes those positions unreachable), the two
    /// boundary slots land on the field's result boundaries, and line / run
    /// byte ranges map through the same function. Field-free paragraphs — and
    /// the whole result view — pass through untouched.
    fn caret_stops_in(&self, mut lines: Vec<LineGeom>, doc: &DocumentTree) -> Vec<LineGeom> {
        let code_view = self.field_code_view;
        hidden_view::give_hidden_bytes_to_lines(&mut lines, doc, code_view);
        grapheme_slots::snap_slots_to_graphemes(&mut lines, doc, code_view);
        match code_view {
            true => geometry_to_source_offsets_in(lines, doc),
            false => lines,
        }
    }
}
