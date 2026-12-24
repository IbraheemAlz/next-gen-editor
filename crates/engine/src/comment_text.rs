//! Issue #1180 — the text of a comment: how it is cut into paragraphs, and
//! how it is changed once the comment is there.
//!
//! The model keeps a comment as plain text, one string per `<w:p>`; a soft
//! break (`<w:br/>`) is a `U+2028` inside its string, a tab a tab. The shell
//! shows and hands back the paragraphs joined by line feeds.

use crate::text_input::{LINE_BREAK, is_break};
use crate::{CommentDef, DocumentTree};

/// The paragraphs of a comment whose text is `text`: one per line. A comment
/// has no pages and no columns, so a page or a column break is an end of a
/// line there too.
pub fn comment_paragraphs(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split(|c| c != LINE_BREAK && is_break(c))
        .map(str::to_owned)
        .collect()
}

impl CommentDef {
    /// The text as the shell shows it: a line per paragraph.
    pub fn text(&self) -> String {
        self.paragraphs.join("\n")
    }
}

impl DocumentTree {
    /// This document with `text` in the comment or reply `id`. Its author,
    /// date, range and thread stay. `None` when no comment has the id, or it
    /// says that already.
    pub fn edit_comment(&self, id: u32, text: &str) -> Option<Self> {
        let paragraphs = comment_paragraphs(text);
        if self.comment_defs.get(&id)?.paragraphs == paragraphs {
            return None;
        }
        let mut doc = self.clone();
        let def = doc.comment_defs.get_mut(&id)?;
        def.paragraphs = paragraphs;
        def.edited = true;
        Some(doc)
    }
}
