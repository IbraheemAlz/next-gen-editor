//! The start tag of a tracked change (CT_TrackChange, issue #306).
//!
//! The model holds a change's kind, id, author and date. A file can say more
//! (`w16du:dateUtc`, `w:userId`), or the same in another order. Such a tag stays
//! with the paragraph as it was read ([`SourceChange`]), and what is left of the
//! change after an edit is written with it.

use crate::schema::ct_rpr::attr_val;
use crate::schema::grab_bag::{NamespaceScope, bound_by_root};
use crate::writer::push_escaped_attr;
use engine::{RevisionKind, SourceChange};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// The kind of change the element `qname` records.
pub fn kind_of(qname: &[u8]) -> Option<RevisionKind> {
    match qname {
        b"w:ins" => Some(RevisionKind::Insert),
        b"w:del" => Some(RevisionKind::Delete),
        b"w:moveFrom" => Some(RevisionKind::MoveFrom),
        b"w:moveTo" => Some(RevisionKind::MoveTo),
        b"w:rPrChange" => Some(RevisionKind::FormatChange),
        _ => None,
    }
}

/// The element that records a change of `kind`.
pub fn element(kind: RevisionKind) -> &'static str {
    match kind {
        RevisionKind::Insert => "w:ins",
        RevisionKind::Delete => "w:del",
        /* Issue #247 — `<w:moveFrom>` content keeps `<w:t>` (only `<w:del>`
        switches to `<w:delText>`). */
        RevisionKind::MoveFrom => "w:moveFrom",
        RevisionKind::MoveTo => "w:moveTo",
        RevisionKind::FormatChange => "w:rPrChange",
    }
}

/// The start tag of a change, without its end, as the writer makes it of
/// what the model holds. CT_TrackChange requires the author (ECMA-376 Part 1
/// §17.13.5), so a change nobody signed has an empty one.
pub fn made(kind: RevisionKind, id: &str, author: &str, date: &str) -> String {
    let mut out = format!("<{} w:id=\"{id}\"", element(kind));
    for (name, value, there) in [
        ("w:author", author, true),
        ("w:date", date, !date.is_empty()),
    ] {
        if there {
            out.push_str(&format!(" {name}=\""));
            push_escaped_attr(value, &mut out);
            out.push('"');
        }
    }
    out
}

/// What a paragraph keeps of `tag`, the start tag of a change: all of it, but
/// for its end, where [`made`] would write another one.
pub fn kept(tag: &[u8], ns: &NamespaceScope) -> Option<SourceChange> {
    let mut reader = Reader::from_reader(tag);
    let mut buf = Vec::new();
    let (Event::Start(e) | Event::Empty(e)) = reader.read_event_into(&mut buf).ok()? else {
        return None;
    };
    let kind = kind_of(e.name().as_ref())?;
    let id = attr_val(&e, b"w:id").and_then(|v| v.trim().parse::<u32>().ok());
    let author = attr_val(&e, b"w:author").unwrap_or_default();
    let date = attr_val(&e, b"w:date").unwrap_or_default();
    let head = tag.strip_suffix(b">")?;
    let head = std::str::from_utf8(head.strip_suffix(b"/").unwrap_or(head)).ok()?;
    let said = id.map(|id| made(kind, &id.to_string(), &author, &date));
    if said.is_some_and(|said| said == head) || !bound_by_root(tag, ns) {
        return None;
    }
    Some(SourceChange {
        kind,
        id,
        author,
        date,
        tag: head.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_nobody_signed_still_has_an_author() {
        for kind in [
            RevisionKind::Insert,
            RevisionKind::Delete,
            RevisionKind::MoveFrom,
            RevisionKind::MoveTo,
            RevisionKind::FormatChange,
        ] {
            let name = element(kind);
            let tag = made(kind, "7", "", "");
            assert_eq!(tag, format!("<{name} w:id=\"7\" w:author=\"\""));
        }
    }
}
