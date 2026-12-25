//! Issue #1360 — the text of a page runs around what its header and its footer
//! hold: a letterhead's logo, a stripe of the footer that reaches up.
//!
//! Where those objects stand is known before the page is filled. So a
//! paragraph is laid out around them as it is placed, and once more where it,
//! or the rest of it, goes on. The wrap plan ([`crate::wrap`]) learns the place
//! of a page's text from a finished layout: one page settles in a pass, and a
//! paragraph that is cut for the top of the next page has other lines, fits at
//! the foot of this one again, and comes and goes for ever.
//!
//! The plan is still asked for what stands aside here
//! ([`BesideBands::Unasked`]): a flow without a [`ColumnReflow`], text in
//! several columns, text that goes to another place when its page is left
//! (`<w:vAlign>`), a paragraph of many pages, and a page whose header came out
//! otherwise in the end ([`crate::PageDecor::band_objects`]).

use super::*;
use crate::BesideBands;
use crate::boxes::FloatBox;
use crate::column_flow::{fragment_range, refit_with};
use crate::wrap::{ROOM_BESIDE_PT, WrapCutout, cutouts_for_float, cuts_meet, segments_for_band};

/// The rest of a paragraph is laid out again on each of its pages. One of more
/// bytes than this (about eight pages) keeps its lines, or that would cost the
/// square of them; the wrap plan settles it in two passes.
const MAX_BYTES: usize = 24 * 1_024;

/// What the bands of a page have in the way of its text, and which bands they
/// are.
#[derive(Clone)]
pub(super) struct PageObjects {
    headers: Arc<HeaderBands>,
    footers: Arc<HeaderBands>,
    role: HeaderRole,
    number: u32,
    geometry: PageGeometry,
    floats: Arc<[FloatBox]>,
    /// No line of the page has room beside them: its text stands over them.
    no_room: bool,
}

/// Whether `block` or a cell of it has the place of a floating object.
fn holds_objects(block: &LayoutBlock) -> bool {
    match block {
        LayoutBlock::Paragraph(p) => {
            let mut runs = p.lines.iter().flat_map(|l| &l.runs);
            runs.any(|r| r.glyphs.iter().any(|g| g.float.is_some()))
        }
        LayoutBlock::Table(t) => {
            let mut cells = t.rows.iter().flat_map(|r| r.cells.iter());
            cells.any(|c| c.content.iter().any(holds_objects))
        }
    }
}

/// The objects of `page`'s header and footer that text runs around.
pub(crate) fn of_bands(page: &PageBox) -> impl Iterator<Item = &FloatBox> {
    let of_band = |f: &&FloatBox| !matches!(f.anchor, crate::FloatAnchorRef::Body { .. });
    let all = page.floats.iter().filter(of_band);
    all.filter(|f| f.wrap.cuts_text() && !f.hidden)
}

/// Where they stand on `page`, when a text of it was laid out around them.
pub(super) fn gone_around(page: &PageBox) -> Vec<Point> {
    let asked = |b: &LayoutBlock| {
        let p = b.as_paragraph();
        p.is_some_and(|p| p.flow.bands != BesideBands::Unasked)
    };
    if !page.blocks.iter().any(asked) {
        return Vec::new();
    }
    of_bands(page).map(|f| f.origin).collect()
}

/// Whether they still stand there: a header laid out again for the fields of
/// its page may be higher than the one the text was laid out under.
pub(crate) fn stand_there(page: &PageBox) -> bool {
    let then = &page.decor.band_objects;
    let near = |a: f32, b: f32| (a - b).abs() <= 0.01;
    of_bands(page).count() == then.len()
        && of_bands(page)
            .zip(then)
            .all(|(f, at)| near(f.origin.x, at.x) && near(f.origin.y, at.y))
}

impl Paginator<'_> {
    /// `block`, a paragraph about to be placed at the cursor, laid out around
    /// what the header and the footer of the page have there.
    pub(super) fn run_around_bands(&mut self, block: &mut LayoutBlock) {
        let LayoutBlock::Paragraph(p) = &mut *block else {
            return;
        };
        let was_cut = p.flow.bands == BesideBands::Cut;
        p.flow.bands = BesideBands::Unasked;
        let Some(reflow) = self.reflow else {
            return;
        };
        let id = p.source_paragraph_id;
        if id == ParagraphBox::NO_SOURCE_ID
            || p.dropped_letter().is_some()
            || self.columns.is_multi()
            || self.page_align.moves_text()
        {
            return;
        }
        let objects = self.objects_of_bands(reflow.slab_height());
        if objects.floats.is_empty() && !was_cut {
            return;
        }
        let (Some((line_height, outside)), Some(range)) = (reflow.measures(id), fragment_range(p))
        else {
            return;
        };
        let width = p.size.width;
        let cuts = if objects.no_room {
            Vec::new()
        } else {
            let y = self.cur_y + p.text_top();
            self.cuts_at(&objects.floats, (width, y), reflow.slab_height())
        };
        let meets = cuts_meet(&cuts, p, line_height, outside);
        if !meets && !was_cut {
            p.flow.bands = BesideBands::Clear;
            return;
        }
        if range.len() > MAX_BYTES {
            return;
        }
        let cuts = if meets { cuts } else { Vec::new() };
        let from_row = p.flow.from_row;
        let lay = |range| reflow.relayout_beside(id, range, width, from_row, &cuts);
        let Some(mut fitted) = refit_with(p, width, lay) else {
            return;
        };
        fitted.flow.bands = if meets {
            BesideBands::Cut
        } else {
            BesideBands::Clear
        };
        self.undo_join(block);
        *block = LayoutBlock::Paragraph(fitted);
        self.join_border_box(block);
    }

    /// What `floats` cut out of text `width` wide whose first line is `y` down
    /// the text area, in the column being filled.
    fn cuts_at(
        &mut self,
        floats: &[FloatBox],
        (width, y): (f32, f32),
        slab: f32,
    ) -> Vec<WrapCutout> {
        let margins = self.current_page_margins();
        let at = (
            margins.left + self.current_column_origin_x(),
            margins.top + y,
        );
        let room = ROOM_BESIDE_PT * self.scale;
        let mut fallback = false;
        let cuts = floats
            .iter()
            .flat_map(|f| cutouts_for_float(f, at.0, width, at.1, slab, room, &mut fallback))
            .collect();
        let note = LayoutDegradation {
            reason: DegradeReason::WrapPolygonFallback,
            page: self.cur_page_index(),
        };
        if fallback && !self.watchdog.notes().contains(&note) {
            self.watchdog.note(note.reason, note.page);
        }
        cuts
    }

    /// What the bands of the page being filled have in the way of its text.
    fn objects_of_bands(&mut self, slab: f32) -> PageObjects {
        let (role, number) = (self.page_role(), self.current_formatted_page_no());
        if let Some(known) = &self.band_objects
            && (known.role, known.number, known.geometry) == (role, number, self.geometry)
            && Arc::ptr_eq(&known.headers, &self.headers)
            && Arc::ptr_eq(&known.footers, &self.footers)
        {
            return known.clone();
        }
        let holds = |bands: &HeaderBands| {
            let band = bands.resolve(role)?;
            band.blocks.iter().any(holds_objects).then(|| band.clone())
        };
        /* The footer stands on its foot: how high it is counts for both. */
        let (header, footer) = (holds(&self.headers), holds(&self.footers));
        let mut floats = Vec::new();
        if header.is_some() || footer.is_some() {
            let size = Size {
                width: self.geometry.width,
                height: self.geometry.height,
            };
            let mut page = crate::floats::story_frame_page(Vec::new(), size, number);
            page.margins = self.current_page_margins();
            page.scale = self.scale;
            page.header_offset = self.geometry.header_offset;
            page.footer_offset = self.geometry.footer_offset;
            page.decor.exact_margins = self.geometry.exact;
            (page.header, page.footer, page.hf_role) = (header, footer, role);
            page.floats = crate::floats::resolve_page_floats(&page);
            floats = of_bands(&page).cloned().collect();
        }
        let no_room = !floats.is_empty() && !self.leaves_room(&floats, slab);
        let found = PageObjects {
            headers: Arc::clone(&self.headers),
            footers: Arc::clone(&self.footers),
            role,
            number,
            geometry: self.geometry,
            floats: floats.into(),
            no_room,
        };
        self.band_objects = Some(found.clone());
        found
    }

    /// Whether a line of text finds room beside `floats` on the page. (Around
    /// a picture as large as the page every line would take a page of its
    /// own.)
    fn leaves_room(&mut self, floats: &[FloatBox], slab: f32) -> bool {
        let (width, height) = (self.column_width(), self.geometry.content_height());
        let cuts = self.cuts_at(floats, (width, 0.0), slab);
        let line = slab.max(1.0);
        let rows = (height / line).clamp(1.0, 1_000.0) as usize;
        (0..rows).any(|row| {
            let y = row as f32 * line;
            let free = segments_for_band(0.0, width, &cuts, y, y + line);
            free.iter().any(|s| s.width() >= width.min(line))
        })
    }
}
