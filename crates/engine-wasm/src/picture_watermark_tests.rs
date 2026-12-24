//! Issue #934 - `SetPictureWatermark` through the dispatcher: behind the text of
//! every page, one step of the history, none for the picture that is there.

use super::*;
use crate::picture_command_tests::{apply, undo_depth};
use render::scene::DisplayCmd;

fn image(bytes: Vec<u8>, width: u32, height: u32) -> bridge::ImageBlob {
    bridge::ImageBlob {
        bytes,
        mime: "image/png".into(),
        width,
        height,
    }
}

fn mark(scale: Option<f32>, washout: bool) -> Command {
    Command::SetPictureWatermark {
        image: Some(image(b"a seal".to_vec(), 200, 100)),
        scale,
        washout,
    }
}

fn two_pages() -> Engine {
    tests::test_engine_with_doc(DocumentTree::from_text("One\n\u{C}\nTwo"))
}

/// On every page: the pictures under its text, by whether they are pale.
fn under_the_text(e: &Engine) -> Vec<Vec<bool>> {
    let pages = e.build_pages(1.0, false, None).expect("layout").0;
    pages
        .iter()
        .map(|page| {
            let cmds = render::scene::build_document_scene(std::slice::from_ref(page), 0.0).cmds;
            cmds.iter()
                .take_while(|c| !matches!(c, DisplayCmd::DrawGlyphRun(_)))
                .filter_map(|c| match c {
                    DisplayCmd::DrawImage { washout, .. } => Some(*washout),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

fn is_there(e: &Engine) -> bool {
    e.page_marks_state().is_some_and(|m| m.picture_watermark)
}

#[test]
fn a_picture_stands_behind_the_text_of_every_page() {
    let mut e = two_pages();
    let before = undo_depth(&e);
    apply(&mut e, mark(None, true));
    assert_eq!(under_the_text(&e), [[true], [true]]);
    assert!(is_there(&e));
    assert_eq!(undo_depth(&e), before + 1);
    /* The same again is no step; another look is one. */
    apply(&mut e, mark(None, true));
    assert_eq!(undo_depth(&e), before + 1);
    apply(&mut e, mark(None, false));
    assert_eq!(under_the_text(&e), [[false], [false]]);
    assert_eq!(undo_depth(&e), before + 2);

    apply(&mut e, Command::SetWatermark { watermark: None });
    assert!(!is_there(&e));
    assert_eq!(under_the_text(&e), [[false; 0], [false; 0]]);
    apply(&mut e, Command::Undo);
    assert!(is_there(&e));
}

#[test]
fn a_size_out_of_range_changes_nothing() {
    let mut e = two_pages();
    let before = undo_depth(&e);
    for scale in [0.0, -1.0, 10.5, f32::MAX, f32::NAN, f32::INFINITY] {
        let evt = crate::picture_command_tests::send(&mut e, mark(Some(scale), true));
        assert!(matches!(evt, Event::Error { .. }), "{scale}: {evt:?}");
    }
    assert!(!is_there(&e));
    assert_eq!(undo_depth(&e), before);
    /* Sizes no picture has come to something that can be drawn. */
    for (w, h) in [(0, 0), (u32::MAX, 1), (1, u32::MAX)] {
        apply(
            &mut e,
            Command::SetPictureWatermark {
                image: Some(image(vec![1], w, h)),
                scale: Some(10.0),
                washout: true,
            },
        );
        assert_eq!(under_the_text(&e).len(), 2);
    }
}

/// Issue #1097 - a photo that was held upright stands upright, as large as the
/// margins allow for what is seen, and says so in the file.
#[test]
fn a_photo_stands_upright() {
    let mut e = two_pages();
    apply(
        &mut e,
        Command::SetPictureWatermark {
            image: Some(bridge::ImageBlob {
                bytes: crate::photo_upright_tests::photo(6, 400, 300),
                mime: "image/jpeg".into(),
                width: 300,
                height: 400,
            }),
            scale: None,
            washout: true,
        },
    );
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let back = format_docx::read_docx(&bytes).expect("reopen").document;
    for doc in [e.undo.current(), &back] {
        let Some(engine::watermark::WatermarkRef::Picture(o)) = doc.shown_watermark() else {
            panic!("no watermark");
        };
        let engine::InlineKind::Image {
            width_emu,
            height_emu,
            framing,
            ..
        } = &o.kind
        else {
            panic!("no picture");
        };
        assert_eq!(framing.rotation, 5_400_000);
        /* The text column (A4, 1 in margins) is what is seen of its height. */
        let column = 9_026 * 635;
        assert!((height_emu - column).abs() <= 127, "{height_emu}");
        assert!((width_emu * 3 - height_emu * 4).abs() < 1_000);
    }
}

/// Issue #1347 - the dialog shows how the picture stands, and changes that
/// without the file: in one step, also after the document is opened again.
#[test]
fn the_picture_that_is_there_gets_another_size_and_colour() {
    let look = |e: &Engine| {
        let picture = e.page_marks_state().and_then(|m| m.picture);
        picture.map(|p| (p.scale.map(|s| (s * 100.0).round()), p.washout))
    };
    let change = |scale, washout| Command::SetPictureWatermark {
        image: None,
        scale,
        washout,
    };
    let mut e = two_pages();
    let none = crate::picture_command_tests::send(&mut e, change(None, true));
    let said = matches!(
        &none,
        Event::Error {
            kind: Some(bridge::ErrorKind::InvalidArgument),
            ..
        }
    );
    assert!(said, "{none:?}");
    assert_eq!(look(&e), None);

    let png = format_pdf::test_images::png_rgba(80, 40, &[120; 80 * 40 * 4]);
    let picture = image(png, 80, 40);
    apply(
        &mut e,
        Command::SetPictureWatermark {
            image: Some(picture.clone()),
            scale: None,
            washout: true,
        },
    );
    assert_eq!(look(&e), Some((None, true)));
    let before = undo_depth(&e);
    apply(&mut e, change(None, true));
    assert_eq!(undo_depth(&e), before, "as it is");
    apply(&mut e, change(Some(0.5), false));
    assert_eq!(undo_depth(&e), before + 1);
    assert_eq!(look(&e), Some((Some(50.0), false)));

    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let mut back = crate::review_record_tests::open(&bytes);
    assert_eq!(look(&back), Some((Some(50.0), false)));
    apply(&mut back, change(Some(3.0), true));
    assert_eq!(look(&back), Some((Some(300.0), true)));
    assert_eq!(under_the_text(&back), [[true], [true]]);
    let doc = back.undo.current();
    let there = doc.picture_watermark_in(&doc.effective_sections());
    assert_eq!(&there.expect("a picture").picture.data[..], picture.bytes);
    apply(&mut back, Command::Undo);
    assert_eq!(look(&back), Some((Some(50.0), false)));
}
