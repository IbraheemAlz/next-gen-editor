//! Issue #851 — Insert > Symbol offers only characters the editor draws.
//!
//! Every character of the picker's table (`packages/ui/src/symbols.json`)
//! is laid out with the faces the editor boots with (`editor_faces`, the
//! `ts/public/fonts.json` manifest) at each place a user inserts it: alone,
//! inside Latin text and inside Arabic text. A character that comes out as
//! glyph 0 is invisible in the document, so it must not be offered (#763).

use harness_fonts::harness_stack_with_substitutes;
use layout::paragraph::{ParagraphConfig, layout_paragraph};
use text_pipeline::{Alignment, FontStack, ShapingDirection, needs_glyph};

struct Offered {
    group: String,
    name: String,
    label: Option<String>,
    ch: char,
}

fn offered() -> Vec<Offered> {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../packages/ui/src/symbols.json"))
            .expect("the symbol table is JSON");
    let groups = table["groups"].as_array().expect("groups");
    groups
        .iter()
        .flat_map(|g| {
            let group = g["name"].as_str().expect("group name").to_string();
            let symbols = g["symbols"].as_array().expect("symbols");
            symbols.iter().map(move |s| {
                let code = s["code"].as_str().expect("code");
                Offered {
                    group: group.clone(),
                    name: s["name"].as_str().expect("name").to_string(),
                    label: s["label"].as_str().map(str::to_string),
                    ch: u32::from_str_radix(code, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or_else(|| panic!("`{code}` is no character")),
                }
            })
        })
        .collect()
}

/// `(glyph id, advance)` of every glyph that stands for byte `at` of `text`.
fn glyphs_at(fonts: &FontStack, text: &str, at: usize) -> Vec<(u16, f32)> {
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
    paragraph
        .lines
        .iter()
        .flat_map(|line| &line.runs)
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(move |g| ((run.source_range.start + g.cluster) as usize, g))
        })
        .filter(|(byte, _)| *byte == at)
        .map(|(_, g)| (g.id, g.x_advance))
        .collect()
}

#[test]
fn every_offered_symbol_is_drawn_in_latin_and_in_arabic_text() {
    let fonts = harness_stack_with_substitutes();
    let mut invisible = Vec::new();
    for symbol in offered() {
        let Offered {
            group, name, ch, ..
        } = &symbol;
        if !needs_glyph(*ch) {
            continue;
        }
        for (place, before, after) in [
            ("alone", "", ""),
            ("in Latin text", "ab ", " cd"),
            (
                "in Arabic text",
                "\u{0645}\u{0646} ",
                " \u{0625}\u{0644}\u{0649}",
            ),
            ("after an Arabic letter", "\u{0628}", ""),
        ] {
            let text = format!("{before}{ch}{after}");
            /* Where the user-perceived character it belongs to starts: a
            combining mark is part of the letter (or space) before it. */
            let at = text_pipeline::grapheme_boundaries(&text)
                .take_while(|&b| b <= before.len())
                .last()
                .unwrap_or(0);
            let glyphs = glyphs_at(&fonts, &text, at);
            if glyphs.is_empty() || glyphs.iter().any(|(id, _)| *id == 0) {
                invisible.push(format!("{group} / {name} (U+{:04X}) {place}", *ch as u32));
            }
        }
    }
    assert!(
        invisible.is_empty(),
        "the picker offers characters no shipped face draws: {invisible:#?}"
    );
}

/// What draws nothing (a space, a joiner, a direction mark) can only be
/// picked by its name: the table gives its button a label, and only those.
/// A space still moves the text behind it.
#[test]
fn characters_that_paint_nothing_are_labelled() {
    let fonts = harness_stack_with_substitutes();
    for symbol in offered() {
        let Offered {
            name, label, ch, ..
        } = &symbol;
        assert_eq!(
            label.is_some(),
            !needs_glyph(*ch),
            "{name} (U+{:04X}): a label is for a character that paints nothing",
            *ch as u32
        );
        if ch.is_whitespace() {
            let advance: f32 = glyphs_at(&fonts, &format!("a{ch}b"), 1)
                .iter()
                .map(|(_, advance)| advance)
                .sum();
            assert!(advance > 0.0, "{name} takes no room");
        }
    }
}
