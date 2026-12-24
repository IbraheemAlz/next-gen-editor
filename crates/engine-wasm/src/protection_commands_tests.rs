//! Issues #447 / #1343 — a protected document opens with its password, and
//! becomes one here. No password stands in what a test prints or compares:
//! the refusals are looked at for it.

use super::*;
use bridge::{ErrorKind, Password, ProtectionMode, ProtectionSeal};
use format_docx::test_fixtures::protected_docx;

const PASSWORD: &str = "Example";

/// SHA-512 of [`PASSWORD`] as Word makes it, ten rounds, salt 0 to 15:
/// computed with Python's `hashlib`, not with the code under test.
const HASH: &str =
    "1pwJlGR5u8GDl1ByjW+XJIpr+z7m6G/s41Sc+gviVQdhFER8IECnvo5+/hMRUSdlftUM1cRKlxhjsKwNDaa5Yw==";
const SALT: &str = "AAECAwQFBgcICQoLDA0ODw==";

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut fut = Box::pin(e.apply(cmd));
    match std::future::Future::poll(fut.as_mut(), &mut Context::from_waker(Waker::noop())) {
        Poll::Ready(evt) => evt,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn locked(edit: &str) -> Vec<u8> {
    let element = format!(
        "<w:documentProtection w:edit=\"{edit}\" w:enforcement=\"1\" \
         w:cryptProviderType=\"rsaAES\" w:cryptAlgorithmClass=\"hash\" \
         w:cryptAlgorithmType=\"typeAny\" w:cryptAlgorithmSid=\"14\" \
         w:cryptSpinCount=\"10\" w:hash=\"{HASH}\" w:salt=\"{SALT}\"/>"
    );
    protected_docx("<w:p><w:r><w:t>alpha</w:t></w:r></w:p>", &element)
}

fn open(bytes: Vec<u8>) -> Command {
    Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: Some("x.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    }
}

/// An engine with `cmds` done; no layout, nothing here is about the page.
fn engine(cmds: Vec<Command>) -> Engine {
    let mut e = assemble_engine(None, None);
    for cmd in cmds {
        let evt = apply(&mut e, cmd);
        assert_eq!(kind_of(&evt), None, "{evt:?}");
    }
    e
}

fn stop(password: Option<&str>) -> Command {
    Command::StopProtection {
        password: password.map(Password::from),
        proven: false,
    }
}

fn seal() -> ProtectionSeal {
    let bytes = |text| engine::base64::decode(text).expect("base64");
    ProtectionSeal {
        hash: bytes(HASH),
        salt: bytes(SALT),
        rounds: 10,
    }
}

fn protect(mode: ProtectionMode) -> Command {
    Command::ProtectDocument {
        mode,
        password: None,
        seal: Some(seal()),
        withheld: false,
    }
}

fn type_text(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

fn mode_of(e: &mut Engine) -> Option<ProtectionMode> {
    e.protection_mode().map(bridge_protection_mode)
}

fn text(e: &Engine) -> String {
    e.undo.current().to_plain_text()
}

/// Why a command was refused.
fn kind_of(evt: &Event) -> Option<ErrorKind> {
    match evt {
        /* A reply about the caret on a page there is none of here. */
        Event::Error {
            kind: Some(ErrorKind::NotReady | ErrorKind::NoSelection),
            ..
        } => None,
        Event::Error { kind, message, .. } => {
            assert!(!message.contains(PASSWORD), "a password in an error");
            *kind
        }
        _ => None,
    }
}

fn settings_xml(e: &mut Engine) -> String {
    use std::io::Read;
    let Event::DocumentSaved { bytes, .. } = apply(
        e,
        Command::SaveDocument {
            format: DocFormat::Docx,
        },
    ) else {
        panic!("not saved");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let mut xml = String::new();
    /* A document with nothing to set has no such part. */
    if let Ok(mut part) = zip.by_name("word/settings.xml") {
        part.read_to_string(&mut xml).expect("text");
    }
    xml
}

fn recover(tail: Vec<Command>) -> Engine {
    recover_from(Vec::new(), tail)
}

fn recover_from(snapshot: Vec<u8>, tail: Vec<Command>) -> Engine {
    let mut e = assemble_engine(None, None);
    let evt = apply(
        &mut e,
        Command::Recover {
            snapshot,
            log_tail: tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    e
}

#[test]
fn the_password_ends_the_protection() {
    let mut e = engine(vec![open(locked("readOnly"))]);
    for wrong in [None, Some(""), Some("example"), Some("Example ")] {
        let evt = apply(&mut e, stop(wrong));
        assert_eq!(kind_of(&evt), Some(ErrorKind::WrongPassword), "{wrong:?}");
    }
    let refused = apply(&mut e, type_text("no"));
    assert_eq!(kind_of(&refused), Some(ErrorKind::Protected));
    assert!(settings_xml(&mut e).contains("w:documentProtection"));

    let seq = e.mutation_seq;
    apply(&mut e, stop(Some(PASSWORD)));
    assert_eq!(mode_of(&mut e), None);
    assert!(!e.undo.can_undo(), "no undo step");
    assert!(e.mutation_seq > seq, "unsaved changes");
    apply(&mut e, type_text("yes "));
    assert!(text(&e).contains("yes"));
    assert!(!settings_xml(&mut e).contains("documentProtection"));
    /* Nothing to end: nothing changes. */
    let seq = e.mutation_seq;
    assert_eq!(kind_of(&apply(&mut e, stop(None))), None);
    assert_eq!(e.mutation_seq, seq);
}

#[test]
fn a_protection_without_a_password_just_ends() {
    let plain = "<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>";
    let bytes = protected_docx("<w:p/>", plain);
    let mut e = engine(vec![open(bytes), stop(None)]);
    assert_eq!(mode_of(&mut e), None);
}

/// The history of a document that takes tracked changes only stays, and no
/// step of it is protected again.
#[test]
fn undo_does_not_bring_a_protection_back() {
    let edits = [type_text("one "), type_text("two ")];
    let mut e = engine(vec![open(locked("trackedChanges"))]);
    for edit in edits {
        apply(&mut e, edit);
    }
    apply(&mut e, stop(Some(PASSWORD)));
    for step in [Command::Undo, Command::Undo, Command::Redo] {
        apply(&mut e, step);
        assert_eq!(mode_of(&mut e), None);
        assert!(!settings_xml(&mut e).contains("documentProtection"));
    }
}

/// `proven` is the journal's word, and nobody else's.
#[test]
fn a_command_cannot_say_that_the_password_was_right() {
    let mut e = engine(vec![open(locked("readOnly"))]);
    let claim = Command::StopProtection {
        password: None,
        proven: true,
    };
    let evt = apply(&mut e, claim.clone());
    assert_eq!(kind_of(&evt), Some(ErrorKind::WrongPassword));
    /* Nor after a recovery. */
    let mut e = recover(vec![open(locked("readOnly"))]);
    let evt = apply(&mut e, claim);
    assert_eq!(kind_of(&evt), Some(ErrorKind::WrongPassword));
}

/// What the journal keeps brings the session back and holds no password.
#[test]
fn a_recovery_knows_whether_the_document_is_protected() {
    let mut e = engine(vec![open(locked("readOnly"))]);
    let mut journal = vec![open(locked("readOnly"))];
    let mut run = |e: &mut Engine, cmd: Command| {
        let evt = apply(e, cmd.clone());
        let entry = e.journal_entry_for(&cmd, kind_of(&evt).is_none());
        let row = serde_json::to_string(&entry).expect("a row");
        assert!(!row.contains(PASSWORD) && !row.contains("wrong"), "{row}");
        journal.push(entry);
        recover(journal.clone())
    };
    let mut back = run(&mut e, stop(Some("wrong")));
    assert_eq!(mode_of(&mut back), Some(ProtectionMode::ReadOnly));
    let mut back = run(&mut e, stop(Some(PASSWORD)));
    assert_eq!(mode_of(&mut back), None);
    let mut back = run(&mut e, type_text("typed "));
    assert!(text(&back).contains("typed"));
    assert_eq!(mode_of(&mut back), None);

    /* Protected again: with the hash of the file, so the password still ends
    it after the crash. */
    let mut back = run(&mut e, protect(ProtectionMode::Forms));
    assert_eq!(mode_of(&mut back), Some(ProtectionMode::Forms));
    assert_eq!(settings_xml(&mut back), settings_xml(&mut e));
    let evt = apply(&mut back, stop(None));
    assert_eq!(kind_of(&evt), Some(ErrorKind::WrongPassword));
    apply(&mut back, stop(Some(PASSWORD)));
    assert_eq!(mode_of(&mut back), None);
}

/// Issue #1426 — nor does the file bring back a protection that was ended
/// before the snapshot: what was typed behind it would be refused, and lost.
#[test]
fn an_ended_protection_stays_ended_behind_a_snapshot() {
    let start = vec![open(locked("readOnly")), stop(Some(PASSWORD))];
    let mut e = engine(start);
    apply(&mut e, type_text("one "));
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut back = recover_from(snapshot, vec![type_text("two ")]);
    let typed = text(&back);
    assert!(typed.contains("one") && typed.contains("two"), "{typed}");
    assert_eq!(mode_of(&mut back), None);
    apply(&mut back, Command::Undo);
    assert_eq!(mode_of(&mut back), None);
    assert!(!settings_xml(&mut back).contains("documentProtection"));
}

#[test]
fn a_document_is_protected_here() {
    let modes = [
        (ProtectionMode::ReadOnly, "readOnly"),
        (ProtectionMode::Comments, "comments"),
        (ProtectionMode::TrackedChanges, "trackedChanges"),
        (ProtectionMode::Forms, "forms"),
    ];
    for (mode, word) in modes {
        let mut e = engine(vec![type_text("written "), protect(mode)]);
        assert_eq!(mode_of(&mut e), Some(mode));
        assert_eq!(e.tracking_changes, mode == ProtectionMode::TrackedChanges);
        assert!(!e.undo.can_undo(), "Undo would change it");
        apply(&mut e, Command::Undo);
        assert!(text(&e).contains("written"));
        let xml = settings_xml(&mut e);
        let element = format!(
            "<w:documentProtection w:edit=\"{word}\" w:enforcement=\"1\" \
             w:cryptProviderType=\"rsaAES\" w:cryptAlgorithmClass=\"hash\" \
             w:cryptAlgorithmType=\"typeAny\" w:cryptAlgorithmSid=\"14\" \
             w:cryptSpinCount=\"10\" w:hash=\"{HASH}\" w:salt=\"{SALT}\"/>"
        );
        assert!(xml.contains(&element), "{xml}");
        /* It is protected: neither another protection nor text. */
        let evt = apply(&mut e, protect(ProtectionMode::Comments));
        assert_eq!(kind_of(&evt), Some(ErrorKind::Protected));
        let evt = apply(&mut e, stop(Some(PASSWORD)));
        assert_eq!(kind_of(&evt), None);
        assert!(!settings_xml(&mut e).contains("documentProtection"));
    }
}

/// Without a password anybody ends it, and the file says no more than that.
#[test]
fn a_password_is_not_asked_for() {
    let cmd = Command::ProtectDocument {
        mode: ProtectionMode::ReadOnly,
        password: None,
        seal: None,
        withheld: false,
    };
    let mut e = engine(vec![cmd]);
    let xml = settings_xml(&mut e);
    let element = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    assert!(xml.contains(element), "{xml}");
    apply(&mut e, stop(None));
    assert_eq!(mode_of(&mut e), None);
}

#[test]
fn what_no_password_can_be_made_of_changes_nothing() {
    let long = "x".repeat(Password::MAX_UNITS + 1);
    let short = ProtectionSeal {
        hash: vec![1; 20],
        ..seal()
    };
    let endless = ProtectionSeal {
        rounds: u32::MAX,
        ..seal()
    };
    let cases = [
        (Some(long.as_str()), None, false, ErrorKind::OutOfRange),
        (None, Some(short), false, ErrorKind::InvalidArgument),
        (None, Some(endless), false, ErrorKind::InvalidArgument),
        (None, None, true, ErrorKind::InvalidArgument),
    ];
    for (password, seal, withheld, kind) in cases {
        let mut e = engine(vec![type_text("written ")]);
        let evt = apply(
            &mut e,
            Command::ProtectDocument {
                mode: ProtectionMode::ReadOnly,
                password: password.map(Password::from),
                seal,
                withheld,
            },
        );
        assert_eq!(kind_of(&evt), Some(kind));
        assert_eq!(mode_of(&mut e), None);
        assert!(e.undo.can_undo());
    }
}

/// A double click on the margin puts an empty header into a page that has
/// none: not into a document that takes no changes.
#[test]
fn a_protected_document_gets_no_empty_header() {
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: Some(bridge::HeaderFooterSlot {
            section_block: 0,
            role: bridge::BridgeHfRole::Default,
        }),
    };
    let modes = [
        ProtectionMode::ReadOnly,
        ProtectionMode::Comments,
        ProtectionMode::Forms,
        ProtectionMode::TrackedChanges,
    ];
    for mode in modes {
        let takes_it = mode == ProtectionMode::TrackedChanges;
        let mut e = engine(vec![protect(mode)]);
        let evt = apply(&mut e, enter.clone());
        let refused = (!takes_it).then_some(ErrorKind::Protected);
        assert_eq!(kind_of(&evt), refused, "{mode:?}");
        assert_eq!(e.undo.can_undo(), takes_it, "{mode:?}");
        /* One that is there is open to read. */
        let mut e = engine(vec![
            enter.clone(),
            Command::ExitHeaderFooter,
            protect(mode),
        ]);
        let evt = apply(&mut e, enter.clone());
        assert_eq!(kind_of(&evt), None, "{mode:?}");
        assert!(!matches!(e.active_story, StoryTarget::Body), "{mode:?}");
    }
}
