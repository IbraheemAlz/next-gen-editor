//! The places in a document: its headings, in order, and its bookmarks
//! (issues #846 / #850 / #149).
//!
//! One list serves everything that points INTO a document: the link
//! dialog's "Headings and Bookmarks" tab, the navigation pane, and a
//! followed `#anchor` link. What a heading is stays one rule
//! ([`DocumentTree::outline_heading_level`], walked with
//! [`HeadingLevels`]), and where a bookmark lies is read in one place
//! ([`Paragraph::bookmarks_at`]): the model keeps `_Toc*` bookmarks in
//! [`Paragraph::bookmarks`] and every other one as source markup.

use std::collections::HashSet;

use crate::toc::{HeadingLevels, entry_text_at};
use crate::{
    BlockPath, BodyFragment, DocumentTree, Paragraph, visit_rendered_paragraphs, xml_attr,
};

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

/// Where a bookmark starts ([`DocumentTree::bookmark_places`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkPlace {
    pub name: String,
    pub path: BlockPath,
    pub offset: u32,
}

/// `true` for a bookmark Word does not show in its lists: a name that
/// starts with an underscore (`_Toc…`, `_Ref…`, `_Hlk…`, `_GoBack`).
pub fn is_hidden_bookmark(name: &str) -> bool {
    name.starts_with('_')
}

impl Paragraph {
    /// Every bookmark that starts in this paragraph, with the byte offset
    /// it starts at: the modeled `_Toc*` bookmarks (issue #81), the
    /// `<w:bookmarkStart>` markers among the paragraph's source markup
    /// (issues #199 / #106) and the ones just before the paragraph (issue
    /// #120), which start at its first character. Each name once.
    pub fn bookmarks_at(&self) -> Vec<(String, u32)> {
        let mut names = Vec::new();
        let in_text = self.source_markup.as_deref();
        for marker in in_text.map(|m| m.markers.as_slice()).unwrap_or_default() {
            bookmark_starts(&marker.xml, |name| {
                names.push((name, self.snap_offset(marker.at)));
            });
        }
        /* A modeled bookmark's own marker (issue #384) says where it
        starts; without one it wraps the whole paragraph. */
        let modeled = self.bookmarks.iter().map(|b| {
            let at = names.iter().find(|(n, _)| *n == b.name);
            (b.name.clone(), at.map_or(0, |(_, at)| *at))
        });
        let mut out: Vec<(String, u32)> = modeled.collect();
        out.append(&mut names);
        let before = self.body_xml.as_deref().map(|b| b.before.as_slice());
        for frag in before.unwrap_or_default() {
            if let BodyFragment::Verbatim { xml } = frag {
                bookmark_starts(xml, |name| out.push((name, 0)));
            }
        }
        let mut seen = HashSet::new();
        out.retain(|(name, _)| seen.insert(name.clone()));
        out
    }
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
                number: p.resolved_marker.clone().filter(|m| !m.is_empty()),
            });
        });
        out
    }

    /// Every bookmark that starts in the body, in document order, hidden
    /// ones ([`is_hidden_bookmark`]) included.
    pub fn bookmark_places(&self) -> Vec<BookmarkPlace> {
        let mut out = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |steps, p| {
            let mut here = p.bookmarks_at();
            here.sort_by_key(|(_, at)| *at);
            out.extend(here.into_iter().map(|(name, offset)| BookmarkPlace {
                name,
                path: BlockPath {
                    steps: steps.to_vec(),
                },
                offset,
            }));
        });
        out
    }
}

/// Hand `f` the `w:name` of every `<w:bookmarkStart …>` in `xml`.
fn bookmark_starts(xml: &[u8], mut f: impl FnMut(String)) {
    const OPEN: &[u8] = b"<w:bookmarkStart";
    let mut from = 0;
    while let Some(rel) = xml[from..].windows(OPEN.len()).position(|w| w == OPEN) {
        let start = from + rel + OPEN.len();
        let Some(end) = xml[start..].iter().position(|&b| b == b'>') else {
            return;
        };
        let tag = String::from_utf8_lossy(&xml[start..start + end]);
        if let Some(name) = xml_attr(&tag, "w:name") {
            f(name);
        }
        from = start + end;
    }
}
