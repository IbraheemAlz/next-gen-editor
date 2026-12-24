//! `docProps/core.xml` — OPC core properties (Dublin Core subset).
//!
//! Issue #77 — the `AUTHOR` field resolves to `<dc:creator>`; `<dc:title>`
//! rides along for a future `TITLE` field. Issue #360 — the PDF exporter's
//! document information (`/Info` + XMP `dc:*`) also reads `<dc:subject>`,
//! `<cp:keywords>` and `<dc:language>`.
//!
//! Issue #127 — a document made here gets the part ([`add_part`]); one that was
//! opened keeps its own, and a file without the part gets none. What a save
//! says of the file goes into it in place ([`write_into`]): only the values it
//! changes. Without such a save the part passes through byte-identical.

use crate::error::DocxError;
use crate::opc::archive::CORE_PROPS_XML;
use crate::opc::relationships::parse_relationships;
use crate::opc::rows::{
    CONTENT_TYPES_PART, NewRel, NewType, RelIds, add_content_types, add_relationships,
};
use crate::parts::bound_data::{core_part_name, with_core_value};
use crate::schema::personal_info::names_withheld;
use engine::file_record::{FileRecord, Moment};
use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreProps {
    /// `<dc:creator>` — the document author.
    pub creator: Option<String>,
    /// `<dc:title>`.
    pub title: Option<String>,
    /// Issue #360 — `<dc:subject>` (Word's "Subject" property).
    pub subject: Option<String>,
    /// Issue #360 — `<cp:keywords>` (Word's "Tags"), verbatim.
    pub keywords: Option<String>,
    /// Issue #360 — `<dc:language>` (a BCP 47 tag, e.g. `ar-SA`).
    pub language: Option<String>,
    /// Issue #127 — `<dcterms:created>`, `<dcterms:modified>`,
    /// `<cp:lastPrinted>`, `<cp:lastModifiedBy>` and `<cp:revision>`.
    pub record: FileRecord,
}

const DC: &str = "http://purl.org/dc/elements/1.1/";
pub(crate) const DCTERMS: &str = "http://purl.org/dc/terms/";
pub(crate) const CP: &str =
    "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const CORE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const CORE_CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const ROOT_RELS: &str = "_rels/.rels";

/// The part with nothing in it yet, as Word declares it.
fn empty_part() -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"{CP}\" xmlns:dc=\"{DC}\" xmlns:dcterms=\"{DCTERMS}\" \
         xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"></cp:coreProperties>"
    )
    .into_bytes()
}

/// Say what `record` knows in the part of the package `entries`.
pub(crate) fn write_into(entries: &mut [(String, Vec<u8>)], record: &FileRecord) {
    let name = core_part_name(entries);
    let part = entries.iter_mut().find(|(n, _)| Some(n) == name.as_ref());
    let Some((_, xml)) = part else {
        return;
    };
    let said = parse_core_props_xml(xml).unwrap_or_default().record;
    let time = |m: Option<Moment>| m.map(|m| m.to_string());
    let named = |name: &Option<String>| name.clone().filter(|_| !names_withheld());
    /* Whoever saved it before did not save this: with no name given, the
    file names nobody. */
    let saved_by = named(&record.saved_by).unwrap_or_default();
    /* When it was made stays as the file spells it. */
    let created = record.created.filter(|_| said.created.is_none());
    let values = [
        (DC, "creator", named(&record.author)),
        (CP, "lastModifiedBy", Some(saved_by)),
        (CP, "revision", record.revision.map(|r| r.to_string())),
        (DCTERMS, "created", time(created)),
        (DCTERMS, "modified", time(record.saved)),
    ];
    for (namespace, element, value) in values {
        let new = value.and_then(|v| with_core_value(xml, namespace, element, &v));
        if let Some(new) = new {
            *xml = new;
        }
    }
}

/// Give a package made here the part, named once in each of its two tables.
pub(crate) fn add_part(entries: &mut Vec<(String, Vec<u8>)>) -> Result<(), DocxError> {
    for (name, xml) in entries.iter_mut() {
        if name == ROOT_RELS {
            let taken = parse_relationships(xml)?.items.into_iter().map(|r| r.id);
            let row = NewRel {
                id: RelIds::new(taken).mint().into(),
                rel_type: CORE_REL_TYPE.into(),
                target: CORE_PROPS_XML.into(),
                external: false,
                named: false,
            };
            *xml = add_relationships(ROOT_RELS, xml, &[row])?.into_owned();
        } else if name == CONTENT_TYPES_PART {
            let row = NewType::Override {
                part: CORE_PROPS_XML.into(),
                content_type: CORE_CONTENT_TYPE,
            };
            *xml = add_content_types(xml, &[row])?.into_owned();
        }
    }
    entries.push((CORE_PROPS_XML.to_owned(), empty_part()));
    Ok(())
}

/// Local (un-prefixed) element name — `dc:creator` → `creator`.
fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|&b| b == b':').next().unwrap_or(name)
}

pub fn parse_core_props_xml(xml: &[u8]) -> Result<CoreProps, DocxError> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut out = CoreProps::default();
    let mut buf = Vec::new();
    /* Which slot the current text event fills. */
    let mut slot: Option<u8> = None;
    let mut acc = String::new();
    loop {
        let evt = reader.read_event_into(&mut buf)?;
        match evt {
            Event::Start(e) => {
                slot = match local_name(e.name().as_ref()) {
                    b"creator" => Some(0),
                    b"title" => Some(1),
                    b"subject" => Some(2),
                    b"keywords" => Some(3),
                    b"language" => Some(4),
                    b"created" => Some(5),
                    b"modified" => Some(6),
                    b"lastPrinted" => Some(7),
                    b"lastModifiedBy" => Some(8),
                    b"revision" => Some(9),
                    _ => None,
                };
                acc.clear();
            }
            Event::Text(t) if slot.is_some() => {
                acc.push_str(&t.unescape()?);
            }
            Event::End(e) => {
                let which = slot.take();
                match (which, local_name(e.name().as_ref())) {
                    (Some(0), b"creator") => out.creator = non_empty(&acc),
                    (Some(1), b"title") => out.title = non_empty(&acc),
                    (Some(2), b"subject") => out.subject = non_empty(&acc),
                    (Some(3), b"keywords") => out.keywords = non_empty(&acc),
                    (Some(4), b"language") => out.language = non_empty(&acc),
                    (Some(5), b"created") => out.record.created = Moment::parse(&acc),
                    (Some(6), b"modified") => out.record.saved = Moment::parse(&acc),
                    (Some(7), b"lastPrinted") => out.record.printed = Moment::parse(&acc),
                    (Some(8), b"lastModifiedBy") => out.record.saved_by = non_empty(&acc),
                    (Some(9), b"revision") => out.record.revision = acc.trim().parse().ok(),
                    _ => {}
                }
                acc.clear();
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creator_and_title_lift_from_core_xml() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<dc:title>Quarterly &amp; Annual</dc:title>
<dc:subject>Finance</dc:subject>
<dc:creator>Ibrahim Z.</dc:creator>
<cp:keywords>budget; Q3</cp:keywords>
<dc:language>ar-SA</dc:language>
<cp:lastModifiedBy>Someone Else</cp:lastModifiedBy>
<dcterms:created xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:created>
</cp:coreProperties>"#;
        let props = parse_core_props_xml(xml).expect("parse");
        assert_eq!(props.creator.as_deref(), Some("Ibrahim Z."));
        assert_eq!(props.title.as_deref(), Some("Quarterly & Annual"));
        assert_eq!(props.subject.as_deref(), Some("Finance"));
        assert_eq!(props.keywords.as_deref(), Some("budget; Q3"));
        assert_eq!(props.language.as_deref(), Some("ar-SA"));
    }

    #[test]
    fn blank_creator_is_none() {
        let xml = br#"<cp:coreProperties xmlns:cp="x" xmlns:dc="y"><dc:creator>  </dc:creator></cp:coreProperties>"#;
        let props = parse_core_props_xml(xml).expect("parse");
        assert_eq!(props.creator, None);
        assert_eq!(props.title, None);
    }
}
