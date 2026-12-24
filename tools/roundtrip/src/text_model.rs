//! Steps 255 – 259 — text as Word writes and reads it.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos};
use format_docx::test_fixtures::package_with_styles;
use format_docx::{DocxArchive, write_docx};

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
