//! Steps 285 / 286 — issue #967: a tracked change of a section
//! (`<w:sectPrChange>`). One made here is the last child of the `<w:sectPr>`
//! and goes again, byte for byte, when it is rejected; one another editor
//! made survives a page setup beside it as it came.

use super::page_setup::{doc_xml, start};
use super::{assert_document_xml_well_formed, read_docx};
use anyhow::{Context, Result, bail};
use engine::{DocumentTree, ReviewStamp};
use format_docx::test_fixtures::{GUTTER_TEXTS, gutter_docx, package_with_sect_extra};
use format_docx::{DocxArchive, save_docx, write_docx};

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T00:00:00Z",
};

fn narrow(doc: &DocumentTree) -> DocumentTree {
    doc.set_section_margins_at(start(), 72.0, 54.0, 72.0, 54.0)
}

/// `doc` saved both ways, each checked to say `want` in its `document.xml`.
fn saves_as(archive: &DocxArchive, doc: &DocumentTree, want: &str, what: &str) -> Result<Vec<u8>> {
    let written = write_docx(archive, doc).with_context(|| what.to_string())?;
    let saved = save_docx(doc).with_context(|| what.to_string())?;
    for bytes in [&written, &saved] {
        assert_document_xml_well_formed(bytes).with_context(|| what.to_string())?;
        let got = doc_xml(bytes)?;
        if got != want {
            bail!("{what}:\n--- expected ---\n{want}\n--- got ---\n{got}");
        }
    }
    Ok(written)
}

/// Step 285 — new margins with Track Changes on: the section as it is now,
/// then the whole of what it was. The re-read decides it both ways.
pub(super) fn run_section_change_roundtrip() -> Result<()> {
    let fixture = gutter_docx(true, false);
    let archive = read_docx(&fixture).context("step 285: read")?;
    let (doc, source) = (&archive.document, doc_xml(&fixture)?);
    let accepted = narrow(doc);
    let plain = doc_xml(&write_docx(&archive, &accepted)?)?;
    let from = source.find("<w:sectPr").context("a section")?;
    let to = source.rfind("</w:sectPr>").context("its end")? + "</w:sectPr>".len();
    let record = format!(
        "<w:sectPrChange w:id=\"1\" w:author=\"{}\" w:date=\"{}\">{}</w:sectPrChange></w:sectPr>",
        REVIEW.author,
        REVIEW.date,
        &source[from..to]
    );
    let want = plain.replacen("</w:sectPr>", &record, 1);
    let made = accepted.settle_section_changes(doc, Some(REVIEW));
    let saved = saves_as(&archive, &made, &want, "step 285: recorded")?;

    let back = read_docx(&saved).context("step 285: re-read")?;
    if back.document.revision_entries().len() != 1 {
        bail!("step 285: the change is not listed");
    }
    for (accept, want) in [(false, &source), (true, &plain)] {
        let decided = back.document.resolve_all_revisions(accept);
        saves_as(&back, &decided, want, "step 285: decided")?;
    }
    println!("[roundtrip] step 285 OK — a recorded page setup: saved, re-read, both decisions");
    Ok(())
}

/// Step 286 — a record from another editor. The section is what it is now,
/// not what the record says it was. Untouched it keeps its bytes, and margins changed beside it, in
/// review mode or not, change `<w:pgMar>` alone.
pub(super) fn run_foreign_section_change_roundtrip() -> Result<()> {
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        GUTTER_TEXTS[0]
    );
    let was = "<w:sectPr w:rsidR=\"00A1B2C3\"><w:pgSz w:w=\"15840\" w:h=\"12240\" \
         w:orient=\"landscape\"/><w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr>";
    let extra = format!(
        "<w:cols w:space=\"720\"/><w:docGrid w:linePitch=\"360\"/><w:sectPrChange w:id=\"41\" \
         w:author=\"Ann\" w:date=\"2026-01-02T03:04:05Z\">{was}</w:sectPrChange>"
    );
    let fixture = package_with_sect_extra(&body, &extra);
    let archive = read_docx(&fixture).context("step 286: read")?;
    let (doc, source) = (&archive.document, doc_xml(&fixture)?);
    let section = &doc.effective_sections()[0];
    if section.geometry.width > section.geometry.height || section.columns.count != 1 {
        bail!("step 286: the section is read as it was: {section:?}");
    }
    saves_as(&archive, doc, &source, "step 286: untouched")?;

    let changed = narrow(doc);
    let pg_mar = |xml: &str| -> Result<String> {
        let from = xml.find("<w:pgMar").context("margins")?;
        let to = from + xml[from..].find("/>").context("their end")? + 2;
        Ok(xml[from..to].to_string())
    };
    let old = pg_mar(&source)?;
    let new = old
        .replace("w:right=\"1440\"", "w:right=\"1080\"")
        .replace("w:left=\"1440\"", "w:left=\"1080\"");
    let want = source.replacen(&old, &new, 1);
    for review in [None, Some(REVIEW)] {
        let made = changed.settle_section_changes(doc, review);
        saves_as(&archive, &made, &want, "step 286: margins beside a record")?;
    }
    let rejected = doc_xml(&write_docx(&archive, &doc.resolve_all_revisions(false))?)?;
    if !rejected.ends_with(&format!("{was}</w:body></w:document>")) {
        bail!("step 286: rejected:\n{rejected}");
    }
    println!("[roundtrip] step 286 OK — another editor's section change is kept and decided");
    Ok(())
}
