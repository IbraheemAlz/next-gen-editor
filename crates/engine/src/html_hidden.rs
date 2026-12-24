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

/// Elements nothing closes: they are dropped on their own.
const VOID: [&str; 8] = ["br", "hr", "img", "meta", "link", "input", "col", "wbr"];

/// Elements that nothing closed before we give up on the rest of the markup:
/// each one costs a look at everything behind it.
const MAX_UNCLOSED: usize = 8;

/// One tag of the markup.
struct Tag<'h> {
    /// Its `<`, and the byte behind its `>`.
    at: usize,
    after: usize,
    /// Lower case.
    name: String,
    end: bool,
    closed: bool,
    body: &'h str,
}

/// The first tag at or behind `from`; comments and the text of scripts and
/// style sheets hold none, and a `<` no letter follows is text.
fn next_tag(html: &str, mut from: usize) -> Option<Tag<'_>> {
    loop {
        let at = from + html.get(from..)?.find('<')?;
        let rest = &html[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            from = at + 4 + comment.find("-->")? + 3;
            continue;
        }
        let end = rest[1..].starts_with('/');
        let open = at + 1 + usize::from(end);
        if !html[open..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            from = open;
            continue;
        }
        let after = at + rest.find('>')? + 1;
        let body = html[open..after - 1].trim();
        let name = body
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !end && matches!(name.as_str(), "script" | "style") {
            from = crate::html::skip_past_close(html, after, &name)?;
            continue;
        }
        return Some(Tag {
            at,
            after,
            end,
            closed: body.ends_with('/') || VOID.contains(&name.as_str()),
            name,
            body,
        });
    }
}

/// The attributes of a tag: `(name, value)`, a value without its quotes.
fn attributes(body: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = body
        .split_once(|c: char| c.is_ascii_whitespace())
        .map_or("", |(_, r)| r);
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        /* A `=` in front of a name belongs to it, as in HTML. */
        let stop = |c: char| c.is_ascii_whitespace() || c == '=' || c == '/';
        let mut behind_first = rest.char_indices().skip(1);
        let len = behind_first
            .find(|&(_, c)| stop(c))
            .map_or(rest.len(), |(at, _)| at);
        let (name, behind) = rest.split_at(len);
        let Some(value) = behind.trim_start().strip_prefix('=') else {
            rest = behind;
            return Some((name, ""));
        };
        let value = value.trim_start();
        let quoted = value.strip_prefix(['"', '\'']).and_then(|v| {
            let quote = value.chars().next()?;
            v.split_once(quote)
        });
        let (value, behind) = quoted.unwrap_or_else(|| {
            value
                .split_once(|c: char| c.is_ascii_whitespace())
                .unwrap_or((value, ""))
        });
        rest = behind;
        Some((name, value))
    })
}

/// How the declarations of a `style` attribute hide the element.
fn style_hides(css: &str) -> Hiding {
    let (mut gone, mut word) = (false, false);
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let v = v.split('!').next().unwrap_or("").trim();
        match k.trim() {
            k if k.eq_ignore_ascii_case("display") => gone = v.eq_ignore_ascii_case("none"),
            k if k.eq_ignore_ascii_case("mso-hide") => word = v.eq_ignore_ascii_case("all"),
            _ => {}
        }
    }
    match (gone, word) {
        (true, true) => Hiding::Text,
        (true, false) => Hiding::Gone,
        (false, _) => Hiding::No,
    }
}

/// How the tag `body` (`div class="x" style="…"`) hides its element.
pub(crate) fn tag_hides(body: &str) -> Hiding {
    let mut out = Hiding::No;
    for (name, value) in attributes(body) {
        if name.eq_ignore_ascii_case("hidden") {
            return Hiding::Gone;
        }
        if name.eq_ignore_ascii_case("style") {
            out = style_hides(value);
        }
    }
    out
}

/// Whether `tag` ends an open `name` that has no end tag of its own.
fn implies_end(name: &str, tag: &Tag<'_>) -> bool {
    let t = tag.name.as_str();
    let section = matches!(t, "tbody" | "thead" | "tfoot");
    match name {
        "p" => (t != "br" && crate::html::is_dir_container(t)) || matches!(t, "table" | "hr"),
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
fn element_end(html: &str, from: usize, name: &str) -> Option<usize> {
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
        if nests.contains(&tag.name.as_str()) {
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

/// `html` without the elements it does not display ([`Hiding::Gone`]). An
/// element nothing closes stays: broken markup must not cost the text behind
/// it.
pub(crate) fn displayed(html: &str) -> Cow<'_, str> {
    let says = |word| crate::html::find_ci(html, word).is_some();
    if !says("hidden") && !says("display") {
        return Cow::Borrowed(html);
    }
    let mut out = String::new();
    let (mut kept, mut at, mut unclosed) = (0, 0, 0);
    while let Some(tag) = next_tag(html, at) {
        at = tag.after;
        let page = matches!(tag.name.as_str(), "html" | "body");
        if tag.end || page || tag_hides(tag.body) != Hiding::Gone {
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
