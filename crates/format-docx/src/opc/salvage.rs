//! Issue #496 — "Open what can be read": a damaged `.docx` as a sound list of
//! parts for the one reader.
//!
//! Runs only when the user asked for it; an ordinary open never comes here.
//! Three things happen, each on parts, never on the model:
//!
//! 1. **Unpacking** ([`unpacked`]). Each part on its own, as far as it
//!    inflates; when the package's directory is missing (a download that broke
//!    off) or leads astray, the parts are found by their own headers. The
//!    package limits hold as in any open.
//! 2. **Markup** (`opc::mend`). A part that breaks off or whose tags do not
//!    match is closed up. The main part is tried as it is, then mended, then
//!    as its words alone ([`Salvaged::readings`]): the reader itself judges.
//! 3. **Connections** ([`Salvaged::connect`]). A lost part leaves ids behind
//!    that lead nowhere, and Word refuses such a file: a picture gets a grey
//!    one, a header an empty one, a note its empty note, a link keeps its
//!    words, any other object goes. Relationships and content types are
//!    written anew where they say something else than the parts.
//!
//! What was damaged is reported once per kind ([`DocxWarning::Damaged`]).

use crate::error::{DamagedPart, DocxError, DocxWarning};
use crate::opc::archive::{DOC_XML, image_mime};
use crate::opc::content_types::{ContentTypes, DefaultType, OverrideType, parse_content_types};
use crate::opc::limits::{PackageLimit, PackageLimits, too_large};
use crate::opc::mend::{mended, tag_with, walk, words_only};
use crate::opc::part_names::{rels_entry_name, target_candidates};
use crate::opc::relationships::{Relationship, TargetMode, parse_relationships};
use crate::opc::rows::{CONTENT_TYPES_PART, RelIds};
use crate::opc::well_formed::{beyond_repair, readable_text};
use crate::parts::footer::parse_footer_xml;
use crate::parts::footnotes::parse_notes_xml;
use crate::parts::header::parse_header_xml;
use crate::parts::styles::StyleTable;
use crate::schema::family::same_uri;
use crate::style_resolver::StyleResolver;
use crate::writer::push_escaped_attr;
use engine::NoteKind;
use quick_xml::events::Event;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Far more endings than a document has.
const MAX_DEFAULT_TYPES: usize = 1000;

/// One grey dot, stretched to the size the picture had.
const GREY_PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\
    \0\0\0\nIDATx\xdac\xb8\t\0\0\xdb\0\xda\xc9]\xc7\xf5\0\0\0\0IEND\xaeB`\x82";

/// A kind of part: the last word of its relationship's type, which is also what
/// Word calls the file; what the report says it is; its content type between
/// `application/vnd.openxmlformats-` and `+xml`.
type Kind = (&'static str, DamagedPart, &'static str);

const KINDS: [Kind; 14] = [
    (
        "header",
        DamagedPart::Story,
        "officedocument.wordprocessingml.header",
    ),
    (
        "footer",
        DamagedPart::Story,
        "officedocument.wordprocessingml.footer",
    ),
    (
        "footnotes",
        DamagedPart::Story,
        "officedocument.wordprocessingml.footnotes",
    ),
    (
        "endnotes",
        DamagedPart::Story,
        "officedocument.wordprocessingml.endnotes",
    ),
    (
        "styles",
        DamagedPart::Look,
        "officedocument.wordprocessingml.styles",
    ),
    (
        "numbering",
        DamagedPart::Look,
        "officedocument.wordprocessingml.numbering",
    ),
    (
        "settings",
        DamagedPart::Look,
        "officedocument.wordprocessingml.settings",
    ),
    ("theme", DamagedPart::Look, "officedocument.theme"),
    (
        "comments",
        DamagedPart::Other,
        "officedocument.wordprocessingml.comments",
    ),
    (
        "fontTable",
        DamagedPart::Other,
        "officedocument.wordprocessingml.fontTable",
    ),
    (
        "webSettings",
        DamagedPart::Other,
        "officedocument.wordprocessingml.webSettings",
    ),
    (
        "chart",
        DamagedPart::Other,
        "officedocument.drawingml.chart",
    ),
    ("core", DamagedPart::Other, "package.core-properties"),
    (
        "app",
        DamagedPart::Other,
        "officedocument.extended-properties",
    ),
];

/// `word/header2.xml`: `header`.
fn word_of(part: &str) -> &str {
    let file = part.rsplit('/').next().unwrap_or(part);
    let stem = file.split('.').next().unwrap_or(file);
    stem.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn kind_of(word: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.0 == word)
}

fn what_is(part: &str, word: &str) -> DamagedPart {
    match kind_of(word) {
        Some(kind) => kind.1,
        None if word == "image" || part.contains("/media/") => DamagedPart::Picture,
        None => DamagedPart::Other,
    }
}

fn is_xml(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".xml") || name.ends_with(".rels")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Whole,
    /// All of it is there, with other bytes than it was saved with.
    Changed,
    /// It could not be unpacked to its end.
    Cut,
}

struct Part {
    name: String,
    data: Vec<u8>,
    state: State,
}

// ---------------------------------------------------------------- unpacking

/// Where a part lies in the file.
struct Slot {
    name: String,
    start: usize,
    packed: Option<usize>,
    deflated: bool,
    crc: Option<u32>,
}

/// The parts the package's own directory names, and whether it leads to all of
/// them.
fn by_directory(bytes: &[u8]) -> (Vec<Slot>, bool) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return (Vec::new(), false);
    };
    let slots: Vec<Slot> = (0..zip.len())
        .filter_map(|i| {
            let file = zip.by_index_raw(i).ok()?;
            Some(Slot {
                name: file.name().to_owned(),
                start: file.data_start() as usize,
                packed: Some(file.compressed_size() as usize),
                deflated: file.compression() == zip::CompressionMethod::Deflated,
                crc: Some(file.crc32()),
            })
        })
        .collect();
    let all = slots.len() == zip.len();
    (slots, all)
}

fn number(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    let le = bytes.get(at..at + len)?;
    Some(le.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b)))
}

fn position(bytes: &[u8], from: usize, mark: &[u8]) -> Option<usize> {
    let found = bytes
        .get(from..)?
        .windows(mark.len())
        .position(|w| w == mark)?;
    Some(from + found)
}

/// The part whose own header (`PK\x03\x04`) stands at `at`.
fn slot_at(bytes: &[u8], at: usize) -> Option<Slot> {
    let field = |offset, len| number(bytes, at + offset, len);
    let (flags, method) = (field(6, 2)?, field(8, 2)?);
    let name = bytes.get(at + 30..at + 30 + field(26, 2)?)?;
    let name = std::str::from_utf8(name).ok().filter(|n| !n.is_empty())?;
    let start = at + 30 + name.len() + field(28, 2)?;
    if flags & 1 != 0 || !matches!(method, 0 | 8) || start > bytes.len() {
        return None;
    }
    /* Bit 3: the sizes stand behind the data; all ones: in the header's extra
    field, which a document never needs. */
    let said = flags & 8 == 0;
    Some(Slot {
        name: name.to_owned(),
        start,
        packed: field(18, 4).filter(|n| said && *n != 0xFFFF_FFFF),
        deflated: method == 8,
        crc: field(14, 4).filter(|_| said).map(|n| n as u32),
    })
}

/// Every part that has a header of its own, in the order of the file.
fn by_headers(bytes: &[u8], most: usize) -> Vec<Slot> {
    let mut slots = Vec::new();
    let mut from = 0;
    while let Some(at) = position(bytes, from, b"PK\x03\x04") {
        from = at + 4;
        if let Some(slot) = slot_at(bytes, at) {
            let behind = slot.start + slot.packed.unwrap_or(0);
            from = if behind <= bytes.len() {
                behind
            } else {
                slot.start
            };
            slots.push(slot);
            if slots.len() > most {
                break;
            }
        }
    }
    slots
}

/// What inflates of `packed`, at most one chunk more than `budget`; how many
/// bytes of it that took, and whether the stream ends there.
fn inflated(packed: &[u8], budget: u64) -> (Vec<u8>, usize, bool) {
    let mut unpacker = flate2::Decompress::new(false);
    let mut data = Vec::new();
    let mut chunk = vec![0; 32 * 1024];
    while data.len() as u64 <= budget {
        let (read, written) = (unpacker.total_in(), unpacker.total_out());
        let rest = &packed[read as usize..];
        let status = unpacker.decompress(rest, &mut chunk, flate2::FlushDecompress::None);
        let fresh = (unpacker.total_out() - written) as usize;
        data.extend_from_slice(&chunk[..fresh]);
        match status {
            Ok(flate2::Status::StreamEnd) => return (data, unpacker.total_in() as usize, true),
            Ok(_) if fresh > 0 || unpacker.total_in() > read => {}
            _ => break,
        }
    }
    (data, unpacker.total_in() as usize, false)
}

fn checksum(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// The part in `slot`, and how many bytes of the file were read for it.
fn unpack(bytes: &[u8], slot: &Slot, budget: u64) -> (Vec<u8>, State, usize) {
    let rest = bytes.get(slot.start..).unwrap_or_default();
    let packed = match slot.packed {
        Some(len) => rest.get(..len),
        None => None,
    };
    let (data, end, ends) = if slot.deflated {
        inflated(packed.unwrap_or(rest), budget)
    } else {
        /* Nothing says how long it is: up to the next header. */
        let mark = |w: &[u8]| matches!(w, b"PK\x07\x08" | b"PK\x03\x04" | b"PK\x01\x02");
        let end = match slot.packed {
            Some(_) => packed.map(<[u8]>::len),
            None => rest.windows(4).position(mark),
        };
        let most = usize::try_from(budget.saturating_add(1)).unwrap_or(usize::MAX);
        let len = end.unwrap_or(rest.len());
        (rest[..len.min(most)].to_vec(), len, end.is_some())
    };
    if !ends {
        return (data, State::Cut, end);
    }
    let behind = slot.start + end;
    let crc = slot.crc.or_else(|| {
        let signed = bytes.get(behind..behind + 4) == Some(b"PK\x07\x08");
        number(bytes, behind + 4, 4)
            .filter(|_| signed)
            .map(|n| n as u32)
    });
    let sound = crc.is_none_or(|crc| crc == checksum(&data));
    let state = if sound { State::Whole } else { State::Changed };
    (data, state, end)
}

/// Every part of the package once, the best copy of it.
fn unpacked(bytes: &[u8], limits: &PackageLimits) -> Result<Vec<Part>, DocxError> {
    let mut parts: Vec<Part> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut total = 0u64;
    /* Copies that are thrown away cost time too, and so does a stream that
    goes on without saying anything. */
    let mut left = limits.max_total_bytes.saturating_mul(4);
    let mut take = |slots: Vec<Slot>| -> Result<bool, DocxError> {
        let mut whole = true;
        if slots.len() > limits.max_entries {
            let most = limits.max_entries as u64;
            return Err(too_large(PackageLimit::Entries, most, None));
        }
        for slot in slots {
            let had = at.get(&slot.name).copied();
            if slot.name.ends_with('/') || had.is_some_and(|i| parts[i].state == State::Whole) {
                continue;
            }
            let room = limits.max_total_bytes.saturating_sub(total);
            let budget = limits.max_part_bytes.min(room).min(left);
            let (data, state, read) = unpack(bytes, &slot, budget);
            let len = data.len() as u64;
            if len > budget || left == 0 {
                return Err(if budget == limits.max_part_bytes {
                    too_large(PackageLimit::PartBytes, budget, Some(&slot.name))
                } else {
                    let most = limits.max_total_bytes;
                    too_large(PackageLimit::TotalBytes, most, Some(&slot.name))
                });
            }
            left = left.saturating_sub(len.max(read as u64));
            whole &= state == State::Whole;
            let part = Part {
                data,
                state,
                name: slot.name,
            };
            match had {
                Some(i) if state == State::Whole || part.data.len() > parts[i].data.len() => {
                    total = total - parts[i].data.len() as u64 + len;
                    parts[i] = part;
                }
                Some(_) => {}
                None => {
                    total += len;
                    at.insert(part.name.clone(), parts.len());
                    parts.push(part);
                }
            }
        }
        Ok(whole)
    };
    let (slots, all) = by_directory(bytes);
    if !(take(slots)? && all) {
        take(by_headers(bytes, limits.max_entries))?;
    }
    Ok(parts)
}

// ------------------------------------------------------------------- markup

/// The text of a part that broke off: behind the first thing no text holds
/// comes nothing but noise.
fn before_the_noise(data: &[u8]) -> &[u8] {
    let text = match std::str::from_utf8(data) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&data[..e.valid_up_to()]).unwrap_or_default(),
    };
    let end = text.find(|c| !engine::text_input::is_xml_char(c));
    &data[..end.unwrap_or(text.len())]
}

/// `true` for a header, a footer or notes the reader would leave out.
fn is_refused(word: &str, xml: &[u8]) -> bool {
    let styles = StyleTable::of_no_part();
    let resolver = StyleResolver::new(&styles);
    match word {
        "header" => parse_header_xml(xml, &resolver).is_err(),
        "footer" => parse_footer_xml(xml, &resolver).is_err(),
        "footnotes" => parse_notes_xml(xml, NoteKind::Footnote, &resolver).is_err(),
        "endnotes" => parse_notes_xml(xml, NoteKind::Endnote, &resolver).is_err(),
        _ => false,
    }
}

/// The local name of the first element.
fn root_name(xml: &[u8]) -> Option<Vec<u8>> {
    let mut found = None;
    walk(&readable_text(xml), |event, _, _| {
        if let Event::Start(e) | Event::Empty(e) = event {
            found = Some(e.local_name().as_ref().to_vec());
        }
        found.is_none()
    });
    found
}

/// The values of the attribute `key` of every element `name`.
fn values_of(xml: &[u8], name: &[u8], key: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    walk(&readable_text(xml), |event, _, _| {
        if let Event::Start(e) | Event::Empty(e) = event
            && e.name().as_ref() == name
        {
            let ids = e.attributes().flatten().filter(|a| a.key.as_ref() == key);
            found.extend(ids.filter_map(|a| Some(a.unescape_value().ok()?.into_owned())));
        }
        true
    });
    found
}

// -------------------------------------------------------------- connections

/// The parts that stand in for lost ones: one of a kind serves all.
struct StandIns {
    image: String,
    header: String,
    footer: String,
    used: HashSet<&'static str>,
}

impl StandIns {
    /// The id under which `rows` name the stand-in for `word`.
    fn id_in(&mut self, word: &'static str, rows: &mut Vec<Relationship>) -> String {
        self.used.insert(word);
        let part = match word {
            "header" => &self.header,
            "footer" => &self.footer,
            _ => &self.image,
        };
        row_to(part, word, rows)
    }
}

/// The id of the row of `rows` that leads to `part`; a new row when there is none.
fn row_to(part: &str, word: &str, rows: &mut Vec<Relationship>) -> String {
    let target = format!("/{part}");
    if let Some(row) = rows.iter().find(|r| r.target == target) {
        return row.id.clone();
    }
    let id = RelIds::new(rows.iter().map(|r| r.id.clone())).mint();
    let rel_type = match word {
        "core" => {
            "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"
                .to_string()
        }
        "app" => format!("{REL_BASE}extended-properties"),
        word => format!("{REL_BASE}{word}"),
    };
    rows.push(Relationship {
        id: id.clone(),
        rel_type,
        target,
        target_mode: TargetMode::Internal,
    });
    id
}

/// An open element of [`settled`].
struct Open {
    at: usize,
    object: bool,
    graphic: bool,
    goes: bool,
}

/// `xml` in which every id has its row; `None` when that was so before.
fn settled(xml: &[u8], rows: &mut Vec<Relationship>, stand_ins: &mut StandIns) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(xml.len());
    let mut open: Vec<Open> = Vec::new();
    let mut changed = false;
    let known: HashSet<String> = rows.iter().map(|r| r.id.clone()).collect();
    let mut minted: HashMap<&'static str, String> = HashMap::new();
    walk(xml, |event, raw, _| {
        let (e, empty) = match event {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) => {
                match open.pop() {
                    Some(o) if o.goes => out.truncate(o.at),
                    _ => out.extend_from_slice(raw),
                }
                return true;
            }
            _ => {
                out.extend_from_slice(raw);
                return true;
            }
        };
        let name = e.name();
        let name = name.as_ref();
        let mut goes = false;
        let mut new_ids: Vec<(Vec<u8>, Option<String>)> = Vec::new();
        for a in e.attributes().flatten() {
            let key = a.key.as_ref();
            let id = a.unescape_value().unwrap_or_default();
            let is_id = key.starts_with(b"r:") || key == b"o:relid";
            if !is_id || id.is_empty() || known.contains(&*id) {
                continue;
            }
            let stand_in = match name {
                b"a:blip" | b"v:imagedata" => Some("image"),
                b"w:headerReference" => Some("header"),
                b"w:footerReference" => Some("footer"),
                _ => None,
            };
            match stand_in {
                Some(word) => {
                    let id = minted
                        .entry(word)
                        .or_insert_with(|| stand_ins.id_in(word, rows));
                    new_ids.push((key.to_vec(), Some(id.clone())));
                }
                None if name == b"w:hyperlink" => new_ids.push((key.to_vec(), None)),
                None => goes = true,
            }
        }
        changed |= goes || !new_ids.is_empty();
        /* A chart, a diagram: what stands in the frame IS the object. */
        if goes && open.last().is_some_and(|o| o.graphic) {
            if let Some(object) = open.iter_mut().find(|o| o.object) {
                object.goes = true;
            }
            goes = false;
        }
        let at = out.len();
        if !(goes && empty) {
            let tag = if new_ids.is_empty() {
                Cow::Borrowed(raw)
            } else {
                Cow::Owned(tag_with(e, empty, |key, value| {
                    match new_ids.iter().find(|(k, _)| k == key) {
                        Some((_, id)) => id.as_ref().map(|id| Cow::Owned(id.clone().into_bytes())),
                        None => Some(Cow::Borrowed(value)),
                    }
                }))
            };
            out.extend_from_slice(&tag);
        }
        if !empty {
            open.push(Open {
                at,
                object: matches!(
                    name,
                    b"w:drawing" | b"w:pict" | b"w:object" | b"mc:AlternateContent"
                ),
                graphic: name == b"a:graphicData",
                goes,
            });
        }
        true
    });
    changed.then_some(out)
}

fn rels_xml(rows: &[Relationship]) -> Vec<u8> {
    let mut out = format!(
        "{DECLARATION}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
    );
    for row in rows {
        out.push_str("<Relationship Id=\"");
        push_escaped_attr(&row.id, &mut out);
        out.push_str("\" Type=\"");
        push_escaped_attr(&row.rel_type, &mut out);
        out.push_str("\" Target=\"");
        push_escaped_attr(&row.target, &mut out);
        out.push_str(match row.target_mode {
            TargetMode::Internal => "\"/>",
            TargetMode::External => "\" TargetMode=\"External\"/>",
        });
    }
    out.push_str("</Relationships>");
    out.into_bytes()
}

fn types_xml(types: &ContentTypes) -> Vec<u8> {
    let mut out = format!(
        "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">"
    );
    let defaults = types
        .defaults
        .iter()
        .map(|d| ("Default Extension", &d.extension, &d.content_type));
    let overrides = types
        .overrides
        .iter()
        .map(|o| ("Override PartName", &o.part_name, &o.content_type));
    for (row, name, content_type) in defaults.chain(overrides) {
        out.push_str(&format!("<{row}=\""));
        push_escaped_attr(name, &mut out);
        out.push_str("\" ContentType=\"");
        push_escaped_attr(content_type, &mut out);
        out.push_str("\"/>");
    }
    out.push_str("</Types>");
    out.into_bytes()
}

/// The parts for the reader, and the report of what was damaged.
type Reading = (Vec<(String, Vec<u8>)>, Vec<DocxWarning>);

/// What could be read of a damaged package.
pub(crate) struct Salvaged {
    parts: Vec<Part>,
    main: String,
    main_is_damaged: bool,
    max_depth: usize,
    damaged: Vec<(DamagedPart, String)>,
    /// The parts in `damaged`.
    reported: HashSet<String>,
}

impl Salvaged {
    pub(crate) fn of(bytes: &[u8], limits: &PackageLimits) -> Result<Self, DocxError> {
        let mut package = Salvaged {
            parts: unpacked(bytes, limits)?,
            main: String::new(),
            main_is_damaged: false,
            max_depth: limits.max_xml_depth,
            damaged: Vec::new(),
            reported: HashSet::new(),
        };
        package.main = package.main_part().ok_or_else(|| {
            DocxError::MalformedXml("nothing of the document's text can be read".to_string())
        })?;
        package.mend();
        package.connect();
        Ok(package)
    }

    /// The package with each reading of its main part, the most faithful one
    /// first: as it is, mended, its words alone.
    pub(crate) fn readings(self) -> impl Iterator<Item = Reading> {
        let Salvaged {
            parts,
            main,
            main_is_damaged,
            max_depth,
            damaged,
            ..
        } = self;
        let at = parts.iter().position(|p| p.name == main).unwrap_or(0);
        let mut entries: Vec<(String, Vec<u8>)> =
            parts.into_iter().map(|p| (p.name, p.data)).collect();
        (0..3).filter_map(move |reading| {
            let source = &entries.get(at)?.1;
            let mut damaged = damaged.clone();
            let xml = match reading {
                0 => source.clone(),
                1 => {
                    let mended = mended(source, max_depth)?;
                    let lost = (DamagedPart::Picture, main.clone());
                    if mended.lost_object && !damaged.contains(&lost) {
                        damaged.push(lost);
                    }
                    mended.xml
                }
                _ => words_only(source)?,
            };
            let mut warnings = Vec::new();
            if main_is_damaged || reading > 0 {
                warnings.push(DocxWarning::Damaged {
                    what: DamagedPart::Text,
                    parts: vec![main.clone()],
                });
            }
            for (what, part) in damaged {
                let same = warnings.iter_mut().find_map(|w| match w {
                    DocxWarning::Damaged { what: w, parts } if *w == what => Some(parts),
                    _ => None,
                });
                match same {
                    Some(parts) => parts.push(part),
                    None => warnings.push(DocxWarning::Damaged {
                        what,
                        parts: vec![part],
                    }),
                }
            }
            let source = std::mem::replace(&mut entries[at].1, xml);
            let read = entries.clone();
            entries[at].1 = source;
            Some((read, warnings))
        })
    }

    fn find(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    fn put(&mut self, name: &str, data: Vec<u8>) {
        let state = State::Whole;
        match self.parts.iter_mut().find(|p| p.name == name) {
            Some(part) => part.data = data,
            None => self.parts.push(Part {
                name: name.to_string(),
                data,
                state,
            }),
        }
    }

    fn names(&self) -> HashSet<String> {
        self.parts.iter().map(|p| p.name.clone()).collect()
    }

    fn report(&mut self, part: &str, what: DamagedPart) {
        if part != self.main && self.reported.insert(part.to_string()) {
            self.damaged.push((what, part.to_string()));
        }
    }

    /// The rows of the relationships of `source` (`""`: of the package).
    fn rows(&self, source: &str) -> Vec<Relationship> {
        let part = self.find(&rels_entry_name(source));
        let rows = part.and_then(|p| parse_relationships(&p.data).ok());
        rows.unwrap_or_default().items
    }

    /// The document: what the package says it is, else what looks like it.
    fn main_part(&self) -> Option<String> {
        let office = format!("{REL_BASE}officeDocument");
        let named = self
            .rows("")
            .into_iter()
            .filter(|r| same_uri(&r.rel_type, &office));
        named
            .filter_map(|r| target_candidates("", &r.target).ok())
            .flatten()
            .chain([DOC_XML.to_string()])
            .find(|n| self.find(n).is_some_and(|p| !p.data.is_empty()))
            .or_else(|| {
                let xml = self.parts.iter().filter(|p| is_xml(&p.name));
                let mut found = xml.filter(|p| root_name(&p.data).as_deref() == Some(b"document"));
                found.next().map(|p| p.name.clone())
            })
    }

    /// Every part whole again, or gone.
    fn mend(&mut self) {
        for mut part in std::mem::take(&mut self.parts) {
            let word = word_of(&part.name);
            let what = what_is(&part.name, word);
            let is_main = part.name == self.main;
            if part.state != State::Whole {
                self.report(&part.name, what);
                self.main_is_damaged |= is_main;
            }
            if is_xml(&part.name) {
                if part.state == State::Cut && !part.data.starts_with(b"\xFF\xFE") {
                    part.data.truncate(before_the_noise(&part.data).len());
                }
                let broken = part.state == State::Cut || beyond_repair(&part.data);
                if broken || (!is_main && is_refused(word, &part.data)) {
                    self.report(&part.name, what);
                    self.main_is_damaged |= is_main;
                    match mended(&part.data, self.max_depth) {
                        Some(mended) => {
                            part.data = mended.xml;
                            /* Beside what else the part lost (issue #1422). */
                            if mended.lost_object {
                                let lost = (DamagedPart::Picture, part.name.clone());
                                self.damaged.push(lost);
                            }
                        }
                        /* Its words may still be there. */
                        None if is_main => {}
                        None => continue,
                    }
                }
            } else if part.state == State::Cut {
                continue;
            }
            self.parts.push(part);
        }
    }

    fn free_name(&self, stem: &str, ending: &str) -> String {
        let names = (1..).map(|n: u32| format!("{stem}{n}{ending}"));
        names
            .into_iter()
            .find(|n| self.find(n).is_none())
            .unwrap_or_default()
    }

    /// Every id leads to a part, every part has its type.
    fn connect(&mut self) {
        let types = self
            .find(CONTENT_TYPES_PART)
            .map(|p| (parse_content_types(&p.data), p.state));
        let (types, types_are_whole) = match types {
            Some((Ok(types), state)) => (types, state == State::Whole),
            _ => (ContentTypes::default(), false),
        };
        let names = self.names();
        for lost in &types.overrides {
            let name = lost.part_name.trim_start_matches('/');
            if !names.contains(name) {
                self.report(name, what_is(name, word_of(name)));
            }
        }
        self.top_up_notes("footnotes", b"w:footnoteReference", b"w:footnote");
        self.top_up_notes("endnotes", b"w:endnoteReference", b"w:endnote");
        let mut stand_ins = StandIns {
            image: self.free_name("word/media/image", ".png"),
            header: self.free_name("word/header", ".xml"),
            footer: self.free_name("word/footer", ".xml"),
            used: HashSet::new(),
        };
        let has_rels = |p: &&Part| p.name.to_ascii_lowercase().ends_with(".rels");
        let sources: Vec<String> = [String::new()]
            .into_iter()
            .chain(
                self.parts
                    .iter()
                    .filter(|p| !has_rels(p))
                    .map(|p| p.name.clone()),
            )
            .filter(|n| n != CONTENT_TYPES_PART)
            .collect();
        let names = self.names();
        for source in sources {
            self.connect_part(&source, &names, &mut stand_ins);
        }
        for word in std::mem::take(&mut stand_ins.used) {
            let story = |root: &str| {
                format!("{DECLARATION}<w:{root} xmlns:w=\"{W}\"><w:p/></w:{root}>").into_bytes()
            };
            match word {
                "header" => self.put(&stand_ins.header, story("hdr")),
                "footer" => self.put(&stand_ins.footer, story("ftr")),
                _ => self.put(&stand_ins.image, GREY_PICTURE.to_vec()),
            }
        }
        self.settle_types(types, types_are_whole);
    }

    /// The relationships of one part, and the ids in it.
    fn connect_part(&mut self, source: &str, names: &HashSet<String>, stand_ins: &mut StandIns) {
        let rels_name = rels_entry_name(source);
        let damaged = self.reported.contains(&rels_name);
        let had = self.rows(source);
        let leads_somewhere = |row: &Relationship| {
            row.target_mode == TargetMode::External
                || target_candidates(source, &row.target)
                    .map_or(true, |found| found.iter().any(|n| names.contains(n)))
        };
        let (mut rows, lost): (Vec<_>, Vec<_>) = had.iter().cloned().partition(leads_somewhere);
        for lost in &lost {
            let word = lost.rel_type.rsplit('/').next().unwrap_or_default();
            let names = target_candidates(source, &lost.target).unwrap_or_default();
            if let Some(name) = names.first() {
                self.report(name, what_is(name, word));
            }
        }
        if source.is_empty() {
            let main = self.main.clone();
            let leads = |r: &Relationship| {
                target_candidates("", &r.target).is_ok_and(|names| names.contains(&main))
            };
            if !rows.iter().any(leads) {
                row_to(&main, "officeDocument", &mut rows);
            }
        }
        /* What a part holds only by its kind, no id names it. */
        if damaged || self.find(&rels_name).is_none() {
            let of_the_package = |word: &str| matches!(word, "core" | "app");
            let by_kind = |word: &str| {
                kind_of(word).is_some_and(|k| !matches!(k.0, "header" | "footer" | "chart"))
            };
            /* One of each kind; a glossary has its own. */
            let mut seen: HashSet<&str> = HashSet::new();
            let is_theirs = |p: &&Part| {
                let word = word_of(&p.name);
                is_xml(&p.name)
                    && !p.name.contains("/glossary/")
                    && by_kind(word)
                    && if source.is_empty() {
                        of_the_package(word)
                    } else {
                        !of_the_package(word)
                    }
            };
            if source.is_empty() || source == self.main {
                let known: HashSet<String> = rows
                    .iter()
                    .flat_map(|r| target_candidates(source, &r.target).unwrap_or_default())
                    .collect();
                for part in self.parts.iter().filter(is_theirs) {
                    let word = word_of(&part.name);
                    if seen.insert(word) && !known.contains(&part.name) {
                        row_to(&part.name, word, &mut rows);
                    }
                }
            }
        }
        let story = self.find(source).filter(|p| is_xml(&p.name));
        let xml = story.and_then(|p| settled(&readable_text(&p.data), &mut rows, stand_ins));
        if let Some(xml) = xml {
            if had.len() == rows.len() {
                self.report(source, DamagedPart::Other);
            }
            self.put(source, xml);
        }
        if rows != had {
            self.put(&rels_name, rels_xml(&rows));
        }
    }

    /// A note for every mark in the text; the separators the settings name.
    fn top_up_notes(&mut self, word: &str, mark: &[u8], note: &[u8]) {
        let ids = |package: &Self, name: &str, element: &[u8]| {
            let part = package.find(name);
            part.map_or_else(Vec::new, |p| values_of(&p.data, element, b"w:id"))
        };
        let here = |p: &&Part| is_xml(&p.name) && word_of(&p.name) == word;
        let name = self.parts.iter().find(here).map(|p| p.name.clone());
        let name = name.unwrap_or_else(|| format!("word/{word}.xml"));
        let marks = ids(self, &self.main, mark);
        if marks.is_empty() {
            return;
        }
        let have: HashSet<String> = ids(self, &name, note).into_iter().collect();
        let types = [
            " w:type=\"separator\"",
            " w:type=\"continuationSeparator\"",
            " w:type=\"continuationNotice\"",
        ];
        let separators = ids(self, "word/settings.xml", note).into_iter().zip(types);
        let mut seen: HashSet<String> = HashSet::new();
        let mut added = String::new();
        let element = String::from_utf8_lossy(note).into_owned();
        for (id, note_type) in separators.chain(marks.into_iter().map(|id| (id, ""))) {
            if id.parse::<i64>().is_ok() && !have.contains(&id) && seen.insert(id.clone()) {
                added.push_str(&format!(
                    "<{element}{note_type} w:id=\"{id}\"><w:p/></{element}>"
                ));
            }
        }
        if added.is_empty() {
            return;
        }
        self.report(&name, DamagedPart::Story);
        let had = self.find(&name).map(|p| p.data.clone()).unwrap_or_default();
        let end = had.windows(2).rposition(|w| w == b"</");
        let xml = match end {
            Some(end) => [&had[..end], added.as_bytes(), &had[end..]].concat(),
            None => {
                format!("{DECLARATION}<w:{word} xmlns:w=\"{W}\">{added}</w:{word}>").into_bytes()
            }
        };
        self.put(&name, xml);
        let main = self.main.clone();
        let mut rows = self.rows(&main);
        let known = |r: &Relationship| {
            target_candidates(&main, &r.target).is_ok_and(|names| names.contains(&name))
        };
        if !rows.iter().any(known) {
            row_to(&name, word, &mut rows);
            self.put(&rels_entry_name(&main), rels_xml(&rows));
        }
    }

    /// A type for every part, none for a part that is not there.
    fn settle_types(&mut self, mut types: ContentTypes, whole: bool) {
        let had = types.defaults.len() + types.overrides.len();
        let names = self.names();
        let mut named: HashSet<String> = HashSet::new();
        types.overrides.retain(|o| {
            names.contains(o.part_name.trim_start_matches('/')) && named.insert(o.part_name.clone())
        });
        /* They are looked through for every part; what is cut off and needed
        comes back below. */
        types.defaults.truncate(MAX_DEFAULT_TYPES);
        let gone = types.defaults.len() + types.overrides.len() < had;
        let mut added = false;
        for part in self.parts.iter().filter(|p| p.name != CONTENT_TYPES_PART) {
            let part_name = format!("/{}", part.name);
            let named = named.contains(&part_name);
            let content_type = if part.name == self.main {
                Some("officedocument.wordprocessingml.document.main")
            } else {
                kind_of(word_of(&part.name)).map(|k| k.2)
            };
            let content_type =
                content_type.filter(|_| is_xml(&part.name) && !part.name.ends_with(".rels"));
            if let Some(content_type) = content_type.filter(|_| !named) {
                let content_type = format!("application/vnd.openxmlformats-{content_type}+xml");
                if types.lookup(&part_name) != Some(content_type.as_str()) {
                    types.overrides.push(OverrideType {
                        part_name,
                        content_type,
                    });
                    added = true;
                }
            } else if types.lookup(&part_name).is_none() {
                let extension = part.name.rsplit('.').next().unwrap_or_default().to_string();
                let content_type = match extension.as_str() {
                    "rels" => "application/vnd.openxmlformats-package.relationships+xml",
                    "xml" => "application/xml",
                    _ => image_mime(&part.name, &part.data),
                };
                let content_type = content_type.to_string();
                types.defaults.push(DefaultType {
                    extension,
                    content_type,
                });
                added = true;
            }
        }
        if !whole || gone || added {
            self.put(CONTENT_TYPES_PART, types_xml(&types));
        }
    }
}
