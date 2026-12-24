//! Step 290 — shading as the file says it (issues #1060 / #955): colours only
//! the theme names, patterns and "no color".

use super::{extract_doc_xml, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{BlockPath, DocumentTree, LogicalPos, PathStep};
use format_docx::DocxArchive;
use format_docx::test_fixtures::{NO_COLOR_SHD, shading_docx};

fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<(String, DocumentTree)> {
    let bytes = format_docx::write_docx(archive, doc).context("write")?;
    Ok((
        String::from_utf8(extract_doc_xml(&bytes)?)?,
        read_docx(&bytes).context("re-read")?.document,
    ))
}

/// The start of the paragraph that is block `n` of the body.
fn at(n: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(n), 0)
}

/// a. A zero-edit save gives the file back, and a letter typed into a shaded
///    cell or paragraph is all that changes.
/// b. "No Color" where the table style shades is written the way Word writes
///    it, and takes the fill away; where nothing shades it is no edit.
/// c. A chosen colour replaces a pattern and a colour of the theme.
pub(crate) fn run_shading_roundtrip() -> Result<()> {
    let bytes = shading_docx();
    let source = String::from_utf8(extract_doc_xml(&bytes)?)?;
    let archive = read_docx(&bytes).context("read")?;
    let doc = &archive.document;
    ensure!(
        save(&archive, doc)?.0 == source,
        "step 290a: a zero-edit save changed the file"
    );
    let in_cell = |table: u32, row: u32, col: u32| {
        let cell = BlockPath::top(table).push(PathStep::Cell { row, col });
        LogicalPos::new(cell.push(PathStep::Block(0)), 0)
    };
    for (pos, text) in [
        (in_cell(2, 1, 0), "tinted"),
        (in_cell(2, 0, 1), "no color"),
        (in_cell(4, 1, 0), "horzStripe"),
        (at(6), "A quarter"),
        (at(7), "Thin lines"),
    ] {
        let typed = doc.insert_text(pos, "X");
        let want = source.replacen(&format!(">{text}"), &format!(">X{text}"), 1);
        ensure!(
            want != source && save(&archive, &typed)?.0 == want,
            "step 290a: typing before {text:?} changed more than the text"
        );
    }

    let styled = BlockPath::top(2);
    let cleared = doc
        .try_set_cell_shading(styled.clone(), 0, 0, None)
        .context("step 290b: no change")?;
    let (xml, back) = save(&archive, &cleared)?;
    ensure!(
        xml.replacen(NO_COLOR_SHD, "", 1).len() == source.len()
            && xml.matches(NO_COLOR_SHD).count() == source.matches(NO_COLOR_SHD).count() + 1,
        "step 290b: {xml}"
    );
    let table = back.table_at_path(&styled).context("the table")?;
    let styles = engine::TableStyles {
        by_id: &back.table_styles,
        theme: back.theme.as_deref(),
    };
    let look = engine::resolve_table_format(table, styles);
    let fill = |r, c| look.cell(r, c).and_then(|c| c.shading);
    ensure!(
        fill(0, 0).is_none() && fill(0, 2) == Some([0x44, 0x72, 0xC4, 255]),
        "step 290b: the head row shows {:?}",
        fill(0, 0)
    );
    ensure!(
        doc.try_set_cell_shading(styled, 2, 0, None).is_none(),
        "step 290b: no colour over no colour is an edit"
    );

    let blue = Some([0, 0, 0xFF, 0xFF]);
    let striped = BlockPath::top(4);
    let filled = doc
        .try_set_cell_shading(striped, 1, 0, blue)
        .context("step 290c: no change")?
        .set_paragraph_shading(at(7), at(7), blue);
    let plain = r#"<w:shd w:val="clear" w:color="auto" w:fill="0000FF"/>"#;
    let want = source
        .replacen(r#"<w:shd w:val="horzStripe" w:color="4472C4" w:fill="FFF2CC"/>"#, plain, 1)
        .replacen(
            r#"<w:shd w:val="thinDiagStripe" w:color="auto" w:themeColor="accent6" w:fill="auto"/>"#,
            plain,
            1,
        );
    ensure!(
        save(&archive, &filled)?.0 == want,
        "step 290c: more than two fills changed"
    );
    println!(
        "[roundtrip] step 290 OK — shading is kept as written; no color and a new fill as Word writes them"
    );
    Ok(())
}
