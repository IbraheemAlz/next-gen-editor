//! Issue #135 — images inserted into an OPENED document.
//!
//! `write_docx` re-emits the source package's sibling entries verbatim, so
//! a picture the user inserted after open (`DocumentTree::media` gains an
//! engine-minted key such as `nge_img_1`) has no `word/media/*` part, no
//! `<Relationship>` and possibly no `[Content_Types].xml` `<Default>` for
//! its extension. This module plans the additive OPC plumbing:
//!
//! * a **new** image is a `doc.media` key that some story references
//!   (`InlineKind::Image::rel_id` of a picture WITHOUT a reader-resolved
//!   `media_key` — issue #188) but that is NOT a relationship id of
//!   `word/_rels/document.xml.rels` — imported pictures keep their ids and
//!   their parts byte-identical;
//! * every new image gets a Word-shaped relationship id `rIdN` above the
//!   highest `rIdN` of EVERY `.rels` part of the package (one id that is
//!   free in the document, header, footer and note scopes at once, so the
//!   same id can be declared in whichever parts reference the picture),
//!   and a media part name `word/media/imageK.<ext>` above the highest
//!   existing `imageK` (never colliding with any entry);
//! * the writer renames the model's id to the package id on a copy of the
//!   tree ([`rename_image_rel_ids`]) so every emitter writes `r:embed`
//!   consistently, then splices one `<Relationship>` row per referencing
//!   part into that part's rels (existing rows untouched) and one
//!   `<Default Extension>` per extension the package does not type yet.
//!
//! Unreferenced media (a picture inserted then deleted) is not written.

use crate::opc::part_names::{PartNames, resolve_part_target};
use crate::opc::relationships::parse_relationships;
use crate::opc::rows::RelIds;
use engine::drawing::{Drawing, ShapeFill};
use engine::{Block, DocumentTree, InlineKind, InlineObject};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

pub(crate) const IMAGE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// The part an image reference lives in — each owns its own rels scope.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StoryPart {
    Body,
    /// Header part by its `word/_rels/document.xml.rels` id.
    Header(String),
    Footer(String),
    Footnotes,
    Endnotes,
}

/// One image the package does not carry yet.
#[derive(Debug, Clone)]
pub(crate) struct NewMedia {
    /// Relationship id declared in every referencing part's rels.
    pub rel_id: String,
    /// Archive entry name, `word/media/imageK.<ext>`.
    pub entry_name: String,
    /// Rels target, relative to `word/` (`media/imageK.<ext>`).
    pub target: String,
    pub extension: &'static str,
    /// Content type for the extension's `<Default>` row.
    pub default_content_type: &'static str,
    pub data: Vec<u8>,
    pub parts: BTreeSet<StoryPart>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MediaPlan {
    pub new_media: Vec<NewMedia>,
    /// Model id → package id, for [`rename_image_rel_ids`].
    pub renames: BTreeMap<String, String>,
}

#[cfg(test)]
impl MediaPlan {
    pub fn is_empty(&self) -> bool {
        self.new_media.is_empty()
    }
}

/// Derive the extension a `word/media/*` part uses from its MIME type, and
/// the content type its `<Default>` row declares. Unrecognised types fall
/// back to `bin` / `application/octet-stream`.
pub(crate) fn media_extension_and_type(content_type: &str) -> (&'static str, &'static str) {
    match content_type.trim().to_ascii_lowercase().as_str() {
        "image/png" => ("png", "image/png"),
        "image/jpeg" | "image/jpg" => ("jpeg", "image/jpeg"),
        "image/gif" => ("gif", "image/gif"),
        "image/bmp" => ("bmp", "image/bmp"),
        "image/tiff" => ("tiff", "image/tiff"),
        "image/x-emf" | "image/emf" => ("emf", "image/x-emf"),
        "image/x-wmf" | "image/wmf" => ("wmf", "image/x-wmf"),
        "image/svg+xml" => ("svg", "image/svg+xml"),
        _ => ("bin", "application/octet-stream"),
    }
}

/// Every engine-keyed image `rel_id` referenced by `blocks`, recursing
/// into table cells (any depth) and text-box stories. Issue #188 — a
/// picture carrying a `media_key` was resolved by the reader against its
/// own part's rels, so its relationship and media part already exist in
/// the package: only pictures whose `rel_id` IS their media key (engine-
/// inserted, or a pre-#188 snapshot) are candidates. Issue #581 — so are
/// the pictures of a drawing that has no source bytes.
fn collect_image_refs(blocks: &[Block], out: &mut BTreeSet<String>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    if let InlineKind::Image {
                        rel_id,
                        media_key: None,
                        ..
                    } = &io.kind
                        && !rel_id.is_empty()
                    {
                        out.insert(rel_id.clone());
                    }
                    if let InlineKind::TextBox { story, .. } = &io.kind {
                        collect_image_refs(&story.body, out);
                    }
                    if let Some(drawing) = minted_drawing(io) {
                        out.extend(drawing.media_keys().map(str::to_string));
                        for story in drawing.stories() {
                            collect_image_refs(&story.body, out);
                        }
                    }
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        collect_image_refs(&cell.blocks, out);
                    }
                }
            }
        }
    }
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

/// `(story part, image ids it references)` for every part the writer can
/// emit: the body, each referenced header / footer, both note parts.
pub(crate) fn image_refs_by_part(doc: &DocumentTree) -> Vec<(StoryPart, BTreeSet<String>)> {
    let mut out = Vec::new();
    let body: Vec<Block> = doc.blocks.iter().cloned().collect();
    let mut ids = BTreeSet::new();
    collect_image_refs(&body, &mut ids);
    out.push((StoryPart::Body, ids));
    doc.for_each_referenced_story(&mut |header, rid, blocks| {
        let mut ids = BTreeSet::new();
        collect_image_refs(blocks, &mut ids);
        let part = if header {
            StoryPart::Header(rid.to_string())
        } else {
            StoryPart::Footer(rid.to_string())
        };
        out.push((part, ids));
    });
    for (part, stories) in [
        (StoryPart::Footnotes, &doc.footnote_stories),
        (StoryPart::Endnotes, &doc.endnote_stories),
    ] {
        let mut ids = BTreeSet::new();
        for story in stories.values() {
            collect_image_refs(&story.body, &mut ids);
        }
        out.push((part, ids));
    }
    out
}

/// Numeric suffix of a `word/media/imageK.<ext>` entry name.
fn media_index(entry: &str, media_dir: &str) -> Option<u32> {
    let base = entry.strip_prefix(media_dir)?.strip_prefix("image")?;
    let (digits, _) = base.split_once('.')?;
    digits.parse().ok()
}

/// Plan the OPC additions for every image in `doc` the package `entries`
/// (the source archive's non-`document.xml` entries) does not carry.
pub(crate) fn plan_new_media(
    entries: &[(String, Vec<u8>)],
    doc: &DocumentTree,
    names: &PartNames,
) -> MediaPlan {
    let part_dir = names.main.rsplit_once('/').map_or("", |(d, _)| d);
    let media_dir = if part_dir.is_empty() {
        "media/".to_string()
    } else {
        format!("{part_dir}/media/")
    };
    let doc_rel_ids: HashSet<String> = entries
        .iter()
        .find(|(n, _)| *n == names.main_rels)
        .and_then(|(_, b)| parse_relationships(b).ok())
        .map(|r| r.items.into_iter().map(|i| i.id).collect())
        .unwrap_or_default();

    /* model id → every part referencing it. */
    let mut referencing: BTreeMap<String, BTreeSet<StoryPart>> = BTreeMap::new();
    for (part, ids) in image_refs_by_part(doc) {
        for id in ids {
            if doc.media.contains_key(&id) && !doc_rel_ids.contains(&id) {
                referencing.entry(id).or_default().insert(part.clone());
            }
        }
    }

    /* Every id already declared by ANY rels part, and every media name one
    points at — issue #636: a row whose part is missing still names it, so a
    new picture under that name would show up in the missing one's place. */
    let mut taken_ids: Vec<String> = Vec::new();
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
    let mut rel_ids = RelIds::new(taken_ids);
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
    for (model_id, parts) in referencing {
        let Some(blob) = doc.media.get(&model_id) else {
            continue;
        };
        let rel_id = rel_ids.mint();
        let (extension, default_content_type) = media_extension_and_type(&blob.content_type);
        let entry_name = loop {
            let candidate = format!("{media_dir}image{next_media}.{extension}");
            next_media += 1;
            if !entry_names.contains(&candidate.to_ascii_lowercase()) {
                break candidate;
            }
        };
        let target = entry_name
            .strip_prefix(&format!("{part_dir}/"))
            .unwrap_or(&entry_name)
            .to_string();
        if rel_id != model_id {
            plan.renames.insert(model_id.clone(), rel_id.clone());
        }
        plan.new_media.push(NewMedia {
            rel_id,
            entry_name,
            target,
            extension,
            default_content_type,
            data: blob.data.clone(),
            parts,
        });
    }
    plan
}

fn rename_in_blocks(blocks: &mut [Block], renames: &BTreeMap<String, String>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for io in &mut p.inline_objects {
                    let minted = minted_drawing(io).is_some();
                    match &mut io.kind {
                        InlineKind::Image { rel_id, .. } => {
                            if let Some(new) = renames.get(rel_id.as_str()) {
                                *rel_id = new.clone();
                            }
                        }
                        InlineKind::TextBox { story, .. } => {
                            rename_in_blocks(&mut story.body, renames)
                        }
                        _ => {}
                    }
                    if let Some(drawing) = io.drawing.as_mut().filter(|_| minted) {
                        let drawing = Arc::make_mut(drawing);
                        for shape in &mut drawing.shapes {
                            if let ShapeFill::Picture { key, .. } = &mut shape.fill
                                && let Some(new) = renames.get(key.as_str())
                            {
                                *key = new.clone();
                            }
                        }
                        for story in drawing.stories_mut() {
                            rename_in_blocks(&mut story.body, renames);
                        }
                    }
                }
            }
            Block::Table(t) => {
                for row in &mut t.rows {
                    for cell in &mut row.cells {
                        rename_in_blocks(&mut cell.blocks, renames);
                    }
                }
            }
        }
    }
}

/// A copy of `doc` whose image references (and `media` keys) use the
/// package ids of `renames`. Only the write path sees the copy; the live
/// document keeps its engine ids.
pub(crate) fn rename_image_rel_ids(
    doc: &DocumentTree,
    renames: &BTreeMap<String, String>,
) -> DocumentTree {
    let mut out = doc.clone();
    let mut body: Vec<Block> = out.blocks.iter().cloned().collect();
    rename_in_blocks(&mut body, renames);
    out.blocks = body.into_iter().collect();
    for blocks in out.headers.values_mut().chain(out.footers.values_mut()) {
        rename_in_blocks(blocks, renames);
    }
    for story in out
        .footnote_stories
        .values_mut()
        .chain(out.endnote_stories.values_mut())
    {
        rename_in_blocks(&mut story.body, renames);
    }
    for (old, new) in renames {
        if let Some(blob) = out.media.remove(old) {
            out.media.insert(new.clone(), blob);
        }
    }
    out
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

    fn doc_with_images(ids: &[&str]) -> DocumentTree {
        let mut doc = DocumentTree::from_paragraphs(["pic".to_string()]);
        for id in ids {
            doc.media.insert(
                (*id).to_string(),
                ImageBlob {
                    content_type: "image/png".into(),
                    data: vec![1, 2, 3],
                },
            );
            doc = with_image(&doc, id);
        }
        doc
    }

    fn with_image(doc: &DocumentTree, id: &str) -> DocumentTree {
        let mut d = doc.clone();
        let mut blocks: Vec<Block> = d.blocks.iter().cloned().collect();
        if let Some(Block::Paragraph(p)) = blocks.first_mut() {
            p.inline_objects.push(engine::InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: id.to_string(),
                    width_emu: 10,
                    height_emu: 10,
                    media_key: None,
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            });
        }
        d.blocks = blocks.into_iter().collect();
        d
    }

    #[test]
    fn plans_ids_above_every_rels_part_and_media_names_above_existing() {
        let entries = vec![
            (
                PartNames::default().main_rels,
                rels(&[("rId3", "media/image1.png"), ("rId7", "media/image2.png")]),
            ),
            (
                "word/_rels/header1.xml.rels".to_string(),
                rels(&[("rId12", "media/image9.png")]),
            ),
            ("word/media/image1.png".to_string(), vec![0]),
            ("word/media/image2.png".to_string(), vec![0]),
            ("word/media/image9.png".to_string(), vec![0]),
        ];
        /* `rId3` is imported (a document rel) — never planned. */
        let doc = doc_with_images(&["rId3", "nge_img_1"]);
        let plan = plan_new_media(&entries, &doc, &PartNames::default());
        assert_eq!(plan.new_media.len(), 1);
        let m = &plan.new_media[0];
        assert_eq!(m.rel_id, "rId13");
        assert_eq!(m.entry_name, "word/media/image10.png");
        assert_eq!(m.target, "media/image10.png");
        assert_eq!(m.parts, BTreeSet::from([StoryPart::Body]));
        assert_eq!(
            plan.renames.get("nge_img_1").map(String::as_str),
            Some("rId13")
        );

        let renamed = rename_image_rel_ids(&doc, &plan.renames);
        assert!(renamed.media.contains_key("rId13"));
        assert!(!renamed.media.contains_key("nge_img_1"));
        let mut ids = BTreeSet::new();
        collect_image_refs(
            &renamed.blocks.iter().cloned().collect::<Vec<_>>(),
            &mut ids,
        );
        assert_eq!(
            ids,
            BTreeSet::from(["rId3".to_string(), "rId13".to_string()])
        );
    }

    /// Issue #188 — a picture the reader resolved against its own part's
    /// rels (`media_key` set, media keyed by target path) already has its
    /// relationship and part: never planned, even when its part-local
    /// `rel_id` is absent from `document.xml.rels`.
    #[test]
    fn reader_resolved_pictures_are_not_planned() {
        let entries = vec![
            (
                PartNames::default().main_rels,
                rels(&[("rId3", "media/image1.png")]),
            ),
            (
                "word/_rels/header1.xml.rels".to_string(),
                rels(&[("rId12", "media/image2.png")]),
            ),
            ("word/media/image2.png".to_string(), vec![0]),
        ];
        let mut doc = DocumentTree::from_paragraphs(["pic".to_string()]);
        doc.media.insert(
            "word/media/image2.png".into(),
            ImageBlob {
                content_type: "image/png".into(),
                data: vec![0],
            },
        );
        let mut blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
        if let Some(Block::Paragraph(p)) = blocks.first_mut() {
            p.inline_objects.push(engine::InlineObject {
                at: 0,
                kind: InlineKind::Image {
                    rel_id: "rId12".into(),
                    width_emu: 10,
                    height_emu: 10,
                    media_key: Some("word/media/image2.png".into()),
                    framing: Default::default(),
                },
                anchor: None,
                source_xml: None,
                drawing: None,
            });
        }
        doc.blocks = blocks.into_iter().collect();
        assert!(plan_new_media(&entries, &doc, &PartNames::default()).is_empty());
    }

    #[test]
    fn unreferenced_media_is_not_planned() {
        let mut doc = DocumentTree::from_paragraphs(["x".to_string()]);
        doc.media.insert(
            "nge_img_1".into(),
            ImageBlob {
                content_type: "image/gif".into(),
                data: vec![0],
            },
        );
        assert!(plan_new_media(&[], &doc, &PartNames::default()).is_empty());
    }
}
