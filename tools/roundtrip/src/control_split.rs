//! Step 222 — Enter inside a content control (issue #273): a control around
//! both lines, or one in each with an id of its own; and the order in which the
//! source nests a control, a link and a tracked change outlives an edit beside
//! them.

use super::{assert_document_xml_well_formed, extract_doc_xml, read_docx};
use anyhow::{Context, Result, bail};
use engine::{BlockPath, DocumentTree, LogicalPos, PathStep};
use format_docx::test_fixtures::docx_with_body;
use format_docx::{save_docx, write_docx};

const PR: &str = "<w:sdtPr><w:alias w:val=\"Name\"/><w:tag w:val=\"n\"/><w:id w:val=\"7\"/>\
     <w:dataBinding w:xpath=\"/a\" w:storeItemID=\"{1}\"/></w:sdtPr>";

fn run(text: &str) -> String {
    format!("<w:r w:rsidR=\"00A1B2C3\"><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn control(pr: &str, content: &str) -> String {
    format!("<w:sdt>{pr}<w:sdtContent>{content}</w:sdtContent></w:sdt>")
}

fn line(content: &str) -> String {
    format!("<w:p>{content}</w:p>")
}

fn doc_xml(bytes: &[u8]) -> Result<String> {
    String::from_utf8(extract_doc_xml(bytes)?).context("utf8 document.xml")
}

/// `doc` through both save paths, which must agree.
fn saved(archive: &format_docx::DocxArchive, doc: &DocumentTree) -> Result<String> {
    let bytes = write_docx(archive, doc)?;
    assert_document_xml_well_formed(&bytes)?;
    let xml = doc_xml(&bytes)?;
    if doc_xml(&save_docx(doc)?)? != xml {
        bail!("the two save paths differ");
    }
    Ok(xml)
}

/// a. Enter in a control that is all of its paragraph, in one beside other
///    text, in both again in a cell: what the file says, and the source once
///    the lines are joined.
/// b. A letter typed beside a control nested with a link and a tracked change
///    in every order: a pure insertion.
pub(super) fn run_control_split_roundtrip() -> Result<()> {
    let alone = line(&control(PR, &run("one two")));
    let beside = line(&(run("ab") + &control(PR, &run("cd")) + &run("ef")));
    let cell = |content: &str| {
        format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc>\
             <w:tcPr/>{content}</w:tc></w:tr></w:tbl><w:p/>"
        )
    };
    let in_cell = |k: u32| {
        BlockPath::top(0)
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(k))
    };
    let around = control(PR, &(line(&run("one")) + &line(&run(" two"))));
    let bound = PR.find("<w:dataBinding").context("the binding")?;
    let of_the_second =
        |id: &str| PR[..bound].replace("w:val=\"7\"", &format!("w:val=\"{id}\"")) + "</w:sdtPr>";
    for (source, in_table) in [
        (alone.clone(), false),
        (cell(&alone), true),
        (beside.clone(), false),
        (cell(&beside), true),
    ] {
        let at = |k: u32, offset: u32| {
            let path = if in_table {
                in_cell(k)
            } else {
                BlockPath::top(k)
            };
            LogicalPos::new(path, offset)
        };
        let whole = source.contains(&alone);
        let archive = read_docx(&docx_with_body(&source)).context("read the control")?;
        let before = saved(&archive, &archive.document)?;
        let split = archive.document.split_paragraph(at(0, 3));
        let xml = saved(&archive, &split)?;
        let want = if whole {
            before.replacen(&alone, &around, 1)
        } else {
            let id = xml
                .split("<w:id w:val=\"")
                .nth(2)
                .and_then(|s| s.split('"').next())
                .context("the second control")?;
            if id == "7" {
                bail!("two controls with one id");
            }
            let first = line(&(run("ab") + &control(PR, &run("c"))));
            let second = line(&(control(&of_the_second(id), &run("d")) + &run("ef")));
            before.replacen(&beside, &(first + &second), 1)
        };
        if xml != want {
            bail!("Enter in the control:\n--- want ---\n{want}\n--- got ---\n{xml}");
        }
        let again = read_docx(&write_docx(&archive, &split)?).context("read it again")?;
        let held = again.document.content_controls().len();
        if held != if whole { 1 } else { 2 } {
            bail!("read again: {held} controls");
        }
        let joined = split.delete_range(at(0, 3), at(1, 0));
        if saved(&archive, &joined)? != before {
            bail!("the joined lines are not the source");
        }
    }
    println!("[roundtrip] step 222a OK — a line in a content control split and joined");

    let link = ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>");
    let change = (
        "<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">",
        "</w:ins>",
    );
    let (open, close) = control(PR, "|")
        .split_once('|')
        .map(owned)
        .context("a control")?;
    let orders: [&[(&str, &str)]; 5] = [
        &[(&open, &close), link],
        &[link, (&open, &close)],
        &[(&open, &close), change],
        &[change, (&open, &close)],
        &[link, (&open, &close), change],
    ];
    for order in orders {
        let wrapped = order.iter().rev().fold(run("ab"), |inner, (open, close)| {
            format!("{open}{inner}{close}")
        });
        let archive = read_docx(&docx_with_body(&line(&(wrapped + &run("z")))))?;
        let before = saved(&archive, &archive.document)?;
        let typed = LogicalPos::new(BlockPath::top(0), 3);
        let xml = saved(&archive, &archive.document.insert_text(typed, "!"))?;
        if xml != before.replacen(">z</w:t>", ">z!</w:t>", 1) {
            bail!("a letter beside {order:?} moved something:\n{before}\n{xml}");
        }
    }
    println!("[roundtrip] step 222b OK — an edit beside nested wrappers keeps their order");
    Ok(())
}

fn owned((a, b): (&str, &str)) -> (String, String) {
    (a.to_owned(), b.to_owned())
}
