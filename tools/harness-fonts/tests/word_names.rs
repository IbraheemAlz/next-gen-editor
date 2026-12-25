//! Issue #474 — the fonts of Word the font lists offer by their own names
//! (`stands_for` and `document_font` of `ts/public/fonts.json`): each is one the
//! engine draws with that very face, in letters as wide.

use text_pipeline::{ScriptClass, substitution_for};

const MANIFEST: &str = include_str!("../../../ts/public/fonts.json");

#[test]
fn a_font_of_word_in_the_list_is_drawn_with_the_face_it_stands_at() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).expect("JSON");
    let rows = manifest["fonts"].as_array().expect("fonts");
    let label = |id: &serde_json::Value| {
        let row = rows.iter().find(|row| row["id"] == *id);
        row.expect("a face of the list")["label"].clone()
    };
    let own = &manifest["document_font"];
    let mut named = vec![(own["label"].clone(), label(&own["drawn_with"]))];
    named.extend(
        rows.iter()
            .filter(|row| !row["stands_for"].is_null())
            .map(|row| (row["stands_for"].clone(), row["label"].clone())),
    );
    for (name, face) in &named {
        let row = substitution_for(name.as_str().expect("a name"), ScriptClass::Latin);
        let row = row.unwrap_or_else(|| panic!("the engine has nothing for {name}"));
        assert!(row.metric_compatible, "{name}");
        assert_eq!(*name, row.family, "as the font spells it");
        assert_eq!(*face, row.substitutes[0], "{name}");
    }
    named.sort_by_key(|(name, _)| name.to_string());
    let names: Vec<_> = named.iter().filter_map(|(name, _)| name.as_str()).collect();
    let word = [
        "Arial",
        "Calibri",
        "Cambria",
        "Courier New",
        "Georgia",
        "Segoe UI",
        "Times New Roman",
    ];
    assert_eq!(names, word);
}
