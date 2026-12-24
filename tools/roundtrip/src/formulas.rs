//! Step 155 — issue #858: a formula keeps its bytes. The document holds one of
//! every OMML element, inline and on a line of its own; a save without an
//! edit is byte-identical, text typed next to a formula is all an edited save
//! adds, and a formula that was deleted is the only thing missing.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, InlineKind, LogicalPos};
use format_docx::test_fixtures::formulas::{formula_paragraphs, formulas_docx};

/// Both save paths' `word/document.xml`, which must agree.
fn saved(archive: &format_docx::DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = format_docx::write_docx(archive, doc).context("step 155 write")?;
    assert_document_xml_well_formed(&bytes).context("step 155")?;
    let xml = String::from_utf8(extract_doc_xml(&bytes)?)?;
    let ui = format_docx::save_docx(doc).context("step 155 ui save")?;
    if extract_doc_xml(&ui)? != xml.as_bytes() {
        bail!("step 155: the two save paths differ");
    }
    Ok(xml)
}

pub(crate) fn run_formulas_roundtrip() -> Result<()> {
    let source = formulas_docx();
    let archive = read_docx(&source).context("step 155 read")?;
    let doc = &archive.document;
    let xml = String::from_utf8(extract_doc_xml(&source)?)?;
    let rows = formula_paragraphs();
    for (i, (before, _, _, says)) in (0..).zip(&rows) {
        let p = doc.nth_paragraph(i).context("step 155: a paragraph")?;
        let read = p.inline_objects.iter().find_map(|o| match &o.kind {
            InlineKind::Math { formula } => Some((o.at as usize, formula.linear_text())),
            _ => None,
        });
        if read != Some((before.len(), (*says).to_owned())) {
            bail!("step 155: paragraph {i} reads {read:?}, not {says:?}");
        }
    }
    if saved(&archive, doc)? != xml {
        bail!("step 155a: a zero-edit save changed the part");
    }

    /* b. Text at the start of every paragraph: insertions only. c. The first
    formula is deleted: its bytes go, nothing else. */
    let mut typed = doc.clone();
    for i in (0..).take(rows.len()) {
        typed = typed.insert_text(LogicalPos::new(BlockPath::top(i), 0), "Q");
    }
    let edited = saved(&archive, &typed)?;
    let mut rest = xml.chars().peekable();
    let added: String = edited
        .chars()
        .filter(|c| rest.next_if_eq(c).is_none())
        .collect();
    if rest.next().is_some() || added.matches('Q').count() != rows.len() {
        bail!("step 155b: an edit beside the formulas rewrote source bytes");
    }
    for (_, formula, _, says) in &rows {
        if !edited.contains(formula.as_str()) {
            bail!("step 155b: the formula {says:?} was respelled");
        }
    }
    let at = rows[0].0.len() as u32;
    let from = LogicalPos::new(BlockPath::top(0), at);
    let to = LogicalPos::new(BlockPath::top(0), at + 3);
    let without = saved(&archive, &doc.delete_range(from, to))?;
    if without != xml.replacen(&rows[0].1, "", 1) {
        bail!("step 155c: deleting a formula touched something else");
    }
    println!(
        "[roundtrip] step 155 OK — {} formulas read as objects and keep their bytes through edits around them",
        rows.len()
    );
    Ok(())
}
