//! Steps 205-207 — issue #859: charts are read for drawing and never
//! re-written.
//!
//! The chart parts are siblings of `word/document.xml`: every save keeps them
//! byte for byte, and the `<w:drawing>` that shows one is written from its
//! own source markup, with the numbers of a new size in it.

use super::{assert_document_xml_well_formed, read_docx, zip_entries};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos};
use format_docx::test_fixtures::{
    CHART_NAMES, CHART_TEXTS, REPORT_CHART_NAMES, charts_docx, report_charts_docx,
};

/// The paragraphs of a file with `charts`: text, the charts two in a row,
/// text.
pub(crate) fn texts(charts: usize) -> Vec<String> {
    let [first, last] = CHART_TEXTS.map(str::to_string);
    let mut all = vec!["\u{FFFC}\u{FFFC}".to_string(); charts / 2 + 2];
    all[0] = first;
    all[charts / 2 + 1] = last;
    all
}

/// The paragraphs of the file with one chart.
pub(crate) fn one() -> Vec<String> {
    let [first, last] = CHART_TEXTS;
    [first, "\u{FFFC}", last].map(str::to_string).to_vec()
}

/// What the document's charts are called, in document order (their
/// paragraphs are body paragraphs).
fn names(doc: &DocumentTree) -> Vec<String> {
    let paragraphs = doc.blocks.iter().filter_map(|b| match b {
        engine::Block::Paragraph(p) => Some(p),
        engine::Block::Table(_) => None,
    });
    paragraphs
        .flat_map(|p| &p.inline_objects)
        .filter_map(|io| {
            let part = io.kind.chart_part()?;
            Some(match doc.chart_of(&io.kind) {
                Some(spec) => spec.description(),
                None => format!("{part} was not read"),
            })
        })
        .collect()
}

fn sorted(docx: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut all = zip_entries(docx)?;
    all.sort();
    Ok(all)
}

/// What `got` holds beside `source`, when everything of `source` is still
/// there around it.
fn insertion<'a>(source: &[u8], got: &'a [u8]) -> Option<&'a [u8]> {
    let head = source.iter().zip(got).take_while(|(a, b)| a == b).count();
    let tail = &source[head..];
    (got.len() >= source.len() && got.ends_with(tail)).then(|| &got[head..got.len() - tail.len()])
}

/// Both save paths of `doc` hold the source's entries byte for byte; the main
/// part of an edited document holds one insertion with `typed` in it.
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
            let kept = if name == "word/document.xml" && !typed.is_empty() {
                insertion(want, got).is_some_and(|i| String::from_utf8_lossy(i).contains(typed))
            } else {
                got == want
            };
            if name != want_name || !kept {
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

/// 205. Ten charts are read with their kinds and titles; a zero-edit save is
///      byte-identical.
/// 206. Typing beside and between charts is a pure insertion.
/// 207. A chart whose part is damaged keeps its bytes too.
/// 208. A resized chart is saved in its numbers (issue #949).
/// 209. The looks of a report's charts (issue #948) are read, never written.
pub(crate) fn run_charts_roundtrip() -> Result<()> {
    let bytes = charts_docx();
    let archive = read_docx(&bytes).context("step 205: read")?;
    let source = sorted(&bytes)?;
    let got = names(&archive.document);
    if got != CHART_NAMES {
        bail!("step 205: charts read as {got:?}");
    }
    check_saves("step 205", &archive, &archive.document, &source, "")?;
    println!("[roundtrip] step 205 OK — ten charts read; a zero-edit save is byte-identical");

    /* Above the charts, below them, and between the two of one line. */
    let object = '\u{FFFC}'.len_utf8() as u32;
    for (block, offset) in [(0, 0), (CHART_NAMES.len() / 2 + 1, 0), (1, object)] {
        let edited = archive.document.insert_text(
            LogicalPos::new(BlockPath::top(block as u32), offset),
            "Typed",
        );
        check_saves("step 206", &archive, &edited, &source, "Typed")?;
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
    if read[1].is_empty() || read[0] != CHART_NAMES[0] {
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

    let archive = read_docx(&charts_docx()).context("step 208: read")?;
    let row = BlockPath::top(1);
    let small = archive
        .document
        .resize_inline_image_at(&row, 0, 1_400_000, 825_000);
    let words = |xml: &[u8]| -> Vec<u8> {
        let kept = xml.iter().filter(|b| !b.is_ascii_digit());
        kept.copied().collect()
    };
    for bytes in [
        format_docx::write_docx(&archive, &small)?,
        format_docx::save_docx(&small)?,
    ] {
        for ((name, got), (_, want)) in sorted(&bytes)?.iter().zip(&source) {
            let kept = if name == "word/document.xml" {
                got != want && words(got) == words(want)
            } else {
                got == want
            };
            if !kept {
                bail!("step 208: {name} is not the source with a new size");
            }
        }
        let again = read_docx(&bytes).context("step 208: re-read")?.document;
        let engine::Block::Paragraph(p) = &again.blocks[1] else {
            bail!("step 208: no paragraph");
        };
        let size_of = |io: &engine::InlineObject| match io.kind {
            engine::InlineKind::Image {
                width_emu,
                height_emu,
                ..
            } => (width_emu, height_emu),
            _ => (0, 0),
        };
        let sizes: Vec<_> = p.inline_objects.iter().map(size_of).collect();
        if sizes != [(1_400_000, 825_000), (2_800_000, 1_650_000)] {
            bail!("step 208: the sizes read back are {sizes:?}");
        }
    }
    println!("[roundtrip] step 208 OK — a resized chart is saved in its numbers");

    let bytes = report_charts_docx();
    let archive = read_docx(&bytes).context("step 209: read")?;
    let got = names(&archive.document);
    if got != REPORT_CHART_NAMES {
        bail!("step 209: charts read as {got:?}");
    }
    let source = sorted(&bytes)?;
    check_saves("step 209", &archive, &archive.document, &source, "")?;
    let start = LogicalPos::new(BlockPath::top(0), 0);
    let edited = archive.document.insert_text(start, "Typed");
    check_saves("step 209", &archive, &edited, &source, "Typed")?;
    println!("[roundtrip] step 209 OK — the charts of a report keep their bytes");
    Ok(())
}
