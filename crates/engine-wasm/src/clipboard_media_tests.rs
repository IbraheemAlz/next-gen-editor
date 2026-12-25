//! Issue #579 - a picture crosses the clipboard by its BYTES.
//!
//! The clipboard used to carry a picture only by its media key
//! (`<img src="" data-rel-id="nge_img_1">`): a key means something only in
//! the document that minted it, so a paste into another document (a second
//! tab, a reopened file) got a grey placeholder - or, every editor document
//! counting from `nge_img_1`, ANOTHER picture that happened to own the same
//! key there - and another application got nothing. Now
//! `GetSelectionAsClipboard` embeds each picture as `<img src="data:…">`
//! (`engine::html::to_clipboard_html`, bounded by
//! `engine::media::MAX_CLIPBOARD_MEDIA_BYTES`) and `PasteHtml` registers the
//! bytes under a key minted in the TARGET document
//! (`engine::html::HtmlTarget`), keeping the pointer only where the key
//! still names those very bytes (a same-document paste, #506).
//!
//! Every test drives the real doors through `Engine::apply_sync` on
//! headless engines - two of them standing in for two tabs.

use super::*;

/// A PNG-signed blob whose body is `fill` repeated `len` times (the paste
/// door checks the signature, not the pixels).
fn png_bytes(fill: u8, len: usize) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend(std::iter::repeat_n(fill, len));
    v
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

fn insert_png(e: &mut Engine, at: BridgeLogicalPos, bytes: Vec<u8>) {
    ok(
        e,
        Command::InsertImage {
            at: Some(at),
            image: bridge::ImageBlob {
                bytes,
                mime: "image/png".into(),
                width: 160,
                height: 100,
            },
            fit: bridge::ImageFit::Original,
            more: Vec::new(),
            pasted: false,
        },
    );
}

/// `(media key, blob bytes)` of every body picture, in document order.
fn pictures(e: &Engine) -> Vec<(String, Option<Vec<u8>>)> {
    let doc = e.undo.current();
    let mut out = Vec::new();
    for p in doc.blocks.iter().filter_map(engine::Block::as_paragraph) {
        for o in &p.inline_objects {
            if let Some(key) = o.kind.image_media_key() {
                out.push((key.to_string(), doc.media.get(key).map(|b| b.data.to_vec())));
            }
        }
    }
    out
}

fn copy(e: &mut Engine) -> (String, String, Vec<bridge::ClipboardMedia>) {
    let Event::ClipboardPayload {
        plain, html, media, ..
    } = ok(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    )
    else {
        panic!("expected ClipboardPayload");
    };
    (plain, html, media)
}

fn paste(e: &mut Engine, html: &str) {
    ok(
        e,
        Command::PasteHtml {
            html: html.to_string(),
            media: Vec::new(),
        },
    );
}

/// A document holding `ab<picture>cd` in its first paragraph.
fn source_with_picture(bytes: Vec<u8>) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text("abcd"));
    insert_png(&mut e, pos(0, 2), bytes);
    e
}

/// The acceptance case: a paragraph with a picture copied in one document
/// and pasted into ANOTHER, which already owns a different picture under
/// the very key the source used (`nge_img_1`). The pasted picture is a NEW
/// key holding the source's bytes; the target's own picture is untouched;
/// the blob is pending a decode, survives a save, and leaves with undo.
#[test]
fn a_picture_copied_in_one_document_pastes_with_its_bytes_into_another() {
    let red = png_bytes(0xd0, 64);
    let mut a = source_with_picture(red.clone());
    assert_eq!(
        pictures(&a),
        vec![("nge_img_1".to_string(), Some(red.clone()))]
    );
    select(&mut a, pos(0, 0), pos(0, 7));
    let (plain, html, media) = copy(&mut a);
    assert_eq!(plain, "abcd", "the picture has no plain-text form");
    assert!(
        html.contains(&format!(
            "<img src=\"data:image/png;base64,{}\" data-rel-id=\"nge_img_1\"",
            engine::base64::encode(&red)
        )),
        "{html}"
    );
    assert_eq!(
        media,
        vec![bridge::ClipboardMedia {
            key: "nge_img_1".into(),
            content_type: "image/png".into(),
            data: red.clone(),
        }]
    );

    /* The other tab: its own (green) picture already owns `nge_img_1`. */
    let green = png_bytes(0x20, 64);
    let mut b = Engine::new_headless(DocumentTree::from_text("xy"));
    insert_png(&mut b, pos(0, 0), green.clone());
    assert_eq!(pictures(&b)[0].0, "nge_img_1");
    let before = b.undo_depth();
    select(&mut b, pos(0, 5), pos(0, 5));
    paste(&mut b, &html);
    assert_eq!(b.undo_depth(), before + 1, "the paste is one edit");

    let got = pictures(&b);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(
        got[0],
        ("nge_img_1".to_string(), Some(green.clone())),
        "the target's own picture keeps its key and bytes"
    );
    let (new_key, bytes) = &got[1];
    assert_ne!(new_key, "nge_img_1", "never the source's key");
    assert_eq!(
        bytes.as_deref(),
        Some(&red[..]),
        "the same bytes, under the new key"
    );
    assert_eq!(
        b.undo.current().paragraph_text(0),
        Some("\u{FFFC}xyab\u{FFFC}cd"),
        "the pasted paragraph, picture in place"
    );
    /* A page that shows it asks for its bitmap under the new key. */
    let media = &b.undo.current().media;
    assert_eq!(
        foreign_pictures::bitmaps(new_key, &media[new_key]),
        std::slice::from_ref(new_key)
    );

    /* The picture is a real picture of B's: it saves with its bytes. */
    let Event::DocumentSaved { bytes: docx, .. } = ok(
        &mut b,
        Command::SaveDocument {
            format: bridge::DocFormat::Docx,
        },
    ) else {
        panic!("expected DocumentSaved");
    };
    let reread = format_docx::read_docx(&docx).expect("the save reads back");
    let saved: Vec<&[u8]> = reread
        .document
        .media
        .values()
        .map(|b| b.data.as_slice())
        .collect();
    assert!(
        saved.contains(&&red[..]),
        "the pasted picture's bytes are in the package"
    );
    assert!(saved.contains(&&green[..]));

    /* Undo takes the paste - picture, key and blob - back. */
    ok(&mut b, Command::Undo);
    assert_eq!(pictures(&b), vec![("nge_img_1".to_string(), Some(green))]);
    assert!(!b.undo.current().media.contains_key(new_key.as_str()));
}

/// A paste back into the document the picture came from keeps its pointer:
/// no second blob (#506's same-document flow, now with the bytes aboard).
#[test]
fn a_same_document_paste_keeps_the_key_and_adds_no_blob() {
    let red = png_bytes(0xd0, 64);
    let mut a = source_with_picture(red);
    select(&mut a, pos(0, 0), pos(0, 7));
    let (_, html, _) = copy(&mut a);
    select(&mut a, pos(0, 7), pos(0, 7));
    paste(&mut a, &html);
    let got = pictures(&a);
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|(k, _)| k == "nge_img_1"), "{got:?}");
    assert_eq!(a.undo.current().media.len(), 1);
}

/// HTML from another application (no `data-*` attributes at all) pastes
/// its `data:` picture as a picture of this document, sized from the
/// `width` / `height` CSS px.
#[test]
fn a_data_uri_picture_from_another_application_pastes_as_a_picture() {
    let bytes = png_bytes(7, 32);
    let html = format!(
        "<p>x<img alt=\"chart\" width=\"20\" height=\"10\" src=\"data:image/png;base64,{}\">y</p>",
        engine::base64::encode(&bytes)
    );
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    paste(&mut e, &html);
    assert_eq!(pictures(&e), vec![("nge_img_1".to_string(), Some(bytes))]);
    let p = e
        .undo
        .current()
        .paragraph_at_path(&engine::BlockPath::top(0))
        .cloned();
    let p = p.expect("paragraph");
    assert_eq!(p.text, "x\u{FFFC}y");
    let engine::InlineKind::Image {
        width_emu,
        height_emu,
        ..
    } = &p.inline_objects[0].kind
    else {
        panic!("not a picture");
    };
    assert_eq!((*width_emu, *height_emu), (20 * 9525, 10 * 9525));
}

/// Untrusted markup: a `data:` URI that is not an allowed, correctly
/// signed picture adds no blob and no object (and no orphan sentinel).
#[test]
fn a_data_uri_that_is_not_an_allowed_picture_pastes_nothing() {
    for src in [
        format!(
            "data:image/png;base64,{}",
            engine::base64::encode(b"GIF89a....")
        ),
        format!(
            "data:image/svg+xml;base64,{}",
            engine::base64::encode(b"<svg/>")
        ),
        "data:image/png;base64,***".to_string(),
        "https://example.com/a.png".to_string(),
    ] {
        let mut e = Engine::new_headless(DocumentTree::from_text(""));
        paste(&mut e, &format!("<p>a<img src=\"{src}\">b</p>"));
        assert_eq!(e.undo.current().paragraph_text(0), Some("ab"), "{src}");
        assert!(pictures(&e).is_empty(), "{src}");
        assert!(e.undo.current().media.is_empty(), "{src}");
    }
}

/// The payload's bound: past `MAX_CLIPBOARD_MEDIA_BYTES` a picture travels
/// by key only and says so. It still pastes into its own document; in
/// another one whose same key names a different picture - or nothing - it
/// is dropped, never painted as that other picture or left without bytes.
#[test]
fn a_picture_over_the_budget_travels_by_key_and_never_becomes_another_picture() {
    let big = png_bytes(1, engine::media::MAX_CLIPBOARD_MEDIA_BYTES);
    let mut a = source_with_picture(big);
    select(&mut a, pos(0, 0), pos(0, 7));
    let (_, html, media) = copy(&mut a);
    assert!(media.is_empty());
    assert!(
        html.contains("<img src=\"\" data-rel-id=\"nge_img_1\""),
        "{html}"
    );
    assert!(html.contains("data-nge-media=\"too-large\""), "{html}");
    assert!(html.contains("data-nge-media-fp=\""), "{html}");

    /* Its own document resolves the key. */
    select(&mut a, pos(0, 7), pos(0, 7));
    paste(&mut a, &html);
    assert_eq!(pictures(&a).len(), 2);

    /* Another document's `nge_img_1` is another picture: dropped. */
    let mut b = Engine::new_headless(DocumentTree::from_text(""));
    insert_png(&mut b, pos(0, 0), png_bytes(2, 16));
    select(&mut b, pos(0, 3), pos(0, 3));
    paste(&mut b, &html);
    assert_eq!(
        pictures(&b).len(),
        1,
        "the oversize picture did not borrow b's"
    );
    assert_eq!(b.undo.current().paragraph_text(0), Some("\u{FFFC}abcd"));

    /* A document where the key names nothing gets no bytes-less picture
    (it would save as an `r:embed` with no relationship). */
    let mut c = Engine::new_headless(DocumentTree::from_text(""));
    paste(&mut c, &html);
    assert!(pictures(&c).is_empty());
    assert_eq!(c.undo.current().paragraph_text(0), Some("abcd"));
}

/// The bound is over the whole payload: the second of two pictures that
/// together exceed it is copied by key.
#[test]
fn the_budget_is_shared_by_every_picture_of_the_payload() {
    let half = engine::media::MAX_CLIPBOARD_MEDIA_BYTES / 2 + 1;
    let mut a = Engine::new_headless(DocumentTree::from_text("ab"));
    insert_png(&mut a, pos(0, 1), png_bytes(1, half));
    insert_png(&mut a, pos(0, 0), png_bytes(2, half));
    select(&mut a, pos(0, 0), pos(0, 8));
    let (_, html, media) = copy(&mut a);
    assert_eq!(media.len(), 1, "one picture fits");
    assert_eq!(html.matches("src=\"data:image/png;base64,").count(), 1);
    assert_eq!(html.matches("data-nge-media=\"too-large\"").count(), 1);
}

/// Issue #579 - a `.html` file's `data:` pictures open as pictures (the
/// same parser as the paste).
#[test]
fn an_opened_html_file_keeps_its_data_uri_pictures() {
    let bytes = png_bytes(9, 16);
    let file = format!(
        "<html><body><p>a<img src=\"data:image/png;base64,{}\" width=\"8\" height=\"8\">b</p></body></html>",
        engine::base64::encode(&bytes)
    );
    let mut e = Engine::new_headless(DocumentTree::from_text("old"));
    ok(
        &mut e,
        Command::OpenDocument {
            bytes: file.into_bytes(),
            format: bridge::DocFormat::Html,
            name: Some("pic.html".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert_eq!(pictures(&e), vec![("nge_img_1".to_string(), Some(bytes))]);
    assert_eq!(e.undo.current().paragraph_text(0), Some("a\u{FFFC}b"));
}
