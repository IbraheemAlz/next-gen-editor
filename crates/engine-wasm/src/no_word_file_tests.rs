//! Issue #1209 — a file that is no Word document, whatever its name says,
//! opens as a new and empty one: nothing of it goes into what is written there.

use super::word_files_tests::{apply, open, save, type_at_start};
use super::*;
use bridge::ReadWarningKind;
use std::io::Write;

/// A workbook of Excel's with a word in it.
fn workbook() -> Vec<u8> {
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let types = "application/vnd.openxmlformats";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="{types}-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="{types}-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{types}-officedocument.spreadsheetml.sharedStrings+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PACKAGE}/relationships"><Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(r#"<workbook xmlns="{main}"><sheets/></workbook>"#),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PACKAGE}/relationships"><Relationship Id="rId1" Type="{OFFICE}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/sharedStrings.xml",
            format!(r#"<sst xmlns="{main}"><si><t>Salaries</t></si></sst>"#),
        ),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, xml) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("an entry");
        zip.write_all(xml.as_bytes()).expect("its bytes");
    }
    zip.finish().expect("a package").into_inner()
}

/// The words went into `xl/workbook.xml`: a file neither Word nor Excel opens,
/// with everything the workbook says in it.
#[test]
fn what_is_written_after_a_workbook_is_a_word_document() {
    let (mut e, told) = open(&workbook(), DocFormat::Docx);
    assert_eq!(told, [ReadWarningKind::NotWordprocessingMl]);
    type_at_start(&mut e, "Dear reader");
    let (saved, notes) = save(&mut e, DocFormat::Docx);
    assert_eq!(notes, []);
    let of_the_workbook: Vec<_> = saved
        .keys()
        .filter(|name| name.starts_with("xl/"))
        .collect();
    assert!(of_the_workbook.is_empty(), "{of_the_workbook:?}");
    let text = String::from_utf8_lossy(&saved["word/document.xml"]);
    assert!(text.contains("Dear reader"), "{text}");

    /* It is the document of File > New, on the host's page. */
    let mut new = assemble_engine(None, None);
    let defaults = Some(DocumentDefaults {
        page_size: Some(bridge::DefaultPageSize::Letter),
        ..Default::default()
    });
    let cmd = Command::CloseDocument { defaults };
    assert!(!matches!(apply(&mut new, cmd), Event::Error { .. }));
    let open = Command::OpenDocument {
        bytes: workbook(),
        format: DocFormat::Docx,
        name: None,
        defaults,
        limits: None,
        password: None,
    };
    let evt = apply(&mut e, open);
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    let of_both = [&mut e, &mut new].map(|e| save(e, DocFormat::Docx).0);
    assert!(of_both[0] == of_both[1]);
}
