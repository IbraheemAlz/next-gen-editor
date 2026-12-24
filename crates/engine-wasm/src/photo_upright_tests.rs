//! Issue #1097 - a photo stands the way its file says it was held: from the
//! insert to the saved file and back, in every fit, recorded or not; one that
//! a file shows as stored stays so until "Reset picture".

use super::*;
use crate::picture_command_tests::{
    apply, every_place, send, text_doc, the_picture, undo_depth, with_picture,
};
use crate::picture_insert_tests::{pictures, stand_in};
use bridge::{ImageFit, PictureFraming};

const PX: i64 = 9_525;
const QUARTER: i32 = 5_400_000;
/// A4 with 1 in margins: the text column and the page's height, in EMU.
const COLUMN: i64 = 9_026 * 635;
const PAGE: i64 = 13_958 * 635;

/// The head of a photo of `w` x `h` stored pixels whose mark says `value`.
pub(crate) fn photo(value: u8, w: u16, h: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 34];
    b.extend_from_slice(b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
    b.extend_from_slice(&[value, 0, 0, 0, 0, 0, 0]);
    b.extend_from_slice(&[0xFF, 0xC0, 0x00, 11, 8]);
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&[1, 1, 0x11, 0, 0xFF, 0xDA, 0x00, 2]);
    b
}

/// The command of the toolbar, a drop and a pasted file; the shell counted the
/// pixels of the picture the browser had turned.
fn insert(value: u8, (w, h): (u16, u16), fit: ImageFit) -> Command {
    let seen = if value >= 5 { (h, w) } else { (w, h) };
    Command::InsertImage {
        at: None,
        image: bridge::ImageBlob {
            bytes: photo(value, w, h),
            mime: "image/jpeg".into(),
            width: u32::from(seen.0),
            height: u32::from(seen.1),
        },
        fit,
        more: Vec::new(),
        pasted: false,
    }
}

fn put_in(value: u8, size: (u16, u16), fit: ImageFit) -> Engine {
    let mut e = tests::test_engine_with_doc(text_doc());
    let caret = bpos_top(1, 0);
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: caret.clone(),
                end: caret.clone(),
            },
            caret,
        },
    );
    apply(&mut e, insert(value, size, fit));
    e
}

/// The frame of the one picture there is, and its framing.
fn frame(e: &mut Engine) -> ((i64, i64), PictureFraming) {
    let im = the_picture(e);
    ((im.width_emu, im.height_emu), im.framing)
}

fn turned(rotation: i32) -> PictureFraming {
    PictureFraming {
        rotation,
        ..PictureFraming::default()
    }
}

#[test]
fn an_inserted_photo_stands_upright_in_its_own_size() {
    for (value, framing) in [
        (1, turned(0)),
        (3, turned(2 * QUARTER)),
        (6, turned(QUARTER)),
        (8, turned(3 * QUARTER)),
        (
            7,
            PictureFraming {
                flip_h: true,
                ..turned(QUARTER)
            },
        ),
    ] {
        let mut e = put_in(value, (400, 300), ImageFit::FitWidth);
        assert_eq!(frame(&mut e), ((400 * PX, 300 * PX), framing), "{value}");
        assert_eq!(undo_depth(&e), 2, "one step");
    }
}

/// What has to fit is the photo as it is seen: held upright, 3 000 px wide and
/// 4 000 high, it is as wide as the column, not as high.
#[test]
fn a_large_photo_is_scaled_to_the_room_it_is_seen_to_take() {
    let size = |value, fit| frame(&mut put_in(value, (4000, 3000), fit)).0;
    let near = |a: (i64, i64), b: (i64, i64)| {
        assert!(
            (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2,
            "{a:?} {b:?}"
        );
    };
    near(size(1, ImageFit::FitWidth), (COLUMN, COLUMN * 3 / 4));
    near(size(6, ImageFit::FitWidth), (COLUMN * 4 / 3, COLUMN));
    near(size(6, ImageFit::FitPage), (COLUMN * 4 / 3, COLUMN));
    /* A long one: its height is the page's. */
    let tall = frame(&mut put_in(6, (8000, 2000), ImageFit::FitPage)).0;
    near(tall, (PAGE, PAGE / 4));
}

/// Held upright it is upright in Word and in a PDF as well: the turn is in the
/// file, whose picture is the camera's, byte for byte.
#[test]
fn the_saved_file_says_the_turn_and_keeps_the_picture() {
    use std::io::Read;
    let mut e = put_in(6, (400, 300), ImageFit::FitWidth);
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("saved");
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).expect("zip");
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .expect("document")
        .read_to_string(&mut xml)
        .expect("utf-8");
    assert!(xml.contains("<a:xfrm rot=\"5400000\">"), "{xml}");
    let name = zip
        .file_names()
        .find(|n| n.starts_with("word/media/"))
        .expect("a picture")
        .to_string();
    let mut picture = Vec::new();
    zip.by_name(&name)
        .expect("the picture")
        .read_to_end(&mut picture)
        .expect("bytes");
    assert_eq!(picture, photo(6, 400, 300));
    let again = format_docx::read_docx(&bytes).expect("read").document;
    let mut again = tests::test_engine_with_doc(again);
    assert_eq!(frame(&mut again), frame(&mut e));
}

/// Review mode records it like any other picture, and Reject All leaves the
/// document as it was.
#[test]
fn a_recorded_photo_is_upright_too_and_goes_with_a_rejection() {
    let mut e = tests::test_engine_with_doc(text_doc());
    let before = e.undo.current().clone();
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    apply(&mut e, insert(6, (400, 300), ImageFit::FitWidth));
    assert_eq!(frame(&mut e), ((400 * PX, 300 * PX), turned(QUARTER)));
    let rejected = e.undo.current().resolve_all_revisions(false);
    let blocks =
        |doc: &DocumentTree| format!("{:?}", doc.blocks).replace("dirty: true", "dirty: false");
    assert_eq!(blocks(&rejected), blocks(&before));
}

#[test]
fn it_is_upright_in_every_story() {
    for (place, mut e) in every_place() {
        stand_in(&place, &mut e);
        apply(&mut e, insert(8, (40, 30), ImageFit::FitWidth));
        let all = pictures(&mut e);
        let put = all
            .iter()
            .find(|im| im.framing == turned(3 * QUARTER))
            .unwrap_or_else(|| panic!("{place}: {all:?}"));
        assert_eq!(
            (put.width_emu, put.height_emu),
            (40 * PX, 30 * PX),
            "{place}"
        );
    }
}

/// A document that shows a photo as it is stored, as Word does when nobody
/// turned it, opens like that; "Reset picture" knows which way up it was held,
/// and the crop mode gets a file no browser turns.
#[test]
fn the_details_say_how_the_photo_was_held() {
    let details = |doc: DocumentTree| {
        let mut e = tests::test_engine_with_doc(doc);
        let im = the_picture(&mut e);
        let evt = send(
            &mut e,
            Command::GetPictureDetails {
                path: im.path.clone(),
                at: im.at,
                data: true,
                story: Vec::new(),
            },
        );
        let Event::PictureDetails { details } = evt else {
            panic!("{evt:?}");
        };
        (im.framing, details.expect("a picture"))
    };
    let mut doc = with_picture(&text_doc(), EngineBlockPath::top(1));
    let key = doc.media.keys().next().expect("a blob").clone();
    let (framing, png) = details(doc.clone());
    assert_eq!((framing, png.natural_framing), (turned(0), None));

    let mut media = (*doc.media).clone();
    media.get_mut(&key).expect("the blob").data = photo(6, 400, 300).into();
    doc.media = media.into();
    let (framing, held) = details(doc);
    assert_eq!(framing, turned(0));
    assert_eq!(held.natural_framing, Some(turned(QUARTER)));
    assert_eq!(held.data.expect("its file").bytes, photo(1, 400, 300));
}
