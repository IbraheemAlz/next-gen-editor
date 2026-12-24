//! Issue #1050 — the commands behind Insert > Page Numbers. Which headers get
//! a number and how its line reads is the model's (`engine::page_numbers`);
//! this adds what only the session knows: the kind of page the caret stands
//! on, the direction of the text there, and the caret of a header being
//! edited.

use crate::lazy_nav::top_block_of;
use crate::{
    Engine, EnginePos, StoryTarget, bridge_to_engine_path, captions, hf_role_to_engine,
    paragraph_base_direction, to_bridge_pos, to_engine_pos,
};
use bridge::{
    AnnouncementPriority, BridgeHfRole, ErrorKind, Event, HeaderFooterArea, PageNumberPlace,
};
use engine::page_numbers::{NewPageNumber, NumberPlace, OpenBand};
use engine::{DocumentTree, HeaderFooterRole, PageNumFormat, PageNumType};
use text_pipeline::ShapingDirection;

impl Engine {
    /// `Command::InsertPageNumbers`.
    pub(crate) fn do_insert_page_numbers(
        &mut self,
        area: HeaderFooterArea,
        place: PageNumberPlace,
        with_count: bool,
        role: Option<BridgeHfRole>,
    ) -> Event {
        let (header, said) = match area {
            HeaderFooterArea::Header => (true, "Page number added to the header"),
            HeaderFooterArea::Footer => (false, "Page number added to the footer"),
            _ => {
                return Event::error_kind(
                    ErrorKind::InvalidArgument,
                    "InsertPageNumbers: a page number goes into a header or a footer",
                );
            }
        };
        /* The page the reader sees it on (#47). */
        self.numbered_role = role.map_or_else(
            || self.in_view(|e| e.page_role_at_caret()),
            hf_role_to_engine,
        );
        let new = NewPageNumber {
            header,
            place: match place {
                PageNumberPlace::Left => NumberPlace::Left,
                PageNumberPlace::Center => NumberPlace::Center,
                PageNumberPlace::Right => NumberPlace::Right,
            },
            with_count,
            role: self.numbered_role,
            rtl: self.body_text_is_rtl(),
        };
        let mut open = self.open_band();
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let doc = self.undo.current();
        let doc = doc.try_insert_page_numbers(&new, open.as_mut(), review);
        self.commit_page_numbers(doc, open, said)
    }

    /// `Command::RemovePageNumbers`.
    pub(crate) fn do_remove_page_numbers(&mut self) -> Event {
        let mut open = self.open_band();
        let date = self.tracking_changes.then(|| self.current_review_date());
        let review = self.review_stamp(date.as_deref());
        let doc = self.undo.current();
        let doc = doc.try_remove_page_numbers(open.as_mut(), review);
        self.commit_page_numbers(doc, open, "Page numbers removed")
    }

    /// `Command::SetPageNumbering`.
    pub(crate) fn do_set_page_numbering(
        &mut self,
        format: &str,
        start: Option<u32>,
        chapter: Option<bridge::CaptionChapter>,
    ) -> Event {
        let known = PageNumFormat::ALL.iter().find(|f| f.token() == format);
        let Some(&format) = known else {
            return Event::error_kind(
                ErrorKind::InvalidArgument,
                "SetPageNumbering: no such number format",
            );
        };
        if chapter.is_some_and(|c| !(1..=9).contains(&c.level)) {
            return Event::error_kind(
                ErrorKind::InvalidArgument,
                "SetPageNumbering: a chapter begins with a heading of level 1 to 9",
            );
        }
        let scope = match self.section_scope("SetPageNumbering", None) {
            Ok(scope) => scope,
            Err(e) => return *e,
        };
        let numbering = PageNumType {
            start,
            format,
            chapter: chapter.map(captions::chapter_from_wire),
        };
        let doc = self
            .undo
            .current()
            .try_set_page_numbering_at(scope, numbering);
        self.commit_page_setup(doc)
    }

    fn commit_page_numbers(
        &mut self,
        doc: Option<DocumentTree>,
        open: Option<OpenBand>,
        said: &str,
    ) -> Event {
        let Some(doc) = doc else {
            return self.selection_changed();
        };
        let boxed = self.band_box_history();
        self.push_edit(doc);
        if boxed.is_some() {
            self.settle_band_box(boxed.as_ref());
        }
        if let Some(open) = open
            && let Some(sel) = self.selection.as_mut()
            && let Ok([anchor, caret]) = <[EnginePos; 2]>::try_from(open.carets)
        {
            sel.anchor = to_bridge_pos(anchor);
            sel.caret = to_bridge_pos(caret);
            sel.ideal_x = None;
        }
        self.announce(AnnouncementPriority::Polite, said);
        self.page_marks_changed()
    }

    /// The header or footer being edited, with the two ends of its selection.
    fn open_band(&self) -> Option<OpenBand> {
        let (header, rid) = match &self.active_story {
            StoryTarget::Header { rid, .. } => (true, rid),
            StoryTarget::Footer { rid, .. } => (false, rid),
            _ => return None,
        };
        let sel = self.selection.as_ref()?;
        Some(OpenBand {
            header,
            rid: rid.clone(),
            carets: vec![
                to_engine_pos(sel.anchor.clone()),
                to_engine_pos(sel.caret.clone()),
            ],
        })
    }

    /// The kind of page the caret stands on.
    fn page_role_at_caret(&self) -> HeaderFooterRole {
        if let Some(band) = self.active_story.band() {
            return band.part.role;
        }
        let page = match &self.active_story {
            StoryTarget::Note { page, .. } | StoryTarget::TextBox { page, .. } => Some(*page),
            StoryTarget::Body | StoryTarget::Header { .. } | StoryTarget::Footer { .. } => None,
        };
        let (block, _) = self.section_anchor_for_toggles();
        let two_sided = self.undo.current().settings.even_and_odd_headers;
        if !two_sided && !self.section_for_block_cached(block).title_pg {
            return HeaderFooterRole::Default;
        }
        let caret = self.selection.as_ref().map(|s| &s.caret);
        let page = page.or_else(|| Some(self.anchor_page_of(caret?)));
        let band = Some(self.lazy_layout.min_target_y * self.scale());
        if self
            .ensure_layout_snapshot(self.scale(), false, band)
            .is_err()
        {
            return HeaderFooterRole::Default;
        }
        self.page_hf_role(page.unwrap_or(0))
    }

    /// Whether the paragraph the body's caret stands in runs from right to
    /// left.
    fn body_text_is_rtl(&self) -> bool {
        let selection = if self.story_active() {
            &self.stashed_body_selection
        } else {
            &self.selection
        };
        let doc = self.undo.current();
        let direction = selection.as_ref().and_then(|s| {
            let path = bridge_to_engine_path(s.caret.path.clone());
            let cell = doc.table_layer_at(&path);
            let styles = doc.style_cascade();
            Some(paragraph_base_direction(
                doc.paragraph_at_path(&path)?,
                &styles.in_table_cell(cell.as_ref()),
                self.layout_base_direction(),
            ))
        });
        direction.unwrap_or_else(|| self.document_direction()) == ShapingDirection::Rtl
    }

    /// The top-level block the caret of the body stands in.
    pub(crate) fn caret_top_block(&self) -> u32 {
        let caret = self.selection.as_ref().map(|s| s.caret.path.clone());
        caret
            .and_then(|path| top_block_of(&bridge_to_engine_path(path)))
            .unwrap_or(0)
    }
}
