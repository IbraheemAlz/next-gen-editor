//! Steps 255 – 259 — text as Word writes and reads it.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos};
use format_docx::test_fixtures::{docx_with_body, docx_with_styles, package_with_styles};
use format_docx::{DocxArchive, build_minimal_docx, write_docx};

fn at(block: u32, offset: usize) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset: offset as u32,
    }
}

/// `document.xml` of `doc` saved over `archive` — the same on both save paths.
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = write_docx(archive, doc).context("write_docx")?;
    assert_document_xml_well_formed(&bytes)?;
    let xml = extract_doc_xml(&bytes)?;
    if xml != extract_doc_xml(&format_docx::save_docx(doc).context("save_docx")?)? {
        bail!("the two save paths differ");
    }
    Ok(String::from_utf8(xml)?)
}

fn same(what: &str, got: &str, expected: &str) -> Result<()> {
    if got != expected {
        bail!("{what}:\n--- expected ---\n{expected}\n--- got ---\n{got}");
    }
    Ok(())
}

/// Step 255 — issue #852: the direction of a run. A file saves its runs as it
/// spells them (Word for the web writes `w:val="1"`); what is typed into a
/// right-to-left run joins it, an Arabic word typed into a left-to-right one
/// becomes a run of its own that says `<w:rtl/>`, and every byte that was there
/// stays.
pub(super) fn run_typed_direction_roundtrip() -> Result<()> {
    const ARABIC: &str = r#"<w:rPr><w:rtl w:val="1"/><w:lang w:val="en-US"/></w:rPr>"#;
    let run = |rpr: &str, text: &str| {
        format!(r#"<w:r w:rsidR="00AA11BB">{rpr}<w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let (mixed, latin) = (run(ARABIC, "نص عربي"), run("", "one two"));
    let word = run("", "word ");
    let body = format!("<w:p>{word}{mixed}</w:p><w:p>{latin}</w:p>");
    let fixture = package_with_styles(&body, "", "");
    let archive = read_docx(&fixture).context("read")?;
    let doc = &archive.document;
    let source = saved(&archive, doc)?;
    same(
        "an untouched document.xml",
        &source,
        &String::from_utf8(extract_doc_xml(&fixture)?)?,
    )?;

    let typed = |at: LogicalPos, text: &str| -> Result<String> {
        saved(
            &archive,
            &doc.insert_text(at, text).with_run_marks(doc, None),
        )
    };
    let end = "word نص عربي".len();
    same(
        "digits and a word typed behind the Arabic",
        &typed(at(0, end), " 12 (نص)")?,
        &source.replacen(&mixed, &run(ARABIC, "نص عربي 12 (نص)"), 1),
    )?;
    let split = [
        run("", "one "),
        run("<w:rPr><w:rtl/></w:rPr>", "نص"),
        run("", " two"),
    ];
    same(
        "an Arabic word typed into Latin text",
        &typed(at(1, 3), " نص")?,
        &source.replacen(&latin, &split.concat(), 1),
    )?;
    println!(
        "[roundtrip] step 255 OK — a run keeps the spelling of its direction, typed Arabic says its own"
    );
    Ok(())
}

/// Step 256 — issue #932: the look of a document that says none is read, not
/// written. A file whose styles part is silent, and one without the part,
/// save as they are, and an edit adds its text only; a new document says its
/// look in `styles.xml` and nothing of it on a paragraph.
pub(super) fn run_silent_look_roundtrip() -> Result<()> {
    let body = "<w:p><w:r><w:t>text</w:t></w:r></w:p>";
    for (what, fixture) in [
        ("a silent styles part", docx_with_styles(body, "")),
        ("no styles part", docx_with_body(body)),
    ] {
        let archive = read_docx(&fixture).context(what)?;
        let doc = &archive.document;
        let source = String::from_utf8(extract_doc_xml(&fixture)?)?;
        same(what, &saved(&archive, doc)?, &source)?;
        let typed = write_docx(&archive, &doc.insert_text(at(0, 4), "ed"))?;
        same(
            what,
            &String::from_utf8(extract_doc_xml(&typed)?)?,
            &source.replacen("text", "texted", 1),
        )?;
        let parts = |bytes: &[u8]| Ok::<_, anyhow::Error>(read_docx(bytes)?.other_entries);
        if parts(&typed)? != parts(&fixture)? {
            bail!("{what}: typing changed another part");
        }
    }

    let new = DocumentTree::new_document().insert_text(at(0, 0), "text");
    let package = build_minimal_docx(&new)?;
    let document = String::from_utf8(extract_doc_xml(&package)?)?;
    for direct in ["<w:sz", "<w:rFonts", "<w:spacing", "<w:pStyle"] {
        if document.contains(direct) {
            bail!("a new document's look is on its text: {document}");
        }
    }
    let again = read_docx(&package)?.document;
    let look = |doc: &DocumentTree| {
        let run = doc.resolve_text_style(None, None);
        (doc.style_defaults.clone(), run.font_size, run.font_family)
    };
    if look(&again) != look(&new) {
        bail!("a new document's look does not come back");
    }
    println!("[roundtrip] step 256 OK — a silent look is not written, a new document's is");
    Ok(())
}
