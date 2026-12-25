//! Issue #1449 — a row of signs read from the right (`" ("` between a number
//! and a Latin word) keeps its order in every shipped face, its pairs kerned or
//! not. A new version of rustybuzz: these tests say whether the way around it in
//! [`super::switched`] still holds. Issue #1497 — and its distance to the word in
//! front of it ([`super::sign_moves_by`]).

use super::*;

/// The faces of `ts/public/fonts`, the pictures of the emoji left out.
fn shipped() -> Vec<(String, LoadedFont)> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
    let files = std::fs::read_dir(folder).expect("the fonts");
    let mut faces: Vec<_> = files
        .map(|file| file.expect("a file").path())
        .filter(|path| path.extension().is_some_and(|e| e == "ttf" || e == "otf"))
        .map(|path| {
            let name = path.file_stem().expect("a name");
            (name.to_string_lossy().into_owned(), path)
        })
        .filter(|(name, _)| !name.contains("Emoji"))
        .map(|(name, path)| {
            let bytes = std::fs::read(&path).expect("a face");
            let face = LoadedFont::parse(name.clone(), bytes).expect("a face");
            (name, face)
        })
        .collect();
    faces.sort_by(|a, b| a.0.cmp(&b.0));
    faces
}

#[test]
fn a_row_of_signs_keeps_its_order_in_every_shipped_face() {
    let faces = shipped();
    let old_table = |(_, f): &&(String, LoadedFont)| f.face_rustybuzz().tables().kern.is_some();
    assert!(faces.len() > 20 && faces.iter().filter(old_table).count() >= 8);
    let rows = [
        " (", ") ", " (\"", "] - [", " / ", "% (", "\u{ab} ", "?! ", "12 (3)",
    ];
    for (name, font) in &faces {
        for text in rows {
            for direction in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
                let whole = 0..text.len() as u32;
                let shaped = |off: bool| {
                    let no_kerning = match off {
                        true => std::slice::from_ref(&whole),
                        false => &[],
                    };
                    let context = ShapeContext {
                        no_kerning,
                        ..ShapeContext::default()
                    };
                    let run = shape_text_in_context(font, text, direction, 24.0, context);
                    let glyph = |g: &ShapedGlyph| (g.cluster, g.glyph_id);
                    run.glyphs.iter().map(glyph).collect::<Vec<_>>()
                };
                let (apart, kerned) = (shaped(true), shaped(false));
                assert_eq!(apart, kerned, "{name}, {text:?}, {direction:?}");
                let mut read: Vec<u32> = apart.iter().map(|g| g.0).collect();
                if direction == ShapingDirection::Rtl {
                    read.reverse();
                }
                assert!(read.is_sorted(), "{name}, {text:?}, {direction:?}");
            }
        }
    }
}

/// The pairs themselves stay apart, in both directions, in one text or in a part
/// of it: every glyph is as wide as the face says.
#[test]
fn nothing_is_kerned_where_kerning_is_off() {
    let faces = shipped();
    for (name, font) in faces.iter().filter(|(n, _)| n.starts_with("Liberation")) {
        let face = font.face_rustybuzz();
        let scale = 24.0 / face.units_per_em() as f32;
        for direction in [ShapingDirection::Ltr, ShapingDirection::Rtl] {
            let text = "AVAVA To";
            let whole = 0..text.len() as u32;
            let context = ShapeContext {
                no_kerning: std::slice::from_ref(&whole),
                ..ShapeContext::default()
            };
            let run = shape_text_in_context(font, text, direction, 24.0, context);
            for g in &run.glyphs {
                let id = rustybuzz::ttf_parser::GlyphId(g.glyph_id as u16);
                let own = face.glyph_hor_advance(id).expect("a width") as f32 * scale;
                assert!((g.x_advance - own).abs() < 0.01, "{name}, {direction:?}");
            }
        }
    }
}

/// The width the face gives a glyph, in pixels.
fn own_width(font: &LoadedFont, g: &ShapedGlyph) -> f32 {
    let face = font.face_rustybuzz();
    let own = face.glyph_hor_advance(GlyphId(g.glyph_id as u16));
    f32::from(own.expect("a width")) * PX / face.units_per_em() as f32
}

const PX: f32 = 100.0;

/// Read from the right, the first sign of a pair stands beside the word in front
/// of it. What follows the sign moves that word's neighbour nowhere: the space
/// between the two is that of the sign alone, in every shipped face.
#[test]
fn a_sign_keeps_its_distance_to_the_word_in_front_of_it() {
    let signs = [
        '"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}', '\u{ab}', '\u{bb}', '(', ')',
        '[', ']', '.', ',', ':', ';', '!', '?', '\u{60c}', '\u{61b}', '\u{61f}', '-', '%',
        '\u{2026}',
    ];
    for (name, font) in &shipped() {
        for pair in signs.iter().flat_map(|a| signs.map(|b| [*a, b])) {
            let text: String = pair.iter().collect();
            let run = shape_text(font, &text, ShapingDirection::Rtl, PX);
            let first = run.glyphs.last().expect("a glyph");
            let place = first.x_advance - first.x_offset;
            let off = place - own_width(font, first);
            assert!(off.abs() < 0.2, "{name}, {text}: {off}");
        }
    }
}

/// The pair itself stands as close as the font wants it, and text read from the
/// left is as it was.
#[test]
fn the_full_stop_comes_under_the_quotation_mark() {
    let faces = shipped();
    let (_, cairo) = faces
        .iter()
        .find(|(n, _)| n == "Cairo-Regular")
        .expect("Cairo");
    let gap = |direction| {
        let run = shape_text(cairo, "\".", direction, PX);
        let [left, right] = &run.glyphs[..] else {
            panic!("two glyphs")
        };
        let between = left.x_advance + right.x_offset - left.x_offset;
        between - own_width(cairo, left)
    };
    let (from_the_left, from_the_right) = (gap(ShapingDirection::Ltr), gap(ShapingDirection::Rtl));
    assert!(from_the_left < -10.0, "{from_the_left}");
    assert!(
        (from_the_left - from_the_right).abs() < 0.2,
        "{from_the_right}"
    );
}
