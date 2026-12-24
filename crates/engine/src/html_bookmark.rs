//! Issue #1035 — bookmarks across the HTML clipboard, so that a reference to
//! text that was cut finds it where it is pasted.
//!
//! A copy takes the bookmarks along that it covers whole
//! ([`crate::bookmarks::Covered`]). An empty element stands at each end of one,
//! ours alone: the first says its number in this copy and its name, the last
//! its number. The paste gives a name only when the document has no bookmark
//! that is called so ([`crate::DocumentTree::settle_pasted_bookmarks`]). So text
//! that was cut keeps its bookmark, a copy leaves it with the original, and
//! another document gets one of its own, as in Word.

use crate::Paragraph;
use crate::bookmarks::{BookmarkEnd, MAX_BOOKMARK_NAME_CHARS};
use crate::html::push_attr;
use crate::html_tags::attr;
use crate::text_input::sanitize_input_text_lossy;

const BOOKMARK: &str = "data-nge-bookmark";

/// The ends of bookmarks in `p`, and where they stand.
pub(crate) fn places(p: &Paragraph) -> impl Iterator<Item = (u32, String)> {
    let whole = p
        .bookmarks
        .iter()
        .map(|b| BookmarkEnd::Whole(b.name.clone()));
    let whole = whole.map(|end| (0, end));
    whole.chain(p.bookmark_ends()).map(|(at, end)| {
        let value = match end {
            BookmarkEnd::Whole(name) => format!("* {name}"),
            BookmarkEnd::Start(id, name) => format!("{id} {name}"),
            BookmarkEnd::End(id) => id.to_string(),
        };
        let mut out = String::from("<span");
        push_attr(&mut out, BOOKMARK, &value);
        out.push_str("></span>");
        (at, out)
    })
}

/// The end the tag `body` stands for.
pub(crate) fn declared(body: &str) -> Option<BookmarkEnd> {
    let value = attr(body, BOOKMARK)?;
    let Some((id, name)) = value.split_once(' ') else {
        return Some(BookmarkEnd::End(value.parse().ok()?));
    };
    let name = sanitize_input_text_lossy(name).trim().to_owned();
    let short = (1..=MAX_BOOKMARK_NAME_CHARS).contains(&name.chars().count());
    if !short || name.chars().any(char::is_whitespace) {
        return None;
    }
    Some(match id {
        "*" => BookmarkEnd::Whole(name),
        id => BookmarkEnd::Start(id.parse().ok()?, name),
    })
}
