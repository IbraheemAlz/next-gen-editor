//! Issue #445 — a document opened with a password is saved with it.

use super::*;
use bridge::{ErrorKind, FilePasswordState, Password};
use format_docx::test_fixtures::{ENCRYPTED_FIXTURE_TEXT, encrypted_agile_docx};

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut fut = Box::pin(e.apply(cmd));
    match std::future::Future::poll(fut.as_mut(), &mut Context::from_waker(Waker::noop())) {
        Poll::Ready(evt) => evt,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// No layout: nothing here is about the page.
fn engine() -> Engine {
    assemble_engine(None, None)
}

fn open(e: &mut Engine, bytes: Vec<u8>, password: Option<&str>) -> Event {
    apply(
        e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("report.docx".into()),
            defaults: None,
            limits: None,
            password: password.map(Password::from),
        },
    )
}

/// An engine with the protected fixture (password `pass`) open.
fn opened() -> Engine {
    let mut e = engine();
    let evt = open(&mut e, encrypted_agile_docx(), Some("pass"));
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn set(e: &mut Engine, password: Option<&str>) -> Event {
    apply(
        e,
        Command::SetDocumentPassword {
            password: password.map(Password::from),
            withheld: false,
        },
    )
}

fn save(e: &mut Engine) -> Vec<u8> {
    match apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    ) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("not saved: {other:?}"),
    }
}

fn type_text(e: &mut Engine, typed: &str) {
    // The reply is about the caret on a page there is none of here.
    apply(
        e,
        Command::InsertText {
            at: None,
            text: typed.into(),
        },
    );
    assert!(text(e).contains(typed));
}

fn text(e: &Engine) -> String {
    e.undo.current().to_plain_text()
}

fn kind_of(evt: &Event) -> Option<ErrorKind> {
    match evt {
        Event::Error { kind, .. } => *kind,
        _ => None,
    }
}

fn is_zip(file: &[u8]) -> bool {
    file.starts_with(b"PK")
}

#[test]
fn a_protected_document_is_saved_with_its_password() {
    let mut e = opened();
    type_text(&mut e, "Edited: ");
    let edited = text(&e);
    assert!(edited.contains(ENCRYPTED_FIXTURE_TEXT));
    let first = save(&mut e);
    assert_eq!(
        format_docx::sniff_compound_file(&first),
        Some(format_docx::CompoundFileKind::EncryptedPackage)
    );

    let mut b = engine();
    assert_eq!(
        kind_of(&open(&mut b, first.clone(), None)),
        Some(ErrorKind::EncryptedDocument)
    );
    assert_eq!(
        kind_of(&open(&mut b, first.clone(), Some("Pass"))),
        Some(ErrorKind::WrongPassword)
    );
    assert_eq!(b.file_password.state(), FilePasswordState::None);
    let evt = open(&mut b, first.clone(), Some("pass"));
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    assert_eq!(text(&b), edited);

    // Saved once more from there, and again from here: always protected,
    // and never the same bytes (a new salt and key each time).
    assert!(!is_zip(&save(&mut b)));
    assert_ne!(save(&mut e), first);
}

#[test]
fn what_leaves_as_another_format_has_no_password() {
    let mut e = opened();
    for format in [DocFormat::PlainText, DocFormat::Html] {
        let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocument { format })
        else {
            panic!("not exported");
        };
        let exported = String::from_utf8(bytes).expect("text");
        assert!(exported.contains(ENCRYPTED_FIXTURE_TEXT), "{exported}");
    }
}

#[test]
fn the_password_goes_with_its_document() {
    let next: [fn(&mut Engine) -> Event; 4] = [
        |e| apply(e, Command::CloseDocument { defaults: None }),
        |e| {
            let plain = format_docx::build_minimal_docx(&DocumentTree::from_text("plain"));
            // A password for a file that has none is nothing to keep.
            open(e, plain.expect("built"), Some("pass"))
        },
        |e| {
            apply(
                e,
                Command::OpenDocument {
                    bytes: b"plain".to_vec(),
                    format: DocFormat::PlainText,
                    name: Some("a.txt".into()),
                    defaults: None,
                    limits: None,
                    password: Some("pass".into()),
                },
            )
        },
        |e| {
            let bytes = format_docx::build_minimal_docx(&DocumentTree::from_text("plain"));
            apply(
                e,
                Command::LoadDocx {
                    bytes: bytes.expect("built"),
                },
            )
        },
    ];
    for (i, replace) in next.into_iter().enumerate() {
        let mut e = opened();
        assert_eq!(e.file_password.state(), FilePasswordState::Set);
        let evt = replace(&mut e);
        assert!(!matches!(evt, Event::Error { .. }), "{i}: {evt:?}");
        assert_eq!(e.file_password.state(), FilePasswordState::None, "{i}");
        assert!(is_zip(&save(&mut e)), "{i}");
    }

    // An open that was refused leaves the document, so its password too.
    let mut e = opened();
    let evt = open(&mut e, b"PK\x03\x04 cut off".to_vec(), Some("other"));
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    let evt = open(&mut e, encrypted_agile_docx(), Some("other"));
    assert_eq!(kind_of(&evt), Some(ErrorKind::WrongPassword));
    let mut b = engine();
    let evt = open(&mut b, save(&mut e), Some("pass"));
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
}

#[test]
fn a_password_is_set_changed_and_removed() {
    let state = |evt: Event| match evt {
        Event::DocumentPassword { state } => state,
        other => panic!("{other:?}"),
    };
    let mut e = engine();
    type_text(&mut e, "Quarterly numbers");
    let steps = e.undo.depth();
    for password in ["first", "كلمة السر", "😀 longer than fifteen characters"] {
        let before = e.mutation_seq;
        assert_eq!(state(set(&mut e, Some(password))), FilePasswordState::Set);
        assert!(e.mutation_seq > before, "the file has to be saved again");
        let before = e.mutation_seq;
        assert_eq!(state(set(&mut e, Some(password))), FilePasswordState::Set);
        assert_eq!(e.mutation_seq, before, "the same one changes nothing");

        let file = save(&mut e);
        let mut b = engine();
        assert_eq!(
            kind_of(&open(&mut b, file.clone(), Some("second"))),
            Some(ErrorKind::WrongPassword)
        );
        open(&mut b, file, Some(password));
        assert_eq!(text(&b), text(&e));
    }

    let long = "é".repeat(Password::MAX_UNITS);
    assert_eq!(state(set(&mut e, Some(&long))), FilePasswordState::Set);
    let before = e.mutation_seq;
    let evt = set(&mut e, Some(&format!("{long}x")));
    assert_eq!(kind_of(&evt), Some(ErrorKind::OutOfRange));
    assert!(!format!("{evt:?}").contains('é'), "{evt:?}");
    assert_eq!(e.mutation_seq, before);
    assert!(open_ok(save(&mut e), &long), "the one before stays");

    for none in [None, Some("")] {
        set(&mut e, Some("again"));
        assert_eq!(state(set(&mut e, none)), FilePasswordState::None);
        assert!(is_zip(&save(&mut e)));
    }
    assert_eq!(e.undo.depth(), steps, "no undo step");
}

fn open_ok(file: Vec<u8>, password: &str) -> bool {
    matches!(
        open(&mut engine(), file, Some(password)),
        Event::DocumentLoaded { .. }
    )
}

fn recover(snapshot: Vec<u8>, log_tail: Vec<Command>) -> Engine {
    let mut e = engine();
    let evt = apply(
        &mut e,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    e
}

/// Brought back from storage a document knows that its file is protected,
/// not with what: it is not written until it is told.
#[test]
fn a_restored_document_is_never_written_without_its_password() {
    let mut e = opened();
    set(&mut e, Some("tr0ub4dor"));
    let snapshot = e.snapshot_bytes().expect("snapshot");
    let withheld = Command::SetDocumentPassword {
        password: None,
        withheld: true,
    };
    for mut b in [
        recover(snapshot.clone(), Vec::new()),
        recover(Vec::new(), vec![withheld]),
    ] {
        assert_eq!(b.file_password.state(), FilePasswordState::Forgotten);
        for cmd in [
            Command::SaveDocx,
            Command::SaveDocument {
                format: DocFormat::Docx,
            },
        ] {
            assert_eq!(
                kind_of(&apply(&mut b, cmd)),
                Some(ErrorKind::EncryptedDocument)
            );
        }
        // Still known to have one after the next crash.
        let again = recover(b.snapshot_bytes().expect("snapshot"), Vec::new());
        assert_eq!(again.file_password.state(), FilePasswordState::Forgotten);
        set(&mut b, Some("pass"));
        assert!(open_ok(save(&mut b), "pass"));
        // It may also be taken away on purpose.
        set(&mut b, None);
        assert!(is_zip(&save(&mut b)));
    }
    let utf16: Vec<u8> = "tr0ub4dor"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for spelling in [b"tr0ub4dor".as_slice(), &utf16] {
        assert!(
            !snapshot.windows(spelling.len()).any(|w| w == spelling),
            "a snapshot holds no password"
        );
    }

    // Nothing of it is in the snapshot of a document without one.
    let mut plain = engine();
    type_text(&mut plain, "plain");
    let bytes = plain.snapshot_bytes().expect("snapshot");
    let field = b"file_has_password";
    assert!(!bytes.windows(field.len()).any(|w| w == field));
}

/// The tail holds the open itself when the crash came before the first
/// snapshot; the worker puts the password back into it (issue #446).
#[test]
fn a_replayed_open_with_its_password_restores_the_document() {
    let command = |password: Option<Password>| Command::OpenDocument {
        bytes: encrypted_agile_docx(),
        format: DocFormat::Docx,
        name: Some("report.docx".into()),
        defaults: None,
        limits: None,
        password,
    };
    let mut e = recover(Vec::new(), vec![command(Some("pass".into()))]);
    assert_eq!(text(&e), ENCRYPTED_FIXTURE_TEXT);
    assert!(open_ok(save(&mut e), "pass"));
    let e = recover(Vec::new(), vec![command(None)]);
    assert_eq!(e.file_password.state(), FilePasswordState::None);
    assert_eq!(text(&e), "");
}

/// Issue #582 - an old `.doc` opens with its password too, and the `.docx` it
/// is saved as has the same one.
#[test]
fn an_old_doc_with_a_password_becomes_a_docx_with_it() {
    use format_doc::test_builder::protect::{Protection, Scheme};
    use format_doc::test_builder::{DocSpec, Para, build};
    for scheme in [Scheme::Xor, Scheme::Rc4, Scheme::CryptoApi(128)] {
        let doc = build(&DocSpec {
            password: Some(Protection::new(scheme, "Pass 97")),
            ..DocSpec::new(vec![Para::plain("The figures of 2003")])
        });
        let mut e = opened();
        for (password, kind) in [
            (None, ErrorKind::EncryptedDocument),
            (Some("pass 97"), ErrorKind::WrongPassword),
        ] {
            let evt = open(&mut e, doc.clone(), password);
            assert_eq!(kind_of(&evt), Some(kind), "{evt:?}");
            assert!(!format!("{evt:?}").contains("pass 97"), "{evt:?}");
            assert!(text(&e).contains(ENCRYPTED_FIXTURE_TEXT));
            assert!(open_ok(save(&mut e), "pass"), "the open one keeps its own");
        }
        let evt = open(&mut e, doc, Some("Pass 97"));
        assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
        assert_eq!(text(&e), "The figures of 2003");
        assert_eq!(e.file_password.state(), FilePasswordState::Set);

        let file = save(&mut e);
        assert_eq!(
            format_docx::sniff_compound_file(&file),
            Some(format_docx::CompoundFileKind::EncryptedPackage)
        );
        let mut b = engine();
        open(&mut b, file, Some("Pass 97"));
        assert_eq!(text(&b), text(&e));
    }

    /* A password for a `.doc` that has none is nothing to keep. */
    let mut e = opened();
    let plain = build(&DocSpec::new(vec![Para::plain("open")]));
    open(&mut e, plain, Some("any"));
    assert_eq!(text(&e), "open");
    assert!(is_zip(&save(&mut e)));
}
