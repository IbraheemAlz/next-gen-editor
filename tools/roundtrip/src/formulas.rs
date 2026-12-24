//! Step 155 — issue #858: a formula keeps its bytes. The document holds one of
//! every OMML element, inline and on a line of its own; a save without an
//! edit is byte-identical, text typed next to a formula is all an edited save
//! adds, and a formula that was deleted is the only thing missing. A formula
//! that was changed (#898) or given a size (#1027) is the only thing respelled,
//! and comes back as it was made.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::math_edit::{MathEditor, MathSelection};
use engine::{BlockPath, DocumentTree, InlineKind, LogicalPos, SpanStyle};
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
    change_every_formula(&archive, &xml, &rows)?;
    println!(
        "[roundtrip] step 155 OK — {} formulas read as objects, keep their bytes through edits around them and change alone",
        rows.len()
    );
    Ok(())
}

/// Every formula of the document, in reading order.
fn formulas_of(doc: &DocumentTree) -> Vec<&engine::InlineObject> {
    let paragraphs = (0..).map_while(|i| doc.nth_paragraph(i));
    paragraphs
        .flat_map(|p| &p.inline_objects)
        .filter(|o| matches!(o.kind, InlineKind::Math { .. }))
        .collect()
}

/// d. A character typed at the start of every formula. e. A size over all of
/// the text.
fn change_every_formula(
    archive: &format_docx::DocxArchive,
    xml: &str,
    rows: &[(&str, String, &str, &str)],
) -> Result<()> {
    let doc = &archive.document;
    /* In the file the root binds the namespaces, in the model each formula. */
    let plain = |s: &str| {
        let bound = [
            ("m", "officeDocument/2006/math"),
            ("w", "wordprocessingml/2006/main"),
        ];
        bound.iter().fold(s.to_owned(), |s, (prefix, name)| {
            let base = "http://schemas.openxmlformats.org";
            s.replace(&format!(" xmlns:{prefix}=\"{base}/{name}\""), "")
        })
    };
    let (mut typed, mut want) = (doc.clone(), xml.to_owned());
    for (i, (before, formula, _, says)) in (0..).zip(rows) {
        let (path, at) = (BlockPath::top(i), before.len() as u32);
        let object = typed.formula_at(&path, at).context("step 155d")?;
        let bytes = object.source_xml.as_deref().context("step 155d: bytes")?;
        let open = format_docx::open_formula(bytes).context("step 155d: open")?;
        let mut editor = MathEditor::open(&open.formula, &MathSelection::default());
        editor.type_plain("7");
        let Ok((changed, _)) = editor.close() else {
            bail!("step 155d: {says:?} grew too large");
        };
        let object = format_docx::formula_from(at, open.write(&changed));
        let bytes = object.source_xml.clone().context("step 155d")?;
        want = want.replacen(formula.as_str(), &String::from_utf8(bytes)?, 1);
        (typed, _) = typed
            .with_formula_at(&path, at, object, None)
            .context("step 155d: change")?;
    }
    let edited = saved(archive, &typed)?;
    if plain(&edited) != plain(&want) {
        bail!("step 155d: changing the formulas touched something else");
    }
    let bytes = format_docx::write_docx(archive, &typed)?;
    let again = read_docx(&bytes).context("step 155d reread")?;
    let trees = |doc: &DocumentTree| {
        let kinds = formulas_of(doc).into_iter().map(|o| o.kind.clone());
        kinds.collect::<Vec<_>>()
    };
    if trees(&again.document) != trees(&typed) {
        bail!("step 155d: a changed formula reads otherwise when it is opened again");
    }

    let size = SpanStyle {
        font_size: Some(20.0),
        ..Default::default()
    };
    let mut sized = doc.clone();
    for i in (0..).take(rows.len()) {
        let end = sized.nth_paragraph(i).context("step 155e")?.text.len() as u32;
        let at = |offset| LogicalPos::new(BlockPath::top(i), offset);
        sized = sized.apply_style(at(0), at(end), size.clone());
    }
    let bytes = format_docx::write_docx(archive, &sized).context("step 155e write")?;
    let again = read_docx(&bytes).context("step 155e reread")?;
    for (i, _) in (0..).zip(rows) {
        let p = again.document.nth_paragraph(i).context("step 155e")?;
        for o in p.inline_objects.iter() {
            let look = p.style_at(o.at).of_formula();
            if look.font_size != Some(20.0) {
                bail!(
                    "step 155e: formula {i} came back with the size {:?}",
                    look.font_size
                );
            }
        }
    }
    if extract_doc_xml(&format_docx::write_docx(&again, &again.document)?)?
        != extract_doc_xml(&bytes)?
    {
        bail!("step 155e: a sized formula does not save as it was read");
    }
    Ok(())
}
