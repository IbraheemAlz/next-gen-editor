//! Issues #1061 / #1338 — what the list of pictures says of one in a cell whose
//! text runs up or down: `rotation_deg` is its turn as it is seen, the text's
//! and its own; `framing` is its own alone. Painted as itself or, for its
//! border or its shape, as a drawing, it is the same picture.

use super::picture_command_tests::apply;
use super::*;
use format_docx::test_fixtures::{
    border_look, docx_of, flag_png, pictures_in_looks_docx, shape_look,
};
use std::io::Read;

const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const LINE: &str = r#"<a:ln w="76200"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill></a:ln>"#;

/// The pictures of `looks` in one cell, a paragraph each, its text running
/// `way`.
fn in_a_cell(way: &str, looks: &[(&str, &str)]) -> Engine {
    let docx = std::io::Cursor::new(pictures_in_looks_docx(looks));
    let mut document = String::new();
    zip::ZipArchive::new(docx)
        .expect("zip")
        .by_name("word/document.xml")
        .expect("the document")
        .read_to_string(&mut document)
        .expect("text");
    let cell = format!(
        "<w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"9000\" w:type=\"dxa\"/><w:textDirection w:val=\"{way}\"/></w:tcPr>"
    );
    let document = document
        .replace("<w:body>", &cell)
        .replace("</w:body>", "</w:tc></w:tr></w:tbl><w:p/></w:body>");
    let docx = docx_of(
        &document,
        &[("word/media/image1.png", flag_png().as_slice())],
        &[("rId7", &format!("{R_NS}/image"), "media/image1.png")],
    );
    let doc = format_docx::read_docx(&docx).expect("read").document;
    crate::tests::test_engine_with_doc(crate::tests::with_config_look(doc))
}

#[test]
fn turned_text_turns_a_picture_whatever_it_is_painted_as() {
    let turned = " rot=\"1800000\"";
    let looks = [
        (turned, border_look("")),
        (turned, border_look(LINE)),
        (turned, shape_look("ellipse", "")),
    ];
    let looks: Vec<(&str, &str)> = looks.iter().map(|(t, l)| (*t, l.as_str())).collect();
    for (way, seen) in [("lrTb", 30.0_f32), ("tbRl", 120.0), ("btLr", 300.0)] {
        let mut e = in_a_cell(way, &looks);
        let Event::ImageRects { images } = apply(&mut e, Command::GetImageRects) else {
            panic!("{way}: no list");
        };
        assert_eq!(images.len(), looks.len(), "{way}");
        for (i, im) in images.iter().enumerate() {
            assert!((im.rotation_deg - seen).abs() < 1e-3, "{way} {i}: {im:?}");
            assert_eq!(im.framing.rotation, 30 * 60_000, "{way} {i}: its own");
            /* Two inches, two pixels to the point in the engine of the tests. */
            assert!((im.rect.w - 288.0).abs() < 0.1, "{way} {i}: {:?}", im.rect);
        }
    }
}
