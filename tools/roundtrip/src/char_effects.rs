//! Steps 145 / 146 — hidden text (issue #857) and the character spacing,
//! scale and position (issue #855): both are read into the model and written
//! back from it, so an untouched save must keep every byte and an edit may
//! only insert.

use super::{assert_document_xml_well_formed, build_styled_docx, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, CharAdvanced, DocumentTree, LogicalPos, SpanStyle};
use format_docx::opc::archive::DocxArchive;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="character" w:styleId="Gone"><w:name w:val="Gone"/><w:rPr><w:vanish/></w:rPr></w:style></w:styles>"#;

fn open(body: &str) -> Result<(String, DocxArchive)> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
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

/// Step 145 — a hidden run, a run hidden by its character style and a hidden
/// mark, beside `<w:webHidden/>` / `<w:specVanish/>` which only travel.
pub fn run_hidden_text_roundtrip() -> Result<()> {
    let (xml, archive) = open(
        r#"<w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r><w:t>one</w:t></w:r><w:r><w:rPr><w:vanish/><w:webHidden/><w:sz w:val="40"/><w:specVanish/></w:rPr><w:t>secret</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Gone"/></w:rPr><w:t>hidden</w:t></w:r><w:r><w:t>two</w:t></w:r></w:p><w:p><w:r><w:t>plain</w:t></w:r></w:p>"#,
    )?;
    let doc = &archive.document;
    let read = doc.without_hidden_text().to_plain_text();
    if read.contains("secret") || read.contains("hidden") || !read.contains("onetwo") {
        bail!("145a: a reader sees {read:?}");
    }
    expect("145b", &save(&archive, doc)?, &xml)?;
    let typed = doc.insert_text(at(0, 18), "X");
    expect(
        "145c",
        &save(&archive, &typed)?,
        &xml.replace("two<", "twoX<"),
    )?;
    // Hiding text writes the element; showing it again drops it.
    let vanish = |on| SpanStyle {
        vanish: Some(on),
        ..SpanStyle::default()
    };
    let hidden = doc.apply_style(at(1, 0), at(1, 5), vanish(true));
    let out = save(&archive, &hidden)?;
    if !out.contains(r#"<w:r><w:rPr><w:vanish/></w:rPr><w:t"#) {
        bail!("145d: a hidden run is not written as hidden: {out}");
    }
    let shown = hidden.apply_style(at(1, 0), at(1, 5), vanish(false));
    let tail = save(&archive, &shown)?;
    let second = tail.rsplit("<w:p>").next().unwrap_or_default();
    if second.contains("<w:vanish/>") {
        bail!("145e: shown again, still hidden: {second}");
    }
    println!(
        "[roundtrip] step 145a–e OK — hidden text by run, style and mark: untouched save \
         identical, typing beside it only inserts, hiding and showing write <w:vanish> (#857)"
    );
    Ok(())
}

/// Step 146 — `<w:spacing>` / `<w:w>` / `<w:position>` from the model, with
/// `<w:kern>` / `<w:em>` between them from the grab bag, in schema order.
pub fn run_character_spacing_roundtrip() -> Result<()> {
    let (xml, archive) = open(
        r#"<w:p><w:r><w:rPr><w:spacing w:val="-15"/><w:w w:val="150"/><w:kern w:val="28"/><w:position w:val="-12"/><w:sz w:val="40"/><w:em w:val="dot"/></w:rPr><w:t>wide</w:t></w:r></w:p><w:p><w:r><w:t>plain</w:t></w:r></w:p>"#,
    )?;
    let doc = &archive.document;
    expect("146a", &save(&archive, doc)?, &xml)?;
    let typed = doc.insert_text(at(0, 4), "X");
    expect(
        "146b",
        &save(&archive, &typed)?,
        &xml.replace("wide<", "wideX<"),
    )?;
    let spaced = SpanStyle {
        advanced: CharAdvanced {
            spacing_twips: Some(60),
            scale_pct: Some(80),
            position_half_pt: Some(6),
        },
        ..SpanStyle::default()
    };
    let set = doc.apply_style(at(1, 0), at(1, 5), spaced);
    let out = save(&archive, &set)?;
    let want = r#"<w:rPr><w:spacing w:val="60"/><w:w w:val="80"/><w:position w:val="6"/></w:rPr>"#;
    if !out.contains(want) {
        bail!("146c: spacing set in the editor is not written: {out}");
    }
    println!(
        "[roundtrip] step 146a–c OK — character spacing, scale and position from the model, \
         kerning and emphasis marks carried along, in schema order (#855)"
    );
    Ok(())
}
