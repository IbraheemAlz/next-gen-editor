//! Issue #1297 — a table inserted at the end of a control that holds text
//! alone stands behind the control, with review mode as without it.

use super::review_record_tests::{A4, check, done, open, p, parts, save, track};
use super::story_tab_tests::apply;
use super::*;
use format_docx::test_fixtures as fixtures;

fn control(id: u32, kind: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{kind}</w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

/// `blocks` are all of the body; or of the header; or the last cell of a table.
fn sources(blocks: &str) -> [(Vec<u8>, BridgeBlockPath, &'static str); 3] {
    let row = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"3000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"3000\" \
         w:type=\"dxa\"/></w:tcPr>{blocks}</w:tc></w:tr></w:tbl>{}",
        p("behind the table")
    );
    let in_cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 0 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 1 },
        ],
    };
    let header = "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    let section = A4.replacen("<w:sectPr>", &format!("<w:sectPr>{header}"), 1);
    let part = |root: &str, content: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root} \
             xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
             {content}</{root}>"
        )
    };
    let mut package = parts(&fixtures::lists_and_headings_docx());
    let body = format!("<w:body>{}{section}</w:body>", p("the text"));
    package.insert("word/document.xml".into(), part("w:document", &body));
    package.insert("word/header1.xml".into(), part("w:hdr", blocks));
    let entries = package.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    let in_header = fixtures::zip_entries(entries.collect());
    let body = |blocks: &str| fixtures::settings_docx(blocks, A4, "", "");
    let top = BridgeBlockPath::top(1);
    [
        (body(blocks), top.clone(), "word/document.xml"),
        (body(&row), in_cell, "word/document.xml"),
        (in_header, top, "word/header1.xml"),
    ]
}

/// The caret at the end of the control's `text`, and a table there.
fn insert(e: &mut Engine, path: &BridgeBlockPath, text: &str, part: &str) {
    if part == "word/header1.xml" {
        let area = bridge::HeaderFooterArea::Header;
        let (page, slot) = (0, None);
        done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
    }
    let caret = BridgeLogicalPos {
        path: path.clone(),
        offset: text.len() as u32,
    };
    let (start, end) = (caret.clone(), caret.clone());
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
    let (rows, cols) = (1, 2);
    done(apply(e, Command::InsertTableAtCaret { rows, cols }));
}

/// Is the last table of the saved `part` in a control?
fn table_in_control(e: &mut Engine, part: &str) -> bool {
    let xml = parts(&save(e)).remove(part).expect("the part");
    let at = xml.rfind("<w:tbl>").expect("the new table");
    let opened = xml[..at].matches("<w:sdtContent>").count();
    opened > xml[..at].matches("</w:sdtContent>").count()
}

#[test]
fn a_table_stands_behind_a_control_that_holds_text_alone() {
    let text = "in it";
    let plain = control(5, "<w:text/>", &p(text));
    let in_rich = control(7, "", &plain);
    /* The table goes where the outermost control that may hold one ends. */
    for (content, inside) in [
        (plain, false),
        (in_rich, true),
        (control(8, "", &p(text)), true),
    ] {
        for (source, path, part) in sources(&(p("Above") + &content)) {
            let edit = |e: &mut Engine| insert(e, &path, text, part);
            for tracking in [false, true] {
                let mut e = open(&source);
                track(&mut e, tracking);
                edit(&mut e);
                let what = format!("{part}, {path:?}, review {tracking}: {content}");
                assert_eq!(table_in_control(&mut e, part), inside, "{what}");
            }
            check(&source, &edit);
        }
    }
}
