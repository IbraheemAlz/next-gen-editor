//! Step 241 — a paragraph's own `<w:widowControl>` is read and kept (issue
//! #840).

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{Alignment, BlockPath, DocumentTree, LogicalPos};
use format_docx::test_fixtures::docx_with_body;
use format_docx::{DocxArchive, write_docx};

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// Save `doc`: its `document.xml` is `want`, and every paragraph reads back
/// with the properties it has in the editor.
fn check(what: &str, archive: &DocxArchive, doc: &DocumentTree, want: &str) -> Result<DocxArchive> {
    let saved = write_docx(archive, doc).with_context(|| format!("{what}: save"))?;
    assert_document_xml_well_formed(&saved).with_context(|| what.to_string())?;
    let xml = doc_xml(&saved)?;
    if xml != want {
        bail!("{what}:\n--- expected ---\n{want}\n--- got ---\n{xml}");
    }
    let back = read_docx(&saved).with_context(|| format!("{what}: re-read"))?;
    for i in 0..doc.blocks.len() as u32 {
        let props = |d: &DocumentTree| d.nth_paragraph(i).map(|p| p.props.clone());
        if props(&back.document) != props(doc) {
            bail!("{what}: paragraph {i} reads back differently");
        }
    }
    Ok(back)
}

/// Step 241 (#840) — the paragraph's own switch, off: read into the model, and
/// in the file once, in its place, after an edit beside it.
pub(super) fn run_widow_control_roundtrip() -> Result<()> {
    let fixture = docx_with_body(
        "<w:p><w:pPr><w:keepNext/><w:widowControl w:val=\"0\"/><w:ind w:left=\"720\"/></w:pPr>\
         <w:r><w:t>Loose</w:t></w:r></w:p><w:p><w:r><w:t>Tight</w:t></w:r></w:p>",
    );
    let archive = read_docx(&fixture).context("step 241: read")?;
    let own = |i| {
        let p = archive.document.nth_paragraph(i);
        p.map(|p| (p.props.widow_control, p.direct_overrides.widow_control))
    };
    if (own(0), own(1)) != (Some((Some(false), Some(false))), Some((None, None))) {
        bail!("step 241: read {:?} / {:?}", own(0), own(1));
    }
    let edited = archive
        .document
        .set_alignment(at(0), at(0), Alignment::Center)
        .insert_text(at(0), "x");
    let want = doc_xml(&fixture)?
        .replace(
            "w:left=\"720\"/>",
            "w:left=\"720\"/><w:jc w:val=\"center\"/>",
        )
        .replace("<w:t>Loose", "<w:t>xLoose");
    check("step 241", &archive, &edited, &want)?;
    println!("[roundtrip] step 241 OK — a paragraph's own widowControl is read and kept");
    Ok(())
}
