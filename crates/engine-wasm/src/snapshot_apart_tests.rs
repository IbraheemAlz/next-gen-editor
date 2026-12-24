//! Issue #1150 - what the snapshot of a document with pictures weighs, and that
//! the document and every undo step have them again after a crash.

use super::*;
use crate::picture_command_tests::{send, text_doc};
use crate::tests::test_engine_with_doc;
use bridge::{Command, Event, ImageBlob, ImageFit};

const MIB: usize = 1 << 20;

const BESIDE: Detach = Detach {
    package: true,
    parts: true,
};

/// Puts a picture file of `size` bytes in; `tint` makes it one of its own.
fn put_in(e: &mut Engine, tint: u8, size: usize) {
    let mut bytes = format_pdf::test_images::png_rgba(10, 10, &[tint; 400]);
    bytes.resize(size, tint);
    let image = ImageBlob {
        bytes,
        mime: "image/png".into(),
        width: 10,
        height: 10,
    };
    let cmd = Command::InsertImage {
        at: None,
        image,
        fit: ImageFit::FitWidth,
        more: Vec::new(),
        pasted: false,
    };
    must(e, cmd);
}

fn must(e: &mut Engine, cmd: Command) -> Event {
    let answer = send(e, cmd);
    assert!(!matches!(answer, Event::Error { .. }), "{answer:?}");
    answer
}

fn edit(e: &mut Engine, steps: usize) {
    for _ in 0..steps {
        must(e, Command::SplitParagraph { at: None });
    }
}

fn file_of(e: &mut Engine) -> Vec<u8> {
    match must(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// An engine that opened a file with a picture of 1 MiB and got another one.
fn opened() -> Engine {
    let mut e = test_engine_with_doc(text_doc());
    put_in(&mut e, 10, MIB);
    let bytes = file_of(&mut e);
    must(&mut e, Command::LoadDocx { bytes });
    assert!(e.undo.current().source_package.is_some());
    put_in(&mut e, 20, MIB);
    edit(&mut e, 5);
    e
}

/// Every undo step a snapshot carries has the pictures `live` has there.
fn same_pictures(live: &Engine, again: &Engine) {
    let (a, b) = (live.capture_session(), again.capture_session());
    assert_eq!(a.undo_cursor, b.undo_cursor);
    assert_eq!(a.doc_history.len(), b.doc_history.len());
    for (i, (a, b)) in a.doc_history.iter().zip(&b.doc_history).enumerate() {
        assert_eq!(a.media.len(), b.media.len(), "step {i}");
        for (key, blob) in a.media.iter() {
            assert!(b.media[key].data == blob.data, "{key} in step {i}");
        }
    }
}

#[test]
fn a_picture_is_in_a_snapshot_once_and_in_every_undo_step_afterwards() {
    let mut e = test_engine_with_doc(text_doc());
    put_in(&mut e, 10, MIB);
    edit(&mut e, 9);
    assert!(e.capture_session().doc_history.len() > 8);
    let bytes = e.snapshot_bytes().expect("a snapshot");
    assert!(bytes.len() < MIB * 3 / 2, "{} bytes", bytes.len());

    let mut again = test_engine_with_doc(DocumentTree::default());
    let (_, report) = again
        .restore_from_bytes_reporting(&bytes, None)
        .expect("restores");
    assert!(!report.package_lost);
    same_pictures(&e, &again);
    /* One picture in memory, not nine. */
    let steps = again.capture_session().doc_history;
    let at = |d: &DocumentTree| d.media.values().next().map(|blob| blob.data.address());
    assert!(at(&steps[0]).is_some());
    assert!(steps.iter().all(|d| at(d) == at(&steps[0])));
}

#[test]
fn a_photo_is_handed_out_once_and_a_recovery_has_it_again() {
    let mut e = opened();
    /* The worker's round: one part at a time, until nothing is missing. */
    let mut stored = Parts::new();
    while let Some((name, bytes)) = e.next_part(&stored.keys().cloned().collect::<Vec<_>>()) {
        assert!(stored.insert(name, bytes).is_none());
    }
    let first = e.snapshot_apart(BESIDE, None).expect("a snapshot");
    let package = first.package.expect("not stored yet");
    assert!(first.parts.iter().eq(stored.keys()), "{:?}", first.parts);
    assert_eq!(first.parts.len(), 2, "the file's picture is one, not two");
    assert!(first.bytes.len() + package.len() < 100_000);

    let mut again = test_engine_with_doc(DocumentTree::default());
    for (name, bytes) in &stored {
        again.hand_over_part(name.clone(), bytes.to_vec());
    }
    let (_, report) = again
        .restore_from_bytes_reporting(&first.bytes, Some(&package))
        .expect("restores");
    assert!(!report.package_lost);
    same_pictures(&e, &again);
    assert!(file_of(&mut again) == file_of(&mut e), "the same file");

    /* Neither writes again what is stored: the next snapshot names it. */
    for e in [&mut e, &mut again] {
        assert!(e.next_part(&first.parts).is_none());
        edit(e, 1);
        let next = e
            .snapshot_apart(BESIDE, first.package_hash.as_deref())
            .expect("a snapshot");
        assert_eq!(next.package_hash, first.package_hash);
        assert!(next.package.is_none());
        assert_eq!(next.parts, first.parts);
    }
}

/// The snapshot has the text and the frames; what is missing is said, and the
/// file that is saved opens.
#[test]
fn a_photo_that_is_gone_is_said_and_costs_nothing_else() {
    let e = opened();
    let text = e.undo.current().to_plain_text();
    let snapshot = e.snapshot_apart(BESIDE, None).expect("a snapshot");
    let mut again = test_engine_with_doc(DocumentTree::default());
    let (name, bytes) = e.next_part(&[]).expect("a picture");
    again.hand_over_part(name, bytes.to_vec());
    let (_, report) = again
        .restore_from_bytes_reporting(&snapshot.bytes, snapshot.package.as_deref())
        .expect("restores");
    assert!(report.package_lost);
    assert_eq!(again.undo.current().to_plain_text(), text);
    assert_eq!(again.undo.current().media.len(), 1);
    let saved = format_docx::read_docx(&file_of(&mut again)).expect("opens");
    assert_eq!(saved.document.media.len(), 1);
}

/// What the builds before version 7 stored: the pictures in every undo step, the package
/// with references to those of the current one.
#[test]
fn a_snapshot_of_the_build_before_still_restores() {
    let mut e = opened();
    let mut state = e.capture_session();
    let now = e.undo.current();
    let package = now.source_package.as_ref().expect("a package");
    state.source_package = Some(Arc::new(package.deduplicated_against(&now.media)));
    let mut bytes = engine::snapshot::encode(&state).expect("encodes");
    assert!(bytes.len() > 5 * MIB);

    for before in [5, 6] {
        bytes[4] = before;
        let mut again = test_engine_with_doc(DocumentTree::default());
        let (version, report) = again
            .restore_from_bytes_reporting(&bytes, None)
            .expect("restores");
        assert_eq!(version, before);
        assert!(!report.package_lost);
        same_pictures(&e, &again);
        assert!(file_of(&mut again) == file_of(&mut e), "the same file");
        /* The first one it writes itself is small. */
        let small = again.snapshot_bytes().expect("a snapshot");
        assert!(small.len() < 5 * MIB / 2, "{} bytes", small.len());
    }
}

/// Issue #410 - an opened file's picture is in memory once.
#[test]
fn the_package_and_the_document_share_a_picture() {
    let e = opened();
    let now = e.undo.current();
    let package = now.source_package.as_ref().expect("a package");
    let in_package: Vec<usize> = package.large_parts().map(SharedBytes::address).collect();
    let in_document = now.media.values().map(|blob| blob.data.address());
    assert_eq!(in_document.filter(|at| in_package.contains(at)).count(), 1);
}
