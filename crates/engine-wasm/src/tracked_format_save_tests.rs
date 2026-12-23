//! Issue #381 — a formatting change made with review mode on survives a
//! save: toggle review on, bold a word, `SaveDocx`, reopen — the reopened
//! document lists ONE formatting revision, Accept keeps the bold and
//! Reject restores the plain word (each saved again without a record).
//! Issue #382 — an opened `<w:pPrChange>` is listed and resolved, by id or
//! all at once. Issue #372 — a formatted paragraph MARK records, saves and
//! resolves its own change the same way.
//! End to end through real `Command`s on the headless `fuzz-native`
//! engine, with `Engine::check_invariants_for_fuzzing` after every command.

use super::*;

fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    if let Err(why) = e.check_invariants_for_fuzzing() {
        panic!("after {name}: {why}");
    }
    evt
}

fn select(e: &mut Engine, a: u32, b: u32) {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, a),
                end: bpos_top(0, b),
            },
            caret: bpos_top(0, b),
        },
    );
}

fn toggle_bold(e: &mut Engine) {
    run(
        e,
        Command::ToggleFormatting {
            attr: bridge::FormattingToggle::Bold,
            underline_style: None,
        },
    );
}

fn save(e: &mut Engine) -> Vec<u8> {
    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("SaveDocx did not answer DocumentSaved");
    };
    bytes
}

fn reopen(bytes: Vec<u8>) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text("seed"));
    let evt = e.apply_sync(Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn bold_at(e: &Engine, offset: u32) -> bool {
    e.undo
        .current()
        .nth_paragraph(0)
        .expect("paragraph")
        .style_at(offset)
        .bold
        == Some(true)
}

/// "Hello brave world" with "brave" bolded in review mode, saved.
fn tracked_bold_saved() -> Vec<u8> {
    let mut e = Engine::new_headless(DocumentTree::from_text("Hello brave world"));
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 6, 11);
    toggle_bold(&mut e);
    let rows = revision_rows(e.undo.current());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].kind, rows[0].start, rows[0].end),
        ("format", 6, 11)
    );
    save(&mut e)
}

#[test]
fn a_tracked_bold_reopens_as_one_formatting_revision() {
    let mut e = reopen(tracked_bold_saved());
    let rows = revision_rows(e.undo.current());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (
            rows[0].kind,
            rows[0].start,
            rows[0].end,
            rows[0].author.as_str()
        ),
        ("format", 6, 11, "You")
    );
    assert!(bold_at(&e, 6) && !bold_at(&e, 0));
    /* A second save of the reopened file keeps the one record. */
    let again = reopen(save(&mut e));
    assert_eq!(revision_rows(again.undo.current()).len(), 1);
}

#[test]
fn accept_after_reopen_keeps_the_bold_and_drops_the_record() {
    let mut e = reopen(tracked_bold_saved());
    let id = revision_rows(e.undo.current())[0].revision_id;
    run(
        &mut e,
        Command::AcceptRevision {
            block: 0,
            start: 0,
            end: 0,
            revision_id: Some(id),
        },
    );
    assert!(!e.undo.current().has_revisions());
    assert!(bold_at(&e, 6));
    let saved = reopen(save(&mut e));
    assert!(!saved.undo.current().has_revisions());
    assert!(bold_at(&saved, 6));
}

#[test]
fn reject_after_reopen_restores_the_plain_word() {
    let mut e = reopen(tracked_bold_saved());
    let id = revision_rows(e.undo.current())[0].revision_id;
    run(
        &mut e,
        Command::RejectRevision {
            block: 0,
            start: 0,
            end: 0,
            revision_id: Some(id),
        },
    );
    assert!(!e.undo.current().has_revisions());
    assert!(!bold_at(&e, 6));
    let saved = reopen(save(&mut e));
    assert!(!saved.undo.current().has_revisions());
    assert!(!bold_at(&saved, 6));
    assert_eq!(
        saved.undo.current().nth_paragraph(0).unwrap().text,
        "Hello brave world"
    );
}

#[test]
fn bold_then_unbold_in_review_mode_leaves_no_revision() {
    let mut e = Engine::new_headless(DocumentTree::from_text("Hello brave world"));
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 6, 11);
    toggle_bold(&mut e);
    toggle_bold(&mut e);
    assert!(
        revision_rows(e.undo.current()).is_empty(),
        "{:?}",
        revision_rows(e.undo.current())
    );
    let saved = reopen(save(&mut e));
    assert!(!saved.undo.current().has_revisions());
}

/// Issue #382 — an opened `<w:pPrChange>` is listed (one `format` row with
/// `para_props`), and Reject / Accept by its `revision_id` restore / keep
/// the alignment; the saved file reopens with no change left.
#[test]
fn a_paragraph_property_change_lists_and_resolves_by_id() {
    for accept in [false, true] {
        let mut e = reopen(format_docx::test_fixtures::tracked_paragraph_change_docx());
        let rows = revision_rows(e.undo.current());
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].para_props, "{rows:?}");
        assert_eq!(
            (
                rows[0].kind,
                rows[0].start,
                rows[0].end,
                rows[0].author.as_str()
            ),
            ("format", 0, 7, "Ann")
        );
        let id = rows[0].revision_id;
        let cmd = if accept {
            Command::AcceptRevision {
                block: 0,
                start: 0,
                end: 0,
                revision_id: Some(id),
            }
        } else {
            Command::RejectRevision {
                block: 0,
                start: 0,
                end: 0,
                revision_id: Some(id),
            }
        };
        run(&mut e, cmd);
        let want = if accept {
            engine::Alignment::Center
        } else {
            engine::Alignment::End
        };
        let p = e.undo.current().nth_paragraph(0).unwrap().clone();
        assert_eq!(p.props.alignment, Some(want), "accept={accept}");
        assert!(!e.undo.current().has_revisions());
        let saved = reopen(save(&mut e));
        let p = saved.undo.current().nth_paragraph(0).unwrap().clone();
        assert_eq!(p.props.alignment, Some(want), "accept={accept}");
        assert!(!saved.undo.current().has_revisions());
    }
}

/// Issue #382 — Accept all / Reject all resolve it too (one undo step).
#[test]
fn accept_all_and_reject_all_resolve_a_paragraph_property_change() {
    for (cmd, want) in [
        (Command::AcceptAllRevisions, engine::Alignment::Center),
        (Command::RejectAllRevisions, engine::Alignment::End),
    ] {
        let mut e = reopen(format_docx::test_fixtures::tracked_paragraph_change_docx());
        let depth = e.undo.depth();
        run(&mut e, cmd);
        assert_eq!(e.undo.depth(), depth + 1);
        assert!(revision_rows(e.undo.current()).is_empty());
        let p = e.undo.current().nth_paragraph(0).unwrap().clone();
        assert_eq!(p.props.alignment, Some(want));
    }
}

/// The package's `word/document.xml`, after the well-formed check.
fn document_xml(bytes: &[u8]) -> String {
    use std::io::Read;
    format_docx::check_part_xml_well_formed(bytes, "word/document.xml").expect("well-formed");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .expect("main part")
        .read_to_string(&mut xml)
        .expect("utf-8");
    xml
}

fn mark_bold(e: &Engine, block: u32) -> bool {
    e.undo
        .current()
        .nth_paragraph(block)
        .and_then(|p| p.mark_style.as_deref())
        .and_then(|m| m.bold)
        == Some(true)
}

/// Issue #372 — Select All + Ctrl+B with review mode on formats every
/// paragraph MARK too (#489) and each mark records its change: a `format`
/// row with `mark`, saved as the mark's `<w:rPrChange>`, listed again
/// after a reopen; Reject (by id, then all) gives the marks their
/// formatting back and the saved file holds no record.
#[test]
fn select_all_in_review_mode_records_the_marks_and_they_survive_a_save() {
    let mut e = Engine::new_headless(DocumentTree::from_paragraphs([
        "one".to_owned(),
        "two".to_owned(),
    ]));
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    run(&mut e, Command::SelectAll);
    toggle_bold(&mut e);
    let marks = |e: &Engine| -> Vec<(u32, &'static str, u32)> {
        revision_rows(e.undo.current())
            .into_iter()
            .filter(|r| r.mark)
            .map(|r| (r.block, r.kind, r.start))
            .collect()
    };
    assert_eq!(marks(&e), vec![(0, "format", 3), (1, "format", 3)]);
    assert!(mark_bold(&e, 0) && mark_bold(&e, 1));
    let bytes = save(&mut e);
    let xml = document_xml(&bytes);
    assert_eq!(xml.matches("<w:rPrChange ").count(), 4, "{xml}");

    let mut e = reopen(bytes);
    assert_eq!(marks(&e), vec![(0, "format", 3), (1, "format", 3)]);
    assert!(mark_bold(&e, 0) && mark_bold(&e, 1));
    let first = revision_rows(e.undo.current())
        .into_iter()
        .find(|r| r.mark && r.block == 0)
        .expect("mark row")
        .revision_id;
    run(
        &mut e,
        Command::RejectRevision {
            block: 0,
            start: 0,
            end: 0,
            revision_id: Some(first),
        },
    );
    assert!(!mark_bold(&e, 0) && mark_bold(&e, 1));
    assert_eq!(marks(&e), vec![(1, "format", 3)]);
    run(&mut e, Command::RejectAllRevisions);
    assert!(!e.undo.current().has_revisions());
    assert!(!mark_bold(&e, 0) && !mark_bold(&e, 1));
    assert!(!bold_at(&e, 0));
    let bytes = save(&mut e);
    assert!(!document_xml(&bytes).contains("rPrChange"));
    let saved = reopen(bytes);
    assert!(!saved.undo.current().has_revisions());
    assert!(!mark_bold(&saved, 0) && !mark_bold(&saved, 1));
}
