//! Issue #162 - the story of a text box in a table's cell is written into the
//! table's own bytes, as it is into those of a paragraph of the body: nothing
//! else of the table changes.

use super::tests::{TB_DOC, document_xml_of, read_docx_from_parts};
use super::*;
use engine::BlockPath;

/// The body of `TB_DOC`: a paragraph with a box (and its VML twin), a tail.
fn boxed_paragraph() -> (&'static str, &'static str, &'static str) {
    let start = TB_DOC.find("<w:p w14:paraId").expect("the paragraph");
    let end = TB_DOC.find("<w:p><w:r><w:t>tail").expect("the tail");
    (&TB_DOC[..start], &TB_DOC[start..end], &TB_DOC[end..])
}

/// A table whose bytes the model could not say again: an unknown attribute, an
/// element it does not know, white space, a property change.
fn table(cell: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"Odd\"/><w:tblCaption w:val=\"c\"/></w:tblPr>\n \
         <w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3001\"/></w:tblGrid>\
         <w:tr w:rsidR=\"00AA00AA\"><w:trPr><w:trPrChange w:id=\"4\" w:author=\"A\"><w:trPr/>\
         </w:trPrChange></w:trPr><w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>\
         <w:p w14:paraId=\"0D0D0D0D\"><w:r><w:t>beside</w:t></w:r></w:p></w:tc>\n\
         <w:tc><w:tcPr/>{cell}</w:tc></w:tr></w:tbl>"
    )
}

fn package(body: &str) -> String {
    let (head, _, tail) = boxed_paragraph();
    format!("{head}{body}{tail}")
}

fn cell(path: BlockPath, col: u32, block: u32) -> BlockPath {
    path.push(PathStep::Cell { row: 0, col })
        .push(PathStep::Block(block))
}

/// The document with `text` as the first paragraph of the box in `host`.
fn retold(doc: &DocumentTree, host: &BlockPath, text: &str) -> DocumentTree {
    let p = doc.paragraph_at_path(host).expect("the host");
    let at = p.inline_objects.first().expect("the box").at;
    let mut body = doc.text_box_at(host, at).expect("a story").body.clone();
    if let Some(Block::Paragraph(p)) = body.first_mut() {
        p.text = text.into();
        p.dirty = true;
        p.source_xml = None;
    }
    doc.with_updated_text_box(host, at, body)
}

/// What stands around the stories of `xml`, and the stories.
fn parts(xml: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut around, mut stories) = (Vec::new(), Vec::new());
    let mut rest = xml;
    while let Some(at) = rest.find("<w:txbxContent>") {
        let end = at + rest[at..].find("</w:txbxContent>").expect("a closed story");
        around.push(&rest[..at]);
        stories.push(&rest[at..end]);
        rest = &rest[end..];
    }
    around.push(rest);
    (around, stories)
}

#[test]
fn only_the_story_of_a_box_in_a_cell_changes() {
    let (_, boxed, _) = boxed_paragraph();
    let inner = table(boxed);
    let nested = table(&format!("{inner}<w:p/>"));
    let in_cell = cell(BlockPath::top(0), 1, 0);
    let in_nested = cell(in_cell.clone(), 1, 0);
    for (body, host) in [(inner, in_cell), (nested, in_nested)] {
        let source = package(&body);
        let parsed = read_docx_from_parts(&[("word/document.xml", &source)]);
        let same = write_docx(&parsed, &parsed.document).expect("write");
        assert_eq!(document_xml_of(&same), source, "no edit, no change");

        let edited = retold(&parsed.document, &host, "retold");
        let bytes = write_docx(&parsed, &edited).expect("write");
        crate::opc::archive::check_document_xml_well_formed(&bytes).expect("well-formed");
        let out = document_xml_of(&bytes);
        let ((was, _), (is, stories)) = (parts(&source), parts(&out));
        assert_eq!(is, was, "what is around the stories");
        assert_eq!(stories.len(), 2, "the box and its VML twin");
        for story in stories {
            assert!(story.contains("retold") && !story.contains("boxed"));
            assert!(
                story.contains(r#"<w:p w14:paraId="0C0C0C0C"><w:r><w:t>kept</w:t></w:r></w:p>"#)
            );
        }
        let back = read_docx_from_parts(&[("word/document.xml", &out)]).document;
        let at = back.paragraph_at_path(&host).expect("the host");
        let story = back.text_box_at(&host, at.inline_objects[0].at);
        let first = story.and_then(|s| s.body[0].as_paragraph());
        assert_eq!(first.expect("a paragraph").text, "retold");
    }
}

/// A cell that was edited itself is written from the model, its box with it.
#[test]
fn an_edited_cell_still_has_its_edited_box() {
    let (_, boxed, _) = boxed_paragraph();
    let source = package(&table(boxed));
    let parsed = read_docx_from_parts(&[("word/document.xml", &source)]);
    let host = cell(BlockPath::top(0), 1, 0);
    let edited = retold(&parsed.document, &host, "retold");
    let beside = engine::LogicalPos::new(cell(BlockPath::top(0), 0, 0), 0);
    let edited = edited.insert_text(beside, "typed ");
    let out = document_xml_of(&write_docx(&parsed, &edited).expect("write"));
    assert_eq!(out.matches("retold").count(), 2, "{out}");
    assert!(
        out.contains("typed ") && out.contains("trPrChange"),
        "{out}"
    );
}
