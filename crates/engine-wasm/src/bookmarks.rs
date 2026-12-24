//! Bookmarks (issue #866): the list, marking the selection, deleting, and
//! going to one. What a bookmark is and what an edit does to it is
//! `engine::bookmarks`.

use super::*;
use bridge::{ErrorKind, HeaderFooterArea as Area};
use engine::{NoteAnchor, NoteKind, StoryRef, StoryRoot};

/// The kind of story `story` is; `None` for the body.
pub(crate) fn story_area(story: &StoryRef) -> Option<Area> {
    if !story.boxes.is_empty() {
        return Some(Area::TextBox);
    }
    match &story.root {
        StoryRoot::Body => None,
        StoryRoot::Header(_) => Some(Area::Header),
        StoryRoot::Footer(_) => Some(Area::Footer),
        StoryRoot::Note(NoteKind::Footnote, _) => Some(Area::Footnote),
        StoryRoot::Note(NoteKind::Endnote, _) => Some(Area::Endnote),
    }
}

/// How the caret gets into a story: what it hangs on, and the page.
enum Door {
    /// It is there already.
    Open,
    Body,
    Band {
        page: u32,
        area: Area,
    },
    Note {
        anchor: NoteAnchor,
        page: u32,
        block: u32,
    },
    TextBox {
        host: EngineBlockPath,
        at: u32,
        inner: Option<(EngineBlockPath, u32)>,
        page: u32,
        block: u32,
    },
}

impl Engine {
    /// `Command::GetBookmarks`.
    pub(crate) fn do_get_bookmarks(&self) -> Event {
        let bookmarks = self.undo.current().all_bookmarks();
        Event::Bookmarks {
            bookmarks: bookmarks
                .into_iter()
                .map(|(story, b)| bridge::BookmarkInfo {
                    hidden: engine::is_hidden_name(&b.name),
                    area: story_area(&story),
                    name: b.name,
                })
                .collect(),
        }
    }

    /// `Command::AddBookmark`. Not a tracked change: like Word, review mode
    /// records what the text says, and a bookmark says nothing.
    pub(crate) fn do_add_bookmark(&mut self, name: &str) -> Event {
        if let Err(why) = engine::check_bookmark_name(name) {
            return Event::error_kind(ErrorKind::InvalidArgument, format!("AddBookmark: {why}"));
        }
        let Some(sel) = self.selection.clone() else {
            return Event::error_kind(ErrorKind::NoSelection, "AddBookmark: no caret");
        };
        let story = self.active_story.part().unwrap_or_default();
        let (from, to) = (to_engine_pos(sel.anchor), to_engine_pos(sel.caret));
        let added = self.undo.current().with_bookmark(&story, name, &from, &to);
        self.commit_bookmarks(added, || format!("Bookmark {name} added"))
    }

    /// `Command::DeleteBookmark`.
    pub(crate) fn do_delete_bookmark(&mut self, name: &str) -> Event {
        let left = self.undo.current().without_bookmark(name);
        self.commit_bookmarks(left, || format!("Bookmark {name} deleted"))
    }

    fn commit_bookmarks(
        &mut self,
        changed: Option<DocumentTree>,
        what: impl FnOnce() -> String,
    ) -> Event {
        let Some(doc) = changed else {
            return self.selection_changed();
        };
        self.undo.push(doc);
        self.announce(AnnouncementPriority::Polite, what());
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }

    /// `Command::GoToBookmark`.
    pub(crate) fn do_go_to_bookmark(&mut self, name: &str) -> Event {
        let Some((story, mark)) = self.undo.current().bookmark(name) else {
            return Event::error_kind(
                ErrorKind::InvalidArgument,
                "GoToBookmark: the document has no such bookmark",
            );
        };
        let deeper = match self.go_into_story(&story) {
            Ok(deeper) => deeper,
            Err(e) => return *e,
        };
        /* The caret is the end that is revealed: where the bookmark
        begins. */
        let start = to_bridge_pos(mark.start);
        let range = BridgeLogicalRange {
            start: start.clone(),
            end: to_bridge_pos(mark.end),
        };
        let reply = self.do_set_selection(range, start.clone());
        /* The place may be on a page that is not laid out yet: the rest of
        the way as an arrow key goes it. */
        match self.lazy_nav_reach_pos(&start) {
            Ok(false) if !deeper => reply,
            Ok(_) => match self.maybe_repaint_result() {
                Ok(_) => self.selection_changed(),
                Err(e) => *e,
            },
            Err(e) => *e,
        }
    }

    /// Move the caret into `story`, on the first page that shows it.
    /// Answers whether pages had to be laid out for it. When there is no
    /// way in, nothing has changed.
    pub(crate) fn go_into_story(&mut self, story: &StoryRef) -> Result<bool, Box<Event>> {
        let laid_out = self.lazy_layout.min_target_y;
        match self.door_to(story)? {
            Door::Open => {}
            Door::Body => {
                self.flush_composition_for_story_switch();
                self.exit_story_to_body();
                self.announce(AnnouncementPriority::Polite, "Returned to document body");
            }
            Door::Band { page, area } => {
                let entered = self.do_enter_header_footer(page, area, None);
                if matches!(entered, Event::Error { .. }) {
                    return Err(Box::new(entered));
                }
            }
            Door::Note {
                anchor,
                page,
                block,
            } => {
                self.flush_composition_for_story_switch();
                self.enter_note_story(anchor, page, block);
            }
            Door::TextBox {
                host,
                at,
                inner,
                page,
                block,
            } => {
                self.flush_composition_for_story_switch();
                self.enter_text_box_story(host, at, inner, page, block);
            }
        }
        Ok(self.lazy_layout.min_target_y != laid_out)
    }

    fn door_to(&mut self, story: &StoryRef) -> Result<Door, Box<Event>> {
        if self.active_story.part().unwrap_or_default() == *story {
            return Ok(Door::Open);
        }
        let no_way = |why: &str| {
            Err(Box::new(Event::error_kind(
                ErrorKind::UnsupportedHere,
                format!("GoToBookmark: {why}"),
            )))
        };
        match (&story.root, story.boxes.as_slice()) {
            (StoryRoot::Body, []) => Ok(Door::Body),
            (StoryRoot::Body, [(host, at), rest @ ..]) if rest.len() < 2 => {
                let block = match host.steps.first() {
                    Some(EnginePathStep::Block(i)) => *i,
                    _ => 0,
                };
                self.lay_out_to_block(block)?;
                let anchor = EnginePos {
                    path: host.clone(),
                    offset: *at,
                };
                Ok(Door::TextBox {
                    page: self.body_page_of(&to_bridge_pos(anchor)),
                    host: host.clone(),
                    at: *at,
                    inner: rest.first().cloned(),
                    block,
                })
            }
            (StoryRoot::Note(kind, id), []) => {
                let anchor = NoteAnchor {
                    kind: *kind,
                    id: *id as u32,
                };
                let block = self.note_reference_block(anchor);
                self.lay_out_to_block(block)?;
                Ok(Door::Note {
                    anchor,
                    page: self.body_page_of(&bpos_top(block, 0)),
                    block,
                })
            }
            (StoryRoot::Header(rid), []) => match self.page_with_band(rid, true)? {
                Some(page) => Ok(Door::Band {
                    page,
                    area: Area::Header,
                }),
                None => no_way("no page shows the header it is in"),
            },
            (StoryRoot::Footer(rid), []) => match self.page_with_band(rid, false)? {
                Some(page) => Ok(Door::Band {
                    page,
                    area: Area::Footer,
                }),
                None => no_way("no page shows the footer it is in"),
            },
            _ => no_way("click into this text box to edit it"),
        }
    }

    /// The first page whose header (or footer) is the part `rid`: among the
    /// pages laid out so far, else in the whole document.
    fn page_with_band(&mut self, rid: &str, is_header: bool) -> Result<Option<u32>, Box<Event>> {
        let target_y = Some(self.lazy_layout.min_target_y * self.scale());
        self.ensure_layout_snapshot(self.scale(), false, target_y)?;
        if let Some(page) = self.laid_out_page_with_band(rid, is_header) {
            return Ok(Some(page));
        }
        self.lay_out_to_end()?;
        Ok(self.laid_out_page_with_band(rid, is_header))
    }

    fn laid_out_page_with_band(&self, rid: &str, is_header: bool) -> Option<u32> {
        let pages = {
            let snap = self.layout_snapshot.borrow();
            snap.as_ref().map_or(0, |s| s.pages.len() as u32)
        };
        (0..pages).find(|page| {
            let section = self.section_index_of_block(self.page_section_block(*page));
            let role = self.page_hf_role(*page);
            self.resolved_hf_rid(section, is_header, role)
                .is_some_and(|(shown, _)| shown == rid)
        })
    }

    /// The page the body block of `at` starts on, whichever story is being
    /// edited.
    fn body_page_of(&self, at: &BridgeLogicalPos) -> u32 {
        let Some(BridgePathStep::Block { idx }) = at.path.steps.first() else {
            return 0;
        };
        let snap = self.layout_snapshot.borrow();
        let on = |path: &EngineBlockPath| matches!(path.steps.first(), Some(EnginePathStep::Block(i)) if i == idx);
        snap.as_ref()
            .and_then(|s| s.page_paths.iter().position(|page| page.iter().any(on)))
            .map_or(0, |page| page as u32)
    }
}

#[cfg(test)]
#[path = "bookmarks_tests.rs"]
mod tests;
