//! Issue #1081 — a reviewed Word 97-2003 `.doc` opens with its tracked
//! changes: listed with who made them, decided one by one or all at once in one
//! undo step, and kept by a save as `.docx`.

use super::*;
use format_doc::test_builder::{build, changes};

fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    assert_eq!(e.check_invariants_for_fuzzing(), Ok(()), "after {name}");
    evt
}

/// `bytes` in an engine of its own, and what the open warned of.
fn opened(bytes: Vec<u8>) -> (Engine, Vec<String>) {
    let mut e = Engine::new_headless(DocumentTree::from_text("previous"));
    let evt = run(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("reviewed.doc".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    let Event::DocumentLoaded { warnings, .. } = evt else {
        panic!("{evt:?}");
    };
    (e, warnings.into_iter().map(|w| w.detail).collect())
}

fn reviewed() -> Engine {
    opened(build(&changes::reviewed_sample())).0
}

/// What the review pane is told of each change.
fn listed(e: &Engine) -> Vec<(String, String, bool)> {
    let rows = revision_rows(e.undo.current());
    let one = |r: RevisionOut| (r.kind.to_string(), r.author, r.date.is_empty());
    rows.into_iter().map(one).collect()
}

#[test]
fn a_reviewed_doc_lists_its_changes_and_who_made_them() {
    let (e, warnings) = opened(build(&changes::reviewed_sample()));
    /* The former look of a table cannot be shown; everything else is there. */
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("tracked changes of a table's formatting"));
    let rows = listed(&e);
    let count = |kind: &str| rows.iter().filter(|r| r.0 == kind).count();
    /* Two of the text, one paragraph, one cell's text, mark and row each, one
    in the header. */
    assert_eq!((count("insert"), count("delete")), (7, 7), "{rows:?}");
    assert_eq!(count("format"), 3, "text, paragraph and page: {rows:?}");
    for (kind, author, undated) in &rows {
        assert!(["First", "Zweiter"].contains(&author.as_str()), "{kind}");
        assert!(!undated, "{kind}");
    }
}

#[test]
fn all_changes_are_taken_or_refused_in_one_undo_step() {
    for (command, text) in [
        (
            Command::AcceptAllRevisions,
            "It ends in June\ninserted\nChapter\nbold now\nstays\ncomes\nend",
        ),
        (
            Command::RejectAllRevisions,
            "It ends in May\ndeleted\nChapter\nbold now\nstays\ngoes\nend",
        ),
    ] {
        let mut e = reviewed();
        let (before, depth) = (listed(&e), e.undo_depth());
        run(&mut e, command);
        assert_eq!(e.undo.current().to_plain_text(), text);
        assert_eq!(listed(&e), []);
        assert_eq!(e.undo_depth(), depth + 1);
        run(&mut e, Command::Undo);
        assert_eq!(listed(&e), before);
    }
}

#[test]
fn a_save_as_docx_keeps_every_change() {
    let mut e = reviewed();
    let saved = Command::SaveDocument {
        format: DocFormat::Docx,
    };
    let Event::DocumentSaved { bytes, .. } = run(&mut e, saved) else {
        panic!("the save answers DocumentSaved");
    };
    let (again, warnings) = opened(bytes);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(listed(&again), listed(&e));
}

#[test]
fn a_crash_loses_no_change() {
    let e = reviewed();
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut back = Engine::new_headless(DocumentTree::from_text(""));
    assert_eq!(
        back.restore_for_fuzzing(&snapshot, None).map(|r| r.1),
        Ok(false)
    );
    assert_eq!(listed(&back), listed(&e));
}
