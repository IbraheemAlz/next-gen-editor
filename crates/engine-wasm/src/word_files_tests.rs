//! Issues #1193 / #1197 — a file is saved as what it is: a template, a
//! document with macros, a signed contract.

use super::*;
use bridge::{ReadWarningKind, SaveNote};
use format_docx::test_fixtures::{docx_with_body, signed_docx, word_file};
use std::collections::BTreeMap;

pub(super) fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut applied = Box::pin(e.apply(cmd));
    match applied
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(evt) => evt,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// `bytes` open in an editor, and what its bar says about them.
pub(super) fn open(bytes: &[u8], format: DocFormat) -> (Engine, Vec<ReadWarningKind>) {
    let mut e = assemble_engine(None, None);
    let open = Command::OpenDocument {
        bytes: bytes.to_vec(),
        format,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    };
    match apply(&mut e, open) {
        Event::DocumentLoaded { warnings, .. } => (e, warnings.iter().map(|w| w.kind).collect()),
        other => panic!("{other:?}"),
    }
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let count = zip.len();
    let part = |i| {
        let mut entry = zip.by_index(i).expect("an entry");
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).expect("its bytes");
        (entry.name().to_owned(), data)
    };
    (0..count).map(part).collect()
}

pub(super) fn save(
    e: &mut Engine,
    format: DocFormat,
) -> (BTreeMap<String, Vec<u8>>, Vec<SaveNote>) {
    match apply(e, Command::SaveDocument { format }) {
        Event::DocumentSaved {
            bytes,
            notes,
            format: said,
            ..
        } => {
            assert_eq!(said, format);
            (parts(&bytes), notes)
        }
        other => panic!("{other:?}"),
    }
}

pub(super) fn type_at_start(e: &mut Engine, text: &str) {
    let caret = bpos_top(0, 0);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret });
    let text = text.to_owned();
    apply(e, Command::InsertText { at: None, text });
}

const KINDS: [(DocFormat, WordFile); 4] = [
    (DocFormat::Docx, WordFile::Document),
    (DocFormat::Dotx, WordFile::Template),
    (DocFormat::Docm, WordFile::MacroDocument),
    (DocFormat::Dotm, WordFile::MacroTemplate),
];
const MACROS: &str = "word/vbaProject.bin";

fn type_of(parts: &BTreeMap<String, Vec<u8>>) -> String {
    let types = String::from_utf8_lossy(&parts["[Content_Types].xml"]);
    let of = |(_, kind): &&(DocFormat, WordFile)| types.contains(kind.content_type());
    let found: Vec<_> = KINDS.iter().filter(of).collect();
    assert_eq!(found.len(), 1, "{types}");
    format!("{:?}", found[0].0)
}

/// Every ending opens, and is saved as what it is: macros and all.
#[test]
fn a_template_and_a_macro_file_stay_what_they_are() {
    for (format, kind) in KINDS {
        let source = word_file(kind.content_type(), kind.keeps_macros());
        let (mut e, told) = open(&source, format);
        let macros = kind.keeps_macros().then_some(ReadWarningKind::MacrosNotRun);
        assert_eq!(told, macros.into_iter().collect::<Vec<_>>());
        let (saved, notes) = save(&mut e, format);
        assert_eq!(notes, []);
        assert!(saved == parts(&source), "{format:?}");

        type_at_start(&mut e, "Oh, ");
        let (saved, notes) = save(&mut e, format);
        assert_eq!(notes, []);
        assert_eq!(type_of(&saved), format!("{format:?}"));
        let of_source = parts(&source);
        assert_eq!(saved.get(MACROS), of_source.get(MACROS));
        let text = String::from_utf8_lossy(&saved["word/document.xml"]);
        assert!(text.contains("Oh, "), "{text}");

        /* As a document it is one, and the macros it cannot hold are told. */
        let (saved, notes) = save(&mut e, DocFormat::Docx);
        assert_eq!(type_of(&saved), "Docx");
        assert!(!saved.contains_key(MACROS));
        let gone = kind.keeps_macros().then_some(SaveNote::MacrosLeftOut);
        assert_eq!(notes, gone.into_iter().collect::<Vec<_>>());
    }
}

/// One made here can be a template too.
#[test]
fn a_new_document_is_saved_as_a_template() {
    let mut e = assemble_engine(None, None);
    apply(&mut e, Command::CloseDocument { defaults: None });
    type_at_start(&mut e, "Dear ");
    let (saved, notes) = save(&mut e, DocFormat::Dotx);
    assert_eq!((type_of(&saved), notes), ("Dotx".to_owned(), vec![]));
}

fn signature(parts: &BTreeMap<String, Vec<u8>>) -> bool {
    let named = parts.keys().any(|name| name.starts_with("_xmlsignatures/"));
    let rels = String::from_utf8_lossy(&parts["_rels/.rels"]);
    assert_eq!(named, rels.contains("digital-signature"));
    named
}

/// The number of pages in this file is an old one: a save brings a field up
/// to date, but not in a file somebody signed and nobody changed.
fn contract() -> Vec<u8> {
    let field = "<w:fldSimple w:instr=\" FILENAME \"><w:r><w:t>old.docx</w:t></w:r></w:fldSimple>";
    let line = "<w:p><w:r><w:t xml:space=\"preserve\">Signed: </w:t></w:r>";
    signed_docx(&docx_with_body(&format!("{line}{field}</w:p>")))
}

fn named(e: &mut Engine) {
    e.document_name = Some("new.docx".to_owned());
}

#[test]
fn a_signature_stays_until_something_is_changed() {
    let source = contract();
    let (mut e, told) = open(&source, DocFormat::Docx);
    named(&mut e);
    assert_eq!(told, [ReadWarningKind::DigitallySigned]);
    let (saved, notes) = save(&mut e, DocFormat::Docx);
    assert_eq!(notes, []);
    assert!(signature(&saved) && saved == parts(&source));

    type_at_start(&mut e, "x");
    let (saved, notes) = save(&mut e, DocFormat::Docx);
    assert_eq!(notes, [SaveNote::SignatureRemoved]);
    assert!(!signature(&saved));
    let text = String::from_utf8_lossy(&saved["word/document.xml"]);
    assert!(text.contains("new.docx"), "{text}");

    /* Taken back, it is the signed file again. */
    apply(&mut e, Command::Undo);
    let (saved, notes) = save(&mut e, DocFormat::Docx);
    assert_eq!(notes, []);
    assert!(saved == parts(&source));

    /* The switch for tracking changes is saved in the file. */
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let (saved, notes) = save(&mut e, DocFormat::Docx);
    assert_eq!(notes, [SaveNote::SignatureRemoved]);
    assert!(!signature(&saved));
}

/// The bytes of a crash snapshot know the signed file too.
#[test]
fn a_restored_session_knows_the_signed_file() {
    let source = contract();
    let (e, _) = open(&source, DocFormat::Docx);
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut again = assemble_engine(None, None);
    let evt = apply(
        &mut again,
        Command::Recover {
            snapshot,
            log_tail: Vec::new(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    named(&mut again);
    let (saved, notes) = save(&mut again, DocFormat::Docx);
    assert_eq!(notes, []);
    assert!(saved == parts(&source));
    type_at_start(&mut again, "x");
    let (saved, notes) = save(&mut again, DocFormat::Docx);
    assert_eq!(notes, [SaveNote::SignatureRemoved]);
    assert!(!signature(&saved));
}

/// A file with a password holds the same package.
#[test]
fn a_signed_file_with_a_password_keeps_its_signature() {
    let source = contract();
    let (mut e, _) = open(&source, DocFormat::Docx);
    let password = Some("open sesame".into());
    let withheld = false;
    let evt = apply(&mut e, Command::SetDocumentPassword { password, withheld });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    let Event::DocumentSaved { bytes, notes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("a save");
    };
    assert_eq!(notes, []);
    let limits = format_docx::PackageLimits::default();
    let a4 = engine::DefaultPageSize::A4;
    let read = format_docx::read_docx_with_password(&bytes, Some("open sesame"), a4, true, &limits);
    let package = read.expect("read").document.source_package;
    assert!(
        package
            .expect("a package")
            .entry("_xmlsignatures/sig1.xml")
            .is_some()
    );
}
