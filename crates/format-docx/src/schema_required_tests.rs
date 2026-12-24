//! What the schema asks for is written, whether the model has it or not, and
//! what a part uses beyond the standard is declared on its root.

use crate::reader::read_docx;
use crate::test_fixtures::docx_with_body;
use crate::writer::{save_docx, write_docx};
use engine::{BlockPath, DocumentTree, LogicalPos};

fn part(docx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut entry = zip.by_name(name).expect("part");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut entry, &mut out).expect("utf-8");
    out
}

/// CT_PageMar has no optional attribute.
#[test]
fn a_page_made_here_says_all_seven_margins() {
    let start = LogicalPos::new(BlockPath::top(0), 0);
    let doc = DocumentTree::from_text("text").set_section_margins_at(start, 72.0, 54.0, 72.0, 54.0);
    let xml = part(&save_docx(&doc).expect("save"), "word/document.xml");
    let at = xml.find("<w:pgMar").expect("margins");
    let margins = &xml[at..at + xml[at..].find("/>").expect("closed")];
    for name in ["top", "right", "bottom", "left", "header", "footer"] {
        assert!(margins.contains(&format!(" w:{name}=\"")), "{margins}");
    }
    assert!(margins.ends_with(" w:gutter=\"0\""), "{margins}");
}

/// A file that leaves the gutter out keeps its own spelling when the text
/// changes.
#[test]
fn a_source_without_a_gutter_keeps_its_bytes() {
    let source = "<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\"/>";
    /* The fixture without the attribute. */
    let bare = {
        let bytes = docx_with_body("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
        let mut from = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut to = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..from.len() {
            let mut file = from.by_index(i).expect("entry");
            let name = file.name().to_owned();
            let mut text = String::new();
            std::io::Read::read_to_string(&mut file, &mut text).expect("utf-8");
            to.start_file(name, zip::write::SimpleFileOptions::default())
                .expect("entry");
            std::io::Write::write_all(&mut to, text.replace(" w:gutter=\"0\"", "").as_bytes())
                .expect("bytes");
        }
        to.finish().expect("zip").into_inner()
    };
    let archive = read_docx(&bare).expect("read");
    let doc = archive
        .document
        .insert_text(LogicalPos::new(BlockPath::top(0), 3), " two");
    let xml = part(
        &write_docx(&archive, &doc).expect("save"),
        "word/document.xml",
    );
    assert!(xml.contains("one two") && xml.contains(source), "{xml}");
}

/// The paragraph ids of a comment are Word 2010's: a reader that does not
/// know them is told to pass over them.
#[test]
fn the_comments_part_declares_what_it_uses() {
    let at = |offset| LogicalPos::new(BlockPath::top(0), offset);
    let (doc, _) = DocumentTree::from_text("some words").insert_comment(
        at(0),
        at(4),
        "Why?".into(),
        "A. Reader".into(),
        "2026-12-24T10:00:00Z".into(),
    );
    let xml = part(&save_docx(&doc).expect("save"), "word/comments.xml");
    let root = &xml[xml.find("<w:comments").expect("root")..];
    let root = &root[..root.find('>').expect("closed")];
    assert!(root.contains("mc:Ignorable=\"w14\""), "{root}");
    assert!(root.contains("xmlns:mc="), "{root}");
}
