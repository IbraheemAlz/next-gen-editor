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

/// Issue #860: the update to a build that knows the page colour, with a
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

/// Issue #1215: a build without a command for hyphenation knew the switch of
/// the file only, and one older still not even that: the recovery takes it
/// from the file, or the next save would drop it.
#[test]
fn a_session_of_an_older_build_hyphenates_as_its_file_says() {
    let docx = format_docx::test_fixtures::hyphenation_docx(true);
    let doc = format_docx::read_docx(&docx).expect("read").document;
    let old = format_2(&test_engine_with_doc(doc), |s| s.auto_hyphenation = false);

    let mut e = test_engine_with_doc(DocumentTree::from_text(""));
    assert_eq!(e.restore_from_bytes(&old), Ok(2));
    assert!(e.undo.current().settings.auto_hyphenation);
    let saved = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&saved).expect("reopen").document;
    assert!(back.settings.auto_hyphenation);
}

/// Issue #999: the format the Format Painter carries is one more way into
/// the document: a damaged snapshot's is held to the same bounds.
#[test]
fn a_damaged_copied_format_is_repaired() {
    let mut huge = DocumentTree::from_text("word");
    let style = SpanStyle {
        font_size: Some(1e9),
        ..Default::default()
    };
    huge.blocks[0]
        .as_paragraph_mut()
        .expect("a paragraph")
        .spans = vec![engine::StyleRun {
        start: 0,
        end: 4,
        style,
    }];
    let word = engine::RangeTarget {
        path: engine::BlockPath::top(0),
        lo: 0,
        hi: 4,
        mark: false,
    };
    let mut live = test_engine_with_doc(DocumentTree::from_text(""));
    live.copied_format = huge.copy_formatting(&[word], &SpanStyle::default());
    assert!(live.copied_format.is_some());
    let bytes = live.snapshot_bytes().expect("snapshot");

    let mut e = test_engine_with_doc(DocumentTree::from_text(""));
    let (_, report) = e
        .restore_from_bytes_reporting(&bytes, None)
        .expect("restore");
    assert!(report.bounds_repaired > 0);
    let mut restored = e.copied_format.expect("kept");
    assert_eq!(restored.repair_bounds(), 0);
}
