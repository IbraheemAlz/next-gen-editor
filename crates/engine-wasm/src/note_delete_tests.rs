//! Issue #1117 — a deleted footnote or endnote is gone from the saved file:
//! its words, its picture and everything that speaks of them, whichever way it
//! was deleted. Undo brings it back whole. What a save makes of the parts of a
//! package: `format-docx`, `writer_note_tests`; the real-UI twin:
//! `note-delete.spec.ts`.

use super::cell_note_tests::{caret_at, in_cell, insert, ok, typed};
use super::story_tab_tests::engine_with;
use super::*;
use bridge::PathStep;
use engine::NoteKind;
use std::collections::BTreeMap;

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];
const MARK: u32 = '\u{FFFC}'.len_utf8() as u32;

/// The saved file, part by part.
fn saved(e: &mut Engine) -> BTreeMap<String, Vec<u8>> {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("a saved file");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("a package");
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).expect("a part");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut part, &mut bytes).expect("its bytes");
        out.insert(part.name().to_owned(), bytes);
    }
    out
}

/// The parts of the saved file in which `words` stand.
fn holding(e: &mut Engine, words: &str) -> Vec<String> {
    let says = |bytes: &[u8]| bytes.windows(words.len()).any(|w| w == words.as_bytes());
    let parts = saved(e).into_iter().filter(|(_, bytes)| says(bytes));
    parts.map(|(name, _)| name).collect()
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let (range, caret) = (
        BridgeLogicalRange {
            start,
            end: end.clone(),
        },
        end,
    );
    ok(e, Command::SetSelection { range, caret });
}

fn delete(e: &mut Engine, forward: bool) {
    let by_word = false;
    ok(e, Command::DeleteAtCaret { forward, by_word });
}

fn track(e: &mut Engine, enabled: bool) {
    ok(e, Command::ToggleTrackChanges { enabled });
}

/// The last cell of the table behind the text.
const CELL: [(u32, u32, u32); 1] = [(1, 1, 1)];

/// "word" with the note "Kept", and a table whose last cell holds "cell" with
/// the note "Secret"; the caret stands behind that mark.
fn with_notes(kind: NoteKind) -> Engine {
    let mut e = engine_with(DocumentTree::from_text("word\nafter"));
    let at = BridgeBlockPath {
        steps: vec![PathStep::Block { idx: 1 }],
    };
    let (rows, cols) = (2, 2);
    ok(&mut e, Command::InsertTable { at, rows, cols });
    caret_at(&mut e, &bpos_top(0, 4));
    insert(&mut e, kind, "Kept");
    caret_at(&mut e, &in_cell(&CELL, 0));
    typed(&mut e, "cell");
    insert(&mut e, kind, "Secret");
    e
}

type Way = (&'static str, fn(&mut Engine));

/// Every way a mark leaves the text: the two keys, cut, typing over it, its
/// row, and in review mode the accepted deletion.
fn ways() -> Vec<Way> {
    vec![
        ("Backspace", |e| delete(e, false)),
        ("Delete", |e| {
            caret_at(e, &in_cell(&CELL, 4));
            delete(e, true);
        }),
        ("cut", |e| {
            select(e, in_cell(&CELL, 4), in_cell(&CELL, 4 + MARK));
            ok(
                e,
                Command::GetSelectionAsClipboard {
                    include_docx: Some(true),
                },
            );
            delete(e, true);
        }),
        ("typing over it", |e| {
            select(e, in_cell(&CELL, 2), in_cell(&CELL, 4 + MARK));
            typed(e, "x");
        }),
        ("the row", |e| {
            let table_path = BridgeBlockPath {
                steps: vec![PathStep::Block { idx: 1 }],
            };
            let row = 1;
            ok(e, Command::DeleteRow { table_path, row });
        }),
        ("an accepted deletion", |e| {
            track(e, true);
            delete(e, false);
            track(e, false);
            /* Struck text still refers to its note. */
            assert_eq!(holding(e, "Secret").len(), 1);
            ok(e, Command::AcceptAllRevisions);
        }),
    ]
}

#[test]
fn a_deleted_note_is_not_in_the_saved_file() {
    for kind in KINDS {
        for (way, delete_it) in ways() {
            let mut e = with_notes(kind);
            let part = holding(&mut e, "Secret");
            assert_eq!(part.len(), 1, "{part:?}");
            let before = saved(&mut e);
            let depth = e.undo.depth();
            delete_it(&mut e);
            let steps = e.undo.depth() - depth;
            assert_eq!(holding(&mut e, "Secret"), [""; 0], "{way}");
            assert_eq!(holding(&mut e, "Kept"), part, "{way}");
            let left = saved(&mut e);
            assert!(left.keys().eq(before.keys()), "{way}: {:?}", left.keys());

            for _ in 0..steps {
                ok(&mut e, Command::Undo);
            }
            assert_eq!(saved(&mut e), before, "{way} taken back");
            for _ in 0..steps {
                ok(&mut e, Command::Redo);
            }
            assert_eq!(saved(&mut e), left, "{way} made again");
        }
    }
}

/// A note put in with review mode on and rejected was never there.
#[test]
fn a_rejected_note_is_not_in_the_saved_file() {
    for kind in KINDS {
        let mut e = engine_with(DocumentTree::from_text("word"));
        let before = saved(&mut e);
        track(&mut e, true);
        caret_at(&mut e, &bpos_top(0, 4));
        insert(&mut e, kind, "Secret");
        assert_eq!(holding(&mut e, "Secret").len(), 1);
        ok(&mut e, Command::RejectAllRevisions);
        track(&mut e, false);
        assert_eq!(holding(&mut e, "Secret"), [""; 0]);
        assert!(saved(&mut e).keys().eq(before.keys()));
    }
}

/// A picture that only a deleted note showed: a document made here, and the
/// same one saved, opened again and only then changed. Neither is left with
/// the picture, the relationships of the notes or the type of the picture.
#[test]
fn a_deleted_note_takes_its_picture_out_of_the_file() {
    for kind in KINDS {
        let mut made = engine_with(DocumentTree::from_text("word"));
        caret_at(&mut made, &bpos_top(0, 4));
        ok(
            &mut made,
            match kind {
                NoteKind::Footnote => Command::InsertFootnote { at: None },
                NoteKind::Endnote => Command::InsertEndnote { at: None },
            },
        );
        let image = bridge::ImageBlob {
            bytes: b"\x89PNG\r\n\x1a\nSecret".to_vec(),
            mime: "image/png".to_string(),
            width: 40,
            height: 30,
        };
        let insert_picture = Command::InsertImage {
            at: None,
            image,
            fit: bridge::ImageFit::FitWidth,
            more: Vec::new(),
            pasted: false,
        };
        ok(&mut made, insert_picture);
        ok(&mut made, Command::ExitHeaderFooter);
        let Event::DocumentSaved { bytes, .. } = ok(&mut made, Command::SaveDocx) else {
            panic!("a saved file");
        };
        let opened = engine_with(format_docx::read_docx(&bytes).expect("opened").document);
        for mut e in [made, opened] {
            let of_the_note =
                |part: &String| part.contains("media/") || part.contains("notes.xml.rels");
            let before = saved(&mut e);
            assert_eq!(before.keys().filter(|p| of_the_note(p)).count(), 2);
            select(&mut e, bpos_top(0, 4), bpos_top(0, 4 + MARK));
            delete(&mut e, false);
            let left = saved(&mut e);
            assert_eq!(left.keys().filter(|p| of_the_note(p)).count(), 0);
            let types = String::from_utf8(left["[Content_Types].xml"].clone()).expect("utf-8");
            assert!(!types.contains("png"), "{types}");
            assert_eq!(holding(&mut e, "Secret"), [""; 0]);
            ok(&mut e, Command::Undo);
            assert_eq!(saved(&mut e), before, "taken back");
        }
    }
}
