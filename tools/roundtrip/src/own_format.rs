//! Steps 240 / 241 — a paragraph's `<w:pPr>` says what the paragraph itself
//! says (issues #841 / #840): editing its style or giving it another one
//! writes none of the style's values into it, and its own
//! `<w:widowControl>` is read and kept.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{Alignment, BlockPath, DocumentTree, LogicalPos, ParaProperties, Spacing};
use format_docx::test_fixtures::{docx_with_body, styles_patch_docx};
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

/// Step 240 (#841) — "heading 1" gets 24 pt before and is centred; a letter
/// typed into each paragraph is all `document.xml` gains, and `styles.xml` is
/// the only other part that changes. The recorded `<w:pPr>` used to be compared
/// with the live one under the OLD style, so the heading came back with the
/// style's new values as its own.
pub(super) fn run_style_edit_roundtrip() -> Result<()> {
    let fixture = styles_patch_docx();
    let archive = read_docx(&fixture).context("step 240: read")?;
    let source = doc_xml(&fixture)?;
    let patch = ParaProperties {
        alignment: Some(Alignment::Center),
        spacing: Spacing {
            before_twips: 480,
            ..Default::default()
        },
        ..Default::default()
    };
    let edited = archive
        .document
        .modify_style("Heading1", Some(patch), None, None, None);
    let typed = edited.insert_text(at(0), "x").insert_text(at(1), "x");
    let want = source
        .replace("<w:t>Chapter", "<w:t>xChapter")
        .replace(">See ", ">xSee ");
    let back = check("step 240", &archive, &typed, &want)?;
    let styles = "word/styles.xml";
    if entry_bytes(&back, styles) == entry_bytes(&archive, styles) {
        bail!("step 240: the edited style was not saved");
    }
    for (name, bytes) in &archive.other_entries {
        if name != styles && entry_bytes(&back, name) != Some(bytes.as_slice()) {
            bail!("step 240: {name} changed");
        }
    }
    /* Another style: another `<w:pStyle>`, nothing else. */
    let restyled = typed.set_paragraph_style(at(1), at(1), Some("Heading1".into()));
    check(
        "step 240 (another style)",
        &archive,
        &restyled,
        &want.replace("\"Quote2\"", "\"Heading1\""),
    )?;
    println!(
        "[roundtrip] step 240 OK — a style edit and another style change styles.xml and the pStyle, never the paragraph's own formatting"
    );
    Ok(())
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
