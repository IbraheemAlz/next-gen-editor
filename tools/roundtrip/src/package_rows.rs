//! Step 72 — issue #636: the rows a save adds to `[Content_Types].xml` and to
//! the main part's `.rels` reach the part however the source spells its root.
//!
//! A `<Relationships …/>` that declares nothing, a prefixed root, an end tag
//! with a space in it are all legal; the splice searched for the literal
//! `</Relationships>` / `</Types>` and wrote the package without the row —
//! a new picture, link, comment or list then had an id nothing declared or a
//! part nothing reached.

use super::{assert_document_xml_well_formed, read_docx, zip_entries};
use anyhow::{Context, Result, bail};
use engine::numbering::ListSynthesisKind;
use engine::{
    BlockPath, CommentDef, DocumentTree, Hyperlink, ImageBlob, InlineKind, LogicalPos, NoteKind,
};
use format_docx::opc::content_types::parse_content_types;
use format_docx::opc::relationships::{TargetMode, parse_relationships};
use format_docx::{save_docx, write_docx};
use std::io::Write;

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const LINK: &str = "https://example.com/?a=1&b=2";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN_RELS: &str = "word/_rels/document.xml.rels";

/// `(what, the main part's rels, the content types)`.
fn spellings() -> Vec<(&'static str, String, String)> {
    let types = |p: &str| {
        format!(
            "<{p}Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <{p}Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <{p}Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>"
        )
    };
    let plain = format!("<Types xmlns=\"{TYPES}\">{}</Types>", types(""));
    vec![
        (
            "a self-closing rels root",
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Relationships xmlns=\"{RELS}\"/>"
            ),
            plain.clone(),
        ),
        (
            "prefixed roots",
            format!("<rel:Relationships xmlns:rel=\"{RELS}\"></rel:Relationships>"),
            format!("<ct:Types xmlns:ct=\"{TYPES}\">{}</ct:Types>", types("ct:")),
        ),
        (
            "spaces in the end tags",
            format!("<Relationships xmlns=\"{RELS}\"></Relationships >"),
            format!("<Types xmlns=\"{TYPES}\">{}</Types\n>", types("")),
        ),
    ]
}

fn fixture(rels: &str, types: &str) -> Result<Vec<u8>> {
    let dot_rels = format!(
        "<Relationships xmlns=\"{RELS}\"><Relationship Id=\"rId1\" Type=\"{REL_TYPE}/officeDocument\" \
         Target=\"word/document.xml\"/></Relationships>"
    );
    let document = "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                    <w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p><w:sectPr/></w:body></w:document>";
    let mut buf = Vec::new();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
    for (name, body) in [
        ("[Content_Types].xml", types),
        ("_rels/.rels", dot_rels.as_str()),
        (MAIN_RELS, rels),
        ("word/document.xml", document),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(body.as_bytes())?;
    }
    zip.finish()?;
    Ok(buf)
}

/// A picture, an external link, a footnote, a comment and a new list.
fn edited(doc: &DocumentTree) -> Result<DocumentTree> {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let blob = ImageBlob {
        content_type: "image/png".into(),
        data: PNG.to_vec().into(),
    };
    let doc = doc.insert_inline_image_at(at(5), blob, 914_400, 914_400);
    let doc = doc.toggle_list_on_range(at(0), at(0), ListSynthesisKind::Bullet);
    let (mut doc, _) = doc.insert_note_at(at(5), NoteKind::Footnote);
    doc.comment_defs.insert(
        0,
        CommentDef {
            author: "Reviewer".into(),
            paragraphs: vec!["note".into()],
            ..Default::default()
        },
    );
    let p = doc.blocks[0].as_paragraph_mut().context("paragraph")?;
    p.hyperlinks.push(Hyperlink {
        start: 0,
        end: 5,
        target: LINK.into(),
        ..Default::default()
    });
    p.dirty = true;
    Ok(doc)
}

/// a. A zero-edit save writes both parts back byte for byte.
/// b. With content that needs seven new parts and a link, every source byte of
///    both parts stays, every id the body names is declared, every internal
///    target exists, every new part has a relationship and a content type.
/// c. The re-read has the picture, the link, the footnote, the comment and
///    the bullet.
pub(crate) fn run_package_rows_roundtrip() -> Result<()> {
    for (what, rels, types) in spellings() {
        let archive =
            read_docx(&fixture(&rels, &types)?).with_context(|| format!("{what}: read"))?;
        let untouched = zip_entries(&write_docx(&archive, &archive.document)?)?;
        for (name, source) in [(MAIN_RELS, &rels), ("[Content_Types].xml", &types)] {
            if !untouched
                .iter()
                .any(|(n, b)| n == name && b == source.as_bytes())
            {
                bail!("step 72a: {what}: a zero-edit save changed {name}");
            }
        }
        let doc = edited(&archive.document)?;
        for (path, bytes) in [
            ("write_docx", write_docx(&archive, &doc)?),
            ("save_docx", save_docx(&doc)?),
        ] {
            let what = format!("{what}, {path}");
            assert_document_xml_well_formed(&bytes).with_context(|| format!("step 72b: {what}"))?;
            let parts = zip_entries(&bytes)?;
            let part = |name: &str| {
                parts
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, b)| b.as_slice())
                    .with_context(|| format!("step 72b: {what}: no {name}"))
            };
            /* Everything before the root's end is the source's. */
            for (name, source) in [(MAIN_RELS, &rels), ("[Content_Types].xml", &types)] {
                let kept = source
                    .strip_suffix("/>")
                    .unwrap_or_else(|| source.rsplit_once("</").map_or(source, |(head, _)| head));
                if !part(name)?.starts_with(kept.as_bytes()) {
                    bail!("step 72b: {what}: {name} was rewritten");
                }
            }
            let rows = parse_relationships(part(MAIN_RELS)?)?;
            let declared = parse_content_types(part("[Content_Types].xml")?)?;
            let xml = std::str::from_utf8(part("word/document.xml")?)?;
            for attr in ["r:id=\"", "r:embed=\""] {
                for rest in xml.split(attr).skip(1) {
                    let id = rest.split('"').next().unwrap_or_default();
                    if rows.by_id(id).is_none() {
                        bail!("step 72b: {what}: `{id}` is declared nowhere");
                    }
                }
            }
            let internal = rows
                .items
                .iter()
                .filter(|r| r.target_mode == TargetMode::Internal);
            let mut reached = 0;
            for r in internal {
                let name = format!("word/{}", r.target);
                part(&name)?;
                reached += 1;
                let content_type = declared.lookup(&format!("/{name}"));
                if content_type.is_none_or(|t| t == "application/xml") {
                    bail!("step 72b: {what}: {name} has no content type of its own");
                }
            }
            /* image, comments, people (who wrote them), footnotes, settings
            (they name the line over the notes, #1263), numbering, styles
            (the list's). */
            if reached != 7 {
                bail!("step 72b: {what}: {reached} parts reached, want 7: {rows:?}");
            }

            let back = read_docx(&bytes).with_context(|| format!("step 72c: {what}: re-read"))?;
            let p = back.document.nth_paragraph(0).context("paragraph")?;
            let picture = p.inline_objects.iter().find_map(|o| match &o.kind {
                InlineKind::Image { media_key, .. } => media_key.clone(),
                _ => None,
            });
            let picture = picture.and_then(|key| back.document.media.get(&key).cloned());
            if picture.map(|b| b.data).as_deref() != Some(PNG)
                || p.hyperlinks.iter().map(|h| h.target.as_str()).ne([LINK])
                || p.resolved_marker.is_none()
                || back.document.comment_defs.len() != 1
                || !back
                    .document
                    .footnote_stories
                    .values()
                    .any(|s| s.note_type == engine::NoteType::Normal)
            {
                bail!("step 72c: {what}: content lost on the re-read: {p:?}");
            }
        }
    }
    println!(
        "[roundtrip] step 72 OK — new parts and links are declared whatever the rels / content-types root looks like; a zero-edit save keeps both parts"
    );
    Ok(())
}
