//! Word's Page Setup as ONE change of the document (issues #874 / #610): the
//! orientation, direction and margins of the section the caret is in and the
//! document's mirrored margins, changed together or not at all. The commands
//! that change one of them (`SetPageMargins`, `SetPageOrientation`,
//! `SetSectionDirection`) are a visit that changed one thing, so the rules
//! below hold for them too.

use crate::{
    Block, BlockPath, DocumentSettings, DocumentTree, GutterSide, LogicalPos, MIN_TEXT_AREA_PT,
    PageGeometry, Section, SectionProps, TextAreaAxis, margins_leave_text_area,
    mutate_paragraph_in_top,
};

/// The margins of a section's page, in points. In a document with mirrored
/// margins `left` is the INSIDE margin and `right` the OUTSIDE one, as in
/// the file (`<w:pgMar w:left w:right>`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageMargins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// Issue #863 — a sheet of paper, in points: its two sides, whichever is
/// named first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
}

/// What a visit to Page Setup changes; `None` leaves that part as it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageSetupChange {
    /// The section's page lies on its long side. Its margins keep their
    /// edges: `<w:pgMar>` names edges, not sides of the paper.
    pub landscape: Option<bool>,
    /// The section is printed on this sheet, which lies the way
    /// `landscape` says, else the way the page lies already.
    pub paper: Option<Paper>,
    /// `<w:sectPr><w:bidi/>`: the section's columns run right to left.
    pub rtl: Option<bool>,
    pub margins: Option<PageMargins>,
    /// `<w:mirrorMargins/>`: of the DOCUMENT, not of the section.
    pub mirror_margins: Option<bool>,
}

impl PageSetupChange {
    fn page(&self, g: &mut PageGeometry) {
        let landscape = self.landscape.unwrap_or(g.width > g.height);
        if let Some(paper) = self.paper {
            (g.width, g.height) = (paper.width, paper.height);
        }
        if landscape != (g.width > g.height) {
            std::mem::swap(&mut g.width, &mut g.height);
        }
        if let Some(m) = self.margins {
            /* Issue #872 — page setup shows an exact margin (below zero) as
            the distance it is and sends all four back: the same distance
            leaves it exact, another one is an ordinary margin. */
            let edge = |from: f32, to: f32| {
                let to = to.max(0.0);
                if from < 0.0 && (from + to).abs() < 0.05 {
                    from
                } else {
                    to
                }
            };
            g.margin_top = edge(g.margin_top, m.top);
            g.margin_right = m.right.max(0.0);
            g.margin_bottom = edge(g.margin_bottom, m.bottom);
            g.margin_left = m.left.max(0.0);
        }
    }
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
    /// Issues #874 / #610 — make every part of `change`, in the section
    /// covering `pos` and (mirrored margins) the document. `Ok(None)` when
    /// they all say what is there already: no undo step. Refused as a whole
    /// when it touches the page and the page that comes out of it — turned,
    /// with its new margins and the gutter where it will lie — has no room
    /// for text.
    pub fn try_set_page_setup_at(
        &self,
        pos: &LogicalPos,
        change: &PageSetupChange,
    ) -> Result<Option<Self>, NoTextArea> {
        let Some(next) = self.with_page_setup_at(pos, change) else {
            return Ok(None);
        };
        if change.landscape.is_some()
            || change.paper.is_some()
            || change.margins.is_some()
            || change.mirror_margins.is_some()
        {
            next.settings
                .leaves_text_area(next.section_geometry_at(pos))?;
        }
        Ok(Some(next))
    }

    /// [`Self::try_set_page_setup_at`] without the question whether text
    /// still fits.
    ///
    /// Issue #705 — when the text area's width moves, the section's explicit
    /// column widths are stored rescaled to it ([`crate::ColumnSpec::fit_to`]),
    /// once for the whole change: the columns keep their proportions on
    /// screen (THE resolution has always fitted them) and the saved
    /// `<w:col w:w>` list keeps adding up to the text width.
    pub(crate) fn with_page_setup_at(
        &self,
        pos: &LogicalPos,
        change: &PageSetupChange,
    ) -> Option<Self> {
        let mirrored = change
            .mirror_margins
            .and_then(|on| self.try_with_mirror_margins(on));
        let doc = mirrored.as_ref().unwrap_or(self);
        let section = doc.try_update_section_props_at(pos, |props| {
            let before = doc.text_width_of(props.geometry);
            change.page(&mut props.geometry);
            if let Some(rtl) = change.rtl {
                props.bidi = rtl;
            }
            let after = doc.text_width_of(props.geometry);
            if after.to_bits() != before.to_bits() {
                props.columns.fit_to(after);
            }
        });
        section.or(mirrored)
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
