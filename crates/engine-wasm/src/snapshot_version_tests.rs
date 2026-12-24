//! What a snapshot of an EARLIER build restores to (`engine::snapshot`'s
//! version history).

use super::tests::test_engine_with_doc;
use super::*;

/// `e`'s snapshot as a build of format 2 wrote it: without what `forget`
/// clears from every undo step.
fn format_2(e: &Engine, forget: impl Fn(&mut engine::DocumentSettings)) -> Vec<u8> {
    let bytes = e.snapshot_bytes().expect("snapshot");
    let mut state = engine::snapshot::decode::<EngineSnapshotV1>(&bytes)
        .expect("decode")
        .payload;
    for d in &mut state.doc_history {
        forget(&mut d.settings);
    }
    let mut bytes = engine::snapshot::encode(&state).expect("encode");
    bytes[4] = 2;
    bytes
}

/// Issue #860 — the update to a build that knows the page colour, with a
/// session of the previous build to recover: the colour shows, and the next
/// save keeps it.
#[test]
fn a_session_of_the_previous_build_keeps_its_page_colour() {
    let docx = format_docx::test_fixtures::page_marks_docx();
    let doc = format_docx::read_docx(&docx).expect("read").document;
    let live = test_engine_with_doc(doc);
    let old = format_2(&live, |s| {
        s.page_color = None;
        s.display_background = false;
    });

    let mut e = test_engine_with_doc(DocumentTree::from_text(""));
    assert_eq!(e.restore_from_bytes(&old), Ok(2));
    let cream = Some(format_docx::test_fixtures::PAGE_COLOR);
    assert_eq!(e.undo.current().settings.shown_page_color(), cream);
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reopen").document;
    assert_eq!(back.settings.shown_page_color(), cream);
}
