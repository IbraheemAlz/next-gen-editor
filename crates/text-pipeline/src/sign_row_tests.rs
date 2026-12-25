//! Issue #1449 — a row of signs read from the right (`" ("` between a number
//! and a Latin word) keeps its order in every shipped face, its pairs kerned or
//! not. A new version of rustybuzz: these tests say whether the way around it in
//! [`super::switched_off`] still holds.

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
