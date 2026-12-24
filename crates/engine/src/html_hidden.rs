//! Issue #981 — what an HTML fragment does not show.
//!
//! `display:none` and the `hidden` attribute take an element off the page
//! with everything in it: the preheader of a newsletter, the closed menu of
//! a web page, the row a spreadsheet writes to size its columns. The reader
//! of the source never saw it and would not know it is in the document, so
//! a paste and a `.html` open leave it out, before anything else reads the
//! markup ([`displayed`]): a table row, a list item or a picture goes as a
//! whole and leaves no empty line behind.
//!
//! Hidden TEXT is something else: Word writes it as
//! `display:none;mso-hide:all`, and it stays hidden text
//! (`SpanStyle::vanish`, issue #857). `mso-hide:all` alone hides from Word
//! what every browser shows (the button of a mail): it shows here too.

use crate::html_css::{Sheet, declarations};
use crate::html_reader::is_block;
use crate::html_tags::{Tag, next_tag, raw_attr};
use std::borrow::Cow;

/// How a start tag hides its element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hiding {
    No,
    /// Word's hidden text: it comes in, hidden.
    Text,
    /// Not displayed: it stays out.
    Gone,
}

/// Elements that nothing closed before we give up on the rest of the markup:
/// each one costs a look at everything behind it.
const MAX_UNCLOSED: usize = 8;

/// How the tag `body` (`div class="x" style="…"`), for which `css` is
/// declared, hides its element.
pub(crate) fn hides(body: &str, css: &str) -> Hiding {
    if raw_attr(body, "hidden").is_some() {
        return Hiding::Gone;
    }
    let (mut gone, mut word) = (false, false);
    for (name, v) in declarations(css) {
        match name.as_ref() {
            "display" => gone = v.eq_ignore_ascii_case("none"),
            "mso-hide" => word = v.eq_ignore_ascii_case("all"),
            /* The comments of a Word document, behind its text: a browser
            shows them as if they were a part of it. */
            "mso-element" if v.eq_ignore_ascii_case("comment-list") => return Hiding::Gone,
            _ => {}
        }
    }
    match (gone, word) {
        (true, true) => Hiding::Text,
        (true, false) => Hiding::Gone,
        (false, _) => Hiding::No,
    }
}

/// Whether `tag` ends an open `name` that has no end tag of its own.
fn implies_end(name: &str, tag: &Tag<'_>) -> bool {
    let t = tag.name.as_ref();
    let section = matches!(t, "tbody" | "thead" | "tfoot");
    match name {
        "p" => is_block(t),
        "li" => t == "li" && !tag.end,
        "td" | "th" => t == "tr" || section || (matches!(t, "td" | "th") && !tag.end),
        "tr" => section || (t == "tr" && !tag.end),
        "tbody" | "thead" | "tfoot" => section && !tag.end,
        _ => false,
    }
}

/// Where the element `name` whose start tag ends at `from` is over: behind
/// its end tag, or in front of the tag that ends it without one. `None`:
/// nothing closes it.
pub(crate) fn element_end(html: &str, from: usize, name: &str) -> Option<usize> {
    /* What may stand inside it and hold tags of the same kind. */
    let (nests, may_stay_open): (&[&str], bool) = match name {
        "p" => (&[], true),
        "li" => (&["ul", "ol"], true),
        "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" => (&["table"], true),
        _ => (&[name], false),
    };
    let mut depth = 0usize;
    let mut at = from;
    while let Some(tag) = next_tag(html, at) {
        at = tag.after;
        let own = tag.name == name;
        if nests.contains(&tag.name.as_ref()) {
            match (tag.end, depth) {
                (false, _) => depth += usize::from(!tag.closed),
                (true, 0) => return Some(if own { tag.after } else { tag.at }),
                (true, _) => depth -= 1,
            }
        } else if depth == 0 {
            if own && tag.end {
                return Some(tag.after);
            }
            if implies_end(name, &tag) {
                return Some(tag.at);
            }
        }
    }
    may_stay_open.then_some(html.len())
}

/// `html` without the elements it does not display ([`Hiding::Gone`]), by
/// their own word or by a class rule of its `sheet`. An element nothing
/// closes stays: broken markup must not cost the text behind it.
pub(crate) fn displayed<'h>(html: &'h str, sheet: &Sheet) -> Cow<'h, str> {
    let says = |word| crate::html::find_ci(html, word).is_some();
    if !says("hidden") && !says("display") && !says("comment-list") {
        return Cow::Borrowed(html);
    }
    let mut out = String::new();
    let (mut kept, mut at, mut unclosed) = (0, 0, 0);
    while let Some(tag) = next_tag(html, at) {
        at = tag.after;
        let page = matches!(tag.name.as_ref(), "html" | "body");
        if tag.end || page {
            continue;
        }
        if hides(tag.body, &sheet.declared(&tag.name, tag.body)) != Hiding::Gone {
            continue;
        }
        let end = if tag.closed {
            Some(tag.after)
        } else {
            element_end(html, tag.after, &tag.name)
        };
        match end {
            Some(end) => {
                out.push_str(&html[kept..tag.at]);
                (kept, at) = (end, end);
            }
            None => {
                unclosed += 1;
                if unclosed == MAX_UNCLOSED {
                    break;
                }
            }
        }
    }
    if kept == 0 {
        return Cow::Borrowed(html);
    }
    out.push_str(&html[kept..]);
    Cow::Owned(out)
}

#[cfg(test)]
#[path = "html_hidden_tests.rs"]
mod tests;
