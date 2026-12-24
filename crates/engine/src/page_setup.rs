//! Word's Page Setup as ONE change of the document (issues #874 / #610 /
//! #998 / #1080): the paper, orientation, direction, margins and vertical
//! alignment of the sections it is for ([`SectionScope`]) and the document's
//! mirrored margins, changed together or not at all. The commands that change
//! one of them (`SetPageMargins`, `SetPageOrientation`, `SetSectionDirection`)
//! are a visit that changed one thing, so the rules below hold for them too.

use crate::{
    Block, BlockPath, DocumentSettings, DocumentTree, GutterSide, MIN_TEXT_AREA_PT, PageGeometry,
    PageVAlign, Section, SectionProps, SectionScope, TextAreaAxis, margins_leave_text_area,
    mutate_paragraph_in_top,
};

/// New margins for a section's page, in points; a side left out keeps the
/// one it has. In a document with mirrored margins `left` is the INSIDE
/// margin and `right` the OUTSIDE one, as in the file
/// (`<w:pgMar w:left w:right>`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageMargins {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

impl PageMargins {
    pub const fn all(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top: Some(top),
            right: Some(right),
            bottom: Some(bottom),
            left: Some(left),
        }
    }
}

/// The two sides of a sheet of paper, in points, whichever is the longer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaperSize {
    pub width: f32,
    pub height: f32,
}

/// What a visit to Page Setup changes; what is left out stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageSetupChange {
    /// The paper. A page keeps the way it lies, and its margins.
    pub paper: Option<PaperSize>,
    /// The section's page lies on its long side. Issue #974 — its margins
    /// turn with it, as in Word (measured in Word for the web): to landscape
    /// the left one comes out on top and the top one on the right, and the
    /// way back is the exact inverse. The header, the footer and the gutter
    /// stay. A square page lies neither way.
    pub landscape: Option<bool>,
    /// `<w:sectPr><w:bidi/>`: the section's columns run right to left.
    pub rtl: Option<bool>,
    /// The margins of the page as it lies in the end.
    pub margins: PageMargins,
    /// Issue #1080 — where the text stands between the top and the bottom
    /// margin.
    pub v_align: Option<PageVAlign>,
    /// `<w:mirrorMargins/>`: of the DOCUMENT, not of the section.
    pub mirror_margins: Option<bool>,
}

/// Two lengths of a page setup (pt) a user cannot tell apart: a page size or
/// a margin that came back from the shell rounded.
pub fn same_page_length(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

/// Issue #872 — a top or bottom margin of `to` points where the page had
/// `from`: exact (below zero) stays exact.
fn exact_as(from: f32, to: f32) -> f32 {
    if from < 0.0 && to > 0.0 { -to } else { to }
}

impl PageSetupChange {
    fn page(&self, g: &mut PageGeometry) {
        if let Some(PaperSize { width, height }) = self.paper {
            let (short, long) = (width.min(height), width.max(height));
            let (w, h) = if g.width > g.height {
                (long, short)
            } else {
                (short, long)
            };
            if !(same_page_length(g.width, w) && same_page_length(g.height, h)) {
                (g.width, g.height) = (w, h);
            }
        }
        if let Some(landscape) = self.landscape
            && landscape != (g.width > g.height)
            && g.width != g.height
        {
            turn(g, landscape);
        }
        /* Issue #872 — page setup shows an exact margin as the distance it
        is: the same distance leaves it exact, another one is an ordinary
        margin. */
        let vertical = |margin: &mut f32, to: Option<f32>| match to.map(|pt| pt.max(0.0)) {
            Some(to) if !(*margin < 0.0 && same_page_length(-*margin, to)) => *margin = to,
            _ => {}
        };
        let PageMargins {
            top,
            right,
            bottom,
            left,
        } = self.margins;
        vertical(&mut g.margin_top, top);
        vertical(&mut g.margin_bottom, bottom);
        if let Some(right) = right {
            g.margin_right = right.max(0.0);
        }
        if let Some(left) = left {
            g.margin_left = left.max(0.0);
        }
    }

    /// It can move the text area of a page.
    fn is_about_the_page(&self) -> bool {
        let Self {
            paper,
            landscape,
            rtl: _,
            margins,
            v_align: _,
            mirror_margins,
        } = self;
        paper.is_some()
            || landscape.is_some()
            || mirror_margins.is_some()
            || *margins != PageMargins::default()
    }
}

/// The page a quarter turned, its margins with it
/// ([`PageSetupChange::landscape`]). "Exactly" stays with the top and the
/// bottom edge: it is about the header and the footer there.
fn turn(g: &mut PageGeometry, landscape: bool) {
    (g.width, g.height) = (g.height, g.width);
    let was = g.with_margin_distances();
    let (top, right, bottom, left) = if landscape {
        (
            was.margin_left,
            was.margin_top,
            was.margin_right,
            was.margin_bottom,
        )
    } else {
        (
            was.margin_right,
            was.margin_bottom,
            was.margin_left,
            was.margin_top,
        )
    };
    g.margin_top = exact_as(g.margin_top, top);
    g.margin_right = right;
    g.margin_bottom = exact_as(g.margin_bottom, bottom);
    g.margin_left = left;
}

/// Margins that leave no room for text on the page they would be on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoTextArea {
    pub axis: TextAreaAxis,
    /// The page as it would have lain.
    pub page: PageGeometry,
}

impl std::fmt::Display for NoTextArea {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} swallows the page - the margins must leave at least {MIN_TEXT_AREA_PT} pt \
             (0.1 in) of text area on a {} x {} pt page",
            self.axis.fields(),
            self.page.width,
            self.page.height
        )?;
        if self.page.gutter > 0.0 {
            write!(f, " with a {} pt gutter", self.page.gutter)?;
        }
        Ok(())
    }
}

impl DocumentSettings {
    /// A section of this document with the page `geometry`, enough of one to
    /// ask where its binding gutter lies and what that leaves.
    fn section_on(&self, geometry: PageGeometry) -> Section {
        Section {
            geometry,
            gutter_at_top: self.gutter_on_top(),
            ..Section::default()
        }
    }

    /// See [`DocumentTree::text_width_of`].
    pub(crate) fn text_width_of(&self, geometry: PageGeometry) -> f32 {
        self.section_on(geometry).page_geometry().content_width()
    }

    /// Issues #503 / #610 — [`margins_leave_text_area`] of `page`'s own
    /// margins, its gutter counted with the one it widens (Word refuses a
    /// margin the gutter leaves no room for).
    fn leaves_text_area(&self, page: PageGeometry) -> Result<(), NoTextArea> {
        let side = self.section_on(page).gutter_side();
        let gutter = |on: GutterSide| if side == on { page.gutter } else { 0.0 };
        margins_leave_text_area(
            page.width,
            page.height,
            page.margin_top.abs() + gutter(GutterSide::Top),
            page.margin_right + gutter(GutterSide::Right),
            page.margin_bottom.abs(),
            page.margin_left + gutter(GutterSide::Left),
        )
        .map_err(|axis| NoTextArea { axis, page })
    }
}

impl DocumentTree {
    /// Issues #874 / #610 / #998 — make every part of `change`, in the
    /// sections of `at` and (mirrored margins) the document. `Ok(None)` when
    /// they all say what is there already: no undo step. Refused as a whole
    /// when a page that comes out of it — turned, with its new margins and
    /// the gutter where it will lie — has no room for text.
    pub fn try_set_page_setup_at(
        &self,
        at: impl Into<SectionScope>,
        change: &PageSetupChange,
    ) -> Result<Option<Self>, NoTextArea> {
        let Some(next) = self.with_page_setup_at(&at.into(), change) else {
            return Ok(None);
        };
        if change.is_about_the_page() {
            let page =
                |doc: &Self, s: &SectionProps| doc.settings.section_on(s.geometry).page_geometry();
            for (was, now) in self.section_props().zip(next.section_props()) {
                if page(self, was) != page(&next, now) {
                    next.settings.leaves_text_area(now.geometry)?;
                }
            }
        }
        Ok(Some(next))
    }

    /// [`Self::try_set_page_setup_at`] without the question whether text
    /// still fits.
    ///
    /// Issue #705 — when the text area's width moves, a section's explicit
    /// column widths are stored rescaled to it ([`crate::ColumnSpec::fit_to`]),
    /// once for the whole change: the columns keep their proportions on
    /// screen (THE resolution has always fitted them) and the saved
    /// `<w:col w:w>` list keeps adding up to the text width.
    pub(crate) fn with_page_setup_at(
        &self,
        at: &SectionScope,
        change: &PageSetupChange,
    ) -> Option<Self> {
        let mirrored = change
            .mirror_margins
            .and_then(|on| self.try_with_mirror_margins(on));
        let doc = mirrored.as_ref().unwrap_or(self);
        let sections = doc.try_update_sections_in(at, |props| {
            let before = doc.text_width_of(props.geometry);
            change.page(&mut props.geometry);
            if let Some(rtl) = change.rtl {
                props.bidi = rtl;
            }
            if let Some(v_align) = change.v_align {
                props.v_align = v_align;
            }
            let after = doc.text_width_of(props.geometry);
            if after.to_bits() != before.to_bits() {
                props.columns.fit_to(after);
            }
        });
        sections.or(mirrored)
    }

    /// Issue #610 — `<w:mirrorMargins/>`, Word's Page Setup > "Multiple
    /// pages: Mirror margins": the left and right margins of every section
    /// become its inside and outside ones. `None` when the document already
    /// says so. Flips `settings_dirty`, so the writer patches settings.xml.
    pub fn try_with_mirror_margins(&self, enabled: bool) -> Option<Self> {
        if self.settings.mirror_margins == enabled {
            return None;
        }
        let mut next = self.clone();
        next.settings.mirror_margins = enabled;
        next.settings_dirty = true;
        if next.settings.gutter_on_top() != self.settings.gutter_on_top() {
            next.refit_columns_of(self);
        }
        Some(next)
    }

    /// The gutters of `was` went from the top of the page to its side, or
    /// back: the explicit columns of every section with one follow the text
    /// width (see [`Self::with_page_setup_at`]).
    fn refit_columns_of(&mut self, was: &DocumentTree) {
        let settings = self.settings.clone();
        let refit = |props: &SectionProps| -> Option<SectionProps> {
            let width = settings.text_width_of(props.geometry);
            if width.to_bits() == was.text_width_of(props.geometry).to_bits() {
                return None;
            }
            let mut next = props.clone();
            next.columns.fit_to(width);
            (next != *props).then_some(next)
        };
        if let Some(props) = refit(&was.body_section) {
            self.body_section = props;
        }
        for (idx, block) in was.blocks.iter().enumerate() {
            let Block::Paragraph(p) = block else { continue };
            if let Some(props) = p.section_end.as_deref().and_then(&refit) {
                let _ = mutate_paragraph_in_top(
                    &mut self.blocks,
                    &BlockPath::top(idx as u32),
                    |para| para.section_end = Some(Box::new(props)),
                );
            }
        }
    }
}
