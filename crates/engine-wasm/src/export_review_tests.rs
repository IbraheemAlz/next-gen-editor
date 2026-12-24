//! Issue #1172 — a web page and a text file made of a document under review
//! hold no struck text, in whatever part of the document it stands.

use super::clipboard_object_tests::{ok, open};
use super::*;
use format_docx::test_fixtures as fx;

const BY: &str = "w:id=\"9\" w:author=\"A\" w:date=\"2026-12-24T10:00:00Z\"";

/// A paragraph that says `kept` and a struck word.
fn paragraph(kept: &str) -> String {
    format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{kept}</w:t></w:r><w:del {BY}><w:r>\
         <w:delText> gone</w:delText></w:r></w:del></w:p>"
    )
}

fn section(header: &str) -> String {
    format!("<w:sectPr><w:headerReference w:type=\"default\" r:id=\"{header}\"/></w:sectPr>")
}

fn table() -> String {
    let row = |props: &str, text: &str| {
        let cell = paragraph(text);
        format!("<w:tr><w:trPr>{props}</w:trPr><w:tc><w:tcPr/>{cell}</w:tc></w:tr>")
    };
    let struck = row(&format!("<w:del {BY}/>"), "gone row");
    let rows = row("", "Cell") + &struck;
    format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>{rows}</w:tbl>")
}

/// A text box; or, `grouped`, one in a group, whose text is painted and
/// cannot be edited.
fn text_box(kept: &str, grouped: bool) -> String {
    let at = "<a:off x=\"0\" y=\"0\"/><a:ext cx=\"1000000\" cy=\"500000\"/>";
    let word = "http://schemas.microsoft.com/office/word/2010";
    let text = paragraph(kept);
    let shape = format!(
        "<wps:wsp><wps:cNvPr id=\"2\" name=\"S\"/><wps:cNvSpPr/><wps:spPr>\
         <a:xfrm>{at}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></wps:spPr>\
         <wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"
    );
    let (kind, drawn) = match grouped {
        false => ("wordprocessingShape", shape),
        true => (
            "wordprocessingGroup",
            format!(
                "<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm>{at}<a:chOff x=\"0\" y=\"0\"/>\
                 <a:chExt cx=\"1000000\" cy=\"500000\"/></a:xfrm></wpg:grpSpPr>{shape}</wpg:wgp>"
            ),
        ),
    };
    format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1000000\" cy=\"500000\"/>\
         <wp:docPr id=\"1\" name=\"G\"/><a:graphic><a:graphicData uri=\"{word}/{kind}\">{drawn}\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
}

fn root(name: &str, content: &str) -> String {
    let (word, office) = (
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        "http://schemas.openxmlformats.org",
    );
    format!(
        "<w:{name} xmlns:w=\"{word}\" xmlns:r=\"{office}/officeDocument/2006/relationships\" \
         xmlns:wp=\"{office}/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"{office}/drawingml/2006/main\" \
         xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
         xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\">\
         {content}</w:{name}>"
    )
}

#[test]
fn no_part_of_a_page_or_a_text_says_what_was_struck() {
    let body = [
        paragraph("One"),
        format!(
            "<w:p><w:pPr>{}</w:pPr><w:r><w:t>End</w:t></w:r></w:p>",
            section("rId1")
        ),
        table(),
        text_box("Box", false),
        text_box("Shape", true),
        "<w:p><w:r><w:t>Two</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r></w:p>".into(),
        section("rId2"),
    ];
    let heads = ["Head 1", "Head 2"].map(|text| root("hdr", &paragraph(text)));
    let note = format!("<w:footnote w:id=\"2\">{}</w:footnote>", paragraph("Note"));
    let notes = root("footnotes", &note);
    let rels = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let [header, footnotes] = ["header", "footnotes"].map(|kind| format!("{rels}/{kind}"));
    let mut e = open(&fx::docx_of(
        &root("document", &format!("<w:body>{}</w:body>", body.concat())),
        &[
            ("word/header1.xml", heads[0].as_bytes()),
            ("word/header2.xml", heads[1].as_bytes()),
            ("word/footnotes.xml", notes.as_bytes()),
        ],
        &[
            ("rId1", &header, "header1.xml"),
            ("rId2", &header, "header2.xml"),
            ("rId3", &footnotes, "footnotes.xml"),
        ],
    ));
    let mut file = |format: DocFormat| match ok(&mut e, Command::SaveDocument { format }) {
        Event::DocumentSaved { bytes, .. } => String::from_utf8(bytes).expect("text"),
        other => panic!("{other:?}"),
    };
    let html = file(DocFormat::Html);
    let order = [
        "Head 1", "One", "End", "Head 2", "Cell", "Box", "Shape", "Two", "Note",
    ];
    let found: Vec<usize> = order
        .iter()
        .map(|text| html.find(text).unwrap_or_else(|| panic!("{text}: {html}")))
        .collect();
    assert!(found.is_sorted(), "{html}");
    let plain = file(DocFormat::PlainText);
    assert!(plain.contains("One") && plain.contains("Two"), "{plain}");
    for text in [html, plain] {
        assert!(!text.contains("gone"), "{text}");
    }
}
