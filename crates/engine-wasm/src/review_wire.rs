//! Issue #47 — what crosses the wire while the page shows a review view.
//!
//! A command that reads the page ([`bridge::CommandMeta::reads_page`]) comes
//! with places of the stored document and answers with places of it, though it
//! runs on the shown one (`review_view.rs`). [`Engine::command_in`] takes its
//! arguments across, [`Engine::event_out`] the places in the reply; the match
//! there names every event, so a new one is classified when it is added. An
//! event whose places lie in a story only its handler knows (a link under the
//! pointer, a bookmark) is taken across by the handler
//! ([`Engine::link_out`], [`Engine::stored_place`]).

use super::*;
use crate::review_view::{Session, Way, shown_block, shown_place, view_to_wire};
use engine::{Reach, ReviewLens, StoryRef, StoryRoot};

impl Engine {
    /// The places in the arguments of `cmd`, on the page. In the view, before
    /// the command runs. (Points are places on the page already; what edits
    /// takes its places as they are.)
    pub(crate) fn command_in(&self, cmd: &mut Command) {
        let Some((lens, story)) = self.way_in() else {
            return;
        };
        let to_page = |pos: &mut BridgeLogicalPos| *pos = shown_place(&lens, &story, pos).0;
        match cmd {
            Command::SetSelection { range, caret } => {
                to_page(&mut range.start);
                to_page(&mut range.end);
                to_page(caret);
            }
            Command::ExtendSelection { to, .. } => to_page(to),
            Command::GetCaptionContext {
                picture: Some(picture),
                ..
            } => to_page(picture),
            Command::GoToPlace {
                place: bridge::DocumentPlace::Heading { path },
                ..
            } => {
                let at = BridgeLogicalPos {
                    path: path.clone(),
                    offset: 0,
                };
                *path = shown_place(&lens, &StoryRef::default(), &at).0.path;
            }
            Command::EnterHeaderFooter {
                slot: Some(slot), ..
            } => slot.section_block = shown_block(&lens, slot.section_block),
            _ => {}
        }
    }

    /// The places in `evt`, a reply made on the page, as places of the stored
    /// document, which is in front again. `now`: the session on the page when
    /// the view was left; `selection`: what became of its selection.
    pub(crate) fn event_out(
        &self,
        lens: &ReviewLens,
        now: &Session,
        selection: Option<&SelectionState>,
        evt: &mut Event,
    ) {
        let way = Way::new(lens, &self.active_story);
        let body = Way::new(lens, &StoryTarget::Body);
        /* The range of the selection itself goes the way the selection went. */
        let page_ends = now.selection.as_ref().map(ends_of);
        let range_out = |way: &Way, range: &mut BridgeLogicalRange| {
            let of_selection = page_ends
                .as_ref()
                .is_some_and(|(start, end)| *start == range.start && *end == range.end);
            (range.start, range.end) = match selection.filter(|_| of_selection) {
                Some(sel) => ends_of(sel),
                None => way.range(&range.start, &range.end),
            };
            of_selection
        };
        match evt {
            Event::SelectionChanged {
                range,
                selection_kind,
                cell_properties,
                editing_story,
                field_at_caret,
                link_at_caret,
                control,
                is_tracking_changes,
                ..
            } => {
                let of_selection = range_out(&way, range);
                match selection.filter(|_| of_selection) {
                    Some(sel) => *selection_kind = sel.kind.clone(),
                    None => {
                        if let SelectionKind::TableCells {
                            table_path,
                            from_row,
                            to_row,
                            ..
                        } = selection_kind
                        {
                            way.rows(table_path, from_row, to_row);
                        }
                    }
                }
                let address = cell_properties.as_mut().and_then(|c| c.address.as_mut());
                if let Some(cell) = address {
                    let mut last = cell.row + cell.row_span.saturating_sub(1);
                    way.rows(&mut cell.table_path, &mut cell.row, &mut last);
                    cell.row_span = last.saturating_sub(cell.row) + 1;
                }
                if let Some(shown) = editing_story {
                    shown.rid = self.active_story.wire_rid();
                }
                if let Some(field) = field_at_caret {
                    (field.start, field.end) = way.range(&field.start, &field.end);
                }
                if let Some(link) = link_at_caret {
                    link_out(&way, link);
                }
                if let Some(control) = control {
                    let at = &mut control.range;
                    (at.start, at.end) = way.range(&at.start, &at.end);
                }
                *is_tracking_changes = self.tracking_changes;
            }
            Event::CompositionUpdated { at, replaces, .. } => {
                if let Some(c) = &self.composition {
                    *at = c.at.clone();
                    if let (Some(replaces), Some(end)) = (replaces, &c.replaces) {
                        replaces.start = c.at.clone();
                        replaces.end = end.clone();
                    }
                }
            }
            Event::HitResult { pos, .. } => *pos = way.pos(pos, Reach::Caret),
            Event::FormattingChanged { range, .. } => {
                range_out(&way, range);
            }
            Event::ClipboardPayload {
                range: Some(range), ..
            } => {
                range_out(&body, range);
            }
            Event::ImageRects { images } => {
                for image in images {
                    image_out(lens, image);
                }
            }
            Event::ReferenceTargets { targets } => {
                for target in targets {
                    target.at = body.pos(&target.at, Reach::Start);
                }
            }
            /* The bookmarks went across in the handler: they are in stories of
            their own. */
            Event::DocumentOutline { headings, .. } => {
                for heading in headings {
                    heading.path = body.path(&heading.path);
                }
            }
            Event::LinkContext {
                link, reference, ..
            } => {
                for link in link.iter_mut().chain(reference) {
                    link_out(&way, link);
                }
            }
            Event::TableProperties { table: Some(table) } => {
                self.table_out(&way, table);
            }
            Event::TableFrames { tables, .. } => {
                for table in tables {
                    let shown = table.table_path.clone();
                    for row in &mut table.rows {
                        let (mut path, mut last) = (shown.clone(), row.row);
                        way.rows(&mut path, &mut row.row, &mut last);
                        table.table_path = path;
                    }
                }
            }
            Event::ClipboardPayload { range: None, .. }
            | Event::TableProperties { table: None }
            /* In the handler. */
            | Event::LinkTarget { .. }
            /* No places in them. */
            | Event::Pong
            | Event::Log { .. }
            | Event::FontLoaded { .. }
            | Event::DocumentFonts { .. }
            | Event::GlyphPainted { .. }
            | Event::ShapedAndPainted { .. }
            | Event::PageRendered { .. }
            | Event::TextInserted { .. }
            | Event::UndoStateChanged { .. }
            | Event::DocumentLoaded { .. }
            | Event::DocumentSaved { .. }
            | Event::Error { .. }
            | Event::Ready { .. }
            | Event::Recovered { .. }
            | Event::Snapshot { .. }
            | Event::DocumentClosed
            | Event::PdfExported { .. }
            | Event::Painted { .. }
            | Event::ZoomPending { .. }
            | Event::AccessibilityTreeDelta { .. }
            | Event::Stats(_)
            | Event::FontMissing { .. }
            | Event::FontPriorityApplied { .. }
            | Event::Trap { .. }
            | Event::PictureDetails { .. }
            | Event::StyleGallery { .. }
            | Event::CaptionContext { .. }
            | Event::FindSeed { .. }
            | Event::FindResults { .. }
            | Event::FindHighlights { .. }
            | Event::TableStyleGallery { .. }
            | Event::TextFields { .. }
            | Event::ThemeColors { .. }
            | Event::ParagraphProperties { .. }
            | Event::StyleProperties { .. }
            | Event::Numbering { .. }
            | Event::Announcement { .. }
            | Event::CommentHighlights { .. }
            | Event::ChangeBars { .. }
            | Event::CheckpointState { .. }
            | Event::CanvasContext { .. }
            | Event::MissingGlyphs { .. }
            | Event::MathFontWanted
            | Event::DocumentPassword { .. }
            | Event::ChartData { .. } => {}
        }
    }

    /// The rows of the table the report is about are the stored table's, the
    /// ones the page does not show included: the tools address them.
    fn table_out(&self, way: &Way, table: &mut bridge::TablePropertiesReport) {
        let shown = table.table_path.clone();
        way.rows(
            &mut table.table_path,
            &mut table.from_row,
            &mut table.to_row,
        );
        if let Some(last) = table.header_rows.checked_sub(1) {
            let (mut path, mut first, mut last) = (shown, 0, last);
            way.rows(&mut path, &mut first, &mut last);
            table.header_rows = last + 1;
        }
        let path = bridge_to_engine_path(table.table_path.clone());
        let rows = self.with_selection_doc(|d| d.table_at_path(&path).map(|t| t.rows.len()));
        table.row_count = rows.map_or(table.row_count, |n| n as u32);
    }

    /// The place `pos` of the story `at` of the page, in the stored document.
    /// Itself outside a view.
    pub(crate) fn stored_place(
        &self,
        at: &StoryRef,
        pos: &BridgeLogicalPos,
        reach: Reach,
    ) -> BridgeLogicalPos {
        match self.lens().filter(|_| self.viewing()) {
            Some(lens) => Way::of_shown(&lens, at).pos(pos, reach),
            None => pos.clone(),
        }
    }

    /// A link of the story `at` of the page, likewise.
    pub(crate) fn link_out(&self, at: &StoryRef, link: &mut bridge::LinkInfo) {
        if let Some(lens) = self.lens().filter(|_| self.viewing()) {
            link_out(&Way::of_shown(&lens, at), link);
        }
    }

    /// What the reply to every selection command says about the page.
    pub(crate) fn markup_view(&self) -> bridge::MarkupView {
        view_to_wire(self.review.view)
    }
}

fn ends_of(sel: &SelectionState) -> (BridgeLogicalPos, BridgeLogicalPos) {
    ordered(sel.anchor.clone(), sel.caret.clone())
}

fn link_out(way: &Way, link: &mut bridge::LinkInfo) {
    let at = |offset| BridgeLogicalPos {
        path: link.path.clone(),
        offset,
    };
    let (start, end) = way.range(&at(link.start), &at(link.end));
    /* A link lies in one paragraph. */
    link.end = if end.path == start.path {
        end.offset
    } else {
        start.offset
    };
    (link.path, link.start) = (start.path, start.offset);
}

/// A picture is a place in the story it is in.
fn image_out(lens: &ReviewLens, image: &mut bridge::ImageRect) {
    use bridge::HeaderFooterArea as A;
    let note = |kind| {
        let id = image.story_rid.parse().unwrap_or_default();
        StoryRef::of(StoryRoot::Note(kind, id))
    };
    /* Issue #162 — a box of a header is named after its part. */
    let part = image.story_rid.rsplit_once(':');
    let part = part.map(|(rid, _)| rid.to_string()).unwrap_or_default();
    let shown = match image.story_area {
        Some(A::Footnote) => note(engine::NoteKind::Footnote),
        Some(A::Endnote) => note(engine::NoteKind::Endnote),
        Some(A::Header) => StoryRef::of(StoryRoot::Header(image.story_rid.clone())),
        Some(A::Footer) => StoryRef::of(StoryRoot::Footer(image.story_rid.clone())),
        _ => StoryRef {
            root: match image.band {
                Some(A::Header) => StoryRoot::Header(part.clone()),
                Some(A::Footer) => StoryRoot::Footer(part.clone()),
                _ => StoryRoot::Body,
            },
            boxes: image
                .story
                .iter()
                .map(|hop| (bridge_path_to_engine(&hop.path), hop.at))
                .collect(),
        },
    };
    let way = Way::of_shown(lens, &shown);
    if let Some((host, at)) = way.story().boxes.first() {
        let in_part = text_box_story_rid(host, *at, way.story().boxes.get(1));
        image.story_rid = match image.band {
            Some(_) => format!("{part}:{in_part}"),
            None => in_part,
        };
        for (hop, (host, at)) in image.story.iter_mut().zip(&way.story().boxes) {
            hop.path = engine_to_bridge_path(host.clone());
            hop.at = *at;
        }
    }
    let at = BridgeLogicalPos {
        path: image.path.clone(),
        offset: image.at,
    };
    let at = way.pos(&at, Reach::Start);
    (image.path, image.at) = (at.path, at.offset);
}
