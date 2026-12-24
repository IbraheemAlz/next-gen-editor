//! The crash-recovery snapshot of every fixture document, held against
//! `rmp-serde`: the engine's own codec (`engine::msgpack`) writes its bytes
//! and reads them back as the same document.

use engine::DocumentTree;
use engine::snapshot::{self, HEADER_LEN};
use std::path::Path;

/// On a big stack: both codecs recurse, unoptimized here, and one fixture
/// nests its tables as deep as a document may.
#[test]
fn every_fixture_document_is_kept_byte_for_byte() {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(compare_every_fixture)
        .expect("a thread")
        .join()
        .expect("the same bytes");
}

fn compare_every_fixture() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("fixtures") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|e| e != "docx") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read");
        let Ok(archive) = format_docx::read_docx(&bytes) else {
            continue;
        };
        let kept = snapshot::encode(&archive.document).expect("encodes");
        let theirs = rmp_serde::to_vec_named(&archive.document).expect("encodes");
        assert_eq!(kept[HEADER_LEN..], theirs[..], "{path:?}");
        let back = snapshot::decode::<DocumentTree>(&kept).expect("decodes");
        let again = snapshot::encode(&back.payload).expect("encodes");
        assert_eq!(kept, again, "{path:?}");
        let theirs: DocumentTree = rmp_serde::from_slice(&kept[HEADER_LEN..]).expect("decodes");
        assert_eq!(
            snapshot::encode(&theirs).expect("encodes"),
            kept,
            "{path:?}"
        );
        seen += 1;
    }
    assert!(seen > 50, "{seen}");
}
