//! Issue #863 — Insert > Emoji offers only what the editor draws: every
//! emoji of the picker's table (`packages/ui/src/emoji.json`) comes out as
//! ONE coloured picture of the shipped colour face, between letters as well as
//! alone. A sequence the face does not know would fall apart into its parts.

use harness_fonts::{DEFAULTS_BY_SCRIPT, LATIN_ID, editor_faces};
use layout::paragraph::{ParagraphConfig, layout_paragraph};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const COLOUR_FACE: &str = "noto-emoji";

/// `(group, name, the emoji)`.
fn offered() -> Vec<(String, String, String)> {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../packages/ui/src/emoji.json"))
            .expect("the emoji table is JSON");
    let text = |v: &serde_json::Value| v.as_str().expect("a text").to_string();
    let character = |code: &str| {
        u32::from_str_radix(code, 16)
            .ok()
            .and_then(char::from_u32)
            .unwrap_or_else(|| panic!("`{code}` is no character"))
    };
    let mut out = Vec::new();
    for group in table["groups"].as_array().expect("groups") {
        for emoji in group["symbols"].as_array().expect("symbols") {
            let code = text(&emoji["code"]);
            let spelled = code.split(' ').map(character).collect();
            out.push((text(&group["name"]), text(&emoji["name"]), spelled));
        }
    }
    out
}

/// The faces the editor has once a document holds an emoji.
fn stack() -> FontStack {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ts/public/fonts/NotoColorEmoji.ttf"
    );
    let colour = std::fs::read(file).expect("the colour face is shipped");
    let mut faces = HashMap::new();
    for (id, bytes) in editor_faces()
        .into_iter()
        .map(|(id, bytes)| (id, bytes.to_vec()))
        .chain([(COLOUR_FACE, colour)])
    {
        let face = LoadedFont::parse(id.to_string(), bytes).expect("parse");
        faces.insert(id.to_string(), Arc::new(face));
    }
    let mut stack = FontStack::from_faces(faces, LATIN_ID);
    for (script, ids) in DEFAULTS_BY_SCRIPT {
        stack.set_priority(*script, ids);
    }
    stack
}

/// The glyphs of `text[at..to]`, each with its face.
fn glyphs(fonts: &FontStack, text: &str, at: usize, to: usize) -> Vec<(String, u16)> {
    let paragraph = layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans: &[layout::boxes::StyleSpan {
            start: 0,
            end: text.len() as u32,
            px_size: 24.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        }],
        base_direction: ShapingDirection::Ltr,
        max_width: 10_000.0,
        line_height: 40.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 24.0,
        tab_stops_px: &[],
        default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    });
    let runs = paragraph.lines.iter().flat_map(|line| &line.runs);
    runs.flat_map(|run| {
        run.glyphs.iter().filter_map(move |g| {
            let byte = (run.source_range.start + g.cluster) as usize;
            (at..to)
                .contains(&byte)
                .then(|| (run.font.to_string(), g.id))
        })
    })
    .collect()
}

#[test]
fn every_offered_emoji_is_one_coloured_picture() {
    let fonts = stack();
    let colour = fonts.face(COLOUR_FACE).expect("the colour face");
    let emoji = offered();
    assert!(emoji.len() > 400, "{}", emoji.len());
    let mut wrong = Vec::new();
    for (group, name, spelled) in &emoji {
        for (before, after) in [("", ""), ("ab ", " cd"), ("\u{0628}", "\u{0628}")] {
            let text = format!("{before}{spelled}{after}");
            let at = before.len();
            let drawn = glyphs(&fonts, &text, at, at + spelled.len());
            let picture = matches!(drawn.as_slice(), [(face, id)]
                if face == COLOUR_FACE && colour.color_glyph(*id).is_some());
            if !picture {
                wrong.push(format!("{group} / {name} in {text:?}: {drawn:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "not one picture each: {wrong:#?}");
}

/// Each once, and each with a name of its own: the buttons are found by it.
#[test]
fn no_emoji_and_no_name_is_offered_twice() {
    let emoji = offered();
    let mut spelled: Vec<&str> = emoji.iter().map(|(_, _, s)| s.as_str()).collect();
    let mut names: Vec<&str> = emoji.iter().map(|(_, n, _)| n.as_str()).collect();
    for list in [&mut spelled, &mut names] {
        let all = list.len();
        list.sort_unstable();
        list.dedup();
        assert_eq!(list.len(), all);
    }
}
