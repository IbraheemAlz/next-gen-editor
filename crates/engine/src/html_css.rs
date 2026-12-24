//! What CSS an element of a paste or a `.html` file gets: its own `style`
//! attribute over the class rules of the page (issue #1042).
//!
//! Word, Outlook, Excel, LibreOffice and most pages write their look into a
//! `<style>` sheet. [`Sheet`] reads its simple selectors (`p`, `.x`, `p.x` and
//! lists of them) and what a page draws in front of its list items
//! ([`DRAWN_MARKER`]), nothing else: no combinators, pseudo classes or
//! `@media`. [`Sheet::declared`] is the one answer to "what is declared for
//! this element": a declaration list in cascade order, so whoever reads it
//! lets the last one win. A reader sees the properties it knows; there is no
//! list of them here.
//!
//! The sheet comes from the clipboard: what one element can get, and what is
//! kept of a sheet, is bounded, and every byte is looked at a fixed number of
//! times.

use crate::html_tags::{Markup, attr, markup_at, skip_past_close};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

/// Declarations kept of all sheets together.
const MAX_DECLARATIONS: usize = 1 << 18;
/// Properties kept per selector.
const MAX_PROPERTIES: usize = 48;
/// The longest value kept: a font list, not a picture.
const MAX_VALUE: usize = 256;
/// The longest name kept, with room for Word's.
const MAX_NAME: usize = 64;
/// Class names looked at per element.
const MAX_CLASSES: usize = 16;
/// How many bytes of the page's rules one element gets, the strongest of
/// them: a few letters of markup ask for them, and every reader looks at all.
const MAX_FROM_RULES: usize = 8 << 10;

/// A property of our own, for a list or one of its items: the `content` that
/// stands in front of the items by a rule like `.x > li:before { content:
/// counter(n) ". " }`. A web page exported by Google Docs has all its numbers
/// there, under a `list-style-type: none`.
pub(crate) const DRAWN_MARKER: &str = "-nge-drawn-marker";

/// The pieces of `css` between the `stop`s that stand in no quotes and no
/// brackets.
fn split_css(css: &str, stop: u8) -> impl Iterator<Item = &str> {
    let mut rest = Some(css);
    std::iter::from_fn(move || {
        let text = rest?;
        let end = find_css(text, |b| b == stop);
        rest = end.map(|at| &text[at + 1..]);
        Some(&text[..end.unwrap_or(text.len())])
    })
}

/// The first of the (ASCII) characters `hit` takes that stands in no string
/// and no round brackets.
fn find_css(css: &str, hit: impl Fn(u8) -> bool) -> Option<usize> {
    let bytes = css.as_bytes();
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        match b {
            b'\\' => at += 1,
            /* A string ends on its line; a quote that does not is an
            apostrophe. */
            b'"' | b'\'' => at = string_end(bytes, at).unwrap_or(at),
            _ if depth == 0 && hit(b) => return Some(at),
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where the string that opens at `at` closes.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut end = at + 1;
    loop {
        match *bytes.get(end)? {
            b'\\' => end += 1,
            b'\n' | b'\r' => return None,
            b if b == bytes[at] => return Some(end),
            _ => {}
        }
        end += 1;
    }
}

/// One declaration.
struct Declaration<'c> {
    /// Lower case.
    name: Cow<'c, str>,
    value: &'c str,
    important: bool,
}

fn parse(css: &str) -> impl Iterator<Item = Declaration<'_>> {
    split_css(css, b';').filter_map(|decl| {
        let (name, value) = decl.split_once(':')?;
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(name.to_ascii_lowercase())
        } else {
            Cow::Borrowed(name)
        };
        let (value, important) = match value.rsplit_once('!') {
            Some((v, word)) if word.trim().eq_ignore_ascii_case("important") => (v.trim(), true),
            _ => (value, false),
        };
        Some(Declaration {
            name,
            value,
            important,
        })
    })
}

/// The declarations of `css` in order: the property in lower case, the value
/// without its priority (a computed-style dump marks some `!important`).
pub(crate) fn declarations(css: &str) -> impl Iterator<Item = (Cow<'_, str>, &str)> {
    parse(css).map(|d| (d.name, d.value))
}

/// The value of the last declaration of `name`.
pub(crate) fn value_of<'c>(css: &'c str, name: &str) -> Option<&'c str> {
    declarations(css)
        .filter(|(n, _)| n == name)
        .map(|(_, v)| v)
        .last()
}

/// What a selector declares, a property once.
#[derive(Default)]
struct Rule(Vec<Kept>);

#[derive(Clone)]
struct Kept {
    name: Rc<str>,
    value: Rc<str>,
    important: bool,
    /// Where it stands among all declarations of the page.
    order: usize,
}

/// The rules of a page's `<style>` sheets.
#[derive(Default)]
pub(crate) struct Sheet {
    /// By class, then by element; `""` for a selector that names none.
    rules: HashMap<String, HashMap<String, Rule>>,
    kept: usize,
    order: usize,
}

/// The texts of the `<style>` elements of `html` a browser reads.
pub(crate) fn style_sheets(html: &str) -> Vec<&str> {
    let mut sheets = Vec::new();
    let mut at = 0;
    while let Some(lt) = html[at..].find('<').map(|rel| at + rel) {
        at = match markup_at(html, lt) {
            None => lt + 1,
            Some(Markup::Cut) => break,
            Some(Markup::Comment(_, after) | Markup::Declaration(after)) => after,
            Some(Markup::Tag(tag)) => {
                let raw = !tag.end && matches!(tag.name.as_ref(), "style" | "script");
                match raw.then(|| skip_past_close(html, tag.after, &tag.name)) {
                    Some(Some(after)) => {
                        let on_screen = attr(tag.body, "media").is_none_or(|m| {
                            m.trim().is_empty()
                                || ["all", "screen"]
                                    .iter()
                                    .any(|s| m.to_ascii_lowercase().contains(s))
                        });
                        if tag.name == "style" && on_screen {
                            let text = &html[tag.after..after];
                            sheets.push(&text[..text.rfind("</").unwrap_or(text.len())]);
                        }
                        after
                    }
                    Some(None) => break,
                    None => tag.after,
                }
            }
        };
    }
    sheets
}

impl Sheet {
    pub(crate) fn new(sheets: &[&str]) -> Self {
        let mut out = Sheet::default();
        for css in sheets {
            out.read(&without_comments(css));
        }
        out
    }

    fn read(&mut self, css: &str) {
        let mut rest = css;
        while self.kept < MAX_DECLARATIONS {
            rest = rest.trim_start();
            if let Some(at_rule) = rest.strip_prefix('@') {
                /* `@import …;` or `@media … { … }`. */
                let Some(end) = find_css(at_rule, |b| matches!(b, b';' | b'{')) else {
                    return;
                };
                rest = if at_rule[end..].starts_with(';') {
                    &at_rule[end + 1..]
                } else {
                    split_block(&at_rule[end + 1..]).1
                };
                continue;
            }
            let Some(open) = find_css(rest, |b| b == b'{') else {
                return;
            };
            let selectors = &rest[..open];
            let (block, behind) = split_block(&rest[open + 1..]);
            rest = behind;
            self.keep(selectors, block);
        }
    }

    fn keep(&mut self, selectors: &str, block: &str) {
        /* What the block says, a property once: every selector in front of it
        costs that much, however long the block is. */
        let mut said = Rule::default();
        for d in parse(block) {
            self.order += 1;
            if d.name.len() <= MAX_NAME && d.value.len() <= MAX_VALUE {
                said.keep(&Kept {
                    name: d.name.as_ref().into(),
                    value: d.value.into(),
                    important: d.important,
                    order: self.order,
                });
            }
        }
        let declared = said.0;
        let drawn = declared.iter().find(|d| &*d.name == "content");
        let drawn = drawn.map(|d| Kept {
            name: DRAWN_MARKER.into(),
            ..d.clone()
        });
        for selector in split_css(selectors, b',') {
            let (named, declared) = match simple_selector(selector) {
                Some(named) => (Some(named), declared.as_slice()),
                None => (marker_selector(selector), drawn.as_slice()),
            };
            let Some((element, class)) = named.filter(|_| !declared.is_empty()) else {
                continue;
            };
            if self.kept >= MAX_DECLARATIONS {
                return;
            }
            let rule = self
                .rules
                .entry(class.to_owned())
                .or_default()
                .entry(element.to_ascii_lowercase())
                .or_default();
            self.kept += 1;
            for d in declared {
                self.kept += rule.keep(d);
            }
        }
    }

    /// What is declared for an element: the declarations of the rules for it,
    /// the weakest first, then its own `style` attribute.
    pub(crate) fn declared<'b>(&self, element: &str, body: &'b str) -> Cow<'b, str> {
        let own = attr(body, "style").unwrap_or_default();
        if self.rules.is_empty() {
            return own;
        }
        let classes = attr(body, "class").unwrap_or_default();
        let mut found: Vec<(u8, &Kept)> = Vec::new();
        for (class, weight) in std::iter::once(("", 0)).chain(
            classes
                .split_ascii_whitespace()
                .take(MAX_CLASSES)
                .map(|class| (class, 2)),
        ) {
            let Some(by_element) = self.rules.get(class) else {
                continue;
            };
            for (name, weight) in [("", weight), (element, weight + 1)] {
                if let Some(rule) = by_element.get(name) {
                    found.extend(rule.0.iter().map(|d| (weight, d)));
                }
            }
        }
        if found.is_empty() {
            return own;
        }
        found.sort_unstable_by_key(|(weight, d)| (*weight, d.order));
        let mut room = MAX_FROM_RULES;
        let past = found.iter().rposition(|(_, d)| {
            let left = room.checked_sub(d.name.len() + d.value.len() + 2);
            room = left.unwrap_or(0);
            left.is_none()
        });
        let found = &found[past.map_or(0, |at| at + 1)..];
        let mut css = String::new();
        let mut push = |name: &str, value: &str| {
            css.push_str(name);
            css.push(':');
            css.push_str(value);
            css.push(';');
        };
        /* `!important` turns the order of the sheet and the attribute around
        for no one: the attribute's own is the strongest of all. */
        for important in [false, true] {
            for (_, d) in found.iter().filter(|(_, d)| d.important == important) {
                push(&d.name, &d.value);
            }
            for d in parse(&own).filter(|d| d.important == important) {
                push(&d.name, d.value);
            }
        }
        Cow::Owned(css)
    }
}

impl Rule {
    /// Keep `d`; how many declarations there are more.
    fn keep(&mut self, d: &Kept) -> usize {
        if let Some(at) = self.0.iter().position(|k| k.name == d.name) {
            if self.0[at].important && !d.important {
                return 0;
            }
            self.0.remove(at);
            self.0.push(d.clone());
            return 0;
        }
        if self.0.len() == MAX_PROPERTIES {
            return 0;
        }
        self.0.push(d.clone());
        1
    }
}

/// `css` without its comments and the `<!--` and `-->` old pages (and Word)
/// put around a sheet.
pub(crate) fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        out.push(' ');
        rest = rest[at + 2..]
            .find("*/")
            .map_or("", |end| &rest[at + 2 + end + 2..]);
    }
    out.push_str(rest);
    if out.contains("<!--") || out.contains("-->") {
        out = out.replace("<!--", " ").replace("-->", " ");
    }
    out
}

/// A block whose `{` was just read, and what stands behind its `}`.
pub(crate) fn split_block(css: &str) -> (&str, &str) {
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(rel) = find_css(&css[at..], |b| matches!(b, b'{' | b'}')) {
        at += rel;
        if css[at..].starts_with('{') {
            depth += 1;
        } else if depth == 0 {
            return (&css[..at], &css[at + 1..]);
        } else {
            depth -= 1;
        }
        at += 1;
    }
    (css, "")
}

/// `(element, class)` of a selector that names only these.
fn simple_selector(selector: &str) -> Option<(&str, &str)> {
    let selector = selector.trim();
    let (element, class) = selector.split_once('.').unwrap_or((selector, ""));
    let named = |s: &str| {
        s.chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let is_class = selector.len() > element.len();
    (named(element) && named(class) && is_class != class.is_empty() && !selector.is_empty())
        .then_some((element, class))
}

/// `(element, class)` of the list, or of the items, that `selector` puts
/// something in front of: `.x > li:before`, `ol li::before`, `li.x:before`.
fn marker_selector(selector: &str) -> Option<(&str, &str)> {
    let item = selector.trim().strip_suffix("before")?;
    let item = item.strip_suffix("::").or(item.strip_suffix(':'))?;
    let is_step = |c: char| c == '>' || c.is_whitespace();
    let (list, last) = match item.rfind(is_step) {
        Some(at) => (item[..at].trim_end_matches(is_step), &item[at + 1..]),
        None => ("", item),
    };
    let named = simple_selector(last).filter(|(element, _)| element.eq_ignore_ascii_case("li"))?;
    match list {
        "" => Some(named),
        _ => simple_selector(list),
    }
}

#[cfg(test)]
#[path = "html_css_tests.rs"]
mod tests;
