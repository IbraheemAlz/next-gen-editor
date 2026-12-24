//! Issue #1340 — a footnote that became an endnote (or the other way) takes the
//! rows its markup names into the part it is written in now.
//!
//! The model finds a link by its address and a picture by its part, so these
//! two get their rows as in any other note. What a note holds as bytes names a
//! row by id: a chart, a text box, SmartArt, an object of another program, a
//! picture that is only linked. In the other part that id is another row, or
//! none. So before anything is written every row such bytes name is put into
//! the rels of the new part, under the same id where that one is free there,
//! else under one as long, which takes its place in the bytes (the ranges of a
//! text box count bytes). The save then finds a note like any other, and the
//! rows left behind go as those of a deleted note do (`gone_parts`).

use crate::error::DocxError;
use crate::media_plan::{Package, target_from};
use crate::opc::archive::DocxArchive;
use crate::opc::part_names::{PartNames, rels_entry_name};
use crate::opc::relationships::{Relationship, TargetMode};
use crate::opc::rows::{EMPTY_RELS_XML, NewRel, add_relationships};
use crate::schema::picture_swap::naming_its_file;
use engine::{
    Block, BodyFragment, BodyPassthrough, DocumentTree, InlineKind, MarkerRole, NoteAnchor,
    NoteKind,
};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// What a save starts from when notes of the document moved.
pub(crate) struct MovedNotes {
    pub entries: Vec<(String, Vec<u8>)>,
    pub doc: DocumentTree,
    /// The parts the new rows lead to.
    pub shown: Vec<String>,
}

fn part_of(kind: NoteKind, names: &PartNames) -> &str {
    match kind {
        NoteKind::Footnote => &names.footnotes,
        NoteKind::Endnote => &names.endnotes,
    }
}

/// `None` when no written note names a row of the other part.
pub(crate) fn plan(
    archive: &DocxArchive,
    doc: &DocumentTree,
) -> Result<Option<MovedNotes>, DocxError> {
    if doc.notes_dirty.moved.is_empty() {
        return Ok(None);
    }
    let names = &archive.part_names;
    let package = Package::of_entries(&archive.other_entries);
    let referred = doc.all_note_reference_anchors();
    let mut out: Option<MovedNotes> = None;
    let mut shown = Vec::new();
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let (from, to) = (part_of(kind.other(), names), part_of(kind, names));
        let there: BTreeMap<String, (Relationship, Option<String>)> = package
            .rows_of(from)
            .into_iter()
            .map(|row| (row.0.id.clone(), row))
            .collect();
        let mut moved: Vec<NoteAnchor> = doc.notes_dirty.moved.iter().copied().collect();
        moved.retain(|note| note.kind == kind && referred.contains(note));
        engine::sort::by_key(&mut moved, |note| note.id);
        if there.is_empty() || moved.is_empty() {
            continue;
        }
        let mut here: HashMap<String, Relationship> = HashMap::new();
        here.extend(
            package
                .rows_of(to)
                .into_iter()
                .map(|(r, _)| (r.id.clone(), r)),
        );
        /* Of all these notes: a chart may be in two of them. */
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut free = FreeIds::default();
        let mut rows: Vec<Relationship> = Vec::new();
        let mut stories = Vec::new();
        for note in &moved {
            let Some(story) = doc.note_story(*note) else {
                continue;
            };
            let mut body = story.body.clone();
            let mut any = false;
            let own = |key: &str| doc.media.contains_key(key);
            each_markup(&mut body, &own, &mut |xml| {
                for (place, id) in ids_in(xml) {
                    let Some((row, entry)) = there.get(&id) else {
                        continue;
                    };
                    let new = ids.entry(id).or_insert_with(|| {
                        let target = match entry {
                            Some(entry) if folder(from) != folder(to) => target_from(to, entry),
                            _ => row.target.clone(),
                        };
                        let same = |r: &Relationship| {
                            r.target == target
                                && r.target_mode == row.target_mode
                                && r.rel_type == row.rel_type
                        };
                        let own = here.get(&row.id);
                        if own.is_some_and(same) {
                            return row.id.clone();
                        }
                        let id = match own {
                            None => row.id.clone(),
                            Some(_) => match free.next(row.id.len(), &here) {
                                Some(id) => id,
                                None => return row.id.clone(),
                            },
                        };
                        let row = Relationship {
                            id: id.clone(),
                            target,
                            ..row.clone()
                        };
                        here.insert(id.clone(), row.clone());
                        rows.push(row);
                        shown.extend(entry.clone());
                        id
                    });
                    if xml[place.clone()] != *new.as_bytes() {
                        xml[place].copy_from_slice(new.as_bytes());
                        any = true;
                    }
                }
            });
            if any {
                stories.push((*note, body));
            }
        }
        if rows.is_empty() && stories.is_empty() {
            continue;
        }
        let next = out.get_or_insert_with(|| MovedNotes {
            entries: archive.other_entries.clone(),
            doc: doc.clone(),
            shown: Vec::new(),
        });
        for (note, body) in stories {
            let stories = match kind {
                NoteKind::Footnote => &mut next.doc.footnote_stories,
                NoteKind::Endnote => &mut next.doc.endnote_stories,
            };
            if let Some(story) = stories.get_mut(&(note.id as i32)) {
                story.body = body;
            }
        }
        let rels = rels_entry_name(to);
        let new: Vec<NewRel<'_>> = rows
            .iter()
            .map(|row| NewRel {
                id: row.id.as_str().into(),
                rel_type: row.rel_type.as_str().into(),
                target: row.target.as_str().into(),
                external: row.target_mode == TargetMode::External,
                named: true,
            })
            .collect();
        match next.entries.iter_mut().find(|(name, _)| *name == rels) {
            Some((_, xml)) => *xml = add_relationships(&rels, xml, &new)?.into_owned(),
            None => {
                let xml = add_relationships(&rels, EMPTY_RELS_XML.as_bytes(), &new)?.into_owned();
                next.entries.push((rels, xml));
            }
        }
    }
    if let Some(out) = &mut out {
        out.shown = shown;
    }
    Ok(out)
}

fn folder(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Ids no row has yet, of a wanted length.
#[derive(Default)]
struct FreeIds {
    /// How many of each length were tried.
    tried: HashMap<usize, usize>,
}

impl FreeIds {
    fn next(&mut self, len: usize, taken: &HashMap<String, Relationship>) -> Option<String> {
        const LETTERS: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";
        let tried = self.tried.entry(len).or_default();
        loop {
            let (mut n, mut id) = (*tried, vec![b'a'; len]);
            for place in id.iter_mut().rev() {
                *place = LETTERS[n % LETTERS.len()];
                n /= LETTERS.len();
            }
            if n > 0 {
                return None;
            }
            *tried += 1;
            let id = String::from_utf8(id).ok()?;
            if !taken.contains_key(&id) {
                return Some(id);
            }
        }
    }
}

/// Everything `blocks` keep of the file as bytes, tables and text boxes in
/// them included. A picture put in since names no row yet: `own` knows its key.
fn each_markup(blocks: &mut [Block], own: &dyn Fn(&str) -> bool, f: &mut dyn FnMut(&mut [u8])) {
    let around = |beside: &mut Option<Box<BodyPassthrough>>, f: &mut dyn FnMut(&mut [u8])| {
        for beside in beside.iter_mut() {
            for part in beside.before.iter_mut().chain(&mut beside.after) {
                match part {
                    BodyFragment::Verbatim { xml } => f(xml),
                    BodyFragment::Open { open_xml, .. } => f(open_xml),
                    BodyFragment::Close { .. } => {}
                }
            }
        }
    };
    let mut open: Vec<&mut Block> = blocks.iter_mut().collect();
    while let Some(block) = open.pop() {
        match block {
            Block::Paragraph(p) => {
                around(&mut p.body_xml, f);
                if let Some(xml) = &mut p.source_xml {
                    f(xml);
                }
                if let Some(markup) = &mut p.source_markup {
                    for marker in &mut markup.markers {
                        f(&mut marker.xml);
                        if let MarkerRole::Open { close_xml, .. } = &mut marker.role {
                            f(close_xml);
                        }
                    }
                }
                for field in &mut p.fields {
                    if let Some(source) = &mut field.source {
                        f(&mut source.open);
                    }
                }
                for object in &mut p.inline_objects {
                    match naming_its_file(object) {
                        /* Issue #1237 - the markup is the note's own, the file
                        is not: never the one that was replaced. */
                        Some(named) => *object = named,
                        None => {
                            if let InlineKind::Image {
                                rel_id: key,
                                media_key: None,
                                ..
                            } = &object.kind
                                && own(key)
                            {
                                continue;
                            }
                        }
                    }
                    if let Some(xml) = &mut object.source_xml {
                        f(xml);
                    }
                    match &mut object.kind {
                        InlineKind::Image { rel_id, .. } => {
                            let mut said = format!("<a r:id=\"{rel_id}\">").into_bytes();
                            f(&mut said);
                            let said = String::from_utf8_lossy(&said);
                            if let Some(id) = said.split('"').nth(1) {
                                *rel_id = id.to_owned();
                            }
                        }
                        InlineKind::TextBox { story, .. } => {
                            if let Some(xml) = story.source_xml.take() {
                                let mut xml = xml.into_bytes();
                                f(&mut xml);
                                story.source_xml = String::from_utf8(xml).ok();
                            }
                            open.extend(&mut story.body);
                        }
                        _ => {}
                    }
                }
            }
            Block::Table(t) => {
                around(&mut t.body_xml, f);
                if let Some(xml) = &mut t.source_xml {
                    f(xml);
                }
                for row in t.rows.iter_mut() {
                    if let Some(markup) = &mut row.source_markup {
                        around(&mut markup.body_xml, f);
                    }
                    for cell in &mut row.cells {
                        if let Some(markup) = &mut cell.source_markup {
                            around(&mut markup.body_xml, f);
                        }
                        open.extend(&mut cell.blocks);
                    }
                }
            }
        }
    }
}

/// The values in the start tags of `xml` that name a row, and where they
/// stand: what an attribute of another vocabulary than Word's own says
/// (`r:id`, `r:embed`, `o:relid`).
fn ids_in(xml: &[u8]) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    let find = |from: usize, end: &[u8]| {
        let found = xml.get(from..)?.windows(end.len()).position(|w| w == end)?;
        Some(from + found + end.len())
    };
    while let Some(open) = xml[at..].iter().position(|b| *b == b'<') {
        let tag = at + open;
        let rest = &xml[tag..];
        let beside = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")];
        let beside = beside
            .iter()
            .find(|(open, _)| rest.starts_with(open.as_bytes()));
        if let Some((open, close)) = beside {
            let Some(end) = find(tag + open.len(), close.as_bytes()) else {
                break;
            };
            at = end;
            continue;
        }
        /* From quote to quote; the name of a value stands in front of it. */
        let (mut i, mut seen) = (tag + 1, tag + 1);
        while let Some(&b) = xml.get(i) {
            if b == b'>' {
                break;
            }
            if b != b'"' && b != b'\'' {
                i += 1;
                continue;
            }
            let from = i + 1;
            let Some(len) = xml[from..].iter().position(|q| *q == b) else {
                return out;
            };
            let name = xml[seen..i].trim_ascii_end();
            let name = name.strip_suffix(b"=").unwrap_or_default().trim_ascii_end();
            let name = name.rsplit(u8::is_ascii_whitespace).next();
            let mut parts = name.unwrap_or_default().split(|b| *b == b':');
            let prefix = parts.next().unwrap_or_default();
            let foreign = parts.next().is_some() && prefix != b"w" && prefix != b"xmlns";
            if foreign && let Ok(id) = std::str::from_utf8(&xml[from..from + len]) {
                out.push((from..from + len, id.to_owned()));
            }
            i = from + len + 1;
            seen = i;
        }
        at = i.max(tag + 1);
    }
    out
}

#[cfg(test)]
#[path = "moved_notes_tests.rs"]
mod tests;
