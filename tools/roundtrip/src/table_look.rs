//! Steps 280 – 284 — how a table looks (`.claude/rules/tables.md`): what the
//! file says about it survives a zero-edit save byte for byte and an edit
//! beside it, and a table command keeps it in step.

use super::{extract_doc_xml, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{BlockPath, DocumentTree, LogicalPos, PathStep, Table};
use format_docx::DocxArchive;
use format_docx::test_fixtures::*;

/// `body` (its first block is the table) read, with its `document.xml`.
fn open(body: &str, styles: &str) -> Result<(String, DocxArchive)> {
    let bytes = table_look_docx(body, styles, 15);
    let source = String::from_utf8(extract_doc_xml(&bytes)?)?;
    Ok((source, read_docx(&bytes).context("read")?))
}

/// `document.xml` of `doc` saved over `archive`, and the document read back.
fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<(String, DocumentTree)> {
    let bytes = format_docx::write_docx(archive, doc).context("write")?;
    Ok((
        String::from_utf8(extract_doc_xml(&bytes)?)?,
        read_docx(&bytes).context("re-read")?.document,
    ))
}

fn table(doc: &DocumentTree) -> Result<&Table> {
    doc.table_at_path(&BlockPath::top(0)).context("a table")
}

/// The start of the first paragraph of the cell at `(row, cell)`.
fn in_cell(row: u32, col: u32) -> LogicalPos {
    let cell = BlockPath::top(0).push(PathStep::Cell { row, col });
    LogicalPos::new(cell.push(PathStep::Block(0)), 0)
}

/// A zero-edit save gives `source` back, and a letter typed into the cell
/// `(row, cell)` is all that changes otherwise.
fn untouched_and_typed_in(
    source: &str,
    archive: &DocxArchive,
    (row, cell): (u32, u32),
    text: &str,
) -> Result<()> {
    ensure!(
        save(archive, &archive.document)?.0 == source,
        "a zero-edit save changed the table"
    );
    let typed = archive.document.insert_text(in_cell(row, cell), "X");
    let want = source.replacen(&format!(">{text}<"), &format!(">X{text}<"), 1);
    ensure!(
        want != source && save(archive, &typed)?.0 == want,
        "typing in the table changed more than its text"
    );
    Ok(())
}

/// Step 280, issue #986: rows that begin further in (`<w:gridBefore>`) or
/// end earlier (`<w:gridAfter>`) than the table.
pub(crate) fn run_skipped_columns_roundtrip() -> Result<()> {
    let (source, archive) = open(&skipped_columns_body(""), "")?;
    untouched_and_typed_in(&source, &archive, (1, 0), "b2").context("step 280a")?;
    /* A column deleted in front of the row's first cell takes the gap with
    it, in the count and in the width. */
    let doc = archive.document.delete_column(BlockPath::top(0), 0);
    let (xml, back) = save(&archive, &doc)?;
    ensure!(
        !xml.contains("w:gridBefore") && !xml.contains("w:wBefore"),
        "step 280b: {xml}"
    );
    ensure!(
        xml.contains(r#"<w:gridAfter w:val="1"/><w:wAfter w:w="4000" w:type="dxa"/>"#),
        "step 280b: {xml}"
    );
    ensure!(
        back.ragged_table_rows() == 0 && table(&back)?.grid == [3000, 4000],
        "step 280b: a row lost its place"
    );
    println!("[roundtrip] step 280 OK — skipped columns are kept, and follow a deleted column");
    Ok(())
}

/// Step 281, issue #877: cells that stand apart (`<w:tblCellSpacing>`), in
/// the table's properties and in a row's.
pub(crate) fn run_cell_spacing_roundtrip() -> Result<()> {
    let own = r#"<w:trPr><w:tblCellSpacing w:w="60" w:type="dxa"/></w:trPr>"#;
    let body = spaced_cells_body("", 3).replacen("<w:tr>", &format!("<w:tr>{own}"), 1);
    let (source, archive) = open(&body, "")?;
    untouched_and_typed_in(&source, &archive, (1, 0), "a2").context("step 281a")?;
    let doc = archive.document.delete_column(BlockPath::top(0), 1);
    let (xml, back) = save(&archive, &doc)?;
    let of_table = r#"<w:tblCellSpacing w:w="40" w:type="dxa"/>"#;
    ensure!(
        xml.matches(own).count() == 1 && xml.matches(of_table).count() == 1,
        "step 281b: {xml}"
    );
    ensure!(
        table(&back)?.props.cell_spacing == Some(engine::CellWidth::Dxa(40)),
        "step 281b: the spacing is lost"
    );
    println!("[roundtrip] step 281 OK — cell spacing is kept, also beside a deleted column");
    Ok(())
}

/// Step 282, issues #924 / #182 / #183: a grid that does not fit its cells is
/// kept until a table command needs its columns, and where a table stands
/// keeps its words.
pub(crate) fn run_table_place_roundtrip() -> Result<()> {
    let cell = |text| look_cell("<w:tcW w:w=\"2500\" w:type=\"dxa\"/>", text);
    let body = look_table(
        "<w:tblLayout w:type=\"fixed\"/>",
        &[5000],
        &[look_row("", &[cell("a1"), cell("b1")])],
    );
    let (source, archive) = open(&body, "")?;
    untouched_and_typed_in(&source, &archive, (0, 1), "b1").context("step 282a")?;
    let doc = archive.document.insert_column(BlockPath::top(0), 2);
    let (xml, back) = save(&archive, &doc)?;
    ensure!(
        table(&back)?.grid.len() == 3 && xml.matches("<w:gridCol ").count() == 3,
        "step 282a: the grid of an edited table: {xml}"
    );
    /* `left` is the start of a right-to-left table; an indent in per cent is
    none, and stays in the file. */
    let place = r#"<w:jc w:val="left"/><w:tblInd w:w="50%" w:type="pct"/>"#;
    let row = look_row("", &[look_cell("", "a1"), look_cell("", "b1")]);
    let body = look_table(&format!("<w:bidiVisual/>{place}"), &[2000, 3000], &[row]);
    let (source, archive) = open(&body, "")?;
    untouched_and_typed_in(&source, &archive, (0, 0), "a1").context("step 282b")?;
    let doc = archive.document.delete_column(BlockPath::top(0), 1);
    let (xml, _) = save(&archive, &doc)?;
    ensure!(
        xml.contains(r#"<w:jc w:val="left"/>"#)
            && xml.contains(r#"<w:tblInd w:w="50%" w:type="pct"/>"#),
        "step 282b: the place of an edited table: {xml}"
    );
    println!(
        "[roundtrip] step 282 OK — a table's columns and place are kept as the file says them"
    );
    Ok(())
}

/// Step 283, issue #726: what the table style says about margins, places and
/// rows is the style's; the table states only what differs, and keeps an
/// explicit "off".
pub(crate) fn run_styled_table_roundtrip() -> Result<()> {
    let styles = format!("{LOOK_NORMAL_TABLE}{LOOK_STYLE}");
    let off = r#"<w:cantSplit w:val="off"/><w:tblHeader w:val="false"/>"#;
    let body = styled_look_body("", off, r#"<w:vAlign w:val="top"/>"#, 2);
    let (source, archive) = open(&body, &styles)?;
    untouched_and_typed_in(&source, &archive, (1, 0), "a2").context("step 283a")?;
    let doc = archive.document.insert_column(BlockPath::top(0), 2);
    let (xml, back) = save(&archive, &doc)?;
    ensure!(
        xml.matches(off).count() == 2 && !xml.contains("w:tblCellMar") && !xml.contains("<w:jc "),
        "step 283b: {xml}"
    );
    let shown = engine::resolve_table_format(table(&back)?, &back.table_styles);
    ensure!(
        shown.header_rows() == 0
            && shown.props.alignment == Some(engine::Alignment::Center)
            && shown.cell(1, 2).context("a cell")?.margins.left_twips == 400,
        "step 283b: the table looks different: {:?}",
        shown.props
    );
    println!("[roundtrip] step 283 OK — a table keeps its style's margins, place and rows");
    Ok(())
}

/// Step 284, issue #988: the lines across a cell (`<w:tl2br>`, `<w:tr2bl>`)
/// stay as they were written beside a new fill and a new border.
pub(crate) fn run_crossed_cells_roundtrip() -> Result<()> {
    let (source, archive) = open(&crossed_cells_body(""), "")?;
    untouched_and_typed_in(&source, &archive, (0, 0), "a1").context("step 284a")?;
    let path = BlockPath::top(0);
    let shaded = archive
        .document
        .try_set_cell_shading(path.clone(), 0, 0, Some([0, 0x80, 0, 255]))
        .context("step 284b: no fill")?;
    let (xml, _) = save(&archive, &shaded)?;
    let shd = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"008000\"/>";
    ensure!(
        xml.replacen(shd, "", 1) == source,
        "step 284b: more than the fill changed: {xml}"
    );
    let borders = engine::CellBorders {
        top: Some(engine::default_word_stroke()),
        ..Default::default()
    };
    let ruled = archive
        .document
        .try_set_cell_borders(path, 0, 0, borders)
        .context("step 284c: no border")?;
    let (xml, back) = save(&archive, &ruled)?;
    ensure!(
        xml.contains("w:color=\"FF0000\" w:themeColor=\"accent2\" w:themeTint=\"99\"/><w:tr2bl "),
        "step 284c: {xml}"
    );
    let own = table(&back)?.rows[0].cells[0].props.borders.clone();
    ensure!(
        own.is_some_and(|b| b.top.is_some() && b.tl2br.is_some() && b.tr2bl.is_some()),
        "step 284c: a line is lost: {xml}"
    );
    println!("[roundtrip] step 284 OK — the lines across a cell stay beside an edit of it");
    Ok(())
}
