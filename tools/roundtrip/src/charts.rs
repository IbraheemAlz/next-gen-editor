//! Steps 205-207 — issue #859: charts are read for drawing and never
//! re-written.
//!
//! The chart parts are siblings of `word/document.xml`: every save keeps them
//! byte for byte, and the `<w:drawing>` that shows one is written from its
//! own source markup.

use super::{assert_document_xml_well_formed, read_docx, zip_entries};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos};
use format_docx::test_fixtures::{CHART_TEXTS, charts_docx};

/// The paragraphs of `charts.docx`: text, three rows of two charts, text.
pub(crate) fn texts() -> Vec<String> {
    let row = "\u{FFFC}\u{FFFC}".to_string();
    let [first, last] = CHART_TEXTS.map(str::to_string);
    vec![first, row.clone(), row.clone(), row, last]
}

/// What the document's charts are called, in part-name order.
fn names(doc: &DocumentTree) -> Vec<String> {
    let mut parts = std::collections::BTreeSet::new();
    doc.chart_parts(&mut parts);
    parts
        .iter()
        .map(|p| match doc.charts.as_ref().and_then(|c| c.get(p)) {
            Some(spec) => spec.description(),
            None => format!("{p} was not read"),
        })
        .collect()
}

fn sorted(docx: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut all = zip_entries(docx)?;
    all.sort();
    Ok(all)
}

/// Both save paths of `doc` hold the source's entries byte for byte, once
/// `typed` is taken out of the main part.
fn check_saves(
    step: &str,
    archive: &format_docx::DocxArchive,
    doc: &DocumentTree,
    source: &[(String, Vec<u8>)],
    typed: &str,
) -> Result<()> {
    for (path, bytes) in [
        ("write_docx", format_docx::write_docx(archive, doc)?),
        ("save_docx", format_docx::save_docx(doc)?),
    ] {
        assert_document_xml_well_formed(&bytes).with_context(|| format!("{step} {path}"))?;
        let saved = sorted(&bytes)?;
        if saved.len() != source.len() {
            bail!(
                "{step} {path}: {} entries, want {}",
                saved.len(),
                source.len()
            );
        }
        for ((name, got), (want_name, want)) in saved.iter().zip(source) {
            let main = name == "word/document.xml";
            let got = String::from_utf8_lossy(got);
            let got = if main && !typed.is_empty() {
                got.replacen(typed, "", 1)
            } else {
                got.into_owned()
            };
            if name != want_name || got.as_bytes() != want.as_slice() {
                bail!("{step} {path}: {name} changed");
            }
        }
        let again = read_docx(&bytes).with_context(|| format!("{step} {path} re-read"))?;
        if names(&again.document) != names(&archive.document) {
            bail!("{step} {path}: the charts changed");
        }
    }
    Ok(())
}

/// 205. Six charts are read with their kinds and titles; a zero-edit save is
///      byte-identical.
/// 206. Typing beside and between charts is a pure insertion.
/// 207. A chart whose part is damaged keeps its bytes too.
pub(crate) fn run_charts_roundtrip() -> Result<()> {
    let bytes = charts_docx();
    let archive = read_docx(&bytes).context("step 205: read")?;
    let source = sorted(&bytes)?;
    let want = [
        "Column chart: Columns",
        "Bar chart: المبيعات (bars)",
        "Column chart: Shares",
        "Line chart: Lines",
        "Pie chart: Pie",
        "Surface chart: Surface",
    ];
    let got = names(&archive.document);
    if got != want {
        bail!("step 205: charts read as {got:?}");
    }
    check_saves("step 205", &archive, &archive.document, &source, "")?;
    println!("[roundtrip] step 205 OK — six charts read; a zero-edit save is byte-identical");

    /* Before the first chart's paragraph, and right behind a chart. */
    for (block, offset) in [(0, 0), (4, 0)] {
        let edited = archive
            .document
            .insert_text(LogicalPos::new(BlockPath::top(block), offset), "Typed ");
        check_saves("step 206", &archive, &edited, &source, "Typed ")?;
    }
    println!("[roundtrip] step 206 OK — typing beside charts is a pure insertion");

    let damaged: Vec<(String, Vec<u8>)> = zip_entries(&bytes)?
        .into_iter()
        .map(|(name, bytes)| {
            let keep = if name == "word/charts/chart2.xml" {
                bytes.len() / 2
            } else {
                bytes.len()
            };
            (name, bytes[..keep].to_vec())
        })
        .collect();
    let bytes = format_docx::test_fixtures::zip_entries(
        damaged
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect(),
    );
    let archive = read_docx(&bytes).context("step 207: read")?;
    let read = names(&archive.document);
    if read[1].is_empty() || read[0] != want[0] {
        bail!("step 207: charts read as {read:?}");
    }
    check_saves(
        "step 207",
        &archive,
        &archive.document,
        &sorted(&bytes)?,
        "",
    )?;
    println!("[roundtrip] step 207 OK — a damaged chart part keeps its bytes");
    Ok(())
}
