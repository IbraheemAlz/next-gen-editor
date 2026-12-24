//! What a copy as `.docx` takes along: every file its markup names, or Word calls
//! it damaged, and none that nothing shows any more.

use super::limits::{PackageLimits, read_package_entries};
use super::zipped;
use crate::test_fixtures::{inline_picture_run, pictures_package};
use crate::{StoryPart, build_clipboard_fragment_docx, read_docx};
use engine::{Block, DocumentTree, InlineKind, Paragraph};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

/// A page with `body` and four files: `rId10` to `rId12` are bitmaps, `rId13` is
/// a drawing.
fn opened(body: &str) -> DocumentTree {
    let image = format!("{REL}/image");
    let link = format!("{REL}/hyperlink");
    let rows = [
        ("rId10", image.as_str(), "media/image1.png", false),
        ("rId11", &image, "media/image2.png", false),
        ("rId12", &image, "media/image3.png", false),
        ("rId13", &image, "media/image4.svg", false),
        ("rId14", &link, "https://example.org/", true),
    ];
    let docx = pictures_package(body, "<w:p/>", &rows, &[]);
    let mut entries = read_package_entries(&docx, &PackageLimits::DEFAULT).expect("a package");
    let data = |name: &str| {
        let found = entries.iter().find(|(n, _)| n == name);
        found.expect(name).1.clone()
    };
    let png = data("word/media/image1.png");
    let types = String::from_utf8(data("[Content_Types].xml")).expect("UTF-8");
    let more = "<Default Extension=\"svg\" ContentType=\"image/svg+xml\"/><Override";
    let types = types.replacen("<Override", more, 1);
    entries.retain(|(name, _)| name != "[Content_Types].xml");
    entries.push(("[Content_Types].xml".into(), types.into_bytes()));
    for n in [2, 3] {
        entries.push((
            format!("word/media/image{n}.png"),
            [&png[..], &[n]].concat(),
        ));
    }
    entries.push(("word/media/image4.svg".into(), SVG.into()));
    let doc = read_docx(&zipped(&entries).expect("a zip"));
    doc.expect("reads").document
}

/// A copy of all of `doc`: its text, its relationships, the names of its files.
fn copied(doc: &DocumentTree) -> (String, String, Vec<String>) {
    let blocks = doc.blocks.iter().cloned().collect();
    let cut = doc.clipboard_fragment(blocks, Vec::new());
    let package = doc.source_package.as_deref();
    let docx = build_clipboard_fragment_docx(&cut, package, &StoryPart::Body).expect("a copy");
    read_docx(&docx).expect("reads again");
    let entries = read_package_entries(&docx, &PackageLimits::DEFAULT).expect("a package");
    let text = |name: &str| {
        let found = entries.iter().find(|(n, _)| n == name);
        String::from_utf8(found.expect(name).1.clone()).expect("UTF-8")
    };
    let files = entries.iter().map(|(name, _)| name);
    let files = files.filter(|n| n.starts_with("word/media/"));
    (
        text("word/document.xml"),
        text("word/_rels/document.xml.rels"),
        files.cloned().collect(),
    )
}

/// Every id the text names has a row, and every row but those of the parts a
/// document always has is named.
fn assert_rows(document: &str, rels: &str) {
    let values = |xml: &str, before: &str| -> Vec<String> {
        let found = xml.match_indices(before);
        let value = |(at, _)| xml[at + before.len()..].split('"').next();
        found.filter_map(value).map(str::to_owned).collect()
    };
    let rows = values(rels, " Id=\"");
    let named = [" r:embed=\"", " r:id=\"", " r:link=\""];
    let named: Vec<String> = named.iter().flat_map(|b| values(document, b)).collect();
    for id in &named {
        assert!(rows.contains(id), "{id} has no row: {rels}");
    }
    for row in rels.split("<Relationship ").skip(1) {
        let id = &values(&format!(" {row}"), " Id=\"")[0];
        let shown = row.contains("/image\"") || row.contains("/hyperlink\"");
        assert!(
            !shown || named.contains(id),
            "nothing names {row}: {document}"
        );
    }
}

#[test]
fn the_drawing_behind_a_bitmap_comes_along() {
    let behind = "<a:blip r:embed=\"rId11\"><a:extLst><a:ext uri=\"{96DAC541-7B7A-43D3-8B79-37D633B846F1}\">\
        <asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" \
        r:embed=\"rId13\"/></a:ext></a:extLst></a:blip>";
    let run = inline_picture_run("rId11").replace("<a:blip r:embed=\"rId11\"/>", behind);
    let run = run.replace(
        "<wp:docPr id=\"1\" name=\"Picture\"/>",
        "<wp:docPr id=\"1\" name=\"Picture\"><a:hlinkClick r:id=\"rId14\"/></wp:docPr>",
    );
    assert!(run.contains("rId13") && run.contains("rId14"));
    let (document, rels, mut files) = copied(&opened(&format!("<w:p>{run}</w:p>")));
    assert!(document.contains("<asvg:svgBlip"), "{document}");
    assert_rows(&document, &rels);
    files.sort_unstable();
    assert_eq!(files, ["word/media/image2.png", "word/media/image4.svg"]);
}

#[test]
fn a_box_whose_text_was_changed_leaves_its_old_picture_behind() {
    let old = inline_picture_run("rId11");
    let boxed = format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"1828800\" cy=\"914400\"/><wp:docPr id=\"2\" name=\"Box\"/><a:graphic>\
         <a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1828800\" cy=\"914400\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
         <a:blipFill><a:blip r:embed=\"rId12\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>\
         </wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>old</w:t></w:r>{old}</w:p></w:txbxContent>\
         </wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    );
    let mut doc = opened(&boxed);
    let (document, rels, mut files) = copied(&doc);
    assert!(document.contains("old"), "{document}");
    assert_rows(&document, &rels);
    files.sort_unstable();
    assert_eq!(files, ["word/media/image2.png", "word/media/image3.png"]);

    let mut paragraph = doc.blocks[0].as_paragraph().expect("a paragraph").clone();
    let object = &mut paragraph.inline_objects[0];
    let InlineKind::TextBox { story, .. } = &mut object.kind else {
        panic!("a text box: {object:?}");
    };
    let words = Paragraph {
        text: "new".into(),
        ..Paragraph::default()
    };
    story.body = vec![Block::Paragraph(words)];
    story.dirty = true;
    doc.blocks.set(0, Block::Paragraph(paragraph));
    let (document, rels, files) = copied(&doc);
    assert!(
        document.contains("new") && !document.contains("old"),
        "{document}"
    );
    assert_rows(&document, &rels);
    assert_eq!(files, ["word/media/image3.png"]);
}
