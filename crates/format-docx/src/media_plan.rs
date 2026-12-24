//! Every picture a save writes is reached from the part it stands in.
//!
//! A picture names its file by a relationship id, and an id means something
//! only in the rels of the part that uses it: a header's `rId5` is not the
//! body's (issue #188). The writer re-emits the source package's entries
//! verbatim, so what the rels say of the pictures that came with the file
//! stays good. This module plans the rows that are missing:
//!
//! * a picture put in after open (issue #135) - its bytes are in
//!   `DocumentTree::media` under a key of the engine's (`nge_img_1`) - gets a
//!   media part, a row in every part that shows it, and a `<Default>` for an
//!   extension the package does not type yet;
//! * one copied into another story of its document gets a row there, for the
//!   part that is already in the package;
//! * in a save WITHOUT the source package (a document made here, a recovered
//!   one whose package was lost, a fragment for the clipboard) no part has
//!   rows, so every picture gets one.
//!
//! A picture keeps its own id wherever its part has no other use for it, so
//! that markup which is replayed still says the truth. The others take an id
//! above the highest `rIdN` of the whole package, and [`with_part_ids`]
//! writes it into a copy of the tree. A picture nothing shows any more is not
//! written.

use crate::opc::archive::{picture_entry, resolve_in_package};
use crate::opc::part_names::{PartNames, resolve_part_target};
use crate::opc::relationships::{Relationships, parse_relationships};
use crate::opc::rows::RelIds;
use crate::writer::hf_part_rels_name;
use engine::media::SharedBytes;
use engine::{Block, DocumentTree, InlineKind};
use std::collections::{HashMap, HashSet};

pub(crate) const IMAGE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// The part an image reference lives in — each owns its own rels scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum StoryPart {
    Body,
    /// Header part by its `word/_rels/document.xml.rels` id.
    Header(String),
    Footer(String),
    Footnotes,
    Endnotes,
}

/// One picture file the package does not carry yet.
#[derive(Debug, Clone)]
pub(crate) struct NewMedia {
    /// Archive entry name, `word/media/imageK.<ext>`.
    pub entry_name: String,
    pub extension: &'static str,
    /// Content type for the extension's `<Default>` row.
    pub default_content_type: &'static str,
    pub data: SharedBytes,
}

/// One relationship a part does not have yet: `rel_id` leads to `entry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PictureRow {
    pub part: StoryPart,
    pub rel_id: String,
    /// The archive entry name of the picture file.
    pub entry: String,
}

/// A picture as the model names it: the part it stands in, its relationship
/// id, and the key of its bytes when that is another name.
type PictureRef = (StoryPart, String, Option<String>);

#[derive(Debug, Clone, Default)]
pub(crate) struct MediaPlan {
    pub new_media: Vec<NewMedia>,
    pub rows: Vec<PictureRow>,
    /// The pictures whose part knows them by another id than their own.
    ids: HashMap<PictureRef, String>,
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
        "image/svg+xml" => ("svg", "image/svg+xml"),
        _ => ("bin", "application/octet-stream"),
    }
}

/// Every picture `blocks` show, in document order: in table cells and in the
/// texts of boxes and shapes too, which belong to the part they are in.
fn for_each_picture<'a>(blocks: &'a [Block], f: &mut impl FnMut(&'a str, Option<&'a str>)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    if let InlineKind::Image {
                        rel_id, media_key, ..
                    } = &io.kind
                        && !rel_id.is_empty()
                    {
                        f(rel_id, media_key.as_deref());
                    }
                    for story in io.stories() {
                        for_each_picture(&story.body, f);
                    }
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    for_each_picture(&cell.blocks, f);
                }
            }
        }
    }
}

/// The pictures of every part the writer can emit (the body, each header and
/// footer a section names, both note parts), each once.
fn pictures(doc: &DocumentTree) -> Vec<PictureRef> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut take = |part: &StoryPart, blocks: &[Block]| {
        for_each_picture(blocks, &mut |id, key| {
            let one = (part.clone(), id.to_owned(), key.map(str::to_owned));
            if seen.insert(one.clone()) {
                out.push(one);
            }
        });
    };
    let body: Vec<Block> = doc.blocks.iter().cloned().collect();
    take(&StoryPart::Body, &body);
    doc.for_each_referenced_story(&mut |header, rid, blocks| {
        let part = match header {
            true => StoryPart::Header(rid.to_owned()),
            false => StoryPart::Footer(rid.to_owned()),
        };
        take(&part, blocks);
    });
    for (part, stories) in [
        (StoryPart::Footnotes, &doc.footnote_stories),
        (StoryPart::Endnotes, &doc.endnote_stories),
    ] {
        let mut stories: Vec<_> = stories.iter().collect();
        stories.sort_by_key(|(id, _)| **id);
        for (_, story) in stories {
            take(&part, &story.body);
        }
    }
    out
}

/// What the pictures of `doc` weigh in the package a save writes: the ones it
/// shows, and every one that came with its file (those parts are written back
/// whatever became of the text).
pub fn saved_media_bytes(doc: &DocumentTree) -> u64 {
    let shown: HashSet<String> = pictures(doc)
        .into_iter()
        .map(|(_, id, key)| key.unwrap_or(id))
        .collect();
    doc.media
        .iter()
        .filter(|(key, _)| key.contains('/') || shown.contains(*key))
        .map(|(_, blob)| blob.data.len() as u64)
        .sum()
}

/// Numeric suffix of a `word/media/imageK.<ext>` entry name.
fn media_index(entry: &str, media_dir: &str) -> Option<u32> {
    let base = entry.strip_prefix(media_dir)?.strip_prefix("image")?;
    let (digits, _) = base.split_once('.')?;
    digits.parse().ok()
}

/// What the rels of `part` say of pictures: the ids it uses, and the file
/// each one that leads to a picture stands for. A header the engine copied
/// starts with the rows of the part it is a copy of.
fn known_pictures(
    part: &StoryPart,
    main: &Relationships,
    entries: &[(String, Vec<u8>)],
    doc: &DocumentTree,
    names: &PartNames,
) -> (HashSet<String>, HashMap<String, String>) {
    let of_row = |rid: &str| {
        let row = main
            .by_id(rid)
            .or_else(|| doc.copied_from(rid).find_map(|from| main.by_id(from)))?;
        Some(resolve_in_package(entries, &names.main, &row.target))
    };
    let entry = match part {
        StoryPart::Body => Some(names.main.clone()),
        StoryPart::Header(rid) | StoryPart::Footer(rid) => of_row(rid),
        StoryPart::Footnotes => Some(names.footnotes.clone()),
        StoryPart::Endnotes => Some(names.endnotes.clone()),
    };
    let Some(entry) = entry else {
        return Default::default();
    };
    let rels_name = match part {
        StoryPart::Body => names.main_rels.clone(),
        _ => hf_part_rels_name(&entry),
    };
    let rows = entries
        .iter()
        .find(|(n, _)| *n == rels_name)
        .and_then(|(_, bytes)| parse_relationships(bytes).ok())
        .unwrap_or_default()
        .items;
    let files = rows
        .iter()
        .filter_map(|r| Some((r.id.clone(), picture_entry(entries, &entry, &r.target)?)))
        .collect();
    (rows.into_iter().map(|r| r.id).collect(), files)
}

/// The rows and files the pictures of `doc` need and the package `entries`
/// (the source archive's non-`document.xml` entries) does not have.
pub(crate) fn plan_new_media(
    entries: &[(String, Vec<u8>)],
    doc: &DocumentTree,
    names: &PartNames,
) -> MediaPlan {
    let media_dir = match names.main.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/media/"),
        None => "media/".to_string(),
    };
    let main = entries
        .iter()
        .find(|(n, _)| *n == names.main_rels)
        .and_then(|(_, b)| parse_relationships(b).ok())
        .unwrap_or_default();
    let pictures = pictures(doc);

    /* Every id some rels part declares or some picture or section names, and
    every media name a row points at — issue #636: a row whose part is missing
    still names it, so a new picture under that name would show up in the
    missing one's place. */
    let stories = || doc.headers.keys().chain(doc.footers.keys());
    let mut taken_ids: Vec<String> = stories()
        .chain(pictures.iter().map(|(_, id, _)| id))
        .cloned()
        .collect();
    let mut named_media: Vec<String> = Vec::new();
    for (name, bytes) in entries {
        if name.ends_with(".rels")
            && let Ok(rels) = parse_relationships(bytes)
        {
            let source_part = name.replacen("_rels/", "", 1);
            for r in rels.items {
                taken_ids.push(r.id);
                named_media.extend(resolve_part_target(&source_part, &r.target));
            }
        }
    }
    let mut minted = RelIds::new(taken_ids);
    let entry_names: HashSet<String> = entries
        .iter()
        .map(|(n, _)| n.to_ascii_lowercase())
        .collect();
    let mut next_media = entries
        .iter()
        .map(|(n, _)| n)
        .chain(&named_media)
        .filter_map(|n| media_index(n, &media_dir))
        .max()
        .map_or(1, |n| u64::from(n) + 1);

    let mut plan = MediaPlan::default();
    /* Part → the ids in use there, and the picture file behind each. */
    let mut parts: HashMap<StoryPart, (HashSet<String>, HashMap<String, String>)> = HashMap::new();
    /* Key of the bytes → the file they are in; → the id minted for it. */
    let mut files: HashMap<String, String> = HashMap::new();
    let mut fresh: HashMap<String, String> = HashMap::new();
    for one in pictures {
        let (part, id, media_key) = &one;
        let (ids, known) = parts.entry(part.clone()).or_insert_with(|| {
            let (mut ids, known) = known_pictures(part, &main, entries, doc, names);
            if *part == StoryPart::Body {
                ids.extend(stories().cloned());
            }
            (ids, known)
        });
        let key = media_key.as_ref().unwrap_or(id);
        /* An id of the main part with no file resolved for it came with the
        document as well (a snapshot from before issue #188). */
        if known.get(id) == Some(key) || media_key.is_none() && main.by_id(id).is_some() {
            continue;
        }
        let Some(blob) = doc.media.get(key) else {
            continue;
        };
        let entry = files.entry(key.clone()).or_insert_with(|| {
            if entries.iter().any(|(n, _)| n == key) {
                return key.clone();
            }
            let (extension, default_content_type) = media_extension_and_type(&blob.content_type);
            let entry_name = loop {
                let candidate = format!("{media_dir}image{next_media}.{extension}");
                next_media += 1;
                if !entry_names.contains(&candidate.to_ascii_lowercase()) {
                    break candidate;
                }
            };
            plan.new_media.push(NewMedia {
                entry_name: entry_name.clone(),
                extension,
                default_content_type,
                data: blob.data.clone(),
            });
            entry_name
        });
        let own = (RelIds::is_word_shaped(id) && !ids.contains(id)).then_some(id);
        let there = known.iter().filter(|(_, file)| *file == entry);
        let rel_id = match (own, there.map(|(id, _)| id).min()) {
            (None, Some(row)) => row.clone(),
            (own, _) => {
                let mint = || minted.mint();
                let rel_id = match own {
                    Some(id) => id.clone(),
                    None => fresh.entry(key.clone()).or_insert_with(mint).clone(),
                };
                ids.insert(rel_id.clone());
                known.insert(rel_id.clone(), entry.clone());
                plan.rows.push(PictureRow {
                    part: part.clone(),
                    rel_id: rel_id.clone(),
                    entry: entry.clone(),
                });
                rel_id
            }
        };
        if rel_id != *id {
            plan.ids.insert(one, rel_id);
        }
    }
    plan
}

/// Give the pictures of `blocks`, which stand in `part`, the ids `part` knows
/// them by; whether one changed. What holds such a picture is written from
/// the model: its source bytes name another one.
fn rename_in(blocks: &mut [Block], part: &StoryPart, ids: &HashMap<PictureRef, String>) -> bool {
    let mut any = false;
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                let mut here = false;
                for io in &mut p.inline_objects {
                    if let InlineKind::Image {
                        rel_id, media_key, ..
                    } = &mut io.kind
                        && let Some(new) =
                            ids.get(&(part.clone(), rel_id.clone(), media_key.clone()))
                    {
                        rel_id.clone_from(new);
                        here = true;
                    }
                    if let InlineKind::TextBox { story, .. } = &mut io.kind
                        && rename_in(&mut story.body, part, ids)
                    {
                        story.dirty = true;
                        here = true;
                    }
                }
                p.dirty |= here;
                any |= here;
            }
            Block::Table(t) => {
                let mut here = false;
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    here |= rename_in(&mut cell.blocks, part, ids);
                }
                t.dirty |= here;
                any |= here;
            }
        }
    }
    any
}

/// A copy of `doc` whose pictures name themselves by the ids of their parts,
/// or `None` when they do. Only the write path sees the copy; the live
/// document keeps its engine ids.
pub(crate) fn with_part_ids(doc: &DocumentTree, plan: &MediaPlan) -> Option<DocumentTree> {
    if plan.ids.is_empty() {
        return None;
    }
    let mut out = doc.clone();
    let mut body: Vec<Block> = out.blocks.iter().cloned().collect();
    if rename_in(&mut body, &StoryPart::Body, &plan.ids) {
        out.blocks = body.into_iter().collect();
    }
    for (rid, blocks) in &mut out.headers {
        rename_in(blocks, &StoryPart::Header(rid.clone()), &plan.ids);
    }
    for (rid, blocks) in &mut out.footers {
        rename_in(blocks, &StoryPart::Footer(rid.clone()), &plan.ids);
    }
    for (part, stories) in [
        (StoryPart::Footnotes, &mut out.footnote_stories),
        (StoryPart::Endnotes, &mut out.endnote_stories),
    ] {
        for story in stories.values_mut() {
            story.dirty |= rename_in(&mut story.body, &part, &plan.ids);
        }
    }
    Some(out)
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
                })
                .collect(),
            ..Default::default()
        }
    }

    fn row(part: StoryPart, rel_id: &str, entry: &str) -> PictureRow {
        PictureRow {
            part,
            rel_id: rel_id.into(),
            entry: entry.into(),
        }
    }

    fn ids(blocks: impl IntoIterator<Item = Block>) -> Vec<String> {
        let mut out = Vec::new();
        for_each_picture(&blocks.into_iter().collect::<Vec<_>>(), &mut |id, _| {
            out.push(id.to_owned())
        });
        out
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
        let doc = doc_with(&[("rId3", None), ("nge_img_1", None)]);
        let plan = plan(&package(), &doc);
        let new: Vec<&str> = plan
            .new_media
            .iter()
            .map(|m| m.entry_name.as_str())
            .collect();
        assert_eq!(new, ["word/media/image10.png"]);
        assert_eq!(
            plan.rows,
            [row(StoryPart::Body, "rId13", "word/media/image10.png")]
        );
        let renamed = with_part_ids(&doc, &plan).expect("a new id");
        assert_eq!(ids(renamed.blocks), ["rId3", "rId13"]);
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
        assert!(
            plan.rows.is_empty() && plan.new_media.is_empty(),
            "{plan:?}"
        );
        assert!(with_part_ids(&doc, &plan).is_none());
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
        assert!(plan.new_media.is_empty(), "the files are there");
        let header = || StoryPart::Header("rId1".into());
        assert_eq!(
            plan.rows,
            [
                row(StoryPart::Body, "rId13", NINTH),
                row(header(), "rId14", FIRST),
                row(header(), "rId7", "word/media/image2.png"),
            ]
        );
        let out = with_part_ids(&doc, &plan).expect("new ids");
        assert_eq!(ids(out.blocks), ["rId3", "rId13"]);
        assert_eq!(ids(out.headers["rId1"].clone()), ["rId3", "rId14", "rId7"]);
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
        assert_eq!(plan.new_media.len(), 2);
        assert_eq!(
            plan.rows,
            [
                row(StoryPart::Body, "rId3", "word/media/image1.png"),
                row(StoryPart::Body, "rId5", "word/media/image1.png"),
                row(
                    StoryPart::Header("rId1".into()),
                    "rId3",
                    "word/media/image2.png"
                ),
            ]
        );
        assert!(with_part_ids(&doc, &plan).is_none());
    }

    #[test]
    fn a_picture_nothing_shows_is_not_planned() {
        let mut doc = DocumentTree::from_paragraphs(["x".to_string()]);
        doc.media.insert("nge_img_1".into(), blob(&[0]));
        assert!(plan(&[], &doc).new_media.is_empty());
    }
}
