//! Issue #1207 — a section of a document as markup of its own: its
//! `<w:sectPr>` with what a page is like. The headers and footers it names,
//! what its printer was told, whether a form protects it and what a reviewer
//! changed in it are its document's; how it begins the break says
//! (`engine::section_copy`).
//!
//! What a paste brings is written anew like what a copy takes along: the
//! elements below, their attributes of Word's own namespace, nothing else.

use super::filter::uri_of;
use crate::parts::document::parse_sect_pr_fragment;
use crate::writer::{self, push_escaped_attr};
use engine::{HeaderFooterRefs, PageGeometry, SectionProps};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

const ROOT: &str = "w:sectPr";
const FOOTNOTE_COLUMNS: &str = "w15:footnoteColumns";

/// The children that go along, each with its own children.
const CHILDREN: [(&str, &[&str]); 17] = [
    ("w:footnotePr", &NOTES),
    ("w:endnotePr", &NOTES),
    ("w:pgSz", &[]),
    ("w:pgMar", &[]),
    ("w:paperSrc", &[]),
    ("w:pgBorders", &["w:top", "w:left", "w:bottom", "w:right"]),
    ("w:lnNumType", &[]),
    ("w:pgNumType", &[]),
    ("w:cols", &["w:col"]),
    (FOOTNOTE_COLUMNS, &[]),
    ("w:vAlign", &[]),
    ("w:noEndnote", &[]),
    ("w:titlePg", &[]),
    ("w:textDirection", &[]),
    ("w:bidi", &[]),
    ("w:rtlGutter", &[]),
    ("w:docGrid", &[]),
];
const NOTES: [&str; 4] = ["w:pos", "w:numFmt", "w:numStart", "w:numRestart"];

/// The most elements, and the longest value: a section has at most 45 columns.
const MAX_ELEMENTS: usize = 200;
const MAX_VALUE: usize = 64;

/// `section` as it leaves its document.
pub(super) fn leaving(section: &SectionProps) -> Option<Vec<u8>> {
    let alone = SectionProps {
        header_refs: HeaderFooterRefs::default(),
        footer_refs: HeaderFooterRefs::default(),
        change: None,
        ..section.clone()
    };
    filtered(writer::section_markup(&alone).as_bytes())
}

/// The section `markup` describes, for another document.
pub(super) fn arriving(markup: &[u8]) -> Option<SectionProps> {
    let markup = filtered(markup)?;
    let mut section = parse_sect_pr_fragment(&markup, PageGeometry::default());
    section.source_xml = Some(markup);
    Some(section)
}

/// What goes along of a `<w:sectPr>`.
fn filtered(markup: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::from_reader(markup);
    let mut out = String::new();
    /* The elements that are open, `None` for one that stays behind. */
    let mut open: Vec<Option<String>> = Vec::new();
    for _ in 0..MAX_ELEMENTS * 2 {
        let event = reader.read_event().ok()?;
        match event {
            Event::Start(e) => {
                let name = taken(&e, &open)?;
                if let Some(name) = &name {
                    out.push_str(&tag(&e, name, ">")?);
                }
                open.push(name);
            }
            Event::Empty(e) => {
                if let Some(name) = taken(&e, &open)? {
                    out.push_str(&tag(&e, &name, "/>")?);
                }
                if open.is_empty() {
                    return Some(out.into_bytes());
                }
            }
            Event::End(_) => {
                if let Some(name) = open.pop()? {
                    out.push_str(&format!("</{name}>"));
                }
                if open.is_empty() {
                    return Some(out.into_bytes());
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
    None
}

/// The name of `e` where it may stand in the elements that are `open`, `None`
/// inside where it stays behind; `None` for what is no section.
fn taken(e: &BytesStart<'_>, open: &[Option<String>]) -> Option<Option<String>> {
    let name = e.name();
    let name = std::str::from_utf8(name.as_ref()).ok()?;
    let inside = |of: &str| {
        let mut all = CHILDREN.iter();
        all.find(|(child, _)| *child == of).map(|(_, inner)| *inner)
    };
    /* A border that is a picture is a part of the package. */
    let shows_a_part = || {
        let mut all = e.attributes().flatten();
        all.any(|a| a.key.as_ref().starts_with(b"r:"))
    };
    let may = match open {
        [] => (name == ROOT).then_some(true)?,
        [Some(_)] => inside(name).is_some(),
        [Some(_), Some(child)] => inside(child).is_some_and(|inner| inner.contains(&name)),
        _ => false,
    };
    Some((may && !shows_a_part()).then(|| name.to_string()))
}

/// The tag `e` as it goes along, which ends with `end`.
fn tag(e: &BytesStart<'_>, name: &str, end: &str) -> Option<String> {
    let mut out = format!("<{name}");
    if name == FOOTNOTE_COLUMNS {
        out.push_str(&format!(" xmlns:w15=\"{}\"", uri_of("w15")));
    }
    for attribute in e.attributes() {
        let attribute = attribute.ok()?;
        let key = std::str::from_utf8(attribute.key.as_ref()).ok()?;
        let plain =
            |local: &str| !local.is_empty() && local.bytes().all(|b| b.is_ascii_alphanumeric());
        /* A revision of Word's is of its file. */
        if !key.strip_prefix("w:").is_some_and(plain) || key.starts_with("w:rsid") {
            continue;
        }
        let value = attribute.unescape_value().ok()?;
        if name == ROOT || value.len() > MAX_VALUE {
            continue;
        }
        out.push_str(&format!(" {key}=\""));
        push_escaped_attr(&value, &mut out);
        out.push('"');
    }
    out.push_str(end);
    Some(out)
}

#[cfg(test)]
#[path = "section_tests.rs"]
mod tests;
