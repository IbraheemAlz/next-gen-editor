//! Issue #1377 — whether the document defines its styles as it did before. A
//! list of them on the page is asked for again when it does not: after a style
//! edit, after Undo and Redo of one, never after a typed letter.

use engine::{CharacterStyle, DocumentTree, ParagraphStyle, Shared};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct StyleTables {
    seen: Option<Seen>,
    /// Moves when they changed (`SelectionChanged.styles_revision`).
    pub(crate) revision: u64,
}

type Seen = (
    Shared<HashMap<String, ParagraphStyle>>,
    Shared<HashMap<String, CharacterStyle>>,
);

impl StyleTables {
    /// An edit that leaves them alone shares them with the document before it,
    /// so this is a comparison of two pointers.
    pub(crate) fn look_at(&mut self, doc: &DocumentTree) {
        let same = |(paragraph, character): &Seen| {
            paragraph.same(&doc.styles) && character.same(&doc.char_styles)
        };
        if !self.seen.as_ref().is_some_and(same) {
            self.seen = Some((doc.styles.clone(), doc.char_styles.clone()));
            self.revision += 1;
        }
    }
}
