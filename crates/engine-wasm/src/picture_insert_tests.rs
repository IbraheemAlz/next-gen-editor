//! Issue #897 - pictures put into the text: in every story, several at once,
//! recorded in review mode, replayed after a crash, saved and opened again.
//!
//! The shell's half (files dropped on the page, chosen in the dialog, pasted)
//! is `ts/e2e/picture-drop.spec.ts`.

use super::picture_command_tests::{apply, caret, every_place, send, text_doc, undo_depth};
use super::picture_insert::{MAX_DOCUMENT_PICTURES, MAX_PICTURES};
use super::*;
use bridge::{ErrorKind, HeaderFooterArea, ImageFit, ImageRect};
use format_docx::PackageLimits;

fn png(width: u32, height: u32) -> BridgeImageBlob {
    let pixels = vec![120; (width * height * 4) as usize];
    BridgeImageBlob {
        bytes: format_pdf::test_images::png_rgba(width, height, &pixels),
        mime: "image/png".into(),
        width,
        height,
    }
}

fn insert(images: &[(u32, u32)]) -> Command {
    let mut images = images.iter().map(|&(w, h)| png(w, h));
    Command::InsertImage {
        at: None,
        image: images.next().expect("a picture"),
        fit: ImageFit::FitWidth,
        more: images.collect(),
        pasted: false,
    }
}

/// The pictures, without the text box they may stand in (#167).
pub(crate) fn pictures(e: &mut Engine) -> Vec<ImageRect> {
    match apply(e, Command::GetImageRects) {
        Event::ImageRects { mut images } => {
            images.retain(|im| !im.text_box);
            images
        }
        other => panic!("{other:?}"),
    }
}

/// The text around the caret: its paragraph's, cut at the caret.
fn around(e: &Engine) -> (String, String) {
    let at = caret(e);
    e.with_selection_doc(|d| {
        let p = d
            .paragraph_at_path(&bridge_to_engine_path(at.path.clone()))
            .expect("the caret's paragraph");
        let (a, b) = p.text.split_at(at.offset as usize);
        (a.to_owned(), b.to_owned())
    })
}

/// The caret in the story each engine of [`every_place`] shows its picture in.
pub(crate) fn stand_in(place: &str, e: &mut Engine) {
    if matches!(place, "body" | "cell" | "nested cell") {
        let im = &pictures(e)[0];
        let at = BridgeLogicalPos {
            path: im.path.clone(),
            offset: im.at,
        };
        let range = bridge::LogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        apply(e, Command::SetSelection { range, caret: at });
    }
}

#[test]
fn pictures_go_in_wherever_the_caret_is() {
    for (place, mut e) in every_place() {
        stand_in(&place, &mut e);
        let depth = undo_depth(&e);
        let before = around(&e);
        apply(&mut e, insert(&[(10, 10), (20, 10)]));

        let now = pictures(&mut e);
        assert_eq!(now.len(), 3, "{place}");
        let sizes: Vec<i64> = now.iter().map(|im| im.width_emu / 9_525).collect();
        assert!(
            sizes.contains(&10) && sizes.contains(&20),
            "{place}: {sizes:?}"
        );
        assert!(
            now.iter()
                .all(|im| im.story == now[0].story && im.story_rid == now[0].story_rid),
            "{place}: in the same story"
        );
        assert_eq!(
            around(&e),
            (before.0.clone() + "\u{FFFC}\u{FFFC}", before.1.clone()),
            "{place}: the caret stands behind them"
        );
        assert_eq!(undo_depth(&e), depth + 1, "{place}: one step");
        assert_eq!(shown_bytes(&e), 3, "{place}: they have their bytes");

        apply(&mut e, Command::Undo);
        assert_eq!(pictures(&mut e).len(), 1, "{place}");
        assert_eq!(around(&e), before, "{place}: the caret is back");
        apply(&mut e, Command::Redo);
        assert_eq!(pictures(&mut e).len(), 3, "{place}");
    }
}

/// Every picture of a document made here is in the saved file, reachable from
/// the part it stands in; opened again and saved, it still is.
#[test]
fn they_are_saved_with_the_part_they_stand_in() {
    for (place, mut e) in every_place() {
        stand_in(&place, &mut e);
        apply(&mut e, insert(&[(10, 10)]));
        let mut saved = save(&mut e);
        for round in ["made here", "opened and saved"] {
            let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
            open(&mut again, saved);
            assert_eq!(shown_bytes(&again), 2, "{place}, {round}");
            /* An edit, so that the package is written anew. */
            apply(
                &mut again,
                Command::InsertText {
                    at: None,
                    text: "x".into(),
                },
            );
            saved = save(&mut again);
        }
    }
}

/// How many of the document's pictures have a file behind them, wherever they
/// stand.
fn shown_bytes(e: &Engine) -> usize {
    let doc = e.undo.current();
    let mut n = 0;
    for at in doc.story_refs() {
        let blocks = doc.story_blocks(&at).expect("a story");
        engine::for_each_paragraph_nested(&blocks, &mut |_, p| {
            let keys = p.inline_objects.iter().map(|io| io.kind.image_media_key());
            n += keys
                .flatten()
                .filter(|key| doc.media.contains_key(*key))
                .count();
        });
    }
    n
}

fn open(e: &mut Engine, bytes: Vec<u8>) {
    apply(
        e,
        Command::OpenDocument {
            bytes,
            format: bridge::DocFormat::Docx,
            name: None,
            password: None,
            defaults: None,
            limits: None,
        },
    );
}

fn save(e: &mut Engine) -> Vec<u8> {
    match apply(
        e,
        Command::SaveDocument {
            format: bridge::DocFormat::Docx,
        },
    ) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// A picture copied out of the header is in the body's own list of files:
/// both call their first picture `rId5`.
#[test]
fn a_picture_copied_from_the_header_is_not_saved_as_the_bodys() {
    let body = format_pdf::test_images::jpeg(24, 16, 3);
    let header = format_pdf::test_images::jpeg(16, 24, 3);
    let bytes = format_docx::test_fixtures::part_scoped_media_docx(&body, &header);
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    open(&mut e, bytes);
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut e, enter);
    apply(&mut e, Command::SelectAll);
    let copy = Command::GetSelectionAsClipboard { include_docx: None };
    let html = match apply(&mut e, copy) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("{other:?}"),
    };
    apply(&mut e, Command::ExitHeaderFooter);
    apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let saved = save(&mut e);

    let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
    open(&mut again, saved);
    let doc = again.undo.current();
    let blocks: Vec<_> = doc.blocks.iter().cloned().collect();
    let mut shown = Vec::new();
    engine::for_each_paragraph_nested(&blocks, &mut |_, p| {
        let keys = p.inline_objects.iter().map(|io| io.kind.image_media_key());
        shown.extend(keys.flatten().map(|key| doc.media[key].data.to_vec()));
    });
    assert!(shown.len() == 2 && shown.contains(&body) && shown.contains(&header));
}

/// Reject takes a dropped picture out again, wherever it was dropped.
#[test]
fn review_mode_records_them() {
    for (place, mut e) in every_place() {
        stand_in(&place, &mut e);
        apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        let text = |e: &Engine| around(e).0 + &around(e).1;
        let before = text(&e);
        apply(&mut e, insert(&[(10, 10), (20, 10)]));
        assert_eq!(e.undo.current().revision_entries().len(), 1, "{place}");
        apply(&mut e, Command::RejectAllRevisions);
        assert_eq!(pictures(&mut e).len(), 1, "{place}");
        assert_eq!(text(&e), before, "{place}");
    }
}

#[test]
fn a_selection_gives_way_and_another_place_leaves_it_alone() {
    let mut e = tests::test_engine_with_doc(text_doc());
    let at = |offset| bpos_top(0, offset);
    let select = |from, to| Command::SetSelection {
        range: bridge::LogicalRange {
            start: at(from),
            end: at(to),
        },
        caret: at(to),
    };
    let text = |e: &Engine| e.undo.current().nth_paragraph(0).expect("one").text.clone();

    apply(&mut e, select(0, 2));
    apply(&mut e, insert(&[(10, 10)]));
    assert_eq!(text(&e), "\u{FFFC}e");
    assert_eq!(around(&e), ("\u{FFFC}".into(), "e".into()));
    apply(&mut e, Command::Undo);

    /* An old journal names the end of the selection it replaced. */
    apply(&mut e, select(0, 2));
    let Command::InsertImage {
        image, fit, more, ..
    } = insert(&[(10, 10)])
    else {
        unreachable!()
    };
    let (image, more) = (&image, &more);
    let there = |offset| Command::InsertImage {
        at: Some(at(offset)),
        image: image.clone(),
        fit,
        more: more.clone(),
        pasted: false,
    };
    apply(&mut e, there(2));
    assert_eq!(text(&e), "\u{FFFC}e");
    apply(&mut e, Command::Undo);

    apply(&mut e, select(1, 2));
    apply(&mut e, there(0));
    assert_eq!(text(&e), "\u{FFFC}one");
    let sel = e.selection.clone().expect("a selection");
    assert_eq!((sel.anchor, sel.caret), (at(4), at(5)), "still on the n");
}

/// A header is as wide as the text, a cell as its column, a text box as itself.
#[test]
fn a_large_picture_is_made_to_fit_the_place_it_goes_to() {
    let mut widths = HashMap::new();
    for (place, mut e) in every_place() {
        stand_in(&place, &mut e);
        apply(&mut e, insert(&[(3000, 300)]));
        let widest = pictures(&mut e)
            .iter()
            .map(|im| im.width_emu)
            .filter(|w| *w != 1_828_800)
            .max()
            .expect("the new picture");
        widths.insert(place, widest);
    }
    assert_eq!(widths["Header"], widths["body"]);
    assert_eq!(widths["Footnote"], widths["body"]);
    assert!(widths["cell"] < widths["body"] / 2 + 1, "{widths:?}");
    assert!(widths["TextBox"] <= 2_743_200, "{widths:?}");
}

/// What the shell sends is journalled as sent, and a header entered by a
/// journalled command is there again: the replay puts the picture back.
#[test]
fn a_crash_loses_none_of_them() {
    let commands = [
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
        insert(&[(10, 10), (20, 10)]),
    ];
    let mut e = tests::test_engine_with_doc(text_doc());
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut log_tail = Vec::new();
    for cmd in commands {
        apply(&mut e, cmd.clone());
        log_tail.push(e.journal_entry_for(&cmd, true));
    }
    let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
    apply(
        &mut again,
        Command::Recover {
            snapshot,
            log_tail,
            renderer_downgrade: None,
            package: None,
        },
    );
    let state = |e: &Engine| engine::snapshot::encode(e.undo.current()).expect("plain data");
    assert_eq!(shown_bytes(&again), 2);
    assert!(state(&again) == state(&e), "the same document");
}

/// A document of more pictures than this editor opens again is not made here,
/// and pictures that were deleted do not count.
#[test]
fn a_document_too_large_to_open_again_is_refused() {
    let mut e = tests::test_engine_with_doc(text_doc());
    let heavy = |mib: usize| {
        let mut image = png(10, 10);
        image.bytes.resize(mib << 20, 0);
        Command::InsertImage {
            at: None,
            image,
            fit: ImageFit::FitWidth,
            more: Vec::new(),
            pasted: false,
        }
    };
    let refusal = |evt: Event| match evt {
        Event::Error { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refusal(send(&mut e, heavy(65))),
        Some(ErrorKind::PicturesTooLarge)
    );
    apply(&mut e, heavy(60));
    let depth = undo_depth(&e);
    let there = around(&e);
    assert_eq!(
        refusal(send(&mut e, heavy(60))),
        Some(ErrorKind::PicturesTooLarge)
    );
    assert_eq!((undo_depth(&e), around(&e)), (depth, there), "as it was");
    /* The first one deleted: there is room. */
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    apply(&mut e, heavy(60));

    let many = insert(&vec![(1, 1); 201]);
    assert_eq!(refusal(send(&mut e, many)), Some(ErrorKind::OutOfRange));
}

#[test]
fn an_empty_body_gets_a_paragraph_for_it() {
    let mut doc = text_doc();
    doc.blocks.clear();
    let mut e = tests::test_engine_with_doc(doc);
    apply(&mut e, insert(&[(10, 10)]));
    assert_eq!(pictures(&mut e).len(), 1);
}

/// `packages/core/src/pictureFiles.ts` refuses files before it reads them, by
/// the same numbers.
#[test]
fn the_shell_knows_the_bounds() {
    let ts = include_str!("../../../packages/core/src/pictureFiles.ts");
    let value = |name: &str| -> u64 {
        let line = ts
            .lines()
            .find(|l| l.starts_with(&format!("export const {name} =")))
            .unwrap_or_else(|| panic!("no {name}"));
        let (_, value) = line.split_once('=').expect("a value");
        value
            .trim()
            .trim_end_matches(';')
            .split('*')
            .map(|n| n.trim().parse::<u64>().expect("a number"))
            .product()
    };
    assert_eq!(value("MAX_PICTURES_AT_ONCE"), MAX_PICTURES as u64);
    assert_eq!(
        value("MAX_PICTURE_BYTES"),
        PackageLimits::DEFAULT.max_part_bytes
    );
    assert_eq!(value("MAX_DOCUMENT_PICTURE_BYTES"), MAX_DOCUMENT_PICTURES);
}
