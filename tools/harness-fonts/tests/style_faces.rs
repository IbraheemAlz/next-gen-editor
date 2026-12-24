//! Issue #474 — the bold and italic files of `ts/public/fonts.json`
//! (`styles`): each is what its row says, of the family it stands under, and
//! can take the regular face's place without moving a line or losing a
//! character. The engine finds them by the name in the file, never by the id.

use harness_fonts::editor_faces;
use text_pipeline::LoadedFont;

const PUBLIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public");

fn face(id: &str, url: &serde_json::Value) -> LoadedFont {
    let url = url.as_str().expect("a file");
    let bytes = std::fs::read(format!("{PUBLIC}/{url}"))
        .unwrap_or_else(|e| panic!("`{id}` names {url}: {e}"));
    LoadedFont::parse(id.to_string(), bytes).unwrap_or_else(|e| panic!("{url}: {e:?}"))
}

/// `(family id, its regular face, the style's key, the style's file)`.
fn styles() -> Vec<(String, LoadedFont, String, LoadedFont)> {
    let manifest = std::fs::read(format!("{PUBLIC}/fonts.json")).expect("fonts.json");
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).expect("JSON");
    let mut out = Vec::new();
    for row in manifest["fonts"].as_array().expect("fonts") {
        let id = row["id"].as_str().expect("an id");
        for (style, url) in row["styles"].as_object().into_iter().flatten() {
            out.push((
                id.to_string(),
                face(id, &row["url"]),
                style.clone(),
                face(id, url),
            ));
        }
    }
    out
}

#[test]
fn a_style_file_is_what_its_row_says() {
    let all = styles();
    assert_eq!(all.len(), 10, "Liberation Sans, Serif, Mono; Noto Naskh");
    for (id, regular, style, file) in &all {
        let declared = match style.as_str() {
            "bold" => (true, false),
            "italic" => (false, true),
            "bold_italic" => (true, true),
            other => panic!("`{id}`: the shell knows no `{other}`"),
        };
        assert_eq!((file.is_bold(), file.is_italic()), declared, "{id} {style}");
        assert!(!regular.is_bold() && !regular.is_italic(), "{id}");
        let shared = |name: &String| regular.family_names().contains(name);
        assert!(
            file.family_names().iter().any(shared),
            "{id} {style} belongs to {:?}, not to {:?}",
            file.family_names(),
            regular.family_names()
        );
    }
}

/// Text made bold keeps its lines' height and every character it has.
#[test]
fn a_style_file_draws_what_its_regular_face_draws() {
    let private = |ch: char| matches!(u32::from(ch), 0xE000..=0xF8FF | 0xF_0000..);
    for (id, regular, style, file) in styles() {
        assert_eq!(file.line_metrics(), regular.line_metrics(), "{id} {style}");
        let differs: Vec<char> = ('\0'..=char::MAX)
            .filter(|&ch| !private(ch) && file.covers(ch) != regular.covers(ch))
            .collect();
        assert!(differs.is_empty(), "{id} {style}: {differs:?}");
    }
}

/// No style file is among the faces the shell loads at boot.
#[test]
fn the_boot_faces_are_regular_ones() {
    for (id, bytes) in editor_faces() {
        let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("parse");
        assert!(!face.is_bold() && !face.is_italic(), "{id}");
    }
}
