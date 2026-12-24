//! What a reviewer leaves in a saved file: who it says they are, what the mark
//! of their comment names, and the marks of others beside it.

use crate::opc::archive::read_docx;
use crate::test_fixtures::{package_with_body, package_with_styles};
use crate::writer::save_docx;
use engine::{Alignment, Block, BlockPath, DocumentTree, LogicalPos, ReviewStamp, SectionType};
use std::io::{Cursor, Read};

const NOW: &str = "2026-12-24T12:00:00Z";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(block),
        offset,
    }
}

fn part(package: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(package)).expect("a package");
    let mut text = String::new();
    let mut entry = zip.by_name(name).expect(name);
    entry.read_to_string(&mut text).expect("utf-8");
    text
}

fn commented(doc: &DocumentTree) -> DocumentTree {
    let (doc, id) = doc.insert_comment(at(0, 0), at(0, 3), "ok".into(), "Me".into(), NOW.into());
    let reply = doc.reply_to_comment(id, "fine".into(), "Me".into(), NOW.into());
    reply.expect("the comment is there").0
}

/// Every kind of change and a comment, made by "Me" beside one of Ann's.
fn reviewed(settings: &str) -> [String; 2] {
    let ann = r#"<w:ins w:id="5" w:author="Ann" w:date="2026-01-01T00:00:00Z"><w:r><w:t>new</w:t></w:r></w:ins>"#;
    let row = "<w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr>";
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">one two </w:t></w:r>{ann}</w:p>\
         <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"900\"/></w:tblGrid>{row}</w:tbl>\
         <w:p><w:r><w:t>three</w:t></w:r></w:p>"
    );
    let part_xml = format!("<w:settings xmlns:w=\"{W}\">{settings}</w:settings>");
    let doc = read_docx(&package_with_body(&body, Some(&part_xml))).expect("read");
    let me = ReviewStamp {
        author: "Me",
        date: NOW,
    };
    let doc = commented(&doc.document)
        .tracked_insert_text(at(0, 4), "and ", "Me".into(), NOW.into())
        .tracked_insert_row(BlockPath::top(1), 1, "Me", NOW)
        .tracked_insert_section_break_at(at(2, 2), SectionType::NextPage, "Me", NOW)
        .paragraph_command(at(0, 0), at(0, 0), Some(me), |doc, from, to| {
            doc.try_set_alignment(from, to, Alignment::Center)
        })
        .expect("aligned");
    let saved = save_docx(&doc).expect("save");
    [
        part(&saved, "word/document.xml"),
        part(&saved, "word/comments.xml"),
    ]
}

/// `<w:removePersonalInformation/>`: who worked on such a document is not in
/// the file, and what it says about others stays.
#[test]
fn a_document_that_keeps_no_names_gets_none() {
    const NAMES: &str = "<w:removePersonalInformation/>";
    const TIMES: &str = "<w:removeDateAndTime/>";
    let ann = r#"<w:ins w:id="5" w:author="Ann" w:date="2026-01-01T00:00:00Z">"#;
    for settings in ["", NAMES, TIMES, &format!("{NAMES}{TIMES}")] {
        let (names, times) = (!settings.contains(NAMES), !settings.contains(TIMES));
        for (xml, marks) in reviewed(settings).iter().zip([4, 2]) {
            let said = |attr: &str| xml.matches(attr).count();
            let (me, nobody) = (said("w:author=\"Me\""), said("w:author=\"Author\""));
            assert_eq!(me + nobody, marks, "{settings}: {xml}");
            assert_eq!(if names { nobody } else { me }, 0, "{settings}: {xml}");
            assert_eq!(said(NOW), if times { marks } else { 0 }, "{settings}");
            assert!(!xml.contains("w:date=\"\""), "{settings}: {xml}");
        }
        assert!(reviewed(settings)[0].contains(ann), "{settings}");
    }
}

/// The mark of a comment names a style the file has: its own one for it, under
/// whatever id, else Word's, which the save adds and changes nothing else.
#[test]
fn the_mark_of_a_comment_names_a_style_of_the_file() {
    let own = r#"<w:style w:type="character" w:styleId="Kommentarzeichen"><w:name w:val="annotation reference"/><w:rPr><w:sz w:val="16"/></w:rPr></w:style>"#;
    let body = "<w:p><w:r><w:t>one two</w:t></w:r></w:p>";
    for (styles, id) in [(own, "Kommentarzeichen"), ("", "CommentReference")] {
        let source = package_with_styles(body, "", styles);
        let doc = read_docx(&source).expect("read").document;
        let saved = save_docx(&commented(&doc)).expect("save");
        let named = format!("<w:rStyle w:val=\"{id}\"/></w:rPr><w:commentReference ");
        let xml = part(&saved, "word/document.xml");
        assert_eq!(xml.matches(&named).count(), 2, "{xml}");
        let (before, after) = (
            part(&source, "word/styles.xml"),
            part(&saved, "word/styles.xml"),
        );
        assert_eq!(
            after.matches(&format!("w:styleId=\"{id}\"")).count(),
            1,
            "{after}"
        );
        assert_eq!(before == after, !styles.is_empty(), "{after}");
        let kept = before.strip_suffix("</w:styles>").expect("the root's end");
        assert!(after.starts_with(kept), "{after}");
    }
}

/// Without a style to name, the mark names none. Such a tree comes out of a
/// session that commented before the style was added.
#[test]
fn a_mark_without_a_style_names_none() {
    let source = package_with_styles("<w:p><w:r><w:t>one two</w:t></w:r></w:p>", "", "");
    let mut doc = commented(&read_docx(&source).expect("read").document);
    doc.char_styles = Default::default();
    doc.styles_dirty = false;
    let xml = part(&save_docx(&doc).expect("save"), "word/document.xml");
    assert_eq!(xml.matches("<w:r><w:commentReference ").count(), 2, "{xml}");
}

/// Somebody else's change to an inline content control (ECMA-376 Part 1
/// §17.13.5.4 to .11) is marked by a pair of its own. Typing beside it drops
/// neither.
#[test]
fn typing_beside_a_changed_control_keeps_its_marks() {
    for change in ["Ins", "Del", "MoveFrom", "MoveTo"] {
        let start = format!(
            r#"<w:customXml{change}RangeStart w:id="7" w:author="Ann" w:date="2026-01-01T00:00:00Z"/>"#
        );
        let end = format!(r#"<w:customXml{change}RangeEnd w:id="7"/>"#);
        let body = format!(
            "<w:p><w:r><w:t xml:space=\"preserve\">one </w:t></w:r>{start}<w:sdt><w:sdtPr/>\
             <w:sdtContent>{end}<w:r><w:t>two</w:t></w:r></w:sdtContent></w:sdt></w:p>"
        );
        let doc = read_docx(&package_with_body(&body, None)).expect("read");
        let typed = doc.document.insert_text(at(0, 1), "x");
        assert!(matches!(typed.blocks.get(0), Some(Block::Paragraph(p)) if p.text == "oxne two"));
        let xml = part(&save_docx(&typed).expect("save"), "word/document.xml");
        let place = format!("{start}<w:sdt><w:sdtPr/><w:sdtContent>{end}<w:r><w:t>two");
        assert!(xml.contains(&place), "{xml}");
    }
}
