//! Bookmarks (issue #866): marking the selection and deleting. What a
//! bookmark is and what an edit does to it is `engine::bookmarks`; the list
//! of them and going to one are `links.rs`, with every other place of the
//! document.

use super::*;
use bridge::ErrorKind;

impl Engine {
    /// `Command::AddBookmark`. Not a tracked change: like Word, review mode
    /// records what the text says, and a bookmark says nothing.
    pub(crate) fn do_add_bookmark(&mut self, name: &str) -> Event {
        if let Err(why) = engine::check_bookmark_name(name) {
            return Event::error_kind(ErrorKind::InvalidArgument, format!("AddBookmark: {why}"));
        }
        let Some(sel) = self.selection.clone() else {
            return Event::error_kind(ErrorKind::NoSelection, "AddBookmark: no caret");
        };
        let story = self.live_story();
        let (from, to) = (to_engine_pos(sel.anchor), to_engine_pos(sel.caret));
        let added = self.undo.current().with_bookmark(&story, name, &from, &to);
        self.commit_bookmarks(added, || format!("Bookmark {name} added"))
    }

    /// `Command::DeleteBookmark`.
    pub(crate) fn do_delete_bookmark(&mut self, name: &str) -> Event {
        let left = self.undo.current().without_bookmark(name);
        self.commit_bookmarks(left, || format!("Bookmark {name} deleted"))
    }

    /// Issue #1035 — the bookmarks of `blocks` and of the notes, headers and
    /// footers that come with them, about to be pasted into `into`, the story
    /// being edited: what was cut brings its own along, a copy leaves them with
    /// the original.
    pub(crate) fn settle_pasted_bookmarks(
        &self,
        into: &DocumentTree,
        blocks: &mut Vec<engine::Block>,
        adopted: &mut engine::html::HtmlAdoption,
    ) {
        /* Text the paste replaces gives its names free. In review mode it
        stays, struck, and so do they. */
        let replaced = match self.selection.clone() {
            Some(sel) if !self.tracking_changes => {
                let (start, end) = ordered(sel.anchor, sel.caret);
                into.bookmarks_covered_by(&self.format_targets_in(into, &start, &end))
            }
            _ => Vec::new(),
        };
        let mut parts = vec![blocks];
        parts.extend(adopted.notes.iter_mut().map(|note| &mut note.body));
        parts.extend(adopted.bands.iter_mut().map(|band| &mut band.body));
        let doc = self.undo.current();
        doc.settle_pasted_bookmarks(&mut parts, &replaced);
    }

    fn commit_bookmarks(
        &mut self,
        changed: Option<DocumentTree>,
        what: impl FnOnce() -> String,
    ) -> Event {
        let Some(doc) = changed else {
            return self.selection_changed();
        };
        self.push_edit(doc);
        self.announce(AnnouncementPriority::Polite, what());
        self.dirty.invalidate(full_page_rect(self.scale()));
        if let Err(e) = self.maybe_repaint_result() {
            return *e;
        }
        self.selection_changed()
    }
}

#[cfg(test)]
#[path = "bookmarks_tests.rs"]
mod tests;
