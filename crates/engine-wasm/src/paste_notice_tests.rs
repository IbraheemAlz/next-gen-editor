//! Issues #616 / #614 / #613 — a paste that leaves pictures behind says
//! so, and a pasted picture replaces the selection.
//!
//! - #616 / #614: `PasteHtml` used to drop every `<img>` it could not
//!   resolve without a word — a picture over the clipboard's budget or in a
//!   format the paste does not take (copied by key only), and every `src`
//!   that is a URL (`https:` from a web page / Google Docs, Word's
//!   `file:///…/clip_image001.png`, an e-mail's `cid:`). The reply now
//!   counts them per reason (`SelectionChanged.pictures_not_pasted`); the
//!   editor does not fetch a web address (cross-origin isolation, and no
//!   network access on the user's behalf) — it reports it.
//! - #613: an image-only clipboard pastes through `InsertImage` at the
//!   caret; an insert aimed at the live selection replaces it, in one undo
//!   step, like any paste.
//!
//! Every test drives the real door through `Engine::apply_sync` on a
//! headless engine.

use super::*;
use bridge::{PictureNotPasted, PictureSkipReason};

/// A PNG-signed blob (the paste door checks the signature, not pixels).
fn png_bytes(len: usize) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend(std::iter::repeat_n(7u8, len));
    v
}

fn png_data_uri() -> String {
    format!(
        "data:image/png;base64,{}",
        engine::base64::encode(&png_bytes(32))
    )
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn pos(block: u32, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: BridgeBlockPath::top(block),
        offset,
    }
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    ok(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start,
                end: end.clone(),
            },
            caret: end,
        },
    );
}

fn paste(e: &mut Engine, html: &str) -> Event {
    ok(
        e,
        Command::PasteHtml {
            html: html.to_string(),
            media: Vec::new(),
        },
    )
}

/// The pictures a paste's reply says it left behind.
fn left_behind(evt: &Event) -> Vec<(PictureSkipReason, u32)> {
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = evt
    else {
        panic!("a paste answers SelectionChanged: {evt:?}");
    };
    pictures_not_pasted
        .iter()
        .map(|PictureNotPasted { reason, count }| (*reason, *count))
        .collect()
}

fn first_text(e: &Engine) -> String {
    e.undo.current().blocks[0]
        .as_paragraph()
        .expect("a paragraph")
        .text
        .clone()
}

fn picture_count(e: &Engine) -> usize {
    e.undo
        .current()
        .blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .flat_map(|p| p.inline_objects.iter())
        .filter(|o| o.kind.image_media_key().is_some())
        .count()
}

#[test]
fn a_rich_paste_that_leaves_pictures_behind_says_why() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let html = format!(
        "<p>text\
         <img src=\"https://example.com/a.png\" width=\"20\" height=\"20\">\
         <img src=\"//cdn.example.com/b.png\">\
         <img src=\"file:///C:/Users/x/AppData/Local/Temp/msohtmlclip1/01/clip_image001.png\">\
         <img src=\"cid:image001.png@01DA0000.00000000\">\
         <img src=\"data:image/svg+xml;base64,PHN2Zy8+\">\
         <img src=\"\" data-rel-id=\"nge_img_9\" data-media-key=\"nge_img_9\" \
              data-nge-media=\"too-large\" data-nge-media-fp=\"0000000000000001\">\
         <img src=\"\" data-rel-id=\"nge_img_8\" data-nge-media=\"unsupported\">\
         <img src=\"\" data-rel-id=\"nge_img_7\">\
         <img src=\"{}\">tail</p>",
        png_data_uri()
    );
    let reply = paste(&mut e, &html);
    assert_eq!(
        left_behind(&reply),
        [
            (PictureSkipReason::TooLarge, 1),
            (PictureSkipReason::UnsupportedFormat, 2),
            (PictureSkipReason::WebAddress, 2),
            (PictureSkipReason::LinkedFile, 2),
            (PictureSkipReason::NoData, 1),
        ]
    );
    /* The text and the one picture that carried its bytes arrive. */
    assert_eq!(first_text(&e), "text\u{FFFC}tail");
    assert_eq!(picture_count(&e), 1);
}

#[test]
fn a_paste_of_web_pictures_alone_changes_nothing_and_still_says_so() {
    let mut e = Engine::new_headless(DocumentTree::from_text("keep"));
    let depth = e.undo.depth();
    let reply = paste(
        &mut e,
        "<img src=\"https://example.com/photo.jpg\" alt=\"photo\">",
    );
    assert_eq!(left_behind(&reply), [(PictureSkipReason::WebAddress, 1)]);
    assert_eq!(first_text(&e), "keep");
    assert_eq!(e.undo.depth(), depth, "nothing was pasted");
}

#[test]
fn a_clean_paste_reports_nothing() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let reply = paste(
        &mut e,
        &format!("<p>a<img src=\"{}\">b</p>", png_data_uri()),
    );
    assert!(left_behind(&reply).is_empty());
    /* Every other reply carries none either. */
    let moved = ok(
        &mut e,
        Command::MoveCaret {
            direction: bridge::MoveDirection::Left,
            extend: false,
        },
    );
    assert!(left_behind(&moved).is_empty());
}

#[test]
fn a_word_picture_bullet_is_marker_not_a_picture_left_behind() {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    let reply = paste(
        &mut e,
        "<style>@list l0:level1 {mso-level-number-format:image;}</style>\
         <p class=MsoListParagraph style='mso-list:l0 level1 lfo1'><![if !supportLists]>\
         <span style='mso-list:Ignore'><img src=\"file:///C:/x/image001.gif\"><span>&nbsp; </span>\
         </span><![endif]>item</p>",
    );
    assert!(left_behind(&reply).is_empty(), "{:?}", left_behind(&reply));
    assert_eq!(first_text(&e), "item");
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .cloned()
        .expect("p");
    assert!(p.list_item.is_some(), "a list item");
}

fn insert_png_at(e: &mut Engine, at: BridgeLogicalPos) -> Event {
    ok(
        e,
        Command::InsertImage {
            at: Some(at),
            image: bridge::ImageBlob {
                bytes: png_bytes(64),
                mime: "image/png".into(),
                width: 40,
                height: 20,
            },
            fit: bridge::ImageFit::FitWidth,
            more: Vec::new(),
            pasted: false,
        },
    )
}

#[test]
fn a_picture_inserted_at_the_live_selection_replaces_it_in_one_undo_step() {
    let mut e = Engine::new_headless(DocumentTree::from_text("abcdef"));
    select(&mut e, pos(0, 1), pos(0, 4));
    let depth = e.undo.depth();
    /* The shell aims the insert at the caret (the selection's end). */
    let reply = insert_png_at(&mut e, pos(0, 4));
    assert_eq!(first_text(&e), "a\u{FFFC}ef");
    assert_eq!(e.undo.depth(), depth + 1, "one undo step");
    let Event::SelectionChanged {
        range,
        selection_kind,
        ..
    } = reply
    else {
        panic!("expected SelectionChanged");
    };
    /* The picture is selected (issue #1024): what is typed or pasted next
    goes behind it. */
    assert_eq!((range.start, range.end), (pos(0, 1), pos(0, 4)));
    assert_eq!(
        selection_kind,
        bridge::SelectionKind::Object {
            inserted: true,
            marked: false
        }
    );
    ok(&mut e, Command::Undo);
    assert_eq!(first_text(&e), "abcdef");
    /* The anchor end addresses the selection too. */
    select(&mut e, pos(0, 1), pos(0, 4));
    insert_png_at(&mut e, pos(0, 1));
    assert_eq!(first_text(&e), "a\u{FFFC}ef");
}

#[test]
fn a_picture_inserted_elsewhere_keeps_the_selection_and_its_text() {
    let mut e = Engine::new_headless(DocumentTree::from_text("abcdef"));
    select(&mut e, pos(0, 1), pos(0, 3));
    insert_png_at(&mut e, pos(0, 6));
    assert_eq!(first_text(&e), "abcdef\u{FFFC}");
    let sel = e.selection.clone().expect("a selection");
    assert_eq!((sel.anchor, sel.caret), (pos(0, 1), pos(0, 3)));
}

/// Issue #789 — a plain paste whose every character the text door drops (a
/// bare object sentinel, control characters) brings nothing, so it replaces
/// nothing: the selected text or picture stays, and stays selected. It used to
/// replace the selection by nothing, which deleted it.
#[test]
fn a_plain_paste_that_brings_nothing_keeps_what_is_selected() {
    for tracking in [false, true] {
        for bare in ["\u{FFFC}", "\u{1}\u{2}", ""] {
            let mut e = Engine::new_headless(DocumentTree::from_text("abcdef"));
            insert_png_at(&mut e, pos(0, 3));
            ok(&mut e, Command::ToggleTrackChanges { enabled: tracking });
            /* Some text, the picture alone, everything. */
            for (from, to) in [(0, 2), (3, 6), (0, 9)] {
                select(&mut e, pos(0, from), pos(0, to));
                let before = (e.undo.depth(), e.mutation_seq);
                let reply = ok(&mut e, Command::PastePlain { text: bare.into() });
                let case = format!("{bare:?} over {from}..{to}, review mode {tracking}");
                let Event::SelectionChanged { range, .. } = reply else {
                    panic!("{case}: expected SelectionChanged");
                };
                assert_eq!(
                    (range.start, range.end),
                    (pos(0, from), pos(0, to)),
                    "{case}"
                );
                assert_eq!(first_text(&e), "abc\u{FFFC}def", "{case}");
                assert_eq!(picture_count(&e), 1, "{case}");
                assert_eq!((e.undo.depth(), e.mutation_seq), before, "{case}: no edit");
            }
        }
    }
}

/// The same inside a story (a header here).
#[test]
fn a_plain_paste_that_brings_nothing_keeps_a_storys_selection() {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("body"));
    let _ = e.apply_sync(Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    });
    assert!(e.story_active(), "inside the header");
    let _ = e.apply_sync(Command::InsertText {
        at: None,
        text: "head".into(),
    });
    let _ = e.apply_sync(Command::SetSelection {
        range: BridgeLogicalRange {
            start: pos(0, 0),
            end: pos(0, 4),
        },
        caret: pos(0, 4),
    });
    let header =
        |e: &Engine| e.with_selection_doc(|d| d.paragraph_text(0).unwrap_or_default().to_string());
    assert_eq!(header(&e), "head");
    let depth = e.undo.depth();
    let _ = e.apply_sync(Command::PastePlain {
        text: "\u{FFFC}".into(),
    });
    assert_eq!(header(&e), "head");
    assert_eq!(e.undo.depth(), depth, "no undo step");
    let sel = e.selection.clone().expect("a selection");
    assert_eq!((sel.anchor, sel.caret), (pos(0, 0), pos(0, 4)));
}
