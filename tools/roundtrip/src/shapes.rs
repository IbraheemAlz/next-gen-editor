//! Step 165 — issue #856: shapes, groups, lines and VML.
//!
//! They are read into a model that is painted (`engine::Drawing`) and are
//! always written from their source bytes: a zero-edit save is byte-identical,
//! typing beside one is a pure insertion, and typing INSIDE a shape changes
//! its story only.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{Block, BlockPath, DocumentTree, InlineKind, LogicalPos, StoryRef};
use format_docx::test_fixtures::{SHAPES_DOCUMENT_XML, shapes_docx};

/// `doc` saved on both paths, the main part of each.
fn save(step: &str, archive: &format_docx::DocxArchive, doc: &DocumentTree) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (path, bytes) in [
        ("write_docx", format_docx::write_docx(archive, doc)),
        ("save_docx", format_docx::save_docx(doc)),
    ] {
        let bytes = bytes.with_context(|| format!("{step} {path}"))?;
        assert_document_xml_well_formed(&bytes).with_context(|| format!("{step} {path}"))?;
        read_docx(&bytes).with_context(|| format!("{step} {path} re-read"))?;
        out.push(String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")?);
    }
    Ok(out)
}

/// What `saved` has more than `source` in ONE place; `None` when a source
/// byte is missing or respelled.
fn insertion<'a>(source: &str, saved: &'a str) -> Option<&'a str> {
    let head = source
        .bytes()
        .zip(saved.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let tail = source
        .bytes()
        .rev()
        .zip(saved.bytes().rev())
        .take(source.len() - head)
        .take_while(|(a, b)| a == b)
        .count();
    (head + tail == source.len()).then(|| saved.get(head..saved.len() - tail))?
}

/// a. Every shape is read; a zero-edit save is byte-identical.
/// b. Typing at the end of every paragraph (behind its shapes) inserts and
///    rewrites nothing.
/// c. Typing in the text of a shape, alone and in a group, inserts into its
///    `<w:txbxContent>` and rewrites nothing.
/// d. A resize of a DrawingML shape changes numbers only, and is read back.
pub(crate) fn run_shapes_roundtrip() -> Result<()> {
    let archive = read_docx(&shapes_docx()).context("step 165: read")?;
    let doc = &archive.document;

    let objects: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .flat_map(|p| &p.inline_objects)
        /* The page's horizontal line is no shape (step 213). */
        .filter(|o| !matches!(o.kind, InlineKind::HorizontalLine(_)))
        .collect();
    let unread = objects.iter().filter(|o| {
        o.drawing
            .as_ref()
            .is_none_or(|d| d.shapes.is_empty() || d.unsupported.is_some())
    });
    let unread = unread.count();
    if objects.len() != 22 || unread > 0 {
        bail!(
            "step 165a: {} objects, {unread} not understood",
            objects.len()
        );
    }
    for xml in save("step 165a", &archive, doc)? {
        if xml != SHAPES_DOCUMENT_XML {
            bail!("step 165a: a zero-edit save changed the part");
        }
    }
    println!("[roundtrip] step 165a OK — 22 drawings read; a zero-edit save is byte-identical");

    for (i, p) in doc.blocks.iter().enumerate() {
        let Some(p) = p.as_paragraph() else { continue };
        let end = LogicalPos::new(BlockPath::top(i as u32), p.text.len() as u32);
        for xml in save("step 165b", &archive, &doc.insert_text(end, "!"))? {
            match insertion(SHAPES_DOCUMENT_XML, &xml) {
                Some(new) if new.contains('!') => {}
                got => bail!("step 165b: typing in paragraph {i} wrote {got:?}"),
            }
        }
    }
    println!("[roundtrip] step 165b OK — typing beside the shapes is a pure insertion");

    for text in ["Ellipse", "Group"] {
        let says = |at: &StoryRef| match doc.story_blocks(at).as_deref() {
            Some([Block::Paragraph(p)]) => p.text == text,
            _ => false,
        };
        let at = doc.story_refs().into_iter().find(says);
        let at = at.with_context(|| format!("step 165c: no text box says {text:?}"))?;
        let end = LogicalPos::new(BlockPath::top(0), text.len() as u32);
        let story = doc.story_tree(&at).context("step 165c: the story")?;
        let story = story.insert_text(end, "!").blocks.into_iter().collect();
        let typed = doc
            .with_story_blocks(&at, story)
            .context("step 165c: the text box is gone")?;
        for xml in save("step 165c", &archive, &typed)? {
            if insertion(SHAPES_DOCUMENT_XML, &xml) != Some("!") {
                bail!("step 165c: typing in {text:?} rewrote its drawing: {xml}");
            }
        }
    }
    println!("[roundtrip] step 165c OK — typing in a shape changes its text only");

    let blank = |xml: &str| -> String { xml.chars().filter(|c| !c.is_ascii_digit()).collect() };
    let mut resized = 0;
    for (i, p) in doc.blocks.iter().enumerate() {
        let Some(p) = p.as_paragraph() else { continue };
        for (k, o) in p.inline_objects.iter().enumerate() {
            /* Word wraps a shape in an `mc:AlternateContent`; VML has no
            extent to patch. */
            let drawn = o.source_xml.as_deref().unwrap_or_default();
            if !drawn.starts_with(b"<w:drawing") && !drawn.starts_with(b"<mc:AlternateContent") {
                continue;
            }
            let at = BlockPath::top(i as u32);
            let small = doc.resize_inline_image_at(&at, o.at, 444_444, 333_333);
            for bytes in [
                format_docx::write_docx(&archive, &small)?,
                format_docx::save_docx(&small)?,
            ] {
                let xml = String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")?;
                if xml == SHAPES_DOCUMENT_XML || blank(&xml) != blank(SHAPES_DOCUMENT_XML) {
                    bail!("step 165d: a resize of shape {k} in paragraph {i} is not its numbers");
                }
                let back = read_docx(&bytes)?.document;
                let back = back.blocks[i].as_paragraph().context("a paragraph")?;
                let back = back.inline_objects[k].drawing.as_deref();
                if back.map(|d| (d.width_emu, d.height_emu)) != Some((444_444, 333_333)) {
                    bail!("step 165d: shape {k} in paragraph {i} is read back as {back:?}");
                }
            }
            resized += 1;
        }
    }
    if resized == 0 {
        bail!("step 165d: nothing was resized");
    }
    println!("[roundtrip] step 165d OK — {resized} resized shapes are saved in their numbers");
    Ok(())
}
