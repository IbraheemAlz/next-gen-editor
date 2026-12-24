//! What a document shows that is a part of its own - pictures (issue #135),
//! charts and whatever else an object names - and the package does not
//! declare where it is shown.
//!
//! `write_docx` re-emits the source package's sibling entries verbatim. This
//! module plans the additive OPC plumbing for the rest. A story refers to a
//! part in one of three ways ([`Reference`]):
//!
//! * a picture the user inserted, by its key in `DocumentTree::media`
//!   (`nge_img_1`): a new `word/media/*` part;
//! * a picture the reader resolved (`media_key`, issue #188), with the
//!   relationship id of the part it was read from. Pasted into another part
//!   that id means nothing, or another part (issue #222);
//! * a pasted object by the NAME of the part, where its bytes have a
//!   relationship id otherwise: `r:embed="/word/media/image2.png"`. An
//!   `r:id` never looks like that. The part is the package's, or one the
//!   paste brought (`DocumentTree::media`, under that name without the `/`).
//!   A picture that is only linked has no part: what names it is a row of
//!   the package, `r:link="/word/document.xml#rId7"`
//!   ([`Package::linked_pictures`], issue #1236).
//!
//! A reference the package already declares where it stands is left as it is,
//! so imported pictures keep their ids and their parts byte-identical. The
//! others get a row in their own story part. Each keeps its id when that is
//! one of Word's and the part has no other use for it, so that markup which
//! is replayed still says the truth; else it gets the id its part has for the
//! picture, else a Word-shaped `rIdN` above the highest `rIdN` of EVERY
//! `.rels` part of the package (one id that is free in all scopes at once).
//! The writer puts the ids into a copy of the tree
//! ([`MediaPlan::applied_to`]), then splices the rows and the parts.
//!
//! A save WITHOUT the source package (a document made here, a recovered one
//! whose package was lost, a fragment for the clipboard) is planned the same
//! way: no part has rows, so every picture gets one where it stands.
//!
//! Unreferenced media (a picture inserted then deleted) is not written.

use crate::chart_edit::{WORKBOOK_CONTENT_TYPE, own_workbooks};
use crate::opc::archive::media_entry;
use crate::opc::part_names::{PartNames, rels_entry_name};
use crate::opc::relationships::{Relationship, TargetMode, parse_relationships};
use crate::opc::rows::{NewType, RelIds};
use crate::schema::family::same_uri;
use engine::drawing::{Drawing, ShapeFill};
use engine::media::SharedBytes;
use engine::{Block, DocumentTree, ImageBlob, InlineKind, InlineObject, NoteKind};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

pub(crate) const IMAGE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
pub(crate) const CHART_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
pub(crate) const CHART_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

pub(crate) const RELS_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-package.relationships+xml";

/// The part of the package a story is in: each has a scope of relationship
/// ids of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoryPart {
    Body,
    /// Header part by its `word/_rels/document.xml.rels` id.
    Header(String),
    Footer(String),
    Footnotes,
    Endnotes,
}

impl StoryPart {
    /// The archive entry of the part, `None` for one the package has not:
    /// `main_rows` are the rows of its main part.
    pub(crate) fn entry(
        &self,
        names: &PartNames,
        main_rows: &[(Relationship, Option<String>)],
    ) -> Option<String> {
        match self {
            StoryPart::Body => Some(names.main.clone()),
            StoryPart::Header(rid) | StoryPart::Footer(rid) => {
                let (_, entry) = main_rows.iter().find(|(r, _)| r.id == *rid)?;
                entry.clone()
            }
            StoryPart::Footnotes => Some(names.footnotes.clone()),
            StoryPart::Endnotes => Some(names.endnotes.clone()),
        }
    }
}

/// How a story refers to a part.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Reference {
    /// A picture by its key in `DocumentTree::media`, its `rel_id`.
    Key(String),
    /// A picture by a relationship id and the part it was read with.
    Picture { rel_id: String, part: String },
    /// A part by its name, in the bytes of an object.
    Named(String),
}

impl Reference {
    /// The relationship id it says, whatever that means where it stands.
    fn own_id(&self) -> Option<&String> {
        match self {
            Reference::Key(id) | Reference::Picture { rel_id: id, .. } => Some(id),
            Reference::Named(_) => None,
        }
    }

    /// The part it means, or its key in `DocumentTree::media`.
    fn part_or_key(&self) -> &String {
        match self {
            Reference::Key(name) | Reference::Named(name) => name,
            Reference::Picture { part, .. } => part,
        }
    }
}

/// One part the package does not hold yet.
#[derive(Debug, Clone)]
pub(crate) struct NewPart {
    /// Archive entry name, `word/media/imageK.<ext>`.
    pub entry_name: String,
    kind: PartKind,
    pub data: SharedBytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartKind {
    /// The extension, and the content type of its `<Default>` row.
    Picture(&'static str, &'static str),
    Chart,
    /// The rels of a copied chart: they lead to its workbook.
    Rels,
    /// Issue #947 — the workbook an edited copy of a chart has for itself.
    Workbook,
}

impl PartKind {
    fn of(blob: &ImageBlob) -> Self {
        if blob.content_type == CHART_CONTENT_TYPE {
            return PartKind::Chart;
        }
        let (extension, content_type) = media_extension_and_type(&blob.content_type);
        PartKind::Picture(extension, content_type)
    }

    fn rel_type(self) -> &'static str {
        match self {
            PartKind::Picture(..) => IMAGE_REL_TYPE,
            PartKind::Chart | PartKind::Rels | PartKind::Workbook => CHART_REL_TYPE,
        }
    }
}

impl NewPart {
    /// The content-type row the package needs for the part.
    pub(crate) fn type_row(&self) -> NewType<'_> {
        match self.kind {
            PartKind::Picture(extension, content_type) => NewType::Default {
                extension,
                content_type,
            },
            PartKind::Chart => NewType::Override {
                part: self.entry_name.as_str().into(),
                content_type: CHART_CONTENT_TYPE,
            },
            PartKind::Rels => NewType::Default {
                extension: "rels",
                content_type: RELS_CONTENT_TYPE,
            },
            PartKind::Workbook => NewType::Default {
                extension: "xlsx",
                content_type: WORKBOOK_CONTENT_TYPE,
            },
        }
    }
}

/// The `Target` that leads from `source_part` to `entry`.
pub(crate) fn target_from(source_part: &str, entry: &str) -> String {
    let dir = source_part.rfind('/').map_or(0, |at| at + 1);
    let (up, below) = match entry.strip_prefix(&source_part[..dir]) {
        Some(below) => ("", below),
        None => ("/", entry),
    };
    let mut target = String::from(up);
    let hex = |at: usize| below.as_bytes().get(at).is_some_and(u8::is_ascii_hexdigit);
    for (at, c) in below.char_indices() {
        /* What a target cannot say as it is (OPC 9.2). A name that is escaped
        already, as a part's name should be, is the target. */
        match c {
            '%' if hex(at + 1) && hex(at + 2) => target.push(c),
            ' ' | '%' | '#' | '?' => target.push_str(&format!("%{:02X}", u32::from(c))),
            c => target.push(c),
        }
    }
    target
}

/// A relationship a story part gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedRow {
    pub id: String,
    pub rel_type: String,
    /// Archive entry name of the part it leads to.
    pub entry: String,
    /// It leads out of the package, and `entry` is the address.
    pub external: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MediaPlan {
    pub parts: Vec<NewPart>,
    pub rows: BTreeMap<StoryPart, Vec<PlannedRow>>,
    /// The ids that take the place of a reference, story part by story part.
    ids: BTreeMap<StoryPart, BTreeMap<Reference, String>>,
}

/// Derive the extension a `word/media/*` part uses from its MIME type, and
/// the content type its `<Default>` row declares. Unrecognised types fall
/// back to `bin` / `application/octet-stream`.
pub(crate) fn media_extension_and_type(content_type: &str) -> (&'static str, &'static str) {
    match content_type.trim().to_ascii_lowercase().as_str() {
        "image/png" => ("png", "image/png"),
        "image/jpeg" | "image/jpg" => ("jpeg", "image/jpeg"),
        "image/gif" => ("gif", "image/gif"),
        "image/webp" => ("webp", "image/webp"),
        "image/bmp" => ("bmp", "image/bmp"),
        "image/tiff" => ("tiff", "image/tiff"),
        "image/x-emf" | "image/emf" => ("emf", "image/x-emf"),
        "image/x-wmf" | "image/wmf" => ("wmf", "image/x-wmf"),
        "image/x-pict" | "image/pict" => ("pict", "image/x-pict"),
        "image/svg+xml" => ("svg", "image/svg+xml"),
        _ => ("bin", "application/octet-stream"),
    }
}

/// The places in `xml` that name a part where a relationship id belongs: the
/// range between the quotes, and the part.
fn names_in(xml: &[u8]) -> Vec<(Range<usize>, String)> {
    /// `r:embed` and its like.
    const LONGEST_ATTRIBUTE: usize = 32;
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = xml[from..].windows(3).position(|w| w == b"=\"/") {
        let equals = from + at;
        let start = equals + 2;
        let Some(len) = xml[start..].iter().position(|b| *b == b'"') else {
            break;
        };
        let end = start + len;
        from = end;
        let before = &xml[equals.saturating_sub(LONGEST_ATTRIBUTE)..equals];
        let name = before.rsplit(u8::is_ascii_whitespace).next();
        if name.is_some_and(|n| n.starts_with(b"r:"))
            && let Ok(value) = std::str::from_utf8(&xml[start + 1..end])
            && let Ok(part) = quick_xml::escape::unescape(value)
        {
            out.push((start..end, part.into_owned()));
        }
    }
    out
}

/// `xml` with the ids of `ids` where it names a part; whether it did. Not a
/// byte longer or shorter: what is behind stays where the ranges of a text box
/// have it.
fn with_ids(xml: &mut [u8], ids: &BTreeMap<Reference, String>) -> bool {
    let mut any = false;
    for (range, part) in names_in(xml) {
        let Some(id) = ids.get(&Reference::Named(part)) else {
            continue;
        };
        /* The closing quote too: white space may follow it. */
        let place = &mut xml[range.start..=range.end];
        if id.len() < place.len() {
            place.fill(b' ');
            place[..id.len()].copy_from_slice(id.as_bytes());
            place[id.len()] = b'"';
            any = true;
        }
    }
    any
}

/// Every reference in `blocks`: in table cells and in the texts of boxes and
/// shapes too, which belong to the part they are in.
fn collect<'a>(blocks: impl Iterator<Item = &'a Block>, out: &mut BTreeSet<Reference>) {
    let mut open: Vec<&Block> = blocks.collect();
    let named = |xml: &[u8], out: &mut BTreeSet<Reference>| {
        out.extend(names_in(xml).into_iter().map(|(_, p)| Reference::Named(p)));
    };
    while let Some(b) = open.pop() {
        match b {
            Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    match &io.kind {
                        InlineKind::Image {
                            rel_id, media_key, ..
                        } if !rel_id.is_empty() => {
                            out.insert(match media_key {
                                None => Reference::Key(rel_id.clone()),
                                Some(part) => Reference::Picture {
                                    rel_id: rel_id.clone(),
                                    part: part.clone(),
                                },
                            });
                        }
                        InlineKind::TextBox { story, .. } => {
                            for xml in crate::parts::textbox::markup_kept(story) {
                                named(xml.as_bytes(), out);
                            }
                        }
                        _ => {}
                    }
                    open.extend(io.stories().flat_map(|story| &story.body));
                    if let Some(drawing) = minted_drawing(io) {
                        out.extend(drawing.media_keys().map(|key| Reference::Key(key.into())));
                    }
                    named(&crate::schema::picture_swap::markup_to_write(io), out);
                }
            }
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                open.extend(cells.flat_map(|c| &c.blocks));
            }
        }
    }
}

/// Issue #1237 — by part, the relationships of the files that pictures of
/// `doc` showed before another file took their place.
pub(crate) fn replaced_files(doc: &DocumentTree) -> Vec<(StoryPart, HashSet<String>)> {
    let mut out = Vec::new();
    let mut add = |part: StoryPart, blocks: Vec<&Block>| {
        let (mut open, mut found) = (blocks, HashSet::new());
        while let Some(b) = open.pop() {
            match b {
                Block::Paragraph(p) => {
                    for io in &p.inline_objects {
                        crate::schema::picture_swap::old_files(io, &mut found);
                        open.extend(io.stories().flat_map(|story| &story.body));
                    }
                }
                Block::Table(t) => {
                    let cells = t.rows.iter().flat_map(|r| &r.cells);
                    open.extend(cells.flat_map(|c| &c.blocks));
                }
            }
        }
        if !found.is_empty() {
            out.push((part, found));
        }
    };
    add(StoryPart::Body, doc.blocks.iter().collect());
    doc.for_each_referenced_story(&mut |header, rid, blocks| {
        let part = match header {
            true => StoryPart::Header(rid.to_string()),
            false => StoryPart::Footer(rid.to_string()),
        };
        add(part, blocks.iter().collect());
    });
    out
}

/// The drawing of an object that is written from it: one without source
/// bytes, which would name their pictures by the ids of their own package.
fn minted_drawing(io: &InlineObject) -> Option<&Drawing> {
    let source = match &io.kind {
        InlineKind::TextBox { story, .. } => story.source_xml.is_some(),
        _ => io.source_xml.is_some(),
    };
    io.drawing.as_deref().filter(|_| !source)
}

/// `(story part, its references)` for every part the writer can emit: the
/// body, each referenced header / footer, both note parts with the notes a
/// save writes.
fn references_by_part(doc: &DocumentTree) -> Vec<(StoryPart, BTreeSet<Reference>)> {
    let mut out = Vec::new();
    let mut found = BTreeSet::new();
    collect(doc.blocks.iter(), &mut found);
    out.push((StoryPart::Body, found));
    doc.for_each_referenced_story(&mut |header, rid, blocks| {
        let mut found = BTreeSet::new();
        collect(blocks.iter(), &mut found);
        let part = if header {
            StoryPart::Header(rid.to_string())
        } else {
            StoryPart::Footer(rid.to_string())
        };
        out.push((part, found));
    });
    /* Issue #1117 — a deleted note takes its pictures along. */
    let referred = doc.all_note_reference_anchors();
    for (part, kind) in [
        (StoryPart::Footnotes, NoteKind::Footnote),
        (StoryPart::Endnotes, NoteKind::Endnote),
    ] {
        let mut found = BTreeSet::new();
        let notes = crate::writer::written_notes(kind, doc, &referred);
        collect(notes.iter().flat_map(|(_, s)| &s.body), &mut found);
        out.push((part, found));
    }
    out
}

/// What the pictures of `doc` weigh in the package a save writes: the ones it
/// shows, and every one that came with its file (written back whatever became
/// of the text, but for a deleted note's).
pub fn saved_media_bytes(doc: &DocumentTree) -> u64 {
    let found = references_by_part(doc);
    let shown: HashSet<&String> = found
        .iter()
        .flat_map(|(_, found)| found)
        .map(Reference::part_or_key)
        .collect();
    let written = |key: &String| key.contains('/') || shown.contains(key);
    let blobs = doc.media.iter().filter(|(key, _)| written(key));
    blobs.map(|(_, blob)| blob.data.len() as u64).sum()
}

/// Issue #225 — whether `row` is that of a picture whose file is not in the
/// package.
pub(crate) fn is_linked_picture(row: &Relationship) -> bool {
    row.target_mode == TargetMode::External && same_uri(&row.rel_type, IMAGE_REL_TYPE)
}

/// The parts of a package by name, and what leads where.
pub(crate) struct Package<'a> {
    parts: HashMap<&'a str, &'a [u8]>,
}

impl<'a> Package<'a> {
    pub(crate) fn new(parts: impl Iterator<Item = (&'a str, &'a [u8])>) -> Self {
        Package {
            parts: parts.collect(),
        }
    }

    pub(crate) fn of_entries(entries: &'a [(String, Vec<u8>)]) -> Self {
        Self::new(entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())))
    }

    pub(crate) fn part(&self, entry: &str) -> Option<&'a [u8]> {
        self.parts.get(entry).copied()
    }

    pub(crate) fn holds(&self, entry: &str) -> bool {
        self.parts.contains_key(entry)
    }

    /// Whether every part the rels `rels` name by their full names is here,
    /// or one of the `own` ones.
    fn holds_all(&self, rels: &[u8], own: &[(String, &ImageBlob)]) -> bool {
        parse_relationships(rels).is_ok_and(|rels| {
            let mut targets = rels.items.iter().map(|r| r.target.strip_prefix('/'));
            let there = |e: &str| self.holds(e) || own.iter().any(|(n, _)| n == e);
            targets.all(|entry| entry.is_some_and(there))
        })
    }

    /// Every part a relationship leads to, with the type of it.
    pub(crate) fn leads_to(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let mut names: Vec<&str> = self.parts.keys().copied().collect();
        names.sort_unstable();
        for rels in names.into_iter().filter(|n| n.ends_with(".rels")) {
            for (row, entry) in self.rows_of(&rels.replacen("_rels/", "", 1).replace(".rels", "")) {
                if let Some(entry) = entry {
                    out.entry(entry).or_insert(row.rel_type);
                }
            }
        }
        out
    }

    /// Issue #1236 — the row of every picture a part only links to, by the
    /// name pasted markup has for it: that of the part, `#`, its id.
    pub(crate) fn linked_pictures(&self) -> BTreeMap<String, Relationship> {
        let mut out = BTreeMap::new();
        for rels in self.parts.keys().filter(|n| n.ends_with(".rels")) {
            let part = rels.replacen("_rels/", "", 1).replace(".rels", "");
            let rows = self.rows_of(&part).into_iter().map(|(row, _)| row);
            let rows = rows.filter(is_linked_picture);
            out.extend(rows.map(|row| (format!("{part}#{}", row.id), row)));
        }
        out
    }

    /// The rows of `part`'s rels, each with the entry it leads to (what is
    /// outside of the package has none).
    pub(crate) fn rows_of(&self, part: &str) -> Vec<(Relationship, Option<String>)> {
        let Some(bytes) = self.part(&rels_entry_name(part)) else {
            return Vec::new();
        };
        let rows = parse_relationships(bytes).map(|r| r.items);
        rows.unwrap_or_default()
            .into_iter()
            .map(|r| {
                let internal = r.target_mode == TargetMode::Internal;
                let entry = internal.then(|| media_entry(&|n| self.holds(n), part, &r.target));
                (r, entry)
            })
            .collect()
    }
}

/// The chart part `xml`, which a paste wrote, without its workbook: the
/// package that has it is lost.
fn without_workbook(xml: &[u8]) -> Vec<u8> {
    let xml = String::from_utf8_lossy(xml);
    let cut = xml.find("<c:externalData").and_then(|from| {
        let end = "</c:externalData>";
        let to = match xml[from..].find(end) {
            Some(at) => from + at + end.len(),
            None => from + xml[from..].find("/>")? + 2,
        };
        Some([&xml[..from], &xml[to..]].concat())
    });
    cut.unwrap_or_else(|| xml.into_owned()).into_bytes()
}

/// `chart` and `7` of `word/charts/chart7.xml`: the number of an entry whose
/// name starts with `stem` in `dir`.
fn numbered(entry: &str, dir: &str, stem: &str) -> Option<u32> {
    let base = entry.strip_prefix(dir)?.strip_prefix(stem)?;
    base.split_once('.')?.0.parse().ok()
}

/// Names for new parts in one directory, above the highest one in use.
struct Numbered {
    dir: String,
    stem: &'static str,
    next: u64,
}

impl Numbered {
    fn new<'n>(dir: String, stem: &'static str, used: impl Iterator<Item = &'n String>) -> Self {
        let highest = used.filter_map(|n| numbered(n, &dir, stem)).max();
        Self {
            dir,
            stem,
            next: highest.map_or(1, |n| u64::from(n) + 1),
        }
    }

    fn mint(&mut self, extension: &str, taken: &HashSet<String>) -> String {
        loop {
            let name = format!("{}{}{}.{extension}", self.dir, self.stem, self.next);
            self.next += 1;
            if !taken.contains(&name.to_ascii_lowercase()) {
                return name;
            }
        }
    }
}

/// Plan the OPC additions for every part `doc` shows: `entries` are the
/// source archive's, without the main part.
pub(crate) fn plan_new_media(
    entries: &[(String, Vec<u8>)],
    doc: &DocumentTree,
    names: &PartNames,
) -> MediaPlan {
    let mut plan = MediaPlan::default();
    let referring = references_by_part(doc);
    let nothing_named = referring.iter().all(|(_, found)| found.is_empty());
    let mut charts = BTreeSet::new();
    doc.chart_parts(&mut charts);
    if nothing_named && charts.is_empty() {
        return plan;
    }
    let package = Package::of_entries(entries);
    /* Issue #947 — the workbooks only the document has, once each. A chart
    that came with the file is in no reference, its object says an id of the
    package; an edit may have given it a workbook of its own all the same
    (issue #1396). */
    let shown = referring.iter().flat_map(|(_, found)| found);
    let shown: BTreeSet<&String> = shown.map(Reference::part_or_key).chain(&charts).collect();
    let books = shown.into_iter().flat_map(|part| own_workbooks(doc, part));
    let books: BTreeMap<String, &ImageBlob> = books.filter(|(n, _)| !package.holds(n)).collect();
    plan.parts
        .extend(books.into_iter().map(|(entry_name, blob)| NewPart {
            entry_name,
            kind: PartKind::Workbook,
            data: blob.data.clone(),
        }));
    if nothing_named {
        return plan;
    }
    let main_rows = package.rows_of(&names.main);

    /* Every id already declared by ANY rels part, and every name one points
    at — issue #636: a row whose part is missing still names it, so a new
    picture under that name would show up in the missing one's place. */
    let mut taken_ids: Vec<String> = Vec::new();
    let mut leads_to: BTreeMap<String, String> = BTreeMap::new();
    for (name, bytes) in entries {
        if name.ends_with(".rels")
            && let Ok(rels) = parse_relationships(bytes)
        {
            let source_part = name.replacen("_rels/", "", 1);
            for r in rels.items {
                if r.target_mode == TargetMode::Internal {
                    let entry = media_entry(&|n| package.holds(n), &source_part, &r.target);
                    leads_to.entry(entry).or_insert(r.rel_type);
                }
                taken_ids.push(r.id);
            }
        }
    }
    /* And every id a section or a reference says already: it may keep it. */
    let stories = || doc.headers.keys().chain(doc.footers.keys());
    let said = referring.iter().flat_map(|(_, found)| found);
    taken_ids.extend(stories().chain(said.filter_map(Reference::own_id)).cloned());
    let mut rel_ids = RelIds::new(taken_ids);
    let taken: HashSet<String> = entries
        .iter()
        .map(|(n, _)| n.to_ascii_lowercase())
        .collect();
    let part_dir = names.main.rsplit_once('/').map_or("", |(d, _)| d);
    let below = |dir: &str| match part_dir {
        "" => format!("{dir}/"),
        d => format!("{d}/{dir}/"),
    };
    let used = || entries.iter().map(|(n, _)| n).chain(leads_to.keys());
    let mut pictures = Numbered::new(below("media"), "image", used());
    let mut charts = Numbered::new(below("charts"), "chart", used());

    /* The row a key names. A document this editor wrote without a package has
    `nge_img_1` for an id, and the next picture put into it gets that very key:
    only the picture itself is meant. And only a picture's row: the id of one
    its own part lost may be the styles of the body. */
    let shown = |r: &Relationship| {
        let types = [IMAGE_REL_TYPE, CHART_REL_TYPE];
        types.iter().any(|t| same_uri(&r.rel_type, t))
    };
    let key_row = |rows: &[(Relationship, Option<String>)], key: &str| {
        let (_, entry) = rows.iter().find(|(r, _)| r.id == key && shown(r))?;
        let there = entry.as_deref().and_then(|e| package.part(e));
        let same = match (doc.media.get(key), there) {
            (Some(blob), Some(bytes)) => *blob.data == *bytes,
            _ => true,
        };
        same.then(|| entry.clone())
    };

    /* Issue #1236 — the pictures that are only linked. */
    let mut found = referring.iter().flat_map(|(_, found)| found);
    let linked = match found.any(|r| matches!(r, Reference::Named(name) if name.contains('#'))) {
        true => package.linked_pictures(),
        false => BTreeMap::new(),
    };

    /* The entry a part or a key is, with the type of its relationship; `None`
    for one neither the package nor the document holds. */
    let mut entry_of: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut id_of: HashMap<String, String> = HashMap::new();
    for (part, found) in referring {
        /* A header the engine copied starts with the rows of its model. */
        let rows_of = |part: &StoryPart| Some(package.rows_of(&part.entry(names, &main_rows)?));
        let rows = match &part {
            StoryPart::Body => main_rows.clone(),
            StoryPart::Header(rid) | StoryPart::Footer(rid) => {
                let copied = doc.copied_from(rid).map(str::to_string);
                let mut parts = std::iter::once(rid.clone()).chain(copied);
                let rows = parts.find_map(|rid| rows_of(&StoryPart::Header(rid)));
                rows.unwrap_or_default()
            }
            _ => rows_of(&part).unwrap_or_default(),
        };
        let mut used: HashSet<String> = rows.iter().map(|(r, _)| r.id.clone()).collect();
        if part == StoryPart::Body {
            used.extend(stories().cloned());
        }
        for reference in found {
            /* It says what it means where it stands. */
            let stands = match &reference {
                Reference::Key(id) => key_row(&rows, id).is_some(),
                Reference::Picture { rel_id, part } => rows
                    .iter()
                    .any(|(r, entry)| r.id == *rel_id && entry.as_ref() == Some(part)),
                Reference::Named(_) => false,
            };
            if stands {
                continue;
            }
            /* A package built around the keys declares them in the main part
            alone. */
            let declared = match &reference {
                Reference::Key(id) => key_row(&main_rows, id).flatten(),
                _ => None,
            };
            let part_or_key = declared.as_ref().unwrap_or(reference.part_or_key());
            let address = linked.get(part_or_key);
            let place = entry_of.entry(part_or_key.clone()).or_insert_with(|| {
                if let Some(row) = address {
                    return Some((row.target.clone(), row.rel_type.clone()));
                }
                if package.holds(part_or_key) {
                    let rel_type = match leads_to.get(part_or_key) {
                        /* Issue #223 — no other relationship shows one. */
                        _ if matches!(reference, Reference::Picture { .. }) => IMAGE_REL_TYPE,
                        Some(rel_type) => rel_type,
                        None if part_or_key.ends_with(".xml") => CHART_REL_TYPE,
                        None => IMAGE_REL_TYPE,
                    };
                    return Some((part_or_key.clone(), rel_type.to_string()));
                }
                let blob = doc.media.get(part_or_key)?;
                let kind = PartKind::of(blob);
                let entry_name = match kind {
                    PartKind::Picture(extension, _) => pictures.mint(extension, &taken),
                    PartKind::Chart | PartKind::Rels | PartKind::Workbook => {
                        charts.mint("xml", &taken)
                    }
                };
                let mut data = blob.data.clone();
                if let Some(rels) = doc.media.get(&rels_entry_name(part_or_key)) {
                    let rels = NewPart {
                        entry_name: rels_entry_name(&entry_name),
                        kind: PartKind::Rels,
                        data: rels.data.clone(),
                    };
                    if package.holds_all(&rels.data, &own_workbooks(doc, part_or_key)) {
                        plan.parts.push(rels);
                    } else {
                        data = without_workbook(&data).into();
                    }
                }
                plan.parts.push(NewPart {
                    entry_name: entry_name.clone(),
                    kind,
                    data,
                });
                Some((entry_name, kind.rel_type().to_string()))
            });
            let Some((entry, rel_type)) = place else {
                continue;
            };
            let planned = plan.rows.entry(part.clone()).or_default();
            let own = reference
                .own_id()
                .filter(|id| RelIds::is_word_shaped(id) && !used.contains(*id));
            let external = address.is_some();
            let there = rows.iter().find(|(row, e)| match external {
                true => is_linked_picture(row) && row.target == *entry,
                false => e.as_ref() == Some(entry),
            });
            let there = there.map(|(row, _)| &row.id);
            let same = |r: &&PlannedRow| r.external == external && r.entry == *entry;
            let there = there.or(planned.iter().find(same).map(|r| &r.id));
            let id = match (own, there) {
                (None, Some(id)) => id.clone(),
                (own, _) => {
                    let mint = || rel_ids.mint();
                    let id = match own {
                        Some(id) => id.clone(),
                        None => id_of.entry(entry.clone()).or_insert_with(mint).clone(),
                    };
                    used.insert(id.clone());
                    planned.push(PlannedRow {
                        id: id.clone(),
                        rel_type: rel_type.clone(),
                        entry: entry.clone(),
                        external,
                    });
                    id
                }
            };
            if reference.own_id() != Some(&id) {
                let ids = plan.ids.entry(part.clone()).or_default();
                ids.insert(reference, id);
            }
        }
    }
    plan.rows.retain(|_, rows| !rows.is_empty());
    plan
}

/// Put the ids of `ids` into `blocks`; whether one changed. What holds a
/// changed one is written from the model: its source bytes say another id.
fn put_ids(blocks: &mut [Block], ids: &BTreeMap<Reference, String>) -> bool {
    let mut any = false;
    for b in blocks {
        let mut here = false;
        match b {
            Block::Paragraph(p) => {
                for io in &mut p.inline_objects {
                    let minted = minted_drawing(io).is_some();
                    match &mut io.kind {
                        InlineKind::Image {
                            rel_id, media_key, ..
                        } if !rel_id.is_empty() => {
                            let reference = match media_key {
                                None => Reference::Key(rel_id.clone()),
                                Some(part) => Reference::Picture {
                                    rel_id: rel_id.clone(),
                                    part: part.clone(),
                                },
                            };
                            if let Some(id) = ids.get(&reference) {
                                rel_id.clone_from(id);
                                here = true;
                            }
                        }
                        InlineKind::TextBox { story, .. } => {
                            let inside = put_ids(&mut story.body, ids);
                            let mut named = false;
                            if let Some(xml) = story.source_xml.take() {
                                let mut bytes = xml.into_bytes();
                                named = with_ids(&mut bytes, ids);
                                story.source_xml = String::from_utf8(bytes).ok();
                            }
                            /* A pasted box says in its own bytes what it
                            shows, and has just been told. */
                            story.dirty |= inside && !named;
                            here |= inside || named;
                        }
                        _ => {}
                    }
                    if let Some(drawing) = io.drawing.as_mut().filter(|_| minted) {
                        let drawing = Arc::make_mut(drawing);
                        for shape in &mut drawing.shapes {
                            if let ShapeFill::Picture { key, .. } = &mut shape.fill
                                && let Some(id) = ids.get(&Reference::Key(key.clone()))
                            {
                                key.clone_from(id);
                                here = true;
                            }
                        }
                        for story in drawing.stories_mut() {
                            here |= put_ids(&mut story.body, ids);
                        }
                    }
                    if let Some(xml) = io.source_xml.as_mut() {
                        here |= with_ids(xml, ids);
                    }
                }
                p.dirty |= here;
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    here |= put_ids(&mut cell.blocks, ids);
                }
                t.dirty |= here;
            }
        }
        any |= here;
    }
    any
}

impl MediaPlan {
    /// The parts the plan leads to: by its rows, and by the relationships of
    /// a chart that was copied.
    pub(crate) fn entries(&self) -> impl Iterator<Item = String> + '_ {
        let rows = self.rows.values().flatten().filter(|r| !r.external);
        let rows = rows.map(|r| r.entry.clone());
        let rels = self.parts.iter().filter(|p| p.kind == PartKind::Rels);
        let targets = rels.filter_map(|p| parse_relationships(&p.data).ok());
        let targets = targets.flat_map(|rels| rels.items).map(|r| r.target);
        rows.chain(targets.filter_map(|t| Some(t.strip_prefix('/')?.to_string())))
    }

    /// The relationship ids the plan declares.
    pub(crate) fn minted_ids(&self) -> impl Iterator<Item = String> + '_ {
        self.rows.values().flatten().map(|r| r.id.clone())
    }

    /// `doc` with every reference the plan resolves as the id of its story
    /// part. Only the write path sees the copy; the live document keeps its
    /// own.
    pub(crate) fn applied_to<'d>(&self, doc: &'d DocumentTree) -> Cow<'d, DocumentTree> {
        if self.ids.is_empty() {
            return Cow::Borrowed(doc);
        }
        let mut out = doc.clone();
        for (part, ids) in &self.ids {
            match part {
                StoryPart::Body => {
                    for at in 0..out.blocks.len() {
                        let mut found = BTreeSet::new();
                        collect(out.blocks.get(at).into_iter(), &mut found);
                        if found.iter().any(|r| ids.contains_key(r))
                            && let Some(block) = out.blocks.get_mut(at)
                        {
                            put_ids(std::slice::from_mut(block), ids);
                        }
                    }
                }
                StoryPart::Header(rid) => {
                    put_ids(out.headers.get_mut(rid).map_or(&mut [], |b| b), ids);
                }
                StoryPart::Footer(rid) => {
                    put_ids(out.footers.get_mut(rid).map_or(&mut [], |b| b), ids);
                }
                StoryPart::Footnotes => {
                    for story in out.footnote_stories.values_mut() {
                        story.dirty |= put_ids(&mut story.body, ids);
                    }
                }
                StoryPart::Endnotes => {
                    for story in out.endnote_stories.values_mut() {
                        story.dirty |= put_ids(&mut story.body, ids);
                    }
                }
            }
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::ImageBlob;

    const RELS_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";

    fn rels(rows: &[(&str, &str)]) -> Vec<u8> {
        let mut s = RELS_HEAD.to_string();
        for (id, target) in rows {
            s.push_str(&format!(
                "<Relationship Id=\"{id}\" Type=\"{IMAGE_REL_TYPE}\" Target=\"{target}\"/>"
            ));
        }
        s.push_str("</Relationships>");
        s.into_bytes()
    }

    fn blob(data: &[u8]) -> ImageBlob {
        ImageBlob {
            content_type: "image/png".into(),
            data: data.to_vec().into(),
        }
    }

    /// A document whose first paragraph shows pictures of these ids and keys.
    fn doc_with(pictures: &[(&str, Option<&str>)]) -> DocumentTree {
        let mut doc = DocumentTree::from_paragraphs(["pic".to_string()]);
        for &(id, key) in pictures {
            let key = key.unwrap_or(id).to_string();
            doc.media.insert(key.clone(), blob(key.as_bytes()));
        }
        doc.blocks = [Block::Paragraph(shows(pictures))].into_iter().collect();
        doc
    }

    fn shows(pictures: &[(&str, Option<&str>)]) -> engine::Paragraph {
        engine::Paragraph {
            text: "\u{FFFC}".repeat(pictures.len()),
            inline_objects: pictures
                .iter()
                .enumerate()
                .map(|(i, (id, key))| engine::InlineObject {
                    at: i as u32 * 3,
                    kind: InlineKind::Image {
                        rel_id: id.to_string(),
                        width_emu: 10,
                        height_emu: 10,
                        media_key: key.map(str::to_string),
                        framing: Default::default(),
                    },
                    anchor: None,
                    source_xml: None,
                    drawing: None,
                    look: None,
                })
                .collect(),
            ..Default::default()
        }
    }

    /// The rows a part gets: an id and the part it leads to.
    fn rows(plan: &MediaPlan, part: &StoryPart) -> Vec<(String, String)> {
        let rows = plan.rows.get(part).into_iter().flatten();
        rows.inspect(|r| assert_eq!(r.rel_type, IMAGE_REL_TYPE))
            .map(|r| (r.id.clone(), r.entry.clone()))
            .collect()
    }

    fn led(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        let rows = rows.iter();
        rows.map(|(id, entry)| (id.to_string(), entry.to_string()))
            .collect()
    }

    /// The relationship ids of the pictures of the first paragraph.
    fn ids<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<String> {
        let first = blocks.into_iter().next().and_then(Block::as_paragraph);
        let objects = &first.expect("a paragraph").inline_objects;
        let id = |io: &engine::InlineObject| match &io.kind {
            InlineKind::Image { rel_id, .. } => rel_id.clone(),
            _ => String::new(),
        };
        objects.iter().map(id).collect()
    }

    /// A package with two pictures of the body and one of its header, which
    /// is `rId1` of the body and calls its picture `rId3` too.
    fn package() -> Vec<(String, Vec<u8>)> {
        vec![
            (
                PartNames::default().main_rels,
                rels(&[
                    ("rId1", "header1.xml"),
                    ("rId3", "media/image1.png"),
                    ("rId7", "media/image2.png"),
                ]),
            ),
            (
                "word/_rels/header1.xml.rels".to_string(),
                rels(&[("rId3", "media/image9.png"), ("rId12", "media/image4.png")]),
            ),
            ("word/header1.xml".to_string(), vec![0]),
            ("word/media/image1.png".to_string(), vec![0]),
            ("word/media/image2.png".to_string(), vec![0]),
            ("word/media/image9.png".to_string(), vec![0]),
        ]
    }

    const FIRST: &str = "word/media/image1.png";
    const NINTH: &str = "word/media/image9.png";

    fn plan(entries: &[(String, Vec<u8>)], doc: &DocumentTree) -> MediaPlan {
        plan_new_media(entries, doc, &PartNames::default())
    }

    #[test]
    fn plans_ids_above_every_rels_part_and_media_names_above_existing() {
        /* `rId3` came with the document (a snapshot from before #188). */
        let mut doc = doc_with(&[("rId3", None), ("nge_img_1", None)]);
        doc.media.insert("rId3".into(), blob(&[0]));
        let plan = plan(&package(), &doc);
        let new: Vec<&str> = plan.parts.iter().map(|m| m.entry_name.as_str()).collect();
        assert_eq!(new, ["word/media/image10.png"]);
        assert_eq!(
            rows(&plan, &StoryPart::Body),
            led(&[("rId13", "word/media/image10.png")])
        );
        assert_eq!(
            target_from("word/document.xml", new[0]),
            "media/image10.png"
        );
        let out = plan.applied_to(&doc);
        assert_eq!(ids(&out.blocks), ["rId3", "rId13"]);
        let first = out.blocks.iter().next().and_then(Block::as_paragraph);
        assert!(first.is_some_and(|p| p.dirty), "its bytes say another id");
    }

    /// Issue #188 - what the part's own rels lead to needs nothing.
    #[test]
    fn pictures_that_came_with_the_file_are_not_planned() {
        let mut doc = doc_with(&[("rId3", Some(FIRST)), ("rId3", Some(FIRST))]);
        doc.media.insert(NINTH.into(), blob(b"9"));
        let header = shows(&[("rId3", Some(NINTH))]);
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(header)]);
        doc.body_section.header_refs.default = Some("rId1".into());
        let plan = plan(&package(), &doc);
        assert!(plan.rows.is_empty() && plan.parts.is_empty(), "{plan:?}");
        assert!(matches!(plan.applied_to(&doc), Cow::Borrowed(_)));
    }

    /// Copied from the body into the header and the other way: the id it had
    /// there means another picture here, or none.
    #[test]
    fn a_picture_copied_into_another_story_gets_a_row_there() {
        let mut doc = doc_with(&[("rId3", Some(FIRST)), ("rId3", Some(NINTH))]);
        let header = shows(&[
            ("rId3", Some(NINTH)),
            ("rId3", Some(FIRST)),
            ("rId7", Some("word/media/image2.png")),
        ]);
        doc.media.insert("word/media/image2.png".into(), blob(b"2"));
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(header)]);
        doc.body_section.header_refs.default = Some("rId1".into());
        let plan = plan(&package(), &doc);
        assert!(plan.parts.is_empty(), "the files are there");
        assert_eq!(rows(&plan, &StoryPart::Body), led(&[("rId13", NINTH)]));
        assert_eq!(
            rows(&plan, &StoryPart::Header("rId1".into())),
            led(&[("rId14", FIRST), ("rId7", "word/media/image2.png")])
        );
        let out = plan.applied_to(&doc);
        assert_eq!(ids(&out.blocks), ["rId3", "rId13"]);
        assert_eq!(ids(&out.headers["rId1"]), ["rId3", "rId14", "rId7"]);
    }

    /// A header names a picture that its own rows do not have: it was lost
    /// before, and what the body calls by that id is no picture.
    #[test]
    fn a_lost_picture_does_not_become_another_part() {
        let mut entries = package();
        let styles = "<Relationship Id=\"rId9\" Target=\"styles.xml\" Type=\"http://schemas.\
                      openxmlformats.org/officeDocument/2006/relationships/styles\"/></Relationships>";
        let rows = String::from_utf8(entries[0].1.clone()).unwrap();
        entries[0].1 = rows.replace("</Relationships>", styles).into_bytes();
        entries.push(("word/styles.xml".into(), vec![0]));
        let mut doc = DocumentTree::from_paragraphs(["x".to_string()]);
        let header = shows(&[("rId9", None)]);
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(header)]);
        doc.body_section.header_refs.default = Some("rId1".into());
        let plan = plan(&entries, &doc);
        assert!(plan.rows.is_empty(), "{plan:?}");
        assert!(matches!(plan.applied_to(&doc), Cow::Borrowed(_)));
    }

    /// A part's name in a package is escaped or, in spite of the standard,
    /// not: either way the target leads to it.
    #[test]
    fn a_target_is_escaped_once() {
        for (entry, target) in [
            ("word/media/my pic.png", "media/my%20pic.png"),
            ("word/media/my%20pic.png", "media/my%20pic.png"),
            ("word/media/100% off.png", "media/100%25%20off.png"),
            ("word/media/5%a.png", "media/5%25a.png"),
            ("media/a%2Fb.png", "/media/a%2Fb.png"),
        ] {
            assert_eq!(target_from("word/document.xml", entry), target);
            let there = |name: &str| name == entry;
            assert_eq!(media_entry(&there, "word/document.xml", target), entry);
        }
    }

    /// The copy of a header starts with the rows of the header it is a copy
    /// of; only what was put into it is planned.
    #[test]
    fn a_copied_header_has_the_rows_of_its_model() {
        let mut doc = doc_with(&[]);
        doc.media.insert(NINTH.into(), blob(b"9"));
        doc.media.insert("nge_img_1".into(), blob(b"new"));
        let header = shows(&[("rId3", Some(NINTH))]);
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(header)]);
        doc.body_section.header_refs.default = Some("rId1".into());
        let (mut doc, rid) = doc.with_copied_part(true, "rId1");
        doc.body_section.header_refs.default = Some(rid.clone());
        let part = StoryPart::Header(rid.clone());
        assert!(rows(&plan(&package(), &doc), &part).is_empty());
        let header = shows(&[("rId3", Some(NINTH)), ("nge_img_1", None)]);
        doc.headers
            .insert(rid.clone(), vec![Block::Paragraph(header)]);
        let plan = plan(&package(), &doc);
        let new = led(&[("rId13", "word/media/image10.png")]);
        assert_eq!(rows(&plan, &part), new);
        assert_eq!(ids(&plan.applied_to(&doc).headers[&rid]), ["rId3", "rId13"]);
    }

    /// Without its package a document keeps every id its markup spells, each
    /// a row of the part it stands in, and one file per picture.
    #[test]
    fn without_the_package_every_part_gets_its_own_rows() {
        let mut doc = doc_with(&[("rId3", Some(FIRST)), ("rId5", Some(FIRST))]);
        doc.media.insert(NINTH.into(), blob(b"9"));
        let header = shows(&[("rId3", Some(NINTH))]);
        doc.headers
            .insert("rId1".into(), vec![Block::Paragraph(header)]);
        doc.body_section.header_refs.default = Some("rId1".into());
        let plan = plan(&[], &doc);
        assert_eq!(plan.parts.len(), 2);
        assert_eq!(
            rows(&plan, &StoryPart::Body),
            led(&[
                ("rId3", "word/media/image1.png"),
                ("rId5", "word/media/image1.png")
            ])
        );
        assert_eq!(
            rows(&plan, &StoryPart::Header("rId1".into())),
            led(&[("rId3", "word/media/image2.png")])
        );
        assert!(matches!(plan.applied_to(&doc), Cow::Borrowed(_)));
    }

    #[test]
    fn a_picture_nothing_shows_is_not_planned() {
        let mut doc = DocumentTree::from_paragraphs(["x".to_string()]);
        doc.media.insert("nge_img_1".into(), blob(&[0]));
        assert!(plan(&[], &doc).parts.is_empty());
    }
}
