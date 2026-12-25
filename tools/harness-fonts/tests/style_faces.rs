//! Issue #474 — the bold and italic files of `ts/public/fonts.json`
//! (`styles`): each is what its row says, of the family it stands under, and
//! can take the regular face's place without moving a line or losing a
//! character. The engine finds them by the name in the file, never by the id.

use harness_fonts::editor_faces;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{FontStack, LoadedFont};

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
    assert!(all.len() >= 24, "only {} files", all.len());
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

/// Text made bold keeps its lines' height and every character it has: the few
/// rare ones a file lacks come from its family's regular face. What only the
/// style file has is drawn in text of its own style alone, or a page would
/// depend on which files other text has loaded.
#[test]
fn a_style_file_stands_beside_its_regular_face() {
    for (id, regular, style, file) in styles() {
        let name = format!("{id}:{style}");
        assert_eq!(file.line_metrics(), regular.line_metrics(), "{name}");
        let (bold, italic) = (file.is_bold(), file.is_italic());
        let differ = |has: &LoadedFont, lacks: &LoadedFont| -> Vec<char> {
            let all = '\0'..=char::MAX;
            all.filter(|&c| has.covers(c) && !lacks.covers(c)).collect()
        };
        let lacks = differ(&regular, &file);
        let common = |c: &&char| matches!(**c, '\0'..='\u{ff}' | '\u{600}'..='\u{6ff}');
        assert_eq!(lacks.iter().find(common), None, "{name}: another font?");
        let more = differ(&file, &regular);
        let faces = [(id.clone(), regular), (name.clone(), file)];
        let faces: HashMap<_, _> = faces.map(|(id, f)| (id, Arc::new(f))).into();
        let fonts = FontStack::from_faces(faces, id.as_str());
        let own = fonts.face(&name).expect("loaded");
        for c in lacks {
            let r = fonts.resolve_cluster_for(own, &c.to_string(), bold, italic);
            let r = r.unwrap_or_else(|| panic!("{name}: nothing draws {c:?}"));
            assert_eq!(r.id, &id, "{name}: {c:?}");
            let made_up = (r.synthesis.faux_bold, r.synthesis.faux_italic);
            assert_eq!(made_up, (bold, italic), "{name}: {c:?}");
        }
        for c in more {
            let other = fonts.resolve_cluster(&c.to_string(), bold, italic);
            assert!(other.is_none_or(|r| r.id != &name), "{name}: {c:?}");
        }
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
