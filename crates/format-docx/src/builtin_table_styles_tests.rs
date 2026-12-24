//! Issue #864 — the built-in table styles as `styles.xml` holds them.

use crate::parts::styles::parse_styles_xml;
use engine::builtin_table_styles::{
    TABLE_NORMAL, builtin_table_gallery, builtin_table_style, builtin_table_style_xml,
};
use engine::{BlockPath, DocumentTree};

fn part_text(docx: &[u8], name: &str) -> String {
    use std::io::Read as _;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

const HEAD: &str =
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">";

/// The element written for a built-in reads back as the very definition the
/// editor formats with, for every id: what is on screen before a save is
/// what the saved file opens as.
#[test]
fn every_builtin_reads_back_as_it_is_defined() {
    for accent in 0..=6 {
        for (id, ..) in builtin_table_gallery(accent) {
            let xml = format!(
                "{HEAD}{}{}</w:styles>",
                builtin_table_style_xml(TABLE_NORMAL, None).unwrap(),
                builtin_table_style_xml(&id, None).unwrap()
            );
            let table = parse_styles_xml(xml.as_bytes()).unwrap();
            let read = table.by_id[&id].table.as_deref().unwrap();
            assert_eq!(read, &builtin_table_style(&id, None).unwrap(), "{id}");
        }
    }
}

/// A style from the gallery is written once, with the default table style
/// it is based on, and the reopened document formats the table with it.
#[test]
fn an_applied_builtin_survives_save_and_reopen() {
    let path = BlockPath::top(0);
    let doc = DocumentTree::from_text("x")
        .insert_table(path.clone(), 3, 3)
        .try_apply_table_style(&path, Some("GridTable4-Accent2"))
        .unwrap();
    let bytes = crate::save_docx(&doc).unwrap();
    let styles = part_text(&bytes, "word/styles.xml");
    assert_eq!(
        styles.matches("w:styleId=\"GridTable4-Accent2\"").count(),
        1
    );
    assert_eq!(styles.matches("w:styleId=\"TableNormal\"").count(), 1);
    assert!(styles.contains("w:themeColor=\"accent2\""));
    let document = part_text(&bytes, "word/document.xml");
    assert_eq!(
        document
            .matches("<w:tblStyle w:val=\"GridTable4-Accent2\"/>")
            .count(),
        1
    );
    let reopened = crate::read_docx(&bytes).unwrap().document;
    let t = reopened.table_at_path(&path).unwrap();
    assert_eq!(
        reopened.table_format(t),
        doc.table_format(doc.table_at_path(&path).unwrap())
    );
}

/// A new table and a gallery style in a document of an Arabic Word: each of
/// Word's styles stands in the file once, under the document's own id.
#[test]
fn a_localized_document_keeps_one_of_each_style() {
    let path = BlockPath::top(0);
    let doc = crate::read_docx(&crate::test_fixtures::localized_table_grid_docx())
        .unwrap()
        .document
        .insert_table(path.clone(), 2, 2);
    let style = |d: &DocumentTree| {
        let t = d.table_at_path(&path).unwrap();
        t.props.table_style_id.clone().unwrap()
    };
    assert_eq!(style(&doc), "a3");
    let id = "GridTable4-Accent1";
    let doc = doc.try_apply_table_style(&path, Some(id)).unwrap();
    let bytes = crate::save_docx(&doc).unwrap();
    let styles = part_text(&bytes, "word/styles.xml");
    for name in ["Normal Table", "Table Grid", "Grid Table 4 Accent 1"] {
        let name = format!("<w:name w:val=\"{name}\"/>");
        assert_eq!(styles.matches(&name).count(), 1, "{name}");
    }
    let read = crate::read_docx(&bytes).unwrap().document;
    assert_eq!(style(&read), id);
    assert_eq!(read.table_styles[id].based_on.as_deref(), Some("a1"));
}
