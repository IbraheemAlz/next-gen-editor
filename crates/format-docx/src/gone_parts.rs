//! Issue #1117 — what leaves the package with a deleted note. Its text goes
//! when the notes part is written anew; its picture, its chart with the
//! workbook behind it and the addresses of its links are rows of that part's
//! relationships and parts of their own. So is the file of a picture that
//! another one took the place of (issue #1237), and what was deleted from the
//! text, a header or a footer (issues #299 / #1443).
//!
//! A row goes when the part named it and names it no more. A part goes when
//! only such rows led to it, and with it its own relationships and its
//! content type. All else stays as it came: rows and parts nothing named
//! when the file was read are not this note's.

use crate::error::DocxError;
use crate::media_plan::Package;
use crate::opc::part_names::{PartNames, rels_entry_name};
use crate::opc::relationships::{Relationship, parse_relationships};
use crate::opc::rows::{CONTENT_TYPES_PART, cut_content_types, cut_relationships};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A part of the package that this save writes anew.
pub(crate) struct Rewritten<'a> {
    pub part: &'a str,
    pub before: Before<'a>,
    pub written: &'a [u8],
}

/// The relationships such a part named and may name no more.
pub(crate) enum Before<'a> {
    /// All that its source names.
    In(&'a [u8]),
    /// These alone; a part may be named itself (`/word/media/image1.png`).
    Only(&'a HashSet<String>),
}

#[derive(Default)]
pub(crate) struct GoneParts {
    /// The entries the save leaves out.
    entries: HashSet<String>,
    /// The extensions no entry has any more, in lower case.
    extensions: HashSet<String>,
}

impl GoneParts {
    /// `shown`: the parts new rows of this save lead to. `replaced`: the
    /// relationships parts it changes, by their names; the rows go from them. `gains`: whether one of them gets rows later.
    pub(crate) fn plan(
        entries: &[(String, Vec<u8>)],
        names: &PartNames,
        rewritten: &[Rewritten<'_>],
        shown: Vec<String>,
        replaced: &mut HashMap<String, Vec<u8>>,
        gains: &dyn Fn(&str) -> bool,
    ) -> Result<Self, DocxError> {
        let package = Package::of_entries(entries);
        let mut cut: BTreeMap<&str, HashSet<String>> = BTreeMap::new();
        for change in rewritten {
            let rows = package.rows_of(change.part);
            let ids: HashSet<String> = rows.iter().map(|(row, _)| row.id.clone()).collect();
            if ids.is_empty() {
                continue;
            }
            let before = match change.before {
                Before::In(source) => named_in(source, &ids),
                /* Issue #1397 - markup that was cut and pasted names the part
                and not the row that leads to it. */
                Before::Only(these) => {
                    let part = |e: &String| these.contains(&format!("/{e}"));
                    let named = rows.iter().filter(|(row, entry)| {
                        these.contains(&row.id) || entry.as_ref().is_some_and(part)
                    });
                    Some(named.map(|(row, _)| row.id.clone()).collect())
                }
            };
            let Some(before) = before.filter(|ids| !ids.is_empty()) else {
                continue;
            };
            /* In most saves all of them are still there, and a long text is
            soon looked through for that. */
            if quoted_in(change.written, &before).len() == before.len() {
                continue;
            }
            let Some(now) = named_in(change.written, &ids) else {
                continue;
            };
            let mut gone: HashSet<String> = before.difference(&now).cloned().collect();
            let drawings = drawings_with(&package, change.part, &gone);
            gone.extend(drawings);
            if !gone.is_empty() {
                cut.insert(change.part, gone);
            }
        }
        let mut out = Self::default();
        if cut.is_empty() {
            return Ok(out);
        }

        let before = reached(&package, names, &BTreeMap::new(), Vec::new());
        let now = reached(&package, names, &cut, shown);
        /* What holds the package together goes with nothing, whatever a row
        of the file leads to. */
        let is_part = |p: &&String| !p.ends_with(".rels") && p.as_str() != CONTENT_TYPES_PART;
        let gone = before.difference(&now).filter(is_part);
        for part in gone.filter(|p| package.holds(p)) {
            let rels = rels_entry_name(part);
            if package.holds(&rels) {
                out.entries.insert(rels);
            }
            out.entries.insert(part.clone());
        }
        for (part, ids) in &cut {
            let rels = rels_entry_name(part);
            let source = replaced.get(&rels).map(Vec::as_slice);
            let Some(source) = source.or_else(|| package.part(&rels)) else {
                continue;
            };
            let left = cut_relationships(&rels, source, ids)?.into_owned();
            if parse_relationships(&left)?.items.is_empty() && !gains(&rels) {
                replaced.remove(&rels);
                out.entries.insert(rels);
            } else {
                replaced.insert(rels, left);
            }
        }
        let extension = |entry: &str| Some(entry.rsplit_once('.')?.1.to_ascii_lowercase());
        out.extensions = out.entries.iter().filter_map(|e| extension(e)).collect();
        let stay = entries.iter().filter(|(e, _)| !out.entries.contains(e));
        for kept in stay.filter_map(|(entry, _)| extension(entry)) {
            out.extensions.remove(&kept);
        }
        Ok(out)
    }

    pub(crate) fn holds(&self, entry: &str) -> bool {
        self.entries.contains(entry)
    }

    /// `[Content_Types].xml` without what the entries were.
    pub(crate) fn content_types<'x>(&self, xml: &'x [u8]) -> Result<Cow<'x, [u8]>, DocxError> {
        if self.entries.is_empty() {
            return Ok(Cow::Borrowed(xml));
        }
        cut_content_types(xml, &self.entries, &self.extensions)
    }
}

/// What a person can delete from the text, by the last word of the type of its
/// relationship. A header, a footer and whatever holds the document together
/// are not among them.
const DELETABLE: [&str; 15] = [
    "image",
    "hyperlink",
    "chart",
    "chartEx",
    "oleObject",
    "package",
    "control",
    "diagramData",
    "diagramLayout",
    "diagramQuickStyle",
    "diagramColors",
    "diagramDrawing",
    "video",
    "audio",
    "media",
];

fn kind(row: &Relationship) -> &str {
    let (_, last) = row.rel_type.rsplit_once('/').unwrap_or_default();
    last
}

/// The drawing of a SmartArt is named in its data, not in the text: the rows of
/// `part` that lead to the drawings of those whose data is among `gone`.
fn drawings_with(package: &Package<'_>, part: &str, gone: &HashSet<String>) -> HashSet<String> {
    let rows = package.rows_of(part);
    let drawings = rows.iter().filter(|(r, _)| kind(r) == "diagramDrawing");
    let drawings: HashSet<String> = drawings.map(|(r, _)| r.id.clone()).collect();
    if drawings.is_empty() {
        return drawings;
    }
    let named_by = |those_gone: bool| -> HashSet<String> {
        rows.iter()
            .filter(|(r, _)| kind(r) == "diagramData" && gone.contains(&r.id) == those_gone)
            .filter_map(|(_, data)| named_in(package.part(data.as_deref()?)?, &drawings))
            .flatten()
            .collect()
    };
    &named_by(true) - &named_by(false)
}

/// Issues #299 / #1443 — the relationships that the main part `main`, `xml`,
/// names for what can be deleted from it, in order. The package keeps them, and
/// not the part.
pub(crate) fn rows_named(entries: &[(String, Vec<u8>)], main: &str, xml: &[u8]) -> Vec<String> {
    let rows = Package::of_entries(entries).rows_of(main).into_iter();
    let rows = rows.filter(|(row, _)| DELETABLE.contains(&kind(row)));
    let ids: HashSet<String> = rows.map(|(row, _)| row.id).collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let mut named: Vec<String> = quoted_in(xml, &ids).into_iter().map(String::from).collect();
    named.sort_unstable();
    named
}

/// Those of `ids` that stand between quotes in `xml`: every one that an
/// attribute says, and any that the text itself quotes.
fn quoted_in<'a>(xml: &[u8], ids: &'a HashSet<String>) -> HashSet<&'a str> {
    let longest = ids.iter().map(String::len).max().unwrap_or(0);
    xml.split(|byte| matches!(byte, b'"' | b'\''))
        .filter(|said| said.len() <= longest)
        .filter_map(|said| ids.get(std::str::from_utf8(said).ok()?))
        .map(String::as_str)
        .collect()
}

/// Those of `ids` that an attribute in `xml` says; `None` when it cannot be
/// read to its end.
fn named_in(xml: &[u8], ids: &HashSet<String>) -> Option<HashSet<String>> {
    let mut reader = Reader::from_reader(xml);
    let mut out = HashSet::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => {
                for attribute in e.attributes() {
                    let attribute = attribute.ok()?;
                    let value = attribute.unescape_value().ok()?;
                    if let Some(id) = ids.get(value.as_ref()) {
                        out.insert(id.clone());
                    }
                }
            }
            Event::Eof => return Some(out),
            _ => {}
        }
    }
}

/// The parts relationships lead to, from the package itself and the parts
/// this editor finds by their names on, without the rows in `cut`; `more` are
/// led to besides.
fn reached(
    package: &Package<'_>,
    names: &PartNames,
    cut: &BTreeMap<&str, HashSet<String>>,
    more: Vec<String>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut open = more;
    open.push(String::new());
    open.extend(names.parts().into_iter().cloned());
    while let Some(part) = open.pop() {
        if out.contains(&part) {
            continue;
        }
        let gone = cut.get(part.as_str());
        for (row, entry) in package.rows_of(&part) {
            if !gone.is_some_and(|ids| ids.contains(&row.id)) {
                open.extend(entry);
            }
        }
        out.insert(part);
    }
    out
}
