//! Issue #1479 — the weights `ts/public/fonts.json` gives a font are those its
//! file names: the shell fetches the file for a document that names one, and the
//! engine draws the text with it.

use text_pipeline::LoadedFont;

const MANIFEST: &str = include_str!("../../../ts/public/fonts.json");
const PUBLIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public");

#[test]
fn the_list_names_the_weights_of_every_variable_font() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).expect("JSON");
    let mut variable = Vec::new();
    for row in manifest["fonts"].as_array().expect("fonts") {
        let of = |key: &str| row[key].as_str().expect("a text").to_string();
        let bytes = std::fs::read(format!("{PUBLIC}/{}", of("url"))).expect("the file");
        let font = LoadedFont::parse(of("id"), bytes).expect("a font");
        let weights = font.named_weights();
        let upright = weights.iter().filter(|face| !face.is_italic());
        let named: Vec<&str> = upright.filter_map(|face| face.family_name()).collect();
        let none = Vec::new();
        let listed = row["weights"].as_array().unwrap_or(&none);
        let listed = listed.iter().map(|weight| {
            let weight = weight.as_str().expect("a name");
            format!("{} {weight}", of("label"))
        });
        assert_eq!(listed.collect::<Vec<_>>(), named, "{}", of("id"));
        if !named.is_empty() {
            variable.push(of("id"));
        }
    }
    assert_eq!(variable, ["cairo"]);
}
