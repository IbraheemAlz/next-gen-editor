//! `Command::EditComment` (issue #1180): the text of a comment or a reply.

use crate::Engine;
use bridge::{AnnouncementPriority, ErrorKind, Event};

impl Engine {
    /// The comment is named by its id, so the caret, the selection and an
    /// open header, note or text box stay as they are; no line of the page
    /// changes either. A text it has already is no undo step.
    pub(crate) fn do_edit_comment(&mut self, id: u32, text: &str) -> Event {
        let current = self.undo.current();
        let Some(def) = current.comment_defs.get(&id) else {
            return Event::error_kind(
                ErrorKind::NoSuchTarget,
                format!("EditComment: unknown comment id {id}"),
            );
        };
        let done = match def.parent_id {
            Some(_) => "Reply edited",
            None => "Comment edited",
        };
        let edited = current.edit_comment(id, text);
        if self.push_edit_if_changed(edited) {
            self.announce(AnnouncementPriority::Polite, done);
        }
        self.selection_changed()
    }
}
