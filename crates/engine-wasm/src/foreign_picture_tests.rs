//! Issue #1082 - pictures no browser decodes: a frame that names the format
//! wherever a picture can stand, in the picture's own frame, on the page and
//! in the PDF; a TIFF gets a bitmap; the file stays as it came.

use super::*;
use crate::picture_command_tests::{apply, every_place, text_doc, the_picture};
use crate::*;
use bridge::PictureFraming;
use engine::media::media_fingerprint;
use format_pdf::{AlphaMode, prepare_image, test_images};
use render::scene::DisplayCmd;

fn blob(content_type: &str, data: Vec<u8>) -> ImageBlob {
    ImageBlob {
        content_type: content_type.to_string(),
        data: data.into(),
    }
}

/// What the browser gets for `file` as the picture `p` of a document.
fn for_the_browser(file: &ImageBlob) -> Option<(String, Vec<u8>)> {
    let media = Media::from([("p".to_string(), file.clone())]);
    browser_file(&media, "p").map(|(mime, bytes)| (mime, bytes.into_owned()))
}

/// A Macintosh picture: 512 empty bytes, then the picture.
fn pict() -> ImageBlob {
    blob("image/pict", vec![0; 600])
}

/// Put `file` behind every picture of the document. The layout finds out by
/// itself: the caches stay.
pub(crate) fn swap(e: &mut Engine, file: &ImageBlob) {
    let mut doc = e.undo.current().clone();
    for known in doc.media.values_mut() {
        *known = file.clone();
    }
    e.push_edit(doc);
}

pub(crate) fn scene(e: &Engine) -> Vec<DisplayCmd> {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    render::scene::build_document_scene(&pages, 0.0).cmds
}

fn bitmaps(cmds: &[DisplayCmd]) -> usize {
    cmds.iter()
        .filter(|c| matches!(c, DisplayCmd::DrawImage { .. }))
        .count()
}

/// The rectangles of the light frames, as the page shows them.
fn frames(cmds: &[DisplayCmd]) -> Vec<kurbo::Rect> {
    painted(cmds, [0xF7, 0xF7, 0xF7, 255])
}

/// Where the page shows a path filled with `color`.
pub(crate) fn painted(cmds: &[DisplayCmd], color: [u8; 4]) -> Vec<kurbo::Rect> {
    let mut within = vec![kurbo::Affine::IDENTITY];
    let mut out = Vec::new();
    for c in cmds {
        match c {
            DisplayCmd::PushTransform(t) => within.push(*within.last().unwrap() * *t),
            DisplayCmd::PopTransform => {
                within.pop();
            }
            DisplayCmd::DrawPath { item, at }
                if item.visible_fill().and_then(|f| f.as_solid()) == Some(color) =>
            {
                let [x0, y0, x1, y1] = item.transform.map_rect(item.path.bounds().unwrap());
                let rect = kurbo::Rect::new(x0.into(), y0.into(), x1.into(), y1.into());
                let shown = within.last().unwrap();
                out.push(shown.transform_rect_bbox(rect + at.to_vec2()));
            }
            _ => {}
        }
    }
    out
}

/// Two inches by one at a scale of 1.
const FRAME: (f64, f64) = (144.0, 72.0);

#[test]
fn a_picture_nobody_decodes_is_named_wherever_it_stands() {
    for (place, mut e) in every_place() {
        assert_eq!(
            (bitmaps(&scene(&e)), frames(&scene(&e)).len()),
            (1, 0),
            "{place}"
        );
        swap(&mut e, &pict());
        let cmds = scene(&e);
        assert_eq!(bitmaps(&cmds), 0, "{place}: no grey box");
        let [frame] = frames(&cmds)[..] else {
            panic!("{place}: {:?}", frames(&cmds));
        };
        assert!(
            (frame.width() - FRAME.0).abs() < 0.1 && (frame.height() - FRAME.1).abs() < 0.1,
            "{place}: {frame:?}"
        );
        /* It is the picture it was: selected, sized, described like one. */
        let im = the_picture(&mut e);
        assert_eq!(
            (im.width_emu, im.height_emu),
            (1_828_800, 914_400),
            "{place}"
        );
        assert!(!im.media_key.is_empty(), "{place}");
    }
}

#[test]
fn the_frame_stands_as_the_picture_is_cropped_and_turned() {
    let (_, mut e) = every_place().remove(0);
    swap(&mut e, &pict());
    let im = the_picture(&mut e);
    let framing = PictureFraming {
        crop_left: 25_000,
        crop_top: 50_000,
        rotation: 5_400_000,
        ..PictureFraming::default()
    };
    apply(
        &mut e,
        Command::SetImageFraming {
            path: im.path,
            at: im.at,
            framing,
            size: None,
            offset: None,
            story: Vec::new(),
        },
    );
    let im = the_picture(&mut e);
    assert_eq!((im.framing, im.rotation_deg), (framing, 90.0));
    let cmds = scene(&e);
    let [frame] = frames(&cmds)[..] else {
        panic!("{:?}", frames(&cmds));
    };
    /* Turned a quarter: as high as the picture is wide. */
    let scale = f64::from(e.scale());
    let (w, h) = (f64::from(im.rect.w) / scale, f64::from(im.rect.h) / scale);
    assert!(
        (frame.width() - h).abs() < 0.1 && (frame.height() - w).abs() < 0.1,
        "{frame:?}, not {h} x {w}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, DisplayCmd::PushClip { .. }))
    );
}

#[test]
fn what_the_browser_decodes_is_decided_by_the_bytes() {
    let png = test_images::png_rgba(1, 1, &[1, 2, 3, 255]);
    assert_eq!(
        for_the_browser(&blob("image/x-emf", png.clone())),
        Some(("image/x-emf".to_string(), png)),
        "a PNG whatever its type says"
    );
    let mut emf = vec![0; 120];
    emf[0] = 1;
    emf[40..44].copy_from_slice(b" EMF");
    for (file, format) in [
        (blob("image/png", emf), "EMF"),
        (blob("", vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0]), "WMF"),
        (blob("", vec![1, 0, 9, 0, 0, 3, 0, 0]), "WMF"),
        (pict(), "PICT"),
        (blob("image/svg+xml", b"<svg/>".to_vec()), "SVG"),
        (blob("", test_images::tiff_gray16(1, 1, &[7])), "TIFF"),
    ] {
        assert!(super::bitmaps("p", &file).is_empty(), "{format}");
        assert!(for_the_browser(&file).is_none(), "{format}");
        assert!(
            matches!(source(&file), Source::Named(f) if f == format),
            "{format}"
        );
    }
}

#[test]
fn a_tiff_reaches_the_browser_as_a_png_of_the_same_pixels() {
    let grey: Vec<u8> = (0..6).map(|v| v * 40).collect();
    let rgb: Vec<u8> = (0..12).map(|v| v * 20).collect();
    let rgba = [
        10, 20, 30, 255, 40, 50, 60, 0, 70, 80, 90, 128, 1, 2, 3, 255,
    ];
    for (tiff, (w, h)) in [
        (test_images::tiff_gray8(3, 2, &grey), (3, 2)),
        (test_images::tiff_rgb8(2, 2, &rgb), (2, 2)),
        (test_images::tiff_rgba8(2, 2, &rgba), (2, 2)),
    ] {
        let file = blob("image/tiff", tiff.clone());
        assert_eq!(super::bitmaps("p", &file), ["p"]);
        let (kind, png) = for_the_browser(&file).expect("a bitmap");
        assert_eq!(kind, "image/png");
        let read = |data: &[u8]| {
            let p = prepare_image(data, "", AlphaMode::SoftMask, true).expect("decodes");
            (p.width, p.height, p.color, p.data, p.alpha)
        };
        assert_eq!(read(&png), read(&tiff));
        assert_eq!((read(&png).0, read(&png).1), (w, h));
    }
    /* Ink on paper: no ink is white, cyan and black. */
    let cmyk = [0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255];
    let png = format_pdf::tiff_as_png(&test_images::tiff_cmyk8(3, 1, &cmyk)).unwrap();
    let p = prepare_image(&png, "", AlphaMode::SoftMask, true).unwrap();
    assert_eq!(p.data, [255, 255, 255, 0, 255, 255, 0, 0, 0]);
    /* One that breaks off goes as it is: the browser reports it. */
    let mut cut = test_images::tiff_rgb8(2, 2, &rgb);
    cut.truncate(cut.len() - 1);
    if let Some((_, bytes)) = for_the_browser(&blob("image/tiff", cut.clone())) {
        assert!(bytes == cut || bytes.starts_with(b"\x89PNG"));
    }
}

/// A media key says nothing about its file: an undone insert frees it, and the
/// next picture takes it.
#[test]
fn another_file_under_the_same_key_is_another_layout() {
    let doc = crate::picture_command_tests::with_picture(&text_doc(), EngineBlockPath::top(1));
    let key = |file: Option<&ImageBlob>| {
        let mut doc = doc.clone();
        if let Some(file) = file {
            for known in doc.media.values_mut() {
                *known = file.clone();
            }
        }
        let obj = &doc.blocks[1].as_paragraph().unwrap().inline_objects[0];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        hash_drawn(obj, Some(&doc.media), &mut h);
        h.finish()
    };
    let nothing = std::collections::hash_map::DefaultHasher::new().finish();
    assert_eq!(key(None), nothing, "a PNG costs its paragraph nothing");
    let other = blob("image/pict", vec![1; 600]);
    assert_ne!(
        media_fingerprint(&pict().data),
        media_fingerprint(&other.data)
    );
    assert_ne!(key(Some(&pict())), nothing);
    assert_ne!(key(Some(&pict())), key(Some(&other)));
}
