//! Issue #1198 - a picture much higher than wide (a phone's screenshot) is on
//! the page whole: Insert > Picture and a paste say `FitPage`, a picture in
//! pasted markup follows the same rule, and so does its "original size".

use super::picture_command_tests::{apply, send, text_doc, the_picture};
use super::*;

/// The A4 page's text, EMU: 21 x 29.7 cm less an inch on every side.
const COLUMN: i64 = 5_731_510;
const PAGE: i64 = 8_863_330;

/// A phone's screenshot, 1 170 x 2 532 px; only its header is read.
fn screenshot() -> Vec<u8> {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&[0, 0, 0, 13]);
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&1170_u32.to_be_bytes());
    png.extend_from_slice(&2532_u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    png
}

#[track_caller]
fn whole_on_the_page(im: &bridge::ImageRect) {
    let near = |a: i64, b: i64| (a - b).abs() <= 1_000;
    assert!(near(im.height_emu, PAGE), "{im:?}");
    assert!(near(im.width_emu, PAGE * 1170 / 2532), "{im:?}");
    assert!(im.width_emu < COLUMN);
}

#[test]
fn a_screenshot_in_pasted_markup_fits_the_page() {
    let data = engine::base64::encode(&screenshot());
    for size in ["", " width=\"1170\" height=\"2532\"", " width=\"1170\""] {
        let mut e = tests::test_engine_with_doc(text_doc());
        let html = format!("<p><img src=\"data:image/png;base64,{data}\"{size}></p>");
        apply(
            &mut e,
            Command::PasteHtml {
                html,
                media: Vec::new(),
            },
        );
        whole_on_the_page(&the_picture(&mut e));
    }
    /* One that fits keeps the size it asks for. */
    let mut e = tests::test_engine_with_doc(text_doc());
    let html =
        format!("<p><img src=\"data:image/png;base64,{data}\" width=\"117\" height=\"253\"></p>");
    apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let im = the_picture(&mut e);
    assert_eq!((im.width_emu, im.height_emu), (117 * 9_525, 253 * 9_525));
}

/// "Reset size" gives it the size it had when it was put in.
#[test]
fn its_original_size_is_the_one_it_came_in_with() {
    let mut e = tests::test_engine_with_doc(text_doc());
    let image = bridge::ImageBlob {
        bytes: screenshot(),
        mime: "image/png".into(),
        width: 1170,
        height: 2532,
    };
    let insert = Command::InsertImage {
        at: None,
        image,
        fit: bridge::ImageFit::FitPage,
        more: Vec::new(),
        pasted: false,
    };
    apply(&mut e, insert);
    let im = the_picture(&mut e);
    whole_on_the_page(&im);
    let evt = send(
        &mut e,
        Command::GetPictureDetails {
            path: im.path.clone(),
            at: im.at,
            data: false,
            story: Vec::new(),
        },
    );
    let Event::PictureDetails { details } = evt else {
        panic!("{evt:?}");
    };
    /* Known once the shell has decoded the picture: natively there is no
    bitmap, so the rule itself is asked. */
    assert!(details.is_some());
    let room = e.undo.current().text_area_at(&EngineBlockPath::top(0));
    let size = |fit| picture_insert::natural_frame(&screenshot(), (1170, 2532), &room, fit);
    assert_eq!(
        size(bridge::ImageFit::FitPage),
        (im.width_emu, im.height_emu)
    );
    assert_eq!(size(bridge::ImageFit::FitWidth).0, COLUMN);
}
