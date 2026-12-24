//! Issue #185 — `<w:tblpPr>`: what the model says about a table beside the
//! text, and that the file keeps every byte of it.

use crate::opc::archive::read_docx;
use crate::test_fixtures::docx_with_body;
use crate::writer::write_docx;
use engine::{Block, FloatAlign, TableAnchor, TableOffset, TablePosition, TextDistance};

fn body(tbl_pr: &str) -> String {
    format!(
        "<w:tbl><w:tblPr>{tbl_pr}</w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid>\
         <w:tr><w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>\
         <w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t>behind</w:t></w:r></w:p>"
    )
}

fn position(tbl_pr: &str) -> Option<TablePosition> {
    let doc = read_docx(&docx_with_body(&body(tbl_pr))).expect("reads");
    let Some(Block::Table(table)) = doc.document.blocks.get(0) else {
        panic!("a table");
    };
    table.props.position
}

#[test]
fn every_attribute_is_read() {
    let full = r#"<w:tblpPr w:leftFromText="180" w:rightFromText="141" w:topFromText="100" w:bottomFromText="200" w:vertAnchor="page" w:horzAnchor="margin" w:tblpX="721" w:tblpY="-1441"/><w:tblOverlap w:val="never"/>"#;
    let want = TablePosition {
        h_anchor: TableAnchor::Margin,
        h: TableOffset::Twips(721),
        v_anchor: TableAnchor::Page,
        v: TableOffset::Twips(-1441),
        from_text: TextDistance {
            left: 180,
            right: 141,
            top: 100,
            bottom: 200,
        },
        apart: true,
    };
    assert_eq!(position(full), Some(want));
    assert_eq!(position("<w:tblpPr/>"), Some(TablePosition::default()));
    assert_eq!(position(r#"<w:tblW w:w="0" w:type="auto"/>"#), None);
    /* The setting alone puts no table beside the text. */
    assert_eq!(position(r#"<w:tblOverlap w:val="never"/>"#), None);
}

#[test]
fn a_keyword_wins_over_the_distance() {
    let p = position(r#"<w:tblpPr w:vertAnchor="margin" w:horzAnchor="page" w:tblpXSpec="center" w:tblpX="500" w:tblpYSpec="bottom" w:tblpY="700"/>"#).expect("beside the text");
    assert_eq!(p.h, TableOffset::Align(FloatAlign::Center));
    assert_eq!(p.v, TableOffset::Align(FloatAlign::Bottom));
    /* From the text only the distance counts down the page. */
    let p = position(
        r#"<w:tblpPr w:vertAnchor="text" w:horzAnchor="text" w:tblpYSpec="bottom" w:tblpY="700"/>"#,
    )
    .expect("beside the text");
    assert_eq!(p.v, TableOffset::Twips(700));
    /* `inline` is a table in the flow. */
    assert_eq!(
        position(r#"<w:tblpPr w:vertAnchor="text" w:tblpYSpec="inline"/>"#),
        None
    );
}

#[test]
fn what_no_page_can_hold_is_bounded() {
    let wild = r#"<w:tblpPr w:leftFromText="-5" w:rightFromText="99999999999" w:vertAnchor="nowhere" w:tblpX="99999999" w:tblpY="abc"/>"#;
    let p = position(wild).expect("beside the text");
    assert_eq!(p.h, TableOffset::Twips(31_680));
    assert_eq!(p.v, TableOffset::Twips(0));
    assert_eq!((p.from_text.left, p.from_text.right), (0, 31_680));
    assert_eq!(p.v_anchor, TablePosition::default().v_anchor);
}

fn part(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut out = String::new();
    let mut entry = zip.by_name("word/document.xml").expect("the text");
    std::io::Read::read_to_string(&mut entry, &mut out).expect("utf-8");
    out
}

/// Without an edit the file is the same, with one beside the table and in it
/// the element is.
#[test]
fn a_save_keeps_the_place() {
    let place = r#"<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="38"/><w:tblOverlap w:val="never"/>"#;
    let bytes = docx_with_body(&body(place));
    let archive = read_docx(&bytes).expect("reads");
    let source = part(&bytes);
    let again = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(part(&again), source);
    let mut edited = archive.document.clone();
    let Some(Block::Table(table)) = edited.blocks.get_mut(0) else {
        panic!("a table");
    };
    table.rows.get_mut(0).expect("a row").props.header = true;
    table.dirty = true;
    let saved = part(&write_docx(&archive, &edited).expect("saves"));
    assert!(saved.contains(place), "{saved}");
    let back = read_docx(&write_docx(&archive, &edited).expect("saves")).expect("reads");
    let Some(Block::Table(table)) = back.document.blocks.get(0) else {
        panic!("a table");
    };
    assert_eq!(table.props.position, position(place));
}
