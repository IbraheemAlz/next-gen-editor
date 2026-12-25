//! Issues #1125 / #806 — pictures that come beside the HTML of a paste: those a
//! copy of ours only names, and those of a text copied in Word, read out of its
//! RTF. In whatever is being edited, in one step, recorded in review mode, in
//! the file and after a crash.

use crate::clipboard_object_tests::{ok, open, recovered, saved, saying, select};
use crate::picture_insert::{MAX_DOCUMENT_PICTURES, MAX_PICTURE};
use crate::review_record_tests::{check, letter};
use crate::*;
use bridge::{HeaderFooterArea, PastedPicture, PictureNotPasted, PictureSkipReason};
use engine::rtf_pictures::RtfPictures;

fn png(tag: u8) -> Vec<u8> {
    format_pdf::test_images::png_rgba(4, 4, &[tag; 64])
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:016x}", engine::media::media_fingerprint(bytes))
}

/// The picture `key` of a copy of ours that was too large for it.
fn large(key: &str, bytes: &[u8]) -> (String, PastedPicture) {
    let print = fingerprint(bytes);
    let html = format!(
        "<img src=\"\" data-rel-id=\"{key}\" data-nge-media=\"too-large\" \
         data-nge-media-fp=\"{print}\" width=\"20\" height=\"10\">"
    );
    let picture = PastedPicture {
        name: key.into(),
        fingerprint: Some(print),
        framing: None,
        bytes: bytes.to_vec(),
    };
    (html, picture)
}

fn paste(e: &mut Engine, html: &str, media: &[PastedPicture]) -> Vec<PictureNotPasted> {
    let (html, media) = (html.to_owned(), media.to_vec());
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = ok(e, Command::PasteHtml { html, media })
    else {
        panic!("a selection");
    };
    pictures_not_pasted
}

fn left_out(reason: PictureSkipReason) -> [PictureNotPasted; 1] {
    [PictureNotPasted { reason, count: 1 }]
}

/// The bytes of every picture in the text, headers and footers included.
fn shown(e: &Engine) -> Vec<Vec<u8>> {
    let doc = e.undo.current();
    let mut out = Vec::new();
    let bands = doc.headers.values().chain(doc.footers.values()).flatten();
    engine::for_each_paragraph_nested(doc.blocks.iter().chain(bands), &mut |_, p| {
        for object in &p.inline_objects {
            let key = object.kind.image_media_key().expect("a picture");
            out.push(doc.media[key].data.to_vec());
        }
    });
    out
}

fn rects(e: &mut Engine) -> Vec<bridge::ImageRect> {
    let Event::ImageRects { images } = ok(e, Command::GetImageRects) else {
        panic!("pictures");
    };
    images
}

const TEXT: &str = "<p>one IMG two</p><p>three</p>";

/// Word's way to say it: the text, a file no page can read, and its RTF.
fn from_word(bytes: &[u8]) -> (String, Vec<PastedPicture>) {
    let img = "<!--[if gte vml 1]><v:shape><v:imagedata src=\"file:///C:/x/clip_image001.png\"/>\
        </v:shape><![endif]--><![if !vml]><img width=200 height=100 \
        src=\"file:///C:/x/clip_image002.png\" v:shapes=\"P_1\"><![endif]>";
    let html = TEXT.replace("IMG", img);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let rtf = format!(
        "{{\\rtf1\\ansi one {{\\*\\shppict{{\\pict\\piccropl300\\picwgoal3300\\pichgoal1500\
         \\pngblip {hex}}}}}{{\\nonshppict{{\\pict\\wmetafile8 00}}}} two\\par three}}"
    );
    let mut read = RtfPictures::new(MAX_PICTURE, MAX_PICTURE);
    read.feed(rtf.as_bytes());
    let media = rtf_reader::brought(read, &html);
    (html, media)
}

#[test]
fn a_text_from_word_has_its_pictures() {
    let (html, media) = from_word(&png(7));
    assert_eq!(media.len(), 1);
    let mut e = saying("There");
    let depth = e.undo.depth();
    assert_eq!(paste(&mut e, &html, &media), []);
    assert_eq!(shown(&e), [png(7)]);
    let rect = &rects(&mut e)[0];
    assert_eq!((rect.width_emu, rect.height_emu), (200 * 9525, 100 * 9525));
    let framing = rect.framing;
    assert_eq!((framing.crop_left, framing.crop_right), (9090, 0));
    assert_eq!(e.undo.depth(), depth + 1);

    /* In the file, and back. */
    let mut again = open(&saved(&mut e));
    assert_eq!(shown(&again), [png(7)]);
    assert_eq!(rects(&mut again)[0].framing, framing);

    ok(&mut e, Command::Undo);
    assert_eq!(e.undo.current().to_plain_text(), "There");
    assert_eq!(shown(&e), Vec::<Vec<u8>>::new());

    /* Without its RTF it is said, as before. */
    let missing = paste(&mut e, &html, &[]);
    assert_eq!(missing, left_out(PictureSkipReason::LinkedFile));
}

#[test]
fn whatever_is_being_edited() {
    let (word, media) = from_word(&png(7));
    let (img, own) = large("nge_img_1", &png(8));
    let ours = TEXT.replace("IMG", &img);
    let stories = [
        None,
        Some(HeaderFooterArea::Header),
        Some(HeaderFooterArea::Footer),
    ];
    for story in stories {
        let mut e = saying("There");
        if let Some(area) = story {
            let slot = None;
            ok(
                &mut e,
                Command::EnterHeaderFooter {
                    page: 0,
                    area,
                    slot,
                },
            );
        }
        assert_eq!(paste(&mut e, &word, &media), [], "{story:?}");
        assert_eq!(paste(&mut e, &ours, std::slice::from_ref(&own)), []);
        assert_eq!(shown(&e).len(), 2, "{story:?}");
    }
    /* In a cell, over what is selected there. */
    let mut e = saying("There");
    let table = "<table><tr><td>left</td><td>right</td></tr></table>";
    paste(&mut e, table, &[]);
    let cell = |offset| BridgeLogicalPos {
        path: bridge::BlockPath {
            steps: vec![
                bridge::PathStep::Block { idx: 0 },
                bridge::PathStep::Cell { row: 0, col: 1 },
                bridge::PathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    let range = BridgeLogicalRange {
        start: cell(0),
        end: cell(5),
    };
    let caret = cell(5);
    ok(&mut e, Command::SetSelection { range, caret });
    assert_eq!(paste(&mut e, &word, &media), []);
    let text = e.undo.current().to_plain_text();
    assert!(!text.contains("right") && text.contains("three"), "{text}");
    assert_eq!(shown(&e), [png(7)]);
}

#[test]
fn review_mode_records_them() {
    let (html, media) = from_word(&png(7));
    check(&letter(), &|e| {
        select(e, (0, 2), (0, 2));
        assert_eq!(paste(e, &html, &media), []);
    });
}

#[test]
fn after_a_crash_they_are_there() {
    let (img, picture) = large("nge_img_1", &png(3));
    let snapshot = saying("There").snapshot().expect("a snapshot");
    let html = TEXT.replace("IMG", &img);
    let media = vec![picture];
    let e = recovered(snapshot, vec![Command::PasteHtml { html, media }]);
    assert_eq!(shown(&e), [png(3)]);
}

#[test]
fn the_name_and_the_print_say_which() {
    let mut e = saying("There");
    let (img, picture) = large("nge_img_1", &png(1));
    assert_eq!(paste(&mut e, &img, std::slice::from_ref(&picture)), []);
    assert_eq!(e.undo.current().media.len(), 1);
    /* The document has it: under this name, and under another one. */
    assert_eq!(paste(&mut e, &img, &[]), []);
    let (other, same) = large("theirs", &png(1));
    assert_eq!(paste(&mut e, &other, &[same]), []);
    assert_eq!(e.undo.current().media.len(), 1);
    assert_eq!(shown(&e), [png(1), png(1), png(1)]);

    /* The same name, another picture. */
    let (img, second) = large("nge_img_1", &png(2));
    let wrong = PastedPicture {
        bytes: png(1),
        ..second.clone()
    };
    assert_eq!(
        paste(&mut e, &img, &[wrong, picture]),
        left_out(PictureSkipReason::NoData)
    );
    assert_eq!(paste(&mut e, &img, &[second]), []);
    assert_eq!(shown(&e).last(), Some(&png(2)));
}

#[test]
fn what_is_no_picture_or_too_much_stays_out() {
    let mut e = saying("There");
    let (img, picture) = large("a", b"<svg onload=alert(1)>");
    let out = paste(&mut e, &format!("<p>x{img}y</p>"), &[picture]);
    assert_eq!(out, left_out(PictureSkipReason::UnsupportedFormat));
    assert_eq!(e.undo.current().to_plain_text(), "xyThere");

    let mut bytes = png(1);
    bytes.resize(MAX_PICTURE + 1, 0);
    let (img, picture) = large("a", &bytes);
    let out = paste(&mut e, &img, &[picture]);
    assert_eq!(out, left_out(PictureSkipReason::TooLarge));

    /* Two of them fill the document, more than one paste would take in one. */
    bytes.resize((MAX_DOCUMENT_PICTURES / 2) as usize, 0);
    for tag in [1, 2] {
        *bytes.last_mut().unwrap() = tag;
        let (img, picture) = large("a", &bytes);
        assert_eq!(paste(&mut e, &img, &[picture]), []);
    }
    let (img, picture) = large("a", &png(5));
    let out = paste(&mut e, &img, &[picture]);
    assert_eq!(out, left_out(PictureSkipReason::NoRoom));
    let data = engine::base64::encode(&png(5));
    let inline = format!("<img src=\"data:image/png;base64,{data}\">");
    let out = paste(&mut e, &inline, &[]);
    assert_eq!(out, left_out(PictureSkipReason::NoRoom));
}
