//! The picture of a letter stands where its outline stands: the painter draws
//! small letters from the one and large ones from the other.

use crate::{LoadedFont, OutlineCmd};
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;

/// Every letter of three faces at three sizes: on the baseline, below it,
/// above it and through it.
fn each_letter(check: impl Fn(&LoadedFont, char, f32)) {
    let arabic = "\u{0627}\u{0644}\u{064A}\u{0629}\u{062A}\u{062C}\u{064E}\u{0650}";
    for (file, letters) in [
        ("LiberationSans-Regular.ttf", "Hxgp_'-j"),
        ("NotoNaskhArabic-Regular.ttf", arabic),
        ("Amiri-Regular.ttf", arabic),
    ] {
        let path = format!("{}/../../ts/fonts/{file}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(path).expect("file");
        let font = LoadedFont::parse(file.to_string(), bytes).expect("a font");
        for letter in letters.chars() {
            for px in [14.67, 34.67, 200.0] {
                check(&font, letter, px);
            }
        }
    }
}

/// The painter of #1394 put every letter too low, by its own height.
#[test]
fn a_letter_is_as_high_above_the_baseline_as_its_outline() {
    each_letter(|font, letter, px| {
        let gid = font.glyph_id(letter).expect("the font has it");
        let mut ends = (f32::MIN, f32::MAX);
        for step in font.glyph_outline(gid, px).expect("an outline") {
            if let OutlineCmd::MoveTo([_, y])
            | OutlineCmd::LineTo([_, y])
            | OutlineCmd::QuadTo(_, [_, y])
            | OutlineCmd::CurveTo(_, _, [_, y]) = step
            {
                ends = (ends.0.max(y), ends.1.min(y));
            }
        }
        let mask = font.rasterize(letter, px).expect("a mask");
        let (top, foot) = (mask.top as f32, mask.top as f32 - mask.height as f32);
        /* Whole pixels, and the font fits it to them: the alef of Amiri is up
        to a fourteenth higher than its outline. */
        let near = |a: f32, b: f32| (a - b).abs() <= 2.0 + px / 15.0;
        assert!(
            near(top, ends.0) && near(foot, ends.1),
            "{letter:?} at {px} px: from {top} to {foot}, its outline {ends:?}"
        );
    });
}

/// The mask is made here, not by the library's own renderer, because of a limit
/// (#1394): pixel for pixel the same.
#[test]
fn a_letter_looks_as_the_library_draws_it() {
    each_letter(|font, letter, px| {
        let face = FontRef::from_index(font.data(), 0).expect("a face");
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(face).size(px).hint(true).build();
        let gid = font.glyph_id(letter).expect("the font has it");
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .render(&mut scaler, gid)
            .expect("an image");
        let (mask, place) = (font.rasterize(letter, px).expect("a mask"), image.placement);
        assert_eq!(
            (mask.left, mask.top, mask.width, mask.height),
            (place.left, place.top, place.width, place.height),
            "{letter:?} at {px} px"
        );
        assert!(mask.alpha == image.data, "{letter:?} at {px} px");
    });
}
