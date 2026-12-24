//! The headings of a document, in order (issues #846 / #850 / #149).
//!
//! With the bookmarks ([`DocumentTree::all_bookmarks`]) they are the list of
//! places everything that points INTO a document reads: the link dialog's
//! "Headings and Bookmarks" tab, the navigation pane, the bookmark and the
//! cross-reference dialog. What a heading is stays one rule
//! ([`DocumentTree::outline_heading_level`], walked with
//! [`HeadingLevels`]).

use crate::toc::{HeadingLevels, entry_text_at};
use crate::{BlockPath, DocumentTree, visit_rendered_paragraphs};

/// One heading of the document ([`DocumentTree::headings`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineHeading {
    /// The heading paragraph. A path of more than one step is a heading in
    /// a table cell (Word's navigation pane leaves those out, its link
    /// dialog lists them).
    pub path: BlockPath,
    /// 1-based level (`Heading 1` = 1).
    pub level: u8,
    /// The heading's text on one line ([`entry_text_at`]); never empty.
    pub text: String,
    /// The number a numbered heading shows (`2.1`).
    pub number: Option<String>,
}

/// `true` for a bookmark Word does not show in its lists: a name that
/// starts with an underscore (`_Toc…`, `_Ref…`, `_Hlk…`, `_GoBack`).
pub fn is_hidden_bookmark(name: &str) -> bool {
    name.starts_with('_')
}

impl DocumentTree {
    /// Every heading of the body in document order, table cells included
    /// (a cell another one is merged over is not shown, so it has none).
    /// A heading without text is skipped, as in Word's navigation pane.
    pub fn headings(&self) -> Vec<OutlineHeading> {
        let levels = HeadingLevels::of(self);
        let hidden = self.hidden_text();
        let mut out = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |steps, p| {
            let Some(level) = levels.level(p) else { return };
            let path = BlockPath {
                steps: steps.to_vec(),
            };
            let text = entry_text_at(self, &path, p, &hidden);
            if text.is_empty() {
                return;
            }
            out.push(OutlineHeading {
                path,
                level,
                text,
                number: hidden
                    .marker(p)
                    .filter(|m| !m.is_empty())
                    .map(str::to_string),
            });
        });
        out
    }
}
