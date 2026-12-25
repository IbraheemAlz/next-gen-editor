//! Issue #804 — a picture inserted with review mode on (Insert → Image, a
//! pasted screenshot) is a tracked insertion of its `U+FFFC` sentinel:
//! Reject takes the picture back and leaves the text as it was, Accept keeps
//! it, and it is saved inside `<w:ins>`. Deleting a picture with review mode
//! on marks it deleted and keeps it.
//!
//! The real-UI twin is `ts/e2e/tracked-picture.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::RevisionKind::{self, Delete, Insert};

const OBJ: &str = "\u{FFFC}";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn track(e: &mut Engine, enabled: bool) {
    ok(e, Command::ToggleTrackChanges { enabled });
}

fn insert_picture(e: &mut Engine, offset: u32) {
    ok(
        e,
        Command::InsertImage {
            at: Some(bpos_top(0, offset)),
            image: bridge::ImageBlob {
                bytes: vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
                mime: "image/png".to_string(),
                width: 40,
                height: 30,
            },
            fit: bridge::ImageFit::FitWidth,
            more: Vec::new(),
            pasted: false,
        },
    );
}

fn type_text(e: &mut Engine, text: &str) {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn caret_to(e: &mut Engine, offset: u32) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(0, offset),
                end: bpos_top(0, offset),
            },
            caret: bpos_top(0, offset),
        },
    );
}

fn delete_picture(e: &mut Engine, at: u32) {
    ok(
        e,
        Command::DeleteRange {
            range: BridgeLogicalRange {
                start: bpos_top(0, at),
                end: bpos_top(0, at + OBJ.len() as u32),
            },
        },
    );
}

/// The paragraph: its text, its changes, its pictures' offsets.
pub(super) fn state(e: &Engine) -> (String, Vec<(RevisionKind, u32, u32)>, Vec<u32>) {
    let p = e.undo.current().nth_paragraph(0).expect("a paragraph");
    (
        p.text.clone(),
        p.revisions
            .iter()
            .map(|r| (r.kind, r.start, r.end))
            .collect(),
        p.inline_objects.iter().map(|o| o.at).collect(),
    )
}

fn saved(e: &mut Engine) -> (String, DocumentTree) {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("no save");
    };
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("a package");
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
    let doc = format_docx::read_docx(&bytes).expect("reopen").document;
    (xml, doc)
}

#[test]
fn an_inserted_picture_is_a_tracked_insertion() {
    let mut e = engine_with(DocumentTree::from_text("one two"));
    track(&mut e, true);
    caret_to(&mut e, 4);
    let depth = e.undo.depth();
    insert_picture(&mut e, 4);
    let with = (format!("one {OBJ}two"), vec![(Insert, 4, 7)], vec![4]);
    assert_eq!(state(&e), with);
    assert_eq!(e.undo.depth(), depth + 1);
    let rev = &e.undo.current().nth_paragraph(0).unwrap().revisions[0];
    assert_eq!(rev.author, e.review_author);

    /* Saved inside `<w:ins>`, and read back as the same change. */
    let (xml, reread) = saved(&mut e);
    let ins = xml.find("<w:ins ").expect("an insertion");
    let end = ins + xml[ins..].find("</w:ins>").expect("closed");
    let drawing = xml.find("<w:drawing").expect("the drawing");
    assert!(ins < drawing && drawing < end, "{xml}");
    let p = reread.nth_paragraph(0).unwrap();
    assert_eq!((p.revisions.len(), p.inline_objects.len()), (1, 1));

    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e), ("one two".to_string(), vec![], vec![]));
    ok(&mut e, Command::Undo);
    assert_eq!(state(&e), with);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(state(&e), (with.0.clone(), vec![], vec![4]));
}

/// With review mode off nothing is recorded, inside another reviewer's
/// insertion nothing is taken from them.
#[test]
fn a_picture_with_review_mode_off_is_plain() {
    let mut e = engine_with(DocumentTree::from_text("one two"));
    insert_picture(&mut e, 4);
    assert_eq!(state(&e), (format!("one {OBJ}two"), vec![], vec![4]));
}

/// Typing, a picture, typing: one insertion, like one stretch of typing.
#[test]
fn a_picture_joins_the_text_typed_around_it() {
    let mut e = engine_with(DocumentTree::from_text("one two"));
    track(&mut e, true);
    caret_to(&mut e, 4);
    type_text(&mut e, "ab");
    insert_picture(&mut e, 6);
    type_text(&mut e, "cd");
    assert_eq!(
        state(&e),
        (format!("one ab{OBJ}cdtwo"), vec![(Insert, 4, 11)], vec![6])
    );
    /* In the middle of the own insertion: it grows. */
    insert_picture(&mut e, 5);
    let (_, revs, pics) = state(&e);
    assert_eq!((revs, pics), (vec![(Insert, 4, 14)], vec![5, 9]));
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e), ("one two".to_string(), vec![], vec![]));
}

/// Inside deleted text the deletion parts around the picture.
#[test]
fn a_picture_inside_deleted_text_is_live() {
    let mut e = engine_with(DocumentTree::from_text("one two"));
    track(&mut e, true);
    ok(
        &mut e,
        Command::DeleteRange {
            range: BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 7),
            },
        },
    );
    insert_picture(&mut e, 3);
    let (text, mut revs, pics) = state(&e);
    revs.sort_by_key(|r| r.1);
    assert_eq!(text, format!("one{OBJ} two"));
    assert_eq!(revs, vec![(Delete, 0, 3), (Insert, 3, 6), (Delete, 6, 10)]);
    assert_eq!(pics, vec![3]);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(state(&e), (OBJ.to_string(), vec![], vec![0]));
}

/// A copied picture arrives as HTML. Pasted over a selected word it is
/// recorded where a typed character is: the word is marked deleted, the
/// picture inserted, and Reject All gives the word back.
#[test]
fn a_picture_pasted_over_a_word_is_recorded_like_typing() {
    let over_word = |cmd: Command| {
        let mut e = engine_with(DocumentTree::from_text("one two three"));
        track(&mut e, true);
        ok(
            &mut e,
            Command::SetSelection {
                range: BridgeLogicalRange {
                    start: bpos_top(0, 4),
                    end: bpos_top(0, 7),
                },
                caret: bpos_top(0, 7),
            },
        );
        ok(&mut e, cmd);
        e
    };
    let png = [b"\x89PNG\r\n\x1a\n".to_vec(), vec![7; 32]].concat();
    let mut e = over_word(Command::PasteHtml {
        html: format!(
            "<img width=\"20\" height=\"10\" src=\"data:image/png;base64,{}\">",
            engine::base64::encode(&png)
        ),
        media: Vec::new(),
    });
    /* Three bytes, as the sentinel. */
    let typed = "\u{20AC}";
    let t = over_word(Command::InsertText {
        at: None,
        text: typed.into(),
    });

    let ((text, mut revs, pics), (typed_text, mut typed_revs, _)) = (state(&e), state(&t));
    revs.sort_by_key(|r| r.1);
    typed_revs.sort_by_key(|r| r.1);
    assert_eq!(text, typed_text.replace(typed, OBJ));
    assert_eq!(revs, typed_revs);
    let kinds: Vec<_> = revs.iter().map(|r| r.0).collect();
    assert!(
        kinds.contains(&Insert) && kinds.contains(&Delete),
        "{revs:?}"
    );
    assert_eq!(pics, vec![text.find(OBJ).unwrap() as u32]);

    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e), ("one two three".to_string(), vec![], vec![]));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(state(&e), (format!("one {OBJ} three"), vec![], vec![4]));
}

/// Deleting a picture marks it; an own pending picture goes outright.
#[test]
fn a_deleted_picture_is_marked_and_kept() {
    let mut e = engine_with(DocumentTree::from_text("one two"));
    insert_picture(&mut e, 4);
    track(&mut e, true);
    delete_picture(&mut e, 4);
    let marked = (format!("one {OBJ}two"), vec![(Delete, 4, 7)], vec![4]);
    assert_eq!(state(&e), marked);
    let (xml, reread) = saved(&mut e);
    let del = xml.find("<w:del ").expect("a deletion");
    let end = del + xml[del..].find("</w:del>").expect("closed");
    let drawing = xml.find("<w:drawing").expect("the drawing");
    assert!(del < drawing && drawing < end, "{xml}");
    assert_eq!(reread.nth_paragraph(0).unwrap().inline_objects.len(), 1);
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e), (marked.0.clone(), vec![], vec![4]));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(state(&e), ("one two".to_string(), vec![], vec![]));

    let mut e = engine_with(DocumentTree::from_text("one two"));
    track(&mut e, true);
    insert_picture(&mut e, 4);
    delete_picture(&mut e, 4);
    assert_eq!(state(&e), ("one two".to_string(), vec![], vec![]));
}

/// The Backspace and Delete keys over a picture, in the header too.
#[test]
fn a_picture_in_a_header_is_marked_by_the_keys() {
    let mut e = engine_with(DocumentTree::from_text("x"));
    insert_picture(&mut e, 1);
    let part = vec![e.undo.current().blocks[0].clone()];
    let doc = e.undo.current().with_updated_header_part("rId7", part);
    let at = EnginePos {
        path: EngineBlockPath::top(0),
        offset: 0,
    };
    let role = engine::HeaderFooterRole::Default;
    e.undo
        .push(doc.set_section_hf_ref_at(at, true, role, Some("rId7")));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    track(&mut e, true);
    caret_to(&mut e, 4);
    let depth = e.undo.depth();
    ok(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(e.undo.depth(), depth + 1);
    let head = |e: &Engine| {
        let p = e.undo.current().headers["rId7"][0]
            .as_paragraph()
            .unwrap()
            .clone();
        (p.text, p.revisions.len(), p.inline_objects.len())
    };
    assert_eq!(head(&e), (format!("x{OBJ}"), 1, 1));
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(head(&e), ("x".to_string(), 0, 0));
}
