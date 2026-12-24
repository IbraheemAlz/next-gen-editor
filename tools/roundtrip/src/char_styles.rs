//! Steps 247 – 249 — issue #801: character styles. A run holds the NAME of
//! its style (`<w:rStyle>`) and its own formatting; the definitions are the
//! document's, and `styles.xml` changes only where one is first used or
//! edited.

use super::{assert_document_xml_well_formed, entry_bytes, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, SpanStyle};
use format_docx::test_fixtures::package_with_styles;
use format_docx::{DocxArchive, write_docx};

/// The default character style, a style with children the model does not hold,
/// and a table style.
const STYLES: &str = concat!(
    r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style>"#,
    r#"<w:style w:type="character" w:customStyle="1" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="DefaultParagraphFont"/><w:rsid w:val="00AA11BB"/><w:rPr><w:b/><w:color w:val="C00000" w:themeColor="accent2"/><w:kern w:val="16"/></w:rPr></w:style>"#,
    r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Table Grid"/></w:style>"#,
);

const PRINT: &str = r#"<w:r w:rsidRPr="00AA11BB"><w:t>Read the small print</w:t></w:r>"#;
const MAIN: &str = r#"<w:r w:rsidRPr="00CC22DD"><w:rPr><w:rStyle w:val="Code"/><w:sz w:val="40"/></w:rPr><w:t>main</w:t></w:r>"#;

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset: offset as u32,
    }
}

/// `document.xml` and `styles.xml` of `doc` saved over `archive` — the same
/// on both save paths.
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> Result<(String, String)> {
    let mut out = None;
    for bytes in [
        write_docx(archive, doc).context("write_docx")?,
        format_docx::save_docx(doc).context("save_docx")?,
    ] {
        assert_document_xml_well_formed(&bytes)?;
        let back = read_docx(&bytes).context("re-read")?;
        let styles = entry_bytes(&back, "word/styles.xml").context("styles.xml")?;
        let parts = (
            String::from_utf8(extract_doc_xml(&bytes)?)?,
            String::from_utf8(styles.to_vec())?,
        );
        if out.get_or_insert_with(|| parts.clone()) != &parts {
            bail!("the two save paths differ");
        }
    }
    out.context("two saves")
}

fn same(what: &str, got: &str, expected: &str) -> Result<()> {
    if got != expected {
        bail!("{what}:\n--- expected ---\n{expected}\n--- got ---\n{got}");
    }
    Ok(())
}

/// Steps:
///
/// - 247 — an untouched save is byte-identical, and the run holds the name of
///   its style next to its own size, nothing of the style.
/// - 248 — a Word built-in put on a word splits its run and adds
///   `<w:rStyle>`; `styles.xml` gains its definition and keeps every byte it
///   had. Taking a run out of its style drops its `<w:rStyle>` only.
/// - 249 — an edited definition changes its own `<w:style>` element only (the
///   children the model does not hold stay), no run; and a package made from
///   the model alone defines the styles its runs name (issue #627).
pub(super) fn run_character_styles_roundtrip() -> Result<()> {
    let body = format!(
        r#"<w:p>{PRINT}</w:p><w:p><w:r><w:t xml:space="preserve">Call </w:t></w:r>{MAIN}</w:p>"#
    );
    let fixture = package_with_styles(&body, "", STYLES);
    let archive = read_docx(&fixture).context("read")?;
    let doc = &archive.document;
    let (source, styles) = saved(&archive, doc)?;
    same(
        "an untouched document.xml",
        &source,
        &String::from_utf8(extract_doc_xml(&fixture)?)?,
    )?;
    same(
        "an untouched styles.xml",
        &styles,
        std::str::from_utf8(entry_bytes(&archive, "word/styles.xml").context("styles.xml")?)?,
    )?;
    let own = SpanStyle {
        char_style: Some("Code".into()),
        font_size: Some(20.0),
        ..SpanStyle::default()
    };
    let main = |doc: &DocumentTree| -> Result<SpanStyle> {
        Ok(doc.nth_paragraph(1).context("two paragraphs")?.style_at(5))
    };
    if main(doc)? != own {
        bail!("the run is more than its style's name: {:?}", main(doc)?);
    }
    println!(
        "[roundtrip] step 247 OK — an untouched save is byte-identical, a run names its character style"
    );

    let (known, id) = doc.with_char_style_for("Emphasis");
    let styled = known.apply_style(at(0, 9), at(0, 14), SpanStyle::char_style_patch(Some(&id)));
    let (xml, defined) = saved(&archive, &styled)?;
    let run = |rpr: &str, text: &str| {
        /* A bare source `<w:t>` gains `xml:space` only where it needs it. */
        let space = if text == text.trim() {
            ""
        } else {
            r#" xml:space="preserve""#
        };
        format!(r#"<w:r w:rsidRPr="00AA11BB">{rpr}<w:t{space}>{text}</w:t></w:r>"#)
    };
    let split = [
        run("", "Read the "),
        run(r#"<w:rPr><w:rStyle w:val="Emphasis"/></w:rPr>"#, "small"),
        run("", " print"),
    ];
    same(
        "a word in Emphasis",
        &xml,
        &source.replacen(PRINT, &split.concat(), 1),
    )?;
    let kept = styles
        .strip_suffix("</w:styles>")
        .context("the root ends")?;
    let added = defined
        .strip_prefix(kept)
        .and_then(|s| s.strip_suffix("</w:styles>"))
        .context("styles.xml lost bytes")?;
    if !added.starts_with("<w:style ")
        || added.matches("<w:style ").count() != 1
        || !added.contains(r#"w:styleId="Emphasis""#)
    {
        bail!("styles.xml gained more than Emphasis: {added}");
    }
    let cleared = doc.apply_style(at(1, 5), at(1, 9), SpanStyle::char_style_patch(None));
    let (xml, unchanged) = saved(&archive, &cleared)?;
    same(
        "a run taken out of its style",
        &xml,
        &source.replacen(r#"<w:rStyle w:val="Code"/>"#, "", 1),
    )?;
    same("styles.xml after that", &unchanged, &styles)?;
    println!(
        "[roundtrip] step 248 OK — a built-in on a word adds its name and its definition, clearing drops the name only"
    );

    let italic = SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    };
    let edited = doc
        .try_modify_char_style("Code", Some(italic), None, None)
        .context("an edit")?;
    let (xml, restyled) = saved(&archive, &edited)?;
    same("document.xml after a style edit", &xml, &source)?;
    same(
        "an edited style",
        &restyled,
        &styles.replacen(
            r#"<w:b/><w:color w:val="C00000""#,
            r#"<w:b/><w:i/><w:color w:val="C00000""#,
            1,
        ),
    )?;
    let mut alone = styled.clone();
    alone.source_package = None;
    let bytes = format_docx::build_minimal_docx(&alone).context("minimal package")?;
    let back = read_docx(&bytes).context("re-read the minimal package")?;
    for id in ["Code", "Emphasis"] {
        let (got, want) = (&back.document.char_styles, &styled.char_styles);
        if got.get(id).map(|s| &s.name) != want.get(id).map(|s| &s.name) {
            bail!("a package made from the model does not define {id}");
        }
    }
    if main(&back.document)? != own {
        bail!("the run changed: {:?}", main(&back.document)?);
    }
    println!(
        "[roundtrip] step 249 OK — a style edit rewrites its own element only, a new package defines the styles its runs name"
    );
    Ok(())
}
