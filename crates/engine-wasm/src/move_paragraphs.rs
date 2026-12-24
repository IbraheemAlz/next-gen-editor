//! Issue #1240 — Alt+Shift+Up / Down: the selected paragraphs, or the rows of
//! the table they are in, go past what stands beside them (`engine`
//! `block_move`), and the selection goes along. Word's own keys; what Word
//! for the web does with them is not measured.
//!
//! In review mode a row is recorded as in a sort (#1095). Paragraphs that
//! change their place are not recorded yet: the command says so and changes
//! nothing.

use super::table_selection::Reshape;
use super::text_table_commands::refused;
use super::*;

const COMMAND: &str = "MoveParagraphs";

impl Engine {
    /// `Command::MoveParagraphs`.
    pub(crate) fn do_move_paragraphs(&mut self, up: bool) -> Event {
        match self.selected_cells_of_one_table() {
            Some((table, rect)) => self.move_rows(&table, (rect.top, rect.bottom), up),
            None => self.move_blocks(up),
        }
    }

    fn move_blocks(&mut self, up: bool) -> Event {
        let (Some((doc, run)), Some(sel)) = (self.selected_run(), self.selection.clone()) else {
            return self.selection_changed();
        };
        let ends = [sel.anchor, sel.caret].map(|p| to_engine_pos(clamp_pos(&doc, p)));
        let moved = doc.with_places_aboard(&ends).try_move_blocks(&run, up);
        let (mut edited, now) = match moved {
            Ok(Some(moved)) => moved,
            Ok(None) => return self.selection_changed(),
            Err(why) => return refused(COMMAND, "moved", why),
        };
        if let Some(refused) = self.refuse_untracked("MoveParagraphs: moving a paragraph") {
            return refused;
        }
        let [anchor, caret] = edited
            .land_places(ends.len(), &doc)
            .and_then(|at| <[EnginePos; 2]>::try_from(at).ok())
            .unwrap_or_else(|| now.bounds(&edited).into())
            .map(to_bridge_pos);
        /* The mark of the last paragraph is selected on (issue #489). */
        let mark = self.live_mark().map(|m| m.by_paragraphs);
        self.announce(AnnouncementPriority::Polite, moved_words(up));
        let reply = self.commit_in_selection_doc(edited, anchor, caret);
        match mark {
            Some(by_paragraphs) if !matches!(reply, Event::Error { .. }) => {
                self.note_mark(by_paragraphs);
                self.selection_changed()
            }
            _ => reply,
        }
    }

    fn move_rows(&mut self, table: &BridgeBlockPath, rows: (u32, u32), up: bool) -> Event {
        let path = bridge_to_engine_path(table.clone());
        let date = self.tracking_changes.then(|| self.current_review_date());
        let Some(review) = self.review_stamp(date.as_deref()) else {
            return self.reshape_table(
                table,
                Reshape::Moves,
                |d| d.try_move_rows(&path, rows, up),
                moved_words(up),
            );
        };
        let moved = self.with_selection_doc(|d| d.tracked_move_rows(&path, rows, up, review));
        let (edited, lands) = match moved {
            Ok(Some(moved)) => moved,
            Ok(None) => return self.selection_changed(),
            Err(why) => return rows_refused(why),
        };
        let Some(sel) = self.selection.clone() else {
            return self.selection_changed();
        };
        /* A row that went is struck where it stood: the selection goes on in
        the one that came. */
        let [anchor, caret] = [sel.anchor, sel.caret].map(|mut p| {
            if let Some(BridgePathStep::Cell { row, .. }) = p.path.steps.get_mut(table.steps.len())
                && let Some(now) = lands.get(*row as usize)
            {
                *row = *now;
            }
            clamp_pos(&edited, p)
        });
        self.announce(AnnouncementPriority::Polite, moved_words(up));
        self.commit_in_selection_doc(edited, anchor, caret)
    }
}

fn moved_words(up: bool) -> &'static str {
    match up {
        true => "Moved up",
        false => "Moved down",
    }
}

fn rows_refused(why: engine::SortRefusal) -> Event {
    let (kind, text) = match why {
        engine::SortRefusal::VerticalMerge => (
            bridge::ErrorKind::CannotTrackChange,
            "rows with a cell merged over them cannot be moved while changes are tracked; \
             turn off Track Changes to move them",
        ),
        engine::SortRefusal::Untrackable => (
            bridge::ErrorKind::CannotTrackChange,
            "a row with a comment, a bookmark, a note or a content control would have to \
             change its place, which cannot be tracked; turn off Track Changes to move it",
        ),
        engine::SortRefusal::BadKeys | engine::SortRefusal::NoTable => (
            bridge::ErrorKind::NoSuchTarget,
            "the selection is in no table",
        ),
    };
    Event::error_kind(kind, format!("{COMMAND}: {text}"))
}
