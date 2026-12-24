//! Issue #1062 — a row's `<w:tblPrEx>`: its children are kept as they are
//! spelled, and read by the handlers of `<w:tblPr>`.

use engine::{GrabBag, RowExceptions, TableProperties, TableRow};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::table::LooseProps;
use crate::schema::ct_ppr::parse_jc;
use crate::schema::ct_rpr::attr_val;
use crate::schema::ct_shd::read_shd;
use crate::schema::ct_tbl;

/// What `xml`, a whole `<w:tblPrEx>`, says; `None` when it is no XML.
pub(crate) fn read_row_exceptions(xml: &[u8]) -> Option<RowExceptions> {
    /* The elements that are open; the first one is read as `<w:tblPr>`. */
    let mut open: Vec<Vec<u8>> = Vec::new();
    let mut out = RowExceptions::default();
    let mut read = LooseProps::default();
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut at, mut child) = (0, 0);
    loop {
        let event = reader.read_event_into(&mut buf).ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        /* What the row was before a tracked change is no property of it. */
        let live = open.iter().all(|n| n != b"w:tblPrExChange");
        match event {
            Event::Start(e) => {
                if open.len() == 1 {
                    child = at;
                }
                if live && !open.is_empty() {
                    read.open(&e, &open);
                    shade(&e, &open, &mut out);
                }
                open.push(match open.is_empty() {
                    true => b"w:tblPr".to_vec(),
                    false => e.name().as_ref().to_vec(),
                });
            }
            Event::Empty(e) => {
                if let Some(parent) = open.last().filter(|_| live) {
                    read.read(e.name().as_ref(), &e, parent);
                    shade(&e, &open, &mut out);
                }
                if open.len() == 1 {
                    out.children.fragments.push(xml.get(at..end)?.to_vec());
                }
            }
            Event::End(_) => {
                open.pop();
                if open.len() == 1 {
                    out.children.fragments.push(xml.get(child..end)?.to_vec());
                }
            }
            Event::Eof => break,
            _ => {}
        }
        at = end;
        buf.clear();
    }
    let (table, ..) = read.into_parts();
    out.props = table.own_styled();
    out.borders = table.borders;
    Some(out)
}

fn shade(e: &BytesStart, open: &[Vec<u8>], out: &mut RowExceptions) {
    if open.len() == 1 && e.name().as_ref() == b"w:shd" {
        let (fill, pattern) = read_shd(e);
        out.shading = fill;
        out.shading_pattern = pattern.map(Box::new);
    }
}

/// The typed views of a child of `parent` that rides the grab bag.
pub(crate) fn read_bagged_view(
    parent: &[u8],
    name: &[u8],
    e: &BytesStart,
    table: &mut TableProperties,
    row: &mut Option<TableRow>,
) {
    match (parent, name, row) {
        (b"w:tblPr", ..) => ct_tbl::read_tbl_pr_view(name, e, table),
        (b"w:trPr", b"w:jc", Some(row)) => {
            row.props.alignment = attr_val(e, b"w:val").and_then(|v| parse_jc(&v));
        }
        _ => {}
    }
}

/// Whether `xml`, the row's `<w:tblPrEx>` as it was read, still says what the
/// row says; a row of an older snapshot says nothing about it.
pub(crate) fn still_says(xml: &[u8], own: Option<&RowExceptions>) -> bool {
    own.is_none_or(|own| read_row_exceptions(xml).is_some_and(|read| read.children == own.children))
}

/// The element with `children`; nothing for none.
pub(crate) fn emit_row_exceptions(children: &GrabBag, out: &mut String) {
    if children.is_empty() {
        return;
    }
    out.push_str("<w:tblPrEx>");
    for child in &children.fragments {
        out.push_str(&String::from_utf8_lossy(child));
    }
    out.push_str("</w:tblPrEx>");
}
