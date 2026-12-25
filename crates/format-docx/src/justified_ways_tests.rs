//! Issue #1271 — `<w:jc>` says in five ways that a line goes from margin to
//! margin. Each is read, written and kept, wherever a paragraph's alignment
//! can stand in the file.

use crate::DocxArchive;
use crate::opc::archive::read_docx;
use crate::test_fixtures::docx_with_styles;
use crate::writer::{save_docx, write_docx};
use engine::{Alignment, Block, BlockPath, DocumentTree, LogicalPos, Paragraph};
use std::io::{Cursor, Read};

const WAYS: [(Alignment, &str); 5] = [
    (Alignment::Justify, "both"),
    (Alignment::Distribute, "distribute"),
    (Alignment::LowKashida, "lowKashida"),
    (Alignment::MediumKashida, "mediumKashida"),
    (Alignment::HighKashida, "highKashida"),
];

fn jc(value: &str) -> String {
    format!("<w:jc w:val=\"{value}\"/>")
}

fn paragraph(props: &str) -> String {
    format!(
        "<w:p><w:pPr><w:bidi/>{props}</w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>نص</w:t></w:r></w:p>"
    )
}

fn body_xml(docx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx)).expect("a zip");
    let mut part = zip.by_name("word/document.xml").expect("the body");
    let mut xml = String::new();
    part.read_to_string(&mut xml).expect("utf-8");
    xml
}

fn paragraphs(doc: &DocumentTree) -> Vec<&Paragraph> {
    let mut all = Vec::new();
    for block in doc.blocks.iter() {
        match block {
            Block::Paragraph(p) => all.push(p),
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                all.extend(
                    cells
                        .flat_map(|c| &c.blocks)
                        .filter_map(Block::as_paragraph),
                );
            }
        }
    }
    all
}

/// A document of five paragraphs, each aligned in one of the ways, itself or
/// by its style, in the text and in a cell.
fn opened() -> (Vec<u8>, DocxArchive) {
    let (mut body, mut styles) = (String::new(), String::new());
    for (_, value) in WAYS {
        let own = paragraph(&jc(value));
        body += &own;
        body += &paragraph("").replace("<w:bidi/>", &format!("<w:pStyle w:val=\"S-{value}\"/>"));
        body += &format!(
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>\
             <w:tr><w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{own}</w:tc></w:tr></w:tbl>"
        );
        styles += &format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"S-{value}\"><w:name w:val=\"S-{value}\"/>\
             <w:pPr>{}</w:pPr></w:style>",
            jc(value)
        );
    }
    let docx = docx_with_styles(&body, &styles);
    let archive = read_docx(&docx).expect("a document");
    (docx, archive)
}

#[test]
fn each_way_is_read_wherever_it_stands() {
    let (docx, archive) = opened();
    let read = paragraphs(&archive.document);
    let read: Vec<_> = read.iter().filter_map(|p| p.props.alignment).collect();
    let three = |(way, _)| [way; 3];
    assert_eq!(read, WAYS.map(three).concat());
    let untouched = write_docx(&archive, &archive.document).expect("saved");
    assert_eq!(body_xml(&untouched), body_xml(&docx));
}

/// An edit beside it does not turn one into another, and a change writes the
/// new one's own word.
#[test]
fn an_edit_keeps_it_and_a_change_writes_its_word() {
    let (docx, archive) = opened();
    let source = body_xml(&docx);
    let typed = archive
        .document
        .insert_text(LogicalPos::new(BlockPath::top(0), 0), "ا");
    let xml = body_xml(&write_docx(&archive, &typed).expect("saved"));
    assert_eq!(xml.replace("انص", "نص"), source);

    for (way, value) in WAYS {
        for block in [0, 3] {
            let at = LogicalPos::new(BlockPath::top(block), 0);
            let Some(changed) = archive.document.try_set_alignment(at.clone(), at, way) else {
                assert_eq!(
                    way,
                    [Alignment::Justify, Alignment::Distribute][block as usize / 3]
                );
                continue;
            };
            let saved = write_docx(&archive, &changed).expect("saved");
            let was = jc(["both", "distribute"][block as usize / 3]);
            let now = body_xml(&saved);
            assert_eq!(now.matches(&was).count() + 1, source.matches(&was).count());
            assert_eq!(
                now.matches(&jc(value)).count(),
                source.matches(&jc(value)).count() + 1
            );
            let again = read_docx(&saved).expect("a document").document;
            let p = again.blocks[block as usize].as_paragraph().expect("text");
            assert_eq!(p.direct_overrides.alignment, Some(way));
        }
    }
}

/// A document that never was a file.
#[test]
fn a_new_document_says_it_too() {
    for (way, value) in WAYS {
        let start = LogicalPos::new(BlockPath::top(0), 0);
        let doc = DocumentTree::from_text("نص").set_alignment(start.clone(), start, way);
        let saved = save_docx(&doc).expect("a package");
        assert!(body_xml(&saved).contains(&jc(value)), "{value}");
        let again = read_docx(&saved).expect("a document").document;
        assert_eq!(paragraphs(&again)[0].props.alignment, Some(way));
    }
}

/// `thaiDistribute` is justified text here; the file keeps its word.
#[test]
fn a_thai_paragraph_is_justified_and_keeps_its_word() {
    let docx = docx_with_styles(&paragraph(&jc("thaiDistribute")), "");
    let archive = read_docx(&docx).expect("a document");
    let at = LogicalPos::new(BlockPath::top(0), 0);
    assert_eq!(
        paragraphs(&archive.document)[0].props.alignment,
        Some(Alignment::Justify)
    );
    let typed = archive.document.insert_text(at, "ا");
    let xml = body_xml(&write_docx(&archive, &typed).expect("saved"));
    assert_eq!(xml.replace("انص", "نص"), body_xml(&docx));
}
