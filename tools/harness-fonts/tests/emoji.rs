//! Issue #863 — Insert > Emoji offers only what the editor draws: every
//! emoji of the picker's table (`packages/ui/src/emoji.json`) comes out as
//! ONE coloured picture of the shipped colour face, between letters as well as
//! alone. A sequence the face does not know would fall apart into its parts.
//!
//! Issue #908 — that face comes in parts (`tools/emoji-font`), and the shell
//! loads one of those that have all of an emoji: each of them draws it alone.

use harness_fonts::{DEFAULTS_BY_SCRIPT, LATIN_ID, editor_faces};
use layout::paragraph::{ParagraphConfig, layout_paragraph};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::test_fonts::emoji_faces;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection, needs_glyph};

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

/// The parts of the colour face.
fn parts() -> Vec<Arc<LoadedFont>> {
    let parse = |(id, bytes)| Arc::new(LoadedFont::parse(id, bytes).expect("parse"));
    emoji_faces().into_iter().map(parse).collect()
}

/// The faces the editor has once a document holds an emoji: those of the boot
/// and `colour`.
fn stack(colour: &[Arc<LoadedFont>]) -> FontStack {
    let mut faces = HashMap::new();
    for (id, bytes) in editor_faces() {
        let face = LoadedFont::parse(id.to_string(), bytes.to_vec()).expect("parse");
        faces.insert(id.to_string(), Arc::new(face));
    }
    for face in colour {
        faces.insert(face.id().to_string(), face.clone());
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

/// Whether `text[at..to]` is one picture, and what it is.
fn one_picture(fonts: &FontStack, text: &str, at: usize, to: usize) -> Result<(), String> {
    let drawn = glyphs(fonts, text, at, to);
    let coloured = |face: &String, id| {
        fonts
            .face(face)
            .is_some_and(|f| f.color_glyph(id).is_some())
    };
    match drawn.as_slice() {
        [(face, id)] if coloured(face, *id) => Ok(()),
        _ => Err(format!("{text:?}: {drawn:?}")),
    }
}

#[test]
fn every_offered_emoji_is_one_coloured_picture() {
    let fonts = stack(&parts());
    let emoji = offered();
    assert!(emoji.len() > 400, "{}", emoji.len());
    let mut wrong = Vec::new();
    for (_, _, spelled) in &emoji {
        for (before, after) in [("", ""), ("ab ", " cd"), ("\u{0628}", "\u{0628}")] {
            let text = format!("{before}{spelled}{after}");
            let at = before.len();
            wrong.extend(one_picture(&fonts, &text, at, at + spelled.len()).err());
        }
    }
    assert!(wrong.is_empty(), "not one picture each: {wrong:#?}");
}

/// Issue #908 — any part that has all characters of an emoji draws it, so it
/// does not matter which one is there; and there is one.
#[test]
fn a_part_with_all_of_an_emoji_draws_it_alone() {
    let sequences = [
        "\u{1F469}\u{200D}\u{1F680}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F469}\u{200D}\u{2764}\u{FE0F}\u{200D}\u{1F468}",
        "\u{1F3C3}\u{1F3FE}\u{200D}\u{2640}\u{FE0F}\u{200D}\u{27A1}\u{FE0F}",
        "\u{2764}\u{FE0F}\u{200D}\u{1F525}",
        "\u{1F43B}\u{200D}\u{2744}\u{FE0F}",
        "\u{1F1F8}\u{1F1E6}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
        "\u{1F3F4}\u{200D}\u{2620}\u{FE0F}",
        "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
        "#\u{FE0F}\u{20E3}",
    ];
    let offered = offered().into_iter().map(|(_, _, emoji)| emoji);
    let emoji: Vec<String> = offered.chain(sequences.map(String::from)).collect();
    let mut found = vec![false; emoji.len()];
    for part in parts() {
        let fonts = stack(std::slice::from_ref(&part));
        for (emoji, found) in emoji.iter().zip(&mut found) {
            let has_all = emoji
                .chars()
                .filter(|&c| needs_glyph(c))
                .all(|c| part.covers(c));
            if has_all {
                *found = true;
                one_picture(&fonts, emoji, 0, emoji.len())
                    .unwrap_or_else(|e| panic!("{} alone: {e}", part.id()));
            }
        }
    }
    let missing: Vec<_> = emoji.iter().zip(&found).filter(|(_, f)| !**f).collect();
    assert!(missing.is_empty(), "in no part: {missing:?}");
}

/// Issue #908 — an emoji costs one download of at most 2 MB (the whole face is
/// 11 MB), and the characters two parts share make them hardly larger.
#[test]
fn the_parts_are_small() {
    const WHOLE: usize = 11_020_136;
    let sizes: Vec<usize> = emoji_faces().iter().map(|(_, bytes)| bytes.len()).collect();
    assert!(sizes.iter().all(|&size| size <= 2_000_000), "{sizes:?}");
    let all: usize = sizes.iter().sum();
    assert!((WHOLE..=WHOLE / 100 * 105).contains(&all), "{all}");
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
