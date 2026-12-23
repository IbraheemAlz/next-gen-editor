//! Links, and the places inside the document they point to (issues #846 /
//! #149 / #850).

use super::*;

impl Engine {
    /// `Command::GetDocumentOutline` — the body's headings and visible
    /// bookmarks, in document order. Asks the model, not the layout: the
    /// answer is complete whatever part of the document is laid out.
    pub(crate) fn do_get_document_outline(&self) -> Event {
        let doc = self.undo.current();
        Event::DocumentOutline {
            headings: doc
                .headings()
                .into_iter()
                .map(|h| bridge::OutlineHeading {
                    path: engine_to_bridge_path(h.path),
                    level: h.level,
                    text: h.text,
                    number: h.number,
                })
                .collect(),
            bookmarks: doc
                .bookmark_places()
                .into_iter()
                .filter(|b| !engine::is_hidden_bookmark(&b.name))
                .map(|b| bridge::OutlineBookmark {
                    at: BridgeLogicalPos {
                        path: engine_to_bridge_path(b.path),
                        offset: b.offset,
                    },
                    name: b.name,
                })
                .collect(),
        }
    }
}
