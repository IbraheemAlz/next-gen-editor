//! Issue #1295 — the file of a document made here says its page, whichever
//! way the document began.

use super::*;

const A4: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar ";

/// `word/document.xml` as a save writes it.
fn saved(e: &mut Engine) -> String {
    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("not saved")
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let entry = zip.by_name("word/document.xml").expect("the document");
    std::io::read_to_string(entry).expect("utf-8")
}

fn opened(bytes: &[u8], format: DocFormat) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::default());
    let evt = e.apply_sync(Command::OpenDocument {
        bytes: bytes.to_vec(),
        format,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

#[test]
fn the_file_of_a_document_made_here_says_its_page() {
    let mut new = Engine::new_headless(DocumentTree::default());
    new.apply_sync(Command::CloseDocument { defaults: None });
    let page = b"<html><body><p>text</p></body></html>";
    let made = [
        new,
        opened(b"text", DocFormat::PlainText),
        opened(page, DocFormat::Html),
    ];
    for (i, mut e) in made.into_iter().enumerate() {
        let xml = saved(&mut e);
        assert!(xml.contains(A4), "{i}: {xml}");
        /* Opened again it says the same, and nothing is written twice. */
        let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
            panic!("not saved")
        };
        assert_eq!(saved(&mut opened(&bytes, DocFormat::Docx)), xml, "{i}");
    }
}

#[test]
fn an_opened_file_that_says_none_gets_none_with_the_first_letter() {
    let xml = format_docx::test_fixtures::document_xml_with_body("<w:p/>");
    assert!(xml.contains("<w:sectPr/>"));
    let bytes = format_docx::test_fixtures::package_with_document_xml(&xml, &[]);
    let mut e = opened(&bytes, DocFormat::Docx);
    assert_eq!(saved(&mut e), xml);
    let evt = e.apply_sync(Command::InsertText {
        at: None,
        text: "a".into(),
    });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let edited = saved(&mut e);
    assert!(edited.contains("<w:sectPr/>"), "{edited}");
    assert!(!edited.contains("<w:pgSz"), "{edited}");
}
