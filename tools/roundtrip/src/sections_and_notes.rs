//! Steps 270 – 279 — breaks, columns, sections and notes through an edit and a
//! save.

use super::{assert_document_xml_well_formed, build_styled_docx, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos};
use format_docx::opc::archive::DocxArchive;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;

fn open(body: &str) -> Result<(String, DocxArchive)> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let archive = read_docx(&build_styled_docx(STYLES_XML, &xml)).context("read")?;
    Ok((xml, archive))
}

fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = super::write_docx(archive, doc).context("save")?;
    assert_document_xml_well_formed(&bytes)?;
    String::from_utf8(extract_doc_xml(&bytes)?).context("utf8")
}

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset as u32)
}

fn expect(step: &str, got: &str, want: &str) -> Result<()> {
    if got != want {
        bail!("{step}: saved\n{got}\nexpected\n{want}");
    }
    Ok(())
}

/// Step 270 — the breaks of a run (issue #871).
///
/// a. Untouched, the save is the source.
/// b. Typing beside a column break, or beside a break that says where the
///    next line starts (`w:clear`), only inserts: the column break used to come
///    back as a line break, the other one without its attributes.
/// c. Split at the column break and joined again: the source once more, but
///    for the run that is two now.
/// d. A column break typed here is Word's element, and the text around it
///    keeps every byte.
pub fn run_breaks_roundtrip() -> Result<()> {
    const COLUMNS: &str = r#"<w:sectPr><w:cols w:num="2" w:space="720"/></w:sectPr>"#;
    let (xml, archive) = open(&format!(
        r#"<w:p><w:r w:rsidR="00B1"><w:t>left</w:t><w:br w:type="column"/><w:t>right</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>float</w:t><w:br w:type="textWrapping" w:clear="all"/><w:t>below</w:t></w:r></w:p>{COLUMNS}"#
    ))?;
    let doc = &archive.document;
    expect("270a", &save(&archive, doc)?, &xml)?;

    for (block, offset, from, to) in [
        (0, 4, "left<", "leftX<"),
        (0, 5, "right<", "Xright<"),
        (1, 5, "float<", "floatX<"),
        (1, 8, "below<", "Xbelow<"),
    ] {
        let typed = doc.insert_text(at(block, offset), "X");
        expect("270b", &save(&archive, &typed)?, &xml.replace(from, to))?;
    }

    let joined = doc
        .split_paragraph(at(0, 4))
        .delete_range(at(0, 4), at(1, 0));
    let seam = r#"</w:r><w:r w:rsidR="00B1">"#;
    expect("270c", &save(&archive, &joined)?.replace(seam, ""), &xml)?;

    let broken = doc.insert_text(at(0, 2), "\u{E}");
    expect(
        "270d",
        &save(&archive, &broken)?,
        &xml.replace(
            "<w:t>left</w:t>",
            r#"<w:t>le</w:t><w:br w:type="column"/><w:t>ft</w:t>"#,
        ),
    )?;
    println!(
        "[roundtrip] step 270a–d OK — a column break stays one through edits, splits and joins, \
         and a break keeps its w:clear (#871)"
    );
    Ok(())
}
