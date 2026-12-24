//! Steps 325 / 326 — issue #660: how a table, its columns, rows and cells were
//! set before a tracked change (`<w:tblPrChange>`, `<w:tblGridChange>`,
//! `<w:trPrChange>`, `<w:tcPrChange>`). Records made here stand last in their
//! elements and go again, byte for byte, when they are rejected; those of
//! another editor keep their bytes beside an edit and are decided like ours.

use super::page_setup::doc_xml;
use super::{assert_document_xml_well_formed, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, PathStep, ReviewStamp};
use format_docx::test_fixtures::docx_with_body;
use format_docx::{DocxArchive, save_docx, write_docx};

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T00:00:00Z",
};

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

fn table() -> BlockPath {
    BlockPath::top(0)
}

/// The four property elements of a table of two cells, each with what stands
/// behind its last child.
fn body(extra: [&str; 4]) -> String {
    let [tbl, grid, tr, tc] = extra;
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>{tbl}\
         </w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/>{grid}</w:tblGrid>\
         <w:tr w:rsidR=\"00A1B2C3\"><w:trPr><w:trHeight w:val=\"400\"/>{tr}</w:trPr>\
         <w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/>{tc}</w:tcPr>\
         <w:p><w:r><w:t>one</w:t></w:r></w:p></w:tc>\
         <w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>\
         <w:p><w:r><w:t>two</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t>after</w:t></w:r></w:p>"
    )
}

/// Step 325 — a cell coloured with Track Changes on: the cell as it is now,
/// then what it was. The re-read decides it both ways.
pub(super) fn run_table_change_roundtrip() -> Result<()> {
    let fixture = docx_with_body(&body([""; 4]));
    let archive = read_docx(&fixture).context("step 325: read")?;
    let (doc, source) = (&archive.document, doc_xml(&fixture)?);
    let coloured = doc
        .try_set_cell_shading(table(), 0, 0, Some([0xFF, 0xF2, 0xCC, 0xFF]))
        .context("step 325: a cell")?;
    let plain = doc_xml(&write_docx(&archive, &coloured)?)?;
    let was = "<w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>";
    let record = format!(
        "<w:tcPrChange w:id=\"1\" w:author=\"{}\" w:date=\"{}\">{was}</w:tcPrChange></w:tcPr>",
        REVIEW.author, REVIEW.date
    );
    let want = plain.replacen("</w:tcPr>", &record, 1);
    let made = coloured
        .settle_table_changes(doc, &table(), Some(REVIEW))
        .context("step 325: a record")?;
    let saved = saves_as(&archive, &made, &want, "step 325: recorded")?;

    let back = read_docx(&saved).context("step 325: re-read")?;
    if back.document.revision_entries().len() != 1 {
        bail!("step 325: the change is not listed");
    }
    for (accept, want) in [(false, &source), (true, &plain)] {
        let decided = back.document.resolve_all_revisions(accept);
        saves_as(&back, &decided, want, "step 325: decided")?;
    }
    println!("[roundtrip] step 325 OK — a recorded cell colour: saved, re-read, both decisions");
    Ok(())
}

/// Step 326 — records from another editor, of the table with its columns, of a
/// row and of a cell. Untouched, and typed beside, they keep their bytes;
/// accepted only they go; rejected the table is what they say.
pub(super) fn run_foreign_table_change_roundtrip() -> Result<()> {
    let ann = "w:author=\"Ann\" w:date=\"2026-01-02T03:04:05Z\"";
    let [tbl, grid, tr, tc] = [
        "<w:tblPr><w:tblW w:w=\"5000\" w:type=\"dxa\"/><w:jc w:val=\"center\"/></w:tblPr>",
        "<w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>",
        "<w:trPr><w:cantSplit/></w:trPr>",
        "<w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/><w:noWrap/></w:tcPr>",
    ];
    let record = |name: &str, id: u32, by: &str, was: &str| {
        format!("<w:{name} w:id=\"{id}\"{by}>{was}</w:{name}>")
    };
    let by = format!(" {ann}");
    let records = [
        record("tblPrChange", 41, &by, tbl),
        record("tblGridChange", 42, "", grid),
        record("trPrChange", 43, &by, tr),
        record("tcPrChange", 44, &by, tc),
    ];
    let fixture = docx_with_body(&body([&records[0], &records[1], &records[2], &records[3]]));
    let archive = read_docx(&fixture).context("step 326: read")?;
    let (doc, source) = (&archive.document, doc_xml(&fixture)?);
    if doc.revision_entries().len() != 3 {
        bail!("step 326: {} records", doc.revision_entries().len());
    }
    saves_as(&archive, doc, &source, "step 326: untouched")?;
    let cell = BlockPath {
        steps: vec![
            PathStep::Block(0),
            PathStep::Cell { row: 0, col: 1 },
            PathStep::Block(0),
        ],
    };
    let typed = doc.insert_text(LogicalPos::new(cell, 3), "!");
    let want = source.replacen("<w:t>two</w:t>", "<w:t>two!</w:t>", 1);
    saves_as(&archive, &typed, &want, "step 326: typed beside")?;

    let kept = records
        .iter()
        .fold(source.clone(), |xml, r| xml.replacen(r, "", 1));
    let accepted = doc.resolve_all_revisions(true);
    saves_as(&archive, &accepted, &kept, "step 326: accepted")?;
    let elements = [
        ("tblPr", tbl),
        ("tblGrid", grid),
        ("trPr", tr),
        ("tcPr", tc),
    ];
    let mut back = kept;
    for (name, was) in elements {
        let from = back.find(&format!("<w:{name}>")).context("an element")?;
        let end = format!("</w:{name}>");
        let to = from + back[from..].find(&end).context("its end")? + end.len();
        back.replace_range(from..to, was);
    }
    let rejected = doc.resolve_all_revisions(false);
    saves_as(&archive, &rejected, &back, "step 326: rejected")?;
    println!("[roundtrip] step 326 OK — another editor's table changes are kept and decided");
    Ok(())
}
