//! Issues #1017 / #1018 — a link is one in the PDF wherever it stands, and a
//! bookmark is a place wherever it opens.

use super::pdf_semantics_tests::{engine_with, export, pdf_text};
use super::*;
use format_pdf::PdfProfile;

fn paragraph(text: &str, linked: &str, target: &str) -> engine::Block {
    let start = text.find(linked).expect("the linked text") as u32;
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        hyperlinks: vec![engine::Hyperlink {
            start,
            end: start + linked.len() as u32,
            target: target.into(),
            ..Default::default()
        }],
        ..Default::default()
    })
}

/// Two pages with a letterhead, a footer and a text box, a link in each, and
/// one in a table inside the header.
pub(super) fn letter() -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = [paragraph(
        "First page\u{000C}",
        "First",
        "https://body.example/",
    )]
    .into_iter()
    .chain([engine::Block::Paragraph(engine::Paragraph {
        text: "Second page".into(),
        ..Default::default()
    })])
    .collect();
    let (mut doc, _, at) = doc.insert_text_box_at(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        2_743_200,
        914_400,
    );
    let engine::Block::Paragraph(p) = &mut doc.blocks[0] else {
        unreachable!("a text box stands in a paragraph");
    };
    let object = p.inline_objects.iter_mut().find(|o| o.at == at);
    let engine::InlineKind::TextBox { story, .. } = &mut object.expect("the text box").kind else {
        unreachable!("it was just put in");
    };
    story.body = vec![paragraph("In a box: here", "here", "https://box.example/")];
    doc.headers.insert(
        "rIdH".into(),
        vec![paragraph(
            "See our site",
            "our site",
            "https://head.example/",
        )],
    );
    doc.footers.insert(
        "rIdF".into(),
        vec![paragraph(
            "Write to office@foot.example",
            "office@foot.example",
            "mailto:office@foot.example",
        )],
    );
    doc.body_section.header_refs.default = Some("rIdH".into());
    doc.body_section.footer_refs.default = Some("rIdF".into());
    doc
}

/// `/Rect` of every annotation that opens `uri`, in points from the bottom.
fn rects(pdf: &str, uri: &str) -> Vec<[f32; 4]> {
    let what = format!("/URI ({uri})");
    pdf.match_indices(&what)
        .map(|(at, _)| {
            let rect = pdf[..at].rfind("/Rect [").expect("a rectangle");
            let rect = &pdf[rect + "/Rect [".len()..];
            let numbers: Vec<f32> = rect[..rect.find(']').expect("closed")]
                .split_whitespace()
                .map(|n| n.parse().expect("a number"))
                .collect();
            numbers.try_into().expect("four numbers")
        })
        .collect()
}

#[test]
fn a_link_is_clickable_in_a_header_a_footer_and_a_text_box() {
    let engine = engine_with(letter());
    for profile in [PdfProfile::A1b, PdfProfile::A2u, PdfProfile::Ua1] {
        let pdf = pdf_text(&export(&engine, profile));
        let height = 842.0;
        /* Once on every page, over the letters of the link alone. */
        let head = rects(&pdf, "https://head.example/");
        assert_eq!(head.len(), 2, "{profile:?}");
        assert_eq!(head[0], head[1], "{profile:?}: the same place on each page");
        let [x0, y0, x1, y1] = head[0];
        assert!(y0 > height - 72.0 && y1 < height, "{profile:?}: {head:?}");
        assert!(x0 > 72.0 + 10.0 && x1 - x0 < 120.0, "{profile:?}: {head:?}");
        let foot = rects(&pdf, "mailto:office@foot.example");
        assert_eq!(foot.len(), 2, "{profile:?}");
        assert!(foot[0][3] < 72.0, "{profile:?}: {foot:?}");
        assert_eq!(rects(&pdf, "https://box.example/").len(), 1, "{profile:?}");
        assert_eq!(rects(&pdf, "https://body.example/").len(), 1, "{profile:?}");
        assert!(pdf.contains("/Contents (our site)"), "{profile:?}");
        assert!(pdf.contains("/Contents (here)"), "{profile:?}");
    }
    /* PDF/X-3 has no annotations. */
    assert!(!pdf_text(&export(&engine, PdfProfile::X3)).contains("/Annots"));
}

/// A bookmark in front of a table, of its second row and of a cell.
pub(super) const PLACES: &str = concat!(
    r##"<w:p><w:hyperlink w:anchor="T1"><w:r><w:t>table</w:t></w:r></w:hyperlink>"##,
    r##"<w:hyperlink w:anchor="R2"><w:r><w:t>row</w:t></w:r></w:hyperlink>"##,
    r##"<w:hyperlink w:anchor="C2"><w:r><w:t>cell</w:t></w:r></w:hyperlink></w:p>"##,
    r#"<w:bookmarkStart w:id="1" w:name="T1"/><w:tbl><w:tblPr/>"#,
    r#"<w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>"#,
    r#"<w:tr><w:tc><w:p><w:r><w:t>one</w:t></w:r></w:p></w:tc>"#,
    r#"<w:tc><w:p><w:r><w:t>two</w:t></w:r></w:p></w:tc></w:tr><w:bookmarkEnd w:id="1"/>"#,
    r#"<w:bookmarkStart w:id="2" w:name="R2"/>"#,
    r#"<w:tr><w:tc><w:p><w:r><w:t>three</w:t></w:r></w:p></w:tc>"#,
    r#"<w:bookmarkStart w:id="3" w:name="C2"/>"#,
    r#"<w:tc><w:p><w:r><w:t>four</w:t></w:r></w:p></w:tc>"#,
    r#"<w:bookmarkEnd w:id="3"/></w:tr><w:bookmarkEnd w:id="2"/></w:tbl>"#,
    r#"<w:p><w:r><w:t>end</w:t></w:r></w:p>"#,
);

#[test]
fn a_bookmark_in_front_of_a_table_a_row_or_a_cell_is_a_place() {
    let bytes = format_docx::test_fixtures::docx_with_body(PLACES);
    let archive = format_docx::read_docx(&bytes).expect("reads");
    let doc = archive.document.clone();
    let xml = |package: &[u8]| {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
        let part = zip.by_name("word/document.xml").expect("its body");
        std::io::read_to_string(part).expect("text")
    };
    let saved = format_docx::save_docx(&doc).expect("saves");
    assert_eq!(xml(&saved), xml(&bytes), "saving changes nothing");
    /* Followed to the first paragraph behind it. */
    let text_at = |name: &str| {
        let (story, place) = doc.anchor_place(name)?;
        doc.place_title(&story, &place.start)
    };
    assert_eq!(text_at("T1").as_deref(), Some("one"));
    assert_eq!(text_at("R2").as_deref(), Some("three"));
    assert_eq!(text_at("C2").as_deref(), Some("four"));

    let engine = engine_with(doc);
    let Event::DocumentOutline { bookmarks, .. } = engine.do_get_document_outline() else {
        panic!("no outline");
    };
    let names: Vec<&str> = bookmarks.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["T1", "R2", "C2"], "the dialog lists them");

    let pdf = pdf_text(&export(&engine, PdfProfile::A2u));
    assert_eq!(pdf.matches("/Subtype /Link").count(), 3);
    let tops: Vec<f32> = ["table", "row", "cell"]
        .iter()
        .map(|what| {
            let at = pdf.find(&format!("/Contents ({what})")).expect("a link");
            let object = &pdf[at..at + pdf[at..].find("endobj").expect("closed")];
            let dest = object.split("/XYZ").nth(1).expect("a destination");
            let top = dest.split_whitespace().nth(1).expect("its height");
            top.parse().expect("a number")
        })
        .collect();
    assert!(tops[0] > tops[1], "the second row lies below: {tops:?}");
    assert_eq!(tops[1], tops[2], "a cell of that row");
}
