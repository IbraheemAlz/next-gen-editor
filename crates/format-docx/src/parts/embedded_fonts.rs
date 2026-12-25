//! Issue #1306 — the fonts a document brings along (Word: "Embed fonts in the
//! file").
//!
//! `fontTable.xml` lists the fonts of the document; one that travels with it
//! has `<w:embedRegular>` and its bold, italic and bold italic companions, each
//! naming a part through the table's own relationships. The part is the font
//! file; `w:fontKey` says that its first 32 bytes are mixed with that key
//! (ECMA-376 Part 1, 17.8.1). Without a key the file lies there as it is.
//!
//! Read only: the parts stay in the retained package and a save writes them
//! back byte for byte. Whether a file IS a font, and one that may be used, is
//! asked of whoever parses it.

use crate::opc::part_names::{PartNames, rels_entry_name, target_candidates};
use crate::opc::relationships::{TargetMode, parse_relationships};
use engine::SourcePackage;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::collections::HashSet;

/// The most font files read from one document: sixteen families of four.
pub const MAX_EMBEDDED_FONTS: usize = 64;
/// The most bytes of them, all together.
pub const MAX_EMBEDDED_FONT_BYTES: usize = 64 * 1024 * 1024;
/// The most rows of the table that are read: Word writes about twenty, and the
/// largest font folders hold some hundred families (issue #1395).
const MAX_LISTED_FONTS: usize = 1000;
/// The most other names of one font, and the most characters of a name: Word
/// writes one or two, and Windows knows none longer than 31. Each file of the
/// font carries them all.
const MAX_OTHER_NAMES: usize = 16;
const MAX_NAME_CHARS: usize = 255;

/// A font file of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFont {
    /// What the document calls it: the table's name, then its other names.
    pub names: Vec<String>,
    pub bold: bool,
    pub italic: bool,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmbeddedFonts {
    pub fonts: Vec<EmbeddedFont>,
    /// The families with a file that is not there or past the bounds, each
    /// once.
    pub left_out: Vec<String>,
    /// All fonts of the table, as the document spells them.
    pub listed: Vec<ListedFont>,
}

/// What the table says of a font, embedded or not (issue #1288).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedFont {
    pub name: String,
    /// `<w:altName>`. A list of names is none to Word.
    pub other_name: Option<String>,
    /// `<w:charset>`, 0 when it is not said.
    pub charset: u8,
    /// `<w:family w:val="roman"/>`.
    pub roman: bool,
}

/// One `<w:font>`: its names and the relationship and key of each file.
#[derive(Default)]
struct Row {
    name: String,
    others: Vec<String>,
    charset: u8,
    roman: bool,
    files: Vec<File>,
}

struct File {
    bold: bool,
    italic: bool,
    id: String,
    key: Option<String>,
}

/// The font files `package`, which a document was opened from, brings along.
pub fn embedded_fonts(package: &SourcePackage) -> EmbeddedFonts {
    let get = |name: &str| package.entry(name);
    let table = PartNames::font_table_name(&get);
    let mut out = EmbeddedFonts::default();
    let rows = get(&table).map(font_rows).unwrap_or_default();
    let listed = rows.iter().map(|row| ListedFont {
        name: row.name.clone(),
        other_name: match &*row.others {
            [one] => Some(one.clone()),
            _ => None,
        },
        charset: row.charset,
        roman: row.roman,
    });
    out.listed = listed.collect();
    if rows.iter().all(|row| row.files.is_empty()) {
        return out;
    }
    let rels = get(&rels_entry_name(&table))
        .and_then(|xml| parse_relationships(xml).ok())
        .unwrap_or_default();
    let part = |id: &str| {
        let rel = rels
            .by_id(id)
            .filter(|r| r.target_mode == TargetMode::Internal)?;
        let places = target_candidates(&table, &rel.target).ok()?;
        places.iter().find_map(|name| get(name))
    };
    let families: HashSet<&str> = rows.iter().map(|row| &*row.name).collect();
    let mut left_out = HashSet::new();
    let mut room = MAX_EMBEDDED_FONT_BYTES;
    for row in &rows {
        for file in &row.files {
            let data = part(&file.id)
                .filter(|data| out.fonts.len() < MAX_EMBEDDED_FONTS && data.len() <= room);
            let Some(data) = data else {
                if left_out.insert(&*row.name) {
                    out.left_out.push(row.name.clone());
                }
                continue;
            };
            room -= data.len();
            /* Another name that is a font of the table itself is that font's. */
            let others = row.others.iter();
            let others = others.filter(|other| !families.contains(&***other));
            out.fonts.push(EmbeddedFont {
                names: std::iter::once(&row.name).chain(others).cloned().collect(),
                bold: file.bold,
                italic: file.italic,
                data: readable(data, file.key.as_deref()),
            });
        }
    }
    out
}

/// The first [`MAX_LISTED_FONTS`] rows of a font table; those of what can be
/// read of a damaged one. A row has one file for a place, as in Word. Text in a
/// font of a later row is told of like text in any font that is not here.
fn font_rows(xml: &[u8]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    loop {
        let (Event::Start(e) | Event::Empty(e)) = (match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(event) => event,
        }) else {
            buf.clear();
            continue;
        };
        let local = e.local_name();
        if local.as_ref() == b"font" {
            if rows.len() == MAX_LISTED_FONTS {
                break;
            }
            rows.push(Row {
                name: attr(&e, b"name")
                    .map(|name| name.chars().take(MAX_NAME_CHARS).collect())
                    .unwrap_or_default(),
                ..Row::default()
            });
        } else if let Some(row) = rows.last_mut() {
            if local.as_ref() == b"altName" {
                let names = attr(&e, b"val").unwrap_or_default();
                let names = names
                    .split(',')
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && n.chars().nth(MAX_NAME_CHARS).is_none());
                let room = MAX_OTHER_NAMES.saturating_sub(row.others.len());
                row.others.extend(names.take(room).map(String::from));
            } else if local.as_ref() == b"charset" {
                let code = attr(&e, b"val").and_then(|v| u8::from_str_radix(&v, 16).ok());
                row.charset = code.unwrap_or_default();
            } else if local.as_ref() == b"family" {
                row.roman = attr(&e, b"val").as_deref() == Some("roman");
            } else if let Some((bold, italic)) = place(local.as_ref())
                && !row
                    .files
                    .iter()
                    .any(|f| (f.bold, f.italic) == (bold, italic))
                && let Some(id) = attr(&e, b"id")
            {
                row.files.push(File {
                    bold,
                    italic,
                    id,
                    key: attr(&e, b"fontKey"),
                });
            }
        }
        buf.clear();
    }
    rows.retain(|row| !row.name.is_empty());
    rows
}

/// `(bold, italic)` of the element that names a font file.
fn place(local: &[u8]) -> Option<(bool, bool)> {
    match local {
        b"embedRegular" => Some((false, false)),
        b"embedBold" => Some((true, false)),
        b"embedItalic" => Some((false, true)),
        b"embedBoldItalic" => Some((true, true)),
        _ => None,
    }
}

fn attr(e: &BytesStart<'_>, local: &[u8]) -> Option<String> {
    let value = e
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == local)?
        .unescape_value()
        .ok()?;
    Some(value.trim().to_string())
}

/// The font file of a part. One that is plain although it has a key is taken
/// as it is.
fn readable(data: &[u8], key: Option<&str>) -> Vec<u8> {
    const STARTS: [&[u8]; 4] = [&[0, 1, 0, 0], b"OTTO", b"true", b"ttcf"];
    let mut data = data.to_vec();
    if !STARTS.iter().any(|start| data.starts_with(start))
        && let Some(key) = key.and_then(key_bytes)
    {
        for (i, byte) in data.iter_mut().take(32).enumerate() {
            *byte ^= key[i % 16];
        }
    }
    data
}

/// The bytes a `w:fontKey` (a GUID in braces) is mixed in with: its digits in
/// the order they are written, from the last pair to the first.
fn key_bytes(guid: &str) -> Option<[u8; 16]> {
    let digits: Vec<u8> = guid
        .chars()
        .filter(|c| !matches!(c, '{' | '}' | '-'))
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let mut key = [0; 16];
    if digits.len() != 32 {
        return None;
    }
    for (byte, pair) in key.iter_mut().rev().zip(digits.chunks_exact(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    Some(key)
}

/// `table` without the elements that name font files: a part of the document
/// goes to the clipboard without them.
pub(crate) fn without_font_files(table: &[u8]) -> Vec<u8> {
    let mut reader = Reader::from_reader(table);
    let mut buf = Vec::new();
    let mut out = Vec::with_capacity(table.len());
    let mut kept = 0;
    loop {
        let from = reader.buffer_position() as usize;
        let event = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(event) => event,
        };
        let names_file = match &event {
            Event::Start(e) | Event::Empty(e) => place(e.local_name().as_ref()).is_some(),
            Event::End(e) => place(e.local_name().as_ref()).is_some(),
            _ => false,
        };
        if names_file && let Some(text) = table.get(kept..from) {
            out.extend_from_slice(text);
            kept = reader.buffer_position() as usize;
        }
        buf.clear();
    }
    out.extend_from_slice(table.get(kept..).unwrap_or_default());
    out
}

#[cfg(test)]
#[path = "embedded_fonts_tests.rs"]
mod tests;
