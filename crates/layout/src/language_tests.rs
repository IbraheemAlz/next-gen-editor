//! Issue #1454 — text in more than one language: each word in the letters of its
//! own, and no word in two.

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LanguageForms, LoadedFont, Script, ShapingDirection};

use crate::boxes::{SpanFx, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");

fn fonts() -> FontStack {
    let face = |id: &str| {
        let bytes = std::fs::read(format!("{FONTS}/{id}.ttf")).expect(id);
        let font = LoadedFont::parse(id.into(), bytes).expect("a font");
        (id.to_string(), Arc::new(font))
    };
    let faces = ["Amiri-Regular", "Gelasio-Regular"].map(face);
    FontStack::from_faces(HashMap::from(faces), "Gelasio-Regular")
        .with_priority(Script::Arabic, &["Amiri-Regular"])
        .with_priority(Script::Latin, &["Gelasio-Regular"])
}

/// The glyphs of a line of `(text, language)`, as they stand, with their widths.
fn glyphs(parts: &[(&str, &str)]) -> Vec<(u16, i32)> {
    let mut text = String::new();
    let mut spans = Vec::new();
    for &(part, language) in parts {
        let start = text.len() as u32;
        text.push_str(part);
        let language = LanguageForms::of(language);
        spans.push(StyleSpan {
            start,
            end: text.len() as u32,
            px_size: 20.0,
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
            fx: SpanFx {
                language,
                language_cs: language,
                ..SpanFx::default()
            },
        });
    }
    let direction = text_pipeline::first_strong_direction(&text);
    let made = layout_paragraph(ParagraphConfig {
        text: &text,
        fonts: &fonts(),
        inline_objects: &[],
        spans: &spans,
        base_direction: direction.unwrap_or(ShapingDirection::Ltr),
        max_width: 4000.0,
        line_height: 24.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: 20.0,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: None,
        hyphenation: None,
    });
    let glyphs = made.lines[0].runs.iter().flat_map(|run| &run.glyphs);
    glyphs
        .map(|g| (g.id, (g.x_advance * 64.0).round() as i32))
        .collect()
}

fn ids(parts: &[(&str, &str)]) -> Vec<u16> {
    glyphs(parts).iter().map(|glyph| glyph.0).collect()
}

/// Wherever a word changes its language, its letters join, the lam keeps its alef
/// and a mark its letter, as in a word of one language.
#[test]
fn a_word_in_two_languages_keeps_its_letters() {
    for word in ["السلام", "بِسْمِ", "گلاب"] {
        let whole = glyphs(&[(word, "fa")]);
        for (cut, _) in word.char_indices().skip(1) {
            let (head, tail) = word.split_at(cut);
            assert_eq!(
                glyphs(&[(head, "ur"), (tail, "fa")]),
                whole,
                "{head}|{tail}"
            );
            assert_eq!(
                glyphs(&[(head, "fa"), (tail, "ur")]),
                whole,
                "{head}|{tail}"
            );
        }
    }
    let fi = glyphs(&[("office", "tr")]);
    assert_ne!(fi, glyphs(&[("office", "en")]), "the i keeps its dot");
    assert_eq!(glyphs(&[("of", "tr"), ("fice", "en")]), fi);
    assert_eq!(glyphs(&[("off", "tr"), ("i", "en"), ("ce", "ro")]), fi);
}

/// The word goes on in the language it began in, what stands behind it does not.
/// The Urdu 4 of Amiri is glyph 1463, the usual one 260.
#[test]
fn what_stands_behind_the_word_is_in_its_own_language() {
    let four = |parts| ids(parts)[0];
    assert_eq!(four(&[("سلام ۴", "ur")]), 1463);
    assert_eq!(four(&[("سلام ۴", "fa")]), 260);
    assert_eq!(four(&[("سلا", "fa"), ("م ۴", "ur")]), 1463);
    assert_eq!(four(&[("سلا", "ur"), ("م ۴", "fa")]), 260);
    assert_eq!(four(&[("سلام ", "ur"), ("۴", "")]), 260);
    let both = ids(&[("۴", "ur"), (" ", ""), ("۴", "fa"), ("۴", "ur")]);
    assert_eq!(both.iter().filter(|&&id| id == 1463).count(), 2);
    assert_eq!(both.iter().filter(|&&id| id == 260).count(), 1);
}

/// Two scripts side by side are two words.
#[test]
fn a_word_of_another_script_is_in_its_own_language() {
    assert_eq!(
        ids(&[("ab", "tr"), ("س۴", "ur")])[2..],
        ids(&[("س۴", "ur")])
    );
}
