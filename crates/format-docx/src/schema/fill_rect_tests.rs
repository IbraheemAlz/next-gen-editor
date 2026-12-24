//! Issue #869 — `<a:fillRect>`: a picture stretched over a part of its frame,
//! or past it, is one with room around it, or a cropped one.

use super::drawing::scan_drawing;
use super::drawing_patch::patch_drawing;
use super::drawing_patch::tests::{ANCHOR, EFFECT, drawing, object, resize};
use engine::{ImageCrop, InlineKind};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> ImageCrop {
    ImageCrop {
        left,
        top,
        right,
        bottom,
    }
}

/// A picture that says these rectangles.
fn source(rects: &str) -> String {
    const SAID: &str = r#"<a:srcRect l="25000" r="12500"/><a:stretch><a:fillRect/>"#;
    let src = drawing(ANCHOR, "</wp:anchor>", EFFECT);
    assert!(src.contains(SAID));
    src.replace(SAID, rects)
}

fn crop(src: &str) -> ImageCrop {
    scan_drawing(src.as_bytes()).framing.crop
}

#[test]
fn a_picture_covers_its_fill_rectangle() {
    for (rects, want) in [
        /* The middle half of the frame: that is twice as wide as the picture. */
        (
            r#"<a:stretch><a:fillRect l="25000" r="25000"/>"#,
            rect(-50_000, 0, -50_000, 0),
        ),
        /* Past the frame, which cuts it off. */
        (
            r#"<a:stretch><a:fillRect t="-25000" b="-25000"/>"#,
            rect(0, 16_667, 0, 16_667),
        ),
        /* What a crop leaves, over the lower four fifths. */
        (
            r#"<a:srcRect l="20000" b="50000"/><a:stretch><a:fillRect t="20000"/>"#,
            rect(20_000, -12_500, 0, 50_000),
        ),
        /* Cut and moved in on one side: what was cut away stays away. */
        (
            r#"<a:srcRect l="20000"/><a:stretch><a:fillRect l="20000" t="10000"/>"#,
            rect(20_000, -11_111, 0, 0),
        ),
        /* No room left to cover. */
        (
            r#"<a:stretch><a:fillRect l="60000" r="40000"/>"#,
            rect(0, 0, 0, 0),
        ),
    ] {
        assert_eq!(crop(&source(rects)), want, "{rects}");
    }
}

/// A new size leaves the rectangle alone; a new crop is of the whole frame.
#[test]
fn a_new_crop_takes_the_place_of_the_fill_rectangle() {
    let src = source(r#"<a:stretch><a:fillRect l="25000" r="25000"/>"#);
    let mut obj = object(&src);
    let same = patch_drawing(&obj, src.as_bytes());
    assert_eq!(same.as_deref(), Some(src.as_str()));
    resize(&mut obj, 914_400, 457_200);
    let sized = patch_drawing(&obj, src.as_bytes()).expect("another size");
    assert!(
        sized.contains(r#"<a:fillRect l="25000" r="25000"/>"#),
        "{sized}"
    );
    if let InlineKind::Image { framing, .. } = &mut obj.kind {
        framing.crop = rect(10_000, 0, 0, 0);
    }
    let cut = patch_drawing(&obj, sized.as_bytes()).expect("another crop");
    assert!(
        cut.contains(r#"<a:srcRect l="10000"/><a:stretch><a:fillRect/>"#),
        "{cut}"
    );
    assert_eq!(crop(&cut), rect(10_000, 0, 0, 0));
}
