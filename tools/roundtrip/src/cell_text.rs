//! Step 291 — the text of cells: turned, unwrapped, fitted (issue #1061).
//! Step 292 — rows that differ from their table (issue #1062).

use super::{extract_doc_xml, read_docx};
use anyhow::{Context, Result, ensure};
use engine::{
    Alignment, BlockPath, CellPropsEdit, CellTextDirection, DocumentTree, GridRect, LogicalPos,
    PathStep, TablePropsEdit,
};
use format_docx::DocxArchive;
use format_docx::test_fixtures::{OWN_INDENT, OWN_LOOK, cell_text_docx, row_exceptions_docx};

fn save(archive: &DocxArchive, doc: &DocumentTree) -> Result<(String, DocumentTree)> {
    let bytes = format_docx::write_docx(archive, doc).context("write")?;
    Ok((
        String::from_utf8(extract_doc_xml(&bytes)?)?,
        read_docx(&bytes).context("re-read")?.document,
    ))
}

/// a. A zero-edit save gives the file back, and a letter typed into a cell
///    whose text is turned, unwrapped or fitted is all that changes.
/// b. A cell that is turned says so where Word says it, one that is turned
///    back says nothing; the rest of its properties stays as it was written.
pub(crate) fn run_cell_text_roundtrip() -> Result<()> {
    let bytes = cell_text_docx();
    let source = String::from_utf8(extract_doc_xml(&bytes)?)?;
    let archive = read_docx(&bytes).context("read")?;
    let doc = &archive.document;
    ensure!(
        save(&archive, doc)?.0 == source,
        "step 291a: a zero-edit save changed the file"
    );
    let in_cell = |table: u32, row: u32, col: u32| {
        let cell = BlockPath::top(table).push(PathStep::Cell { row, col });
        LogicalPos::new(cell.push(PathStep::Block(0)), 0)
    };
    for (pos, text) in [
        (in_cell(0, 0, 0), "Regions"),
        (in_cell(0, 0, 3), "Second"),
        (in_cell(4, 0, 0), "This line"),
        (in_cell(6, 0, 1), "Much"),
    ] {
        let typed = doc.insert_text(pos, "X");
        let want = source.replacen(&format!(">{text}"), &format!(">X{text}"), 1);
        ensure!(
            want != source && save(&archive, &typed)?.0 == want,
            "step 291a: typing before {text:?} changed more than the text"
        );
    }

    let turn = |doc: &DocumentTree, table: u32, col: u32, to| {
        let edit = TablePropsEdit {
            cells: Some(CellPropsEdit {
                rect: GridRect {
                    top: 0,
                    left: col,
                    bottom: 0,
                    right: col,
                },
                text_direction: Some(to),
                ..Default::default()
            }),
            ..Default::default()
        };
        doc.try_edit_table_props(&BlockPath::top(table), &edit)
    };
    let (up, across) = (CellTextDirection::BtLr, CellTextDirection::LrTb);
    for (table, col, to, from, want) in [
        (0, 2, across, r#"<w:textDirection w:val="btLr"/>"#, ""),
        (
            4,
            0,
            up,
            "<w:noWrap/>",
            r#"<w:noWrap/><w:textDirection w:val="btLr"/>"#,
        ),
        (
            6,
            0,
            up,
            "<w:tcFitText/>",
            r#"<w:textDirection w:val="btLr"/><w:tcFitText/>"#,
        ),
    ] {
        let turned = turn(doc, table, col, to).context("step 291b: no change")?;
        let (xml, back) = save(&archive, &turned)?;
        ensure!(
            xml == source.replacen(from, want, 1),
            "step 291b: table {table}, cell {col}: {xml}"
        );
        ensure!(
            turn(&back, table, col, to).is_none(),
            "step 291b: what is there already is an edit"
        );
    }
    println!("[roundtrip] step 291 OK — turned, unwrapped and fitted cells are kept, and turned");
    Ok(())
}

/// a. A zero-edit save gives the file back; a letter typed into a row that
///    differs from its table is all that changes.
/// b. A row put in under one has the same exceptions.
/// c. Placing the table takes the rows' own places away, and nothing else.
pub(crate) fn run_row_exceptions_roundtrip() -> Result<()> {
    let bytes = row_exceptions_docx();
    let source = String::from_utf8(extract_doc_xml(&bytes)?)?;
    let archive = read_docx(&bytes).context("read")?;
    let doc = &archive.document;
    ensure!(
        save(&archive, doc)?.0 == source,
        "step 292a: a zero-edit save changed the file"
    );
    let table = BlockPath::top(0);
    let first_of = |row: u32| {
        let cell = table.clone().push(PathStep::Cell { row, col: 0 });
        LogicalPos::new(cell.push(PathStep::Block(0)), 0)
    };
    for (row, text) in [(1, "own lines"), (2, "an inch"), (3, "in the"), (4, "at")] {
        let typed = doc.insert_text(first_of(row), "X");
        let want = source.replacen(&format!(">{text}"), &format!(">X{text}"), 1);
        ensure!(
            want != source && save(&archive, &typed)?.0 == want,
            "step 292a: typing before {text:?} changed more than the text"
        );
    }

    let grown = doc.insert_row(table.clone(), 2);
    let (xml, back) = save(&archive, &grown)?;
    ensure!(
        xml.matches(OWN_LOOK).count() == source.matches(OWN_LOOK).count() + 1,
        "step 292b: {xml}"
    );
    let rows = &back.table_at_path(&table).context("the table")?.rows;
    ensure!(
        rows.len() == 7 && rows[1].props.exceptions == rows[2].props.exceptions,
        "step 292b: the new row differs"
    );

    let edit = TablePropsEdit {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    let placed = doc
        .try_edit_table_props(&table, &edit)
        .context("step 292c: no change")?;
    let (xml, back) = save(&archive, &placed)?;
    let look = back.table_format(back.table_at_path(&table).context("the table")?);
    ensure!(
        (0..6).all(|r| look.row(r).place.is_none()),
        "step 292c: a row stayed behind"
    );
    let (first, second) = xml.split_at(xml.find("</w:tbl>").context("two tables")?);
    ensure!(
        !first.contains(OWN_INDENT)
            && first.contains(OWN_LOOK)
            && first.matches("<w:jc ").count() == 1
            && source.ends_with(second),
        "step 292c: {xml}"
    );
    println!(
        "[roundtrip] step 292 OK — rows that differ from their table are kept, and placed with it"
    );
    Ok(())
}
