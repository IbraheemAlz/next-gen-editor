//! Steps 297 - 299 — what crosses the clipboard, as the `.docx` it is saved
//! in, and an address made a link while it is typed.

use super::{assert_document_xml_well_formed, read_docx, rewritten_region, zip_entries};
use anyhow::{Context, Result, ensure};
use engine::html::{HtmlTarget, from_html_blocks_into, to_clipboard_html_with};
use engine::{BlockPath, DocumentTree, InlineObject, LinkEdit, LogicalPos, Paragraph};
use format_docx::{DocxArchive, ObjectCopier, ObjectPaster, StoryPart, test_fixtures};
use std::collections::BTreeMap;

type Parts = BTreeMap<String, Vec<u8>>;

const BODY: &str = "word/document.xml";

fn parts(bytes: &[u8]) -> Result<Parts> {
    Ok(zip_entries(bytes)?.into_iter().collect())
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<Vec<u8>> {
    let bytes = format_docx::write_docx(archive, doc)?;
    assert_document_xml_well_formed(&bytes)?;
    Ok(bytes)
}

/// `target` with the whole body of `from` copied and pasted behind it.
fn pasted(from: &DocumentTree, target: &DocumentTree) -> DocumentTree {
    let blocks: Vec<_> = from.blocks.iter().cloned().collect();
    let html = to_clipboard_html_with(
        &blocks,
        from,
        &ObjectCopier::new(from, &StoryPart::Body),
        &from.copied_notes(&blocks, false),
        &|| from.note_markers(),
    );
    let paster = ObjectPaster::new(target);
    let mut reader = HtmlTarget::new(target).with_object_reader(&paster);
    let blocks = from_html_blocks_into(&html.html, &mut reader);
    let adopted = reader.finish();
    let mut doc = target.clone();
    for block in blocks {
        doc.blocks.push_back(block);
    }
    doc.media.extend(adopted.media);
    let mut charts = doc.charts.as_deref().cloned().unwrap_or_default();
    charts.extend(adopted.charts);
    doc.charts = Some(std::sync::Arc::new(charts));
    if let Some(numbering) = adopted.numbering {
        doc.numbering = numbering;
    }
    if let Some(styled) = &adopted.styled {
        doc.adopt_styles_of(styled);
    }
    doc.with_pasted_notes(&adopted.notes, None)
        .with_list_markers_refreshed()
}

fn objects(doc: &DocumentTree) -> Vec<InlineObject> {
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p| {
        out.extend(p.inline_objects.iter().cloned());
    });
    out
}

/// Step 297 — issue #968: a document full of shapes, and one of charts, pasted
/// into another. The other keeps every byte it had, the drawings are there when
/// it is opened again, and each names a part the package has.
fn drawings(step: &str, from: &[u8]) -> Result<usize> {
    let target_bytes = test_fixtures::part_scoped_media_docx(b"body", b"header");
    let before = parts(&target_bytes)?;
    let archive = read_docx(&target_bytes)?;
    let from = read_docx(from)?.document;
    let after_bytes = save(&archive, &pasted(&from, &archive.document))?;
    let after = parts(&after_bytes)?;
    for (name, bytes) in &before {
        let grows = [BODY, "word/_rels/document.xml.rels", "[Content_Types].xml"];
        ensure!(
            grows.contains(&name.as_str()) || after.get(name) == Some(bytes),
            "{step}: the paste changed {name}"
        );
    }
    let (_, lost, _) = rewritten_region(&before[BODY], &after[BODY]);
    ensure!(
        lost == 0,
        "{step}: the paste respelled {lost} bytes of the document"
    );

    let again = read_docx(&after_bytes)?.document;
    let drawn = |doc: &DocumentTree| {
        objects(doc)
            .iter()
            .filter(|o| o.drawing.is_some() || o.kind.chart_part().is_some())
            .count()
    };
    let (want, got) = (drawn(&from), drawn(&again) - drawn(&archive.document));
    ensure!(
        want > 0 && got == want,
        "{step}: {want} drawings copied, {got} saved"
    );
    for part in objects(&again).iter().filter_map(|o| o.kind.chart_part()) {
        ensure!(after.contains_key(part), "{step}: no part {part}");
    }
    Ok(want)
}

/// Step 298 — issues #1002 / #914 / #1038: fields, hidden text, spacing and
/// line breaks in a copy are saved as Word writes them.
fn text() -> Result<()> {
    let field = |code: &str, result: &str| {
        format!(
            concat!(
                r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
                r#"<w:r><w:instrText xml:space="preserve"> {} </w:instrText></w:r>"#,
                r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{}</w:t></w:r>"#,
                r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            ),
            code, result
        )
    };
    let run = |props: &str, text: &str| {
        format!(r#"<w:r><w:rPr>{props}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let kept = [
        r#"<w:spacing w:val="40"/>"#,
        r#"<w:w w:val="150"/>"#,
        r#"<w:position w:val="6"/>"#,
        "<w:vanish/>",
        "<w:br/>",
        "PAGE \\* ROMAN",
        "SEQ Figure",
    ];
    let body = format!(
        "<w:p>{}{}{}{}<w:r><w:br/></w:r>{}{}</w:p>",
        run(kept[0], "spaced "),
        run(kept[1], "wide "),
        run(kept[2], "high "),
        run(kept[3], "hidden "),
        field(kept[5], "IV"),
        field(kept[6], "2"),
    );
    let doc = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let from = read_docx(&test_fixtures::docx_of(&doc, &[], &[]))?.document;
    let target = test_fixtures::part_scoped_media_docx(b"body", b"header");
    let archive = read_docx(&target)?;
    let bytes = save(&archive, &pasted(&from, &archive.document))?;
    let saved = parts(&bytes)?;
    let xml = String::from_utf8_lossy(&saved[BODY]);
    for want in kept {
        ensure!(xml.matches(want).count() == 1, "step 298: {want} in {xml}");
    }
    Ok(())
}

/// Step 299 — issue #893: an address becomes a link as it is typed. Nothing of
/// the paragraph is written anew, and taken back the file is the old one.
fn typed_link() -> Result<()> {
    let typed = "See https://example.com/a";
    let p = Paragraph {
        text: typed.into(),
        ..Default::default()
    };
    let bytes = format_docx::build_minimal_docx(&DocumentTree::from_blocks(vec![
        engine::Block::Paragraph(p),
    ]))?;
    let archive = read_docx(&bytes)?;
    let doc = &archive.document;
    let at = LogicalPos::new(BlockPath::top(0), typed.len() as u32);
    let (scope, found) = doc
        .address_ended_at(&at, ' ', None)
        .context("step 299: an address")?;
    let edit = LinkEdit {
        address: Some(&found.url),
        ..Default::default()
    };
    let (linked, _) = doc
        .try_set_link(&scope, edit, None)
        .context("step 299: a link")?;
    let saved = save(&archive, &linked)?;
    let again = read_docx(&saved)?.document;
    let p = again.blocks[0].as_paragraph().context("a paragraph")?;
    let links = p.links();
    ensure!(
        p.text == typed && links.len() == 1 && links[0].address == "https://example.com/a",
        "step 299: {:?} {links:?}",
        p.text
    );
    ensure!(
        parts(&save(&archive, doc)?)? == parts(&bytes)?,
        "step 299: a save without the link is the file as it was"
    );
    Ok(())
}

pub(crate) fn run_clipboard_roundtrip() -> Result<()> {
    let shapes = drawings("step 297", &test_fixtures::shapes_docx())?;
    let charts = drawings("step 297", &test_fixtures::charts_docx())?;
    println!(
        "[roundtrip] step 297 OK — {shapes} shapes and {charts} charts pasted and saved (issue #968)"
    );
    text().context("step 298")?;
    println!(
        "[roundtrip] step 298 OK — pasted fields, hidden and spaced text saved (issues #1002 / #914)"
    );
    typed_link()?;
    println!("[roundtrip] step 299 OK — a typed address saved as a link (issue #893)");
    Ok(())
}
