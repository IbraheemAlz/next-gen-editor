//! Issue #947 — a part as elements with their places in its bytes, and the
//! changes made to it: what no [`Edits`] names is copied.

use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::ops::Range;

/// Deeper than any part of a chart or a workbook nests.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub(super) struct Element<'a> {
    /// The local name.
    pub name: &'a str,
    /// What stands in front of it, with the colon.
    pub prefix: &'a str,
    /// From `<` of the start tag to behind the end tag.
    pub all: Range<usize>,
    /// The start tag.
    pub tag: Range<usize>,
    /// Between the tags; `None` for `<a/>`.
    pub inner: Option<Range<usize>>,
    pub kids: Vec<Element<'a>>,
}

/// The root of the part `src`; `None` for one that is no such document.
pub(super) fn parse(src: &str) -> Option<Element<'_>> {
    let mut reader = Reader::from_str(src);
    reader.config_mut().trim_text(false);
    let mut open: Vec<Element> = Vec::new();
    let mut from = 0usize;
    loop {
        let event = reader.read_event().ok()?;
        let to = usize::try_from(reader.buffer_position()).ok()?;
        let element = |name: usize| {
            let qname = src.get(from + 1..from + 1 + name)?;
            let colon = qname.find(':').map_or(0, |at| at + 1);
            Some(Element {
                name: &qname[colon..],
                prefix: &qname[..colon],
                all: from..to,
                tag: from..to,
                inner: None,
                kids: Vec::new(),
            })
        };
        let done = match event {
            Event::Eof => return None,
            Event::Start(e) if open.len() < MAX_DEPTH => {
                open.push(element(e.name().as_ref().len())?);
                None
            }
            Event::Start(_) => return None,
            Event::Empty(e) => Some(element(e.name().as_ref().len())?),
            Event::End(_) => {
                let mut e = open.pop()?;
                e.inner = Some(e.tag.end..from);
                e.all.end = to;
                Some(e)
            }
            _ => None,
        };
        if let Some(e) = done {
            match open.last_mut() {
                Some(parent) => parent.kids.push(e),
                None => return Some(e),
            }
        }
        from = to;
    }
}

impl<'a> Element<'a> {
    pub fn child(&self, name: &str) -> Option<&Element<'a>> {
        self.kids.iter().find(|k| k.name == name)
    }

    pub fn children<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'s Element<'a>> {
        self.kids.iter().filter(move |k| k.name == name)
    }

    pub fn at(&self, path: &[&str]) -> Option<&Element<'a>> {
        path.iter().try_fold(self, |e, name| e.child(name))
    }

    /// Where the value of attribute `name` stands, between its quotes.
    pub fn attribute(&self, src: &str, name: &str) -> Option<Range<usize>> {
        let tag = &src[self.tag.clone()];
        let mut at = 1 + self.prefix.len() + self.name.len();
        loop {
            let equals = at + tag.get(at..)?.find('=')?;
            let quote = equals + tag[equals..].find(['"', '\''])?;
            let mark = tag.as_bytes()[quote] as char;
            let end = quote + 1 + tag[quote + 1..].find(mark)?;
            if tag[at..equals].trim() == name {
                return Some(self.tag.start + quote + 1..self.tag.start + end);
            }
            at = end + 1;
        }
    }

    /// What attribute `name` says.
    pub fn value(&self, src: &str, name: &str) -> Option<String> {
        said(&src[self.attribute(src, name)?])
    }

    /// The `val` of the child `name`.
    pub fn val(&self, src: &str, name: &str) -> Option<String> {
        self.child(name)?.value(src, "val")
    }

    /// The text of an element without children.
    pub fn text(&self, src: &str) -> String {
        let inner = self.inner.clone().map_or("", |r| &src[r]);
        said(inner).unwrap_or_default()
    }

    /// What it holds, as it is written.
    pub fn content<'s>(&self, src: &'s str) -> &'s str {
        self.inner.clone().map_or("", |r| &src[r])
    }

    /// Where something goes behind the last child that is one of `names`,
    /// or right behind the start tag.
    pub fn behind(&self, names: &[&str]) -> usize {
        let last = self.kids.iter().rfind(|k| names.contains(&k.name));
        last.map_or(self.tag.end, |k| k.all.end)
    }

    /// `<a>` or `</a>` of a new element `name` beside this one's name.
    pub fn qname(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }
}

/// Written text without its entities.
fn said(raw: &str) -> Option<String> {
    let text = quick_xml::escape::unescape(raw).ok()?;
    Some(text.into_owned())
}

/// `text` as it stands between two tags or two quotes.
pub(super) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    crate::writer::push_escaped_attr(text, &mut out);
    out
}

/// Changes of one part. None lies in another; two at one place go in as they
/// were made.
#[derive(Debug, Default)]
pub(super) struct Edits(Vec<(Range<usize>, String)>);

impl Edits {
    pub fn replace(&mut self, place: Range<usize>, by: impl Into<String>) {
        self.0.push((place, by.into()));
    }

    pub fn insert(&mut self, at: usize, what: impl Into<String>) {
        self.replace(at..at, what);
    }

    pub fn remove(&mut self, element: &Element) {
        self.replace(element.all.clone(), "");
    }

    /// Attribute `name` of `e` says `value`.
    pub fn set(&mut self, src: &str, e: &Element, name: &str, value: &str) {
        match e.attribute(src, name) {
            Some(place) if src[place.clone()] == *value => {}
            Some(place) => self.replace(place, value),
            None => {
                let at = e.tag.start + 1 + e.prefix.len() + e.name.len();
                self.insert(at, format!(" {name}=\"{value}\""));
            }
        }
    }

    /// `content` in `e`, whatever it held.
    pub fn fill(&mut self, src: &str, e: &Element, content: &str) {
        match &e.inner {
            Some(place) if src[place.clone()] == *content => {}
            Some(place) => self.replace(place.clone(), content),
            None => {
                let open = src[e.tag.clone()].trim_end_matches("/>").to_string();
                let name = e.qname(e.name);
                self.replace(e.all.clone(), format!("{open}>{content}</{name}>"));
            }
        }
    }

    pub fn applied(mut self, src: &str) -> String {
        engine::sort::by_key(&mut self.0, |(place, _)| (place.start, place.end));
        let mut out = String::with_capacity(src.len() + 256);
        let mut from = 0;
        for (place, by) in self.0 {
            if place.start < from {
                continue;
            }
            out.push_str(&src[from..place.start]);
            out.push_str(&by);
            from = place.end;
        }
        out.push_str(&src[from..]);
        out
    }
}
