//! Which files of a document a chart is made of, and what an edit leaves of
//! them: the chart part, and the workbook its relationships lead to.
//!
//! The package a document was opened from never changes. What an edit makes
//! of a chart is a file of the DOCUMENT (`DocumentTree::media`, under the
//! name it has in the package), so undo, recovery and copies hold it like a
//! picture; a save writes it in the place of the package's ([`saved_file`]).

use super::markup::{Edits, parse};
use super::new::spelled_out;
use super::{ChartData, ChartEditError, ChartNow, ChartSource, chart_now, edited};
use crate::media_plan::{CHART_CONTENT_TYPE, RELS_CONTENT_TYPE};
use crate::opc::archive::media_entry;
use crate::opc::part_names::rels_entry_name;
use crate::opc::relationships::{Relationship, TargetMode, parse_relationships};
use crate::opc::rows::{EMPTY_RELS_XML, NewRel, add_relationships};
use crate::parts::chart::parse_chart_xml;
use crate::schema::family::{NsFamily, to_family};
use engine::{DocumentTree, ImageBlob};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) const WORKBOOK_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// The file `entry` as it is now.
pub(super) fn file<'a>(doc: &'a DocumentTree, entry: &str) -> Option<&'a [u8]> {
    match doc.media.get(entry) {
        Some(blob) => Some(&blob.data),
        None => doc.source_package.as_deref()?.entry(entry),
    }
}

/// The relationships of the chart `chart` as they are now, each with the file
/// of the document it leads to; the package has those of before an edit.
pub(crate) fn rows_of(doc: &DocumentTree, chart: &str) -> Vec<(Relationship, Option<String>)> {
    let there = |e: &str| file(doc, e).is_some();
    let rows = file(doc, &rels_entry_name(chart)).and_then(|r| parse_relationships(r).ok());
    let rows = rows.map(|r| r.items).unwrap_or_default();
    let with_file = |r: Relationship| {
        let internal = r.target_mode == TargetMode::Internal;
        let entry = internal.then(|| media_entry(&there, chart, &r.target));
        (r, entry.filter(|e| there(e)))
    };
    rows.into_iter().map(with_file).collect()
}

/// Give `piece`, cut out of `doc`, the files only the document has of the
/// charts in it. The package it was read from has those of before an edit, and
/// none of a chart that was put in here (issue #1396).
pub fn bring_chart_files(doc: &DocumentTree, piece: &mut DocumentTree) {
    let mut charts = BTreeSet::new();
    piece.chart_parts(&mut charts);
    for chart in &charts {
        let led_to = rows_of(doc, chart).into_iter().filter_map(|(_, e)| e);
        for entry in led_to.chain([rels_entry_name(chart)]) {
            if let Some(blob) = doc.media.get(&entry) {
                piece.media.insert(entry, blob.clone());
            }
        }
    }
}

/// Where the numbers of a chart are written down.
enum Book<'a> {
    None,
    /// The entry in the document, and the id of its relationship.
    Here(String, String, &'a [u8]),
    Elsewhere,
}

impl Book<'_> {
    fn source(&self) -> ChartSource<'_> {
        match self {
            Book::None => ChartSource::Part,
            Book::Here(_, _, bytes) => ChartSource::Workbook(bytes),
            Book::Elsewhere => ChartSource::Elsewhere,
        }
    }
}

/// The workbook of the chart `name`, whose part is `part`.
fn book_of<'a>(doc: &'a DocumentTree, name: &str, part: &[u8]) -> Book<'a> {
    let id = || {
        let src = std::str::from_utf8(crate::parts::document::strip_utf8_bom(part)).ok()?;
        let root = parse(src)?;
        let id = root.child("externalData")?;
        let tag = &src[id.tag.clone()];
        let of = |a: &str| Some(a.split_once(":id=\"")?.1.split('"').next()?.to_string());
        tag.split_whitespace().find_map(of)
    };
    let Some(id) = id() else {
        return Book::None;
    };
    let Some((row, entry)) = rows_of(doc, name).into_iter().find(|(r, _)| r.id == id) else {
        return Book::None;
    };
    if row.target_mode != TargetMode::Internal {
        return Book::Elsewhere;
    }
    match entry.and_then(|e| Some((file(doc, &e)?, e))) {
        Some((bytes, entry)) => Book::Here(entry, row.id, bytes),
        None => Book::None,
    }
}

/// The chart whose part is `name`, as "Edit data" shows it.
pub fn chart_of(doc: &DocumentTree, name: &str) -> Option<ChartNow> {
    let part = file(doc, name)?;
    chart_now(part, book_of(doc, name, part).source())
}

/// `doc` with the chart `name` saying `wanted`; `None` when it does already.
pub fn with_chart(
    doc: &DocumentTree,
    name: &str,
    wanted: &ChartData,
) -> Result<Option<DocumentTree>, ChartEditError> {
    let part = file(doc, name).ok_or(ChartEditError::Unknown)?;
    let book = book_of(doc, name, part);
    let mut new = edited(part, book.source(), wanted)?;
    let themed = |part: &[u8]| part.windows(9).any(|w| w == b"schemeClr");
    if doc.theme.is_none() && !themed(part) && themed(&new.part) {
        new.part = spelled_out(&new.part).ok_or(ChartEditError::Unknown)?;
    }
    if new.part == part && new.workbook.is_none() {
        return Ok(None);
    }
    let mut out = doc.clone();
    let mut put = |entry: String, content_type: &str, data: Vec<u8>| {
        let blob = ImageBlob {
            content_type: content_type.into(),
            data: data.into(),
        };
        out.media.insert(entry, blob);
    };
    if let (Some(bytes), Book::Here(entry, id, _)) = (new.workbook, &book) {
        /* A copy of the chart shows the numbers of the same workbook: this
        one goes on with one of its own. */
        let others = doc.charts.iter().flat_map(|t| t.keys());
        let mut others = others.filter(|n| *n != name);
        let shared = others.any(|n| {
            let book = file(doc, n).map(|part| book_of(doc, n, part));
            matches!(book, Some(Book::Here(e, ..)) if e == *entry)
        });
        let rels = rels_entry_name(name);
        let own = (1..)
            .map(|n| format!("word/embeddings/nge_sheet_{n}.xlsx"))
            .find(|n| file(doc, n).is_none());
        match own.filter(|_| shared) {
            Some(own) => {
                let rows = file(doc, &rels).and_then(|r| leading_to(r, id, &own));
                put(
                    rels,
                    RELS_CONTENT_TYPE,
                    rows.ok_or(ChartEditError::Unknown)?,
                );
                put(own, WORKBOOK_CONTENT_TYPE, bytes);
            }
            None => put(entry.clone(), WORKBOOK_CONTENT_TYPE, bytes),
        }
    }
    let spec = parse_chart_xml(&new.part, doc.theme.as_deref());
    put(name.to_string(), CHART_CONTENT_TYPE, new.part);
    let mut charts = doc.charts.as_deref().cloned().unwrap_or_default();
    charts.insert(name.to_string(), Arc::new(spec));
    out.charts = Some(Arc::new(charts));
    Ok(Some(out))
}

/// The relationships of the chart `chart`, a file of the document: its row
/// `id` leads to `workbook`.
pub(crate) fn rels_to_workbook(
    chart: &str,
    id: &str,
    workbook: &str,
    family: NsFamily,
) -> Option<(String, ImageBlob)> {
    const PACKAGE_REL_TYPE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
    let rels = rels_entry_name(chart);
    let row = NewRel {
        id: id.into(),
        rel_type: to_family(PACKAGE_REL_TYPE, family),
        target: format!("/{workbook}").into(),
        external: false,
        named: true,
    };
    let xml = add_relationships(&rels, EMPTY_RELS_XML.as_bytes(), &[row]).ok()?;
    let blob = ImageBlob {
        content_type: RELS_CONTENT_TYPE.into(),
        data: xml.into_owned().into(),
    };
    Some((rels, blob))
}

/// The relationships `rels` with the row `id` leading to `entry`.
fn leading_to(rels: &[u8], id: &str, entry: &str) -> Option<Vec<u8>> {
    let src = std::str::from_utf8(crate::parts::document::strip_utf8_bom(rels)).ok()?;
    let root = parse(src)?;
    let row = root
        .kids
        .iter()
        .find(|r| r.value(src, "Id").as_deref() == Some(id))?;
    let mut edits = Edits::default();
    edits.set(src, row, "Target", &format!("/{entry}"));
    Some(edits.applied(src).into_bytes())
}

/// What an edit of a chart left in the place of the package's file `entry`.
pub(crate) fn saved_file<'a>(doc: &'a DocumentTree, entry: &str) -> Option<&'a [u8]> {
    let blob = doc.media.get(entry)?;
    let of_a_chart = [CHART_CONTENT_TYPE, WORKBOOK_CONTENT_TYPE, RELS_CONTENT_TYPE];
    of_a_chart
        .contains(&blob.content_type.as_str())
        .then_some(&blob.data[..])
}

/// The workbooks the relationships `rels` of a chart lead to that only the
/// document has, each with its bytes.
pub(crate) fn own_workbooks<'a>(
    doc: &'a DocumentTree,
    chart: &str,
) -> Vec<(String, &'a ImageBlob)> {
    let files = rows_of(doc, chart)
        .into_iter()
        .filter_map(|(_, entry)| entry);
    files
        .filter_map(|entry| {
            let blob = doc.media.get(&entry)?;
            (blob.content_type == WORKBOOK_CONTENT_TYPE).then_some((entry, blob))
        })
        .collect()
}
