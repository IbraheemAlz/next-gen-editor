//! Issue #496 — "Open what can be read": `OpenDocument` with `limits.repair`.
//! What a repair does to a package is `format-docx`'s (`opc/salvage_tests.rs`).

use super::*;
use bridge::{PackageLimitsOverride, ReadWarningKind};
use format_docx::test_fixtures::docx_with_body;

fn open(e: &mut Engine, bytes: Vec<u8>, name: &str, repair: bool) -> Event {
    let limits = repair.then(|| PackageLimitsOverride {
        repair: Some(true),
        ..Default::default()
    });
    e.apply_sync(Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: Some(name.to_string()),
        defaults: None,
        limits,
        password: None,
    })
}

fn story() -> Vec<u8> {
    let lines: String = (1..=60)
        .map(|n| format!("<w:p><w:r><w:t>Line {n}, {}</w:t></w:r></w:p>", n * 7919))
        .collect();
    docx_with_body(&lines)
}

fn text(e: &Engine) -> String {
    e.undo.current().to_plain_text()
}

#[test]
fn a_damaged_file_opens_only_when_asked_and_says_what_is_lost() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let sound = story();
    assert!(matches!(
        open(&mut e, sound.clone(), "Report.docx", false),
        Event::DocumentLoaded { .. }
    ));
    let whole = text(&e);
    let cut = sound[..sound.len() / 2].to_vec();

    /* Refused as before, and the open document stays. */
    let Event::Error { kind, .. } = open(&mut e, cut.clone(), "Other.docx", false) else {
        panic!("a cut file opened unasked");
    };
    assert_eq!(kind, Some(bridge::ErrorKind::DocumentUnreadable));
    assert_eq!(text(&e), whole);
    assert_eq!(e.document_name.as_deref(), Some("Report.docx"));

    let Event::DocumentLoaded { warnings, .. } = open(&mut e, cut, "Report (repaired).docx", true)
    else {
        panic!("nothing could be read");
    };
    assert_eq!(warnings[0].kind, ReadWarningKind::DamagedText);
    assert_eq!(warnings[0].detail, "word/document.xml");
    assert_eq!(e.document_name.as_deref(), Some("Report (repaired).docx"));
    let read = text(&e);
    assert!(read.starts_with("Line 1, 7919\nLine 2, 15838\n"), "{read}");
    assert!(
        whole.starts_with(read.trim_end().rsplit_once('\n').unwrap().0),
        "{read}"
    );

    /* It is a document like any other: it takes an edit and saves. */
    e.apply_sync(Command::InsertText {
        at: None,
        text: "New ".into(),
    });
    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("not saved");
    };
    let Event::DocumentLoaded { warnings, .. } = open(&mut e, bytes, "again.docx", false) else {
        panic!("the saved file does not open");
    };
    assert_eq!(warnings, []);
    assert!(text(&e).starts_with("New Line 1"), "{}", text(&e));
}

#[test]
fn a_file_with_nothing_in_it_is_refused_and_changes_nothing() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    open(&mut e, story(), "Report.docx", false);
    let before = text(&e);
    for nothing in [b"PK\x03\x04".to_vec(), b"not a package".to_vec()] {
        let Event::Error { kind, message, .. } = open(&mut e, nothing, "Other.docx", true) else {
            panic!("nothing opened as a document");
        };
        assert_eq!(kind, Some(bridge::ErrorKind::DocumentUnreadable));
        assert_eq!(
            message,
            "OpenDocument: nothing of the document's text can be read"
        );
    }
    assert_eq!(text(&e), before);
    assert_eq!(e.document_name.as_deref(), Some("Report.docx"));
}

/// A part whose stream or checksum is broken: a damaged file, not one of
/// another kind (it used to answer `InvalidDocument`).
#[test]
fn a_part_that_does_not_unpack_is_a_damaged_document() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let mut docx = story();
    let at = docx.len() / 2;
    docx[at] ^= 0x55;
    docx[at + 1] ^= 0x55;
    let Event::Error { kind, message, .. } = open(&mut e, docx, "Report.docx", false) else {
        panic!("a broken part opened unasked");
    };
    assert_eq!(
        kind,
        Some(bridge::ErrorKind::DocumentUnreadable),
        "{message}"
    );
}
