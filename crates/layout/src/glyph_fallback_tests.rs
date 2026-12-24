//! Issue #790 — a character the face of its run has no glyph for is drawn
//! by a loaded face that has one, as Word does it. Before, one face shaped
//! every character of a piece, and what it lacked became `.notdef`: an
//! arrow typed into Arabic text, a letter Noto Naskh does not have, Hebrew
//! in a run named "Calibri" were all invisible.

use super::*;
use crate::boxes::StyleSpan;
use std::collections::HashMap;
use std::sync::Arc;

const PX: f32 = 24.0;

fn stack(faces: &[(&str, &[u8])]) -> FontStack {
    let loaded = faces
        .iter()
        .map(|(id, bytes)| {
            let face = text_pipeline::LoadedFont::parse((*id).into(), bytes.to_vec());
            ((*id).to_string(), Arc::new(face.expect("font")))
        })
        .collect::<HashMap<_, _>>();
    FontStack::from_faces(loaded, "liberation")
        .with_priority(Script::Arabic, &["amiri", "noto-naskh"])
        .with_priority(Script::Latin, &["liberation"])
        .with_priority(Script::Common, &["liberation"])
}

const LIBERATION: (&str, &[u8]) = (
    "liberation",
    include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
);
const AMIRI: (&str, &[u8]) = (
    "amiri",
    include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
);
const NOTO_NASKH: (&str, &[u8]) = (
    "noto-naskh",
    include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
);
const CARLITO: (&str, &[u8]) = (
    "carlito",
    include_bytes!("../../../ts/public/fonts/Carlito-Regular.ttf"),
);

fn span(text: &str, family: Option<&str>, bold: bool) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: text.len() as u32,
        px_size: PX,
        color: [0, 0, 0, 255],
        bold,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: family.map(str::to_string),
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
    }
}

fn line(fonts: &FontStack, text: &str, spans: &[StyleSpan], rtl: bool) -> LineBox {
    let cfg = ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: if rtl {
            ShapingDirection::Rtl
        } else {
            ShapingDirection::Ltr
        },
        max_width: 10_000.0,
        line_height: 40.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        font_line: None,
        hyphenation: None,
    };
    build_line(&cfg, &paragraph_bidi(&cfg), 0, text.len())
}

/// Every run in logical order: `(its text, its face, its glyph ids)`.
fn runs<'t>(line: &LineBox, text: &'t str) -> Vec<(&'t str, String, Vec<u16>)> {
    let mut out: Vec<_> = line
        .runs
        .iter()
        .map(|r| {
            let range = r.source_range.start as usize..r.source_range.end as usize;
            (
                range.start,
                (
                    &text[range],
                    r.font.clone(),
                    r.glyphs.iter().map(|g| g.id).collect(),
                ),
            )
        })
        .collect();
    out.sort_by_key(|(start, _)| *start);
    out.into_iter().map(|(_, run)| run).collect()
}

#[test]
fn an_arrow_in_arabic_text_is_drawn_by_the_face_that_has_it() {
    let fonts = stack(&[LIBERATION, AMIRI]);
    let text = "\u{0645}\u{0646} \u{2192} \u{0625}\u{0644}\u{0649}";
    let line = line(&fonts, text, &[span(text, None, false)], true);
    let runs = runs(&line, text);
    let faces: Vec<(&str, &str)> = runs.iter().map(|(t, f, _)| (*t, f.as_str())).collect();
    assert_eq!(
        faces,
        vec![
            ("\u{0645}\u{0646} ", "amiri"),
            ("\u{2192}", "liberation"),
            (" \u{0625}\u{0644}\u{0649}", "amiri"),
        ],
    );
    assert!(
        runs.iter().all(|(_, _, ids)| !ids.contains(&0)),
        "every character is drawn: {runs:?}"
    );
}

/// The letters around the seam keep the forms they take beside a letter of
/// their own face: the shaper sees the neighbour as context.
#[test]
fn a_letter_from_another_face_still_joins_its_neighbours() {
    let fonts = stack(&[LIBERATION, NOTO_NASKH, AMIRI]);
    /* BEH WITH SMALL MEEM ABOVE (Unicode 14): Amiri has it, Noto lacks it. */
    let beh = "\u{0628}";
    let rare = "\u{08B6}";
    let text = format!("{beh}{rare}{beh}");
    let named = [span(&text, Some("Noto Naskh Arabic"), false)];
    let mixed = line(&fonts, &text, &named, true);
    let mixed = runs(&mixed, &text);
    assert_eq!(
        mixed
            .iter()
            .map(|(t, f, _)| (*t, f.as_str()))
            .collect::<Vec<_>>(),
        vec![(beh, "noto-naskh"), (rare, "amiri"), (beh, "noto-naskh")],
    );

    let plain = beh.repeat(3);
    let whole = line(
        &fonts,
        &plain,
        &[span(&plain, Some("Noto Naskh Arabic"), false)],
        true,
    );
    let by_byte = |at: u32| -> Vec<u16> {
        whole.runs[0]
            .glyphs
            .iter()
            .filter(|g| g.cluster == at)
            .map(|g| g.id)
            .collect()
    };
    assert_eq!(
        mixed[0].2,
        by_byte(0),
        "the first BEH keeps its initial form"
    );
    assert_eq!(mixed[2].2, by_byte(4), "the last BEH keeps its final form");

    let alone = line(&fonts, rare, &[span(rare, Some("amiri"), false)], true);
    assert_ne!(
        mixed[1].2,
        runs(&alone, rare)[0].2,
        "the letter between them is not drawn isolated"
    );
}

#[test]
fn a_mark_goes_with_the_letter_it_sits_on() {
    let fonts = stack(&[LIBERATION, NOTO_NASKH, AMIRI]);
    let marked = "\u{08B6}\u{064E}";
    let text = format!("\u{0628}{marked}\u{0628}");
    let line = line(
        &fonts,
        &text,
        &[span(&text, Some("Noto Naskh Arabic"), false)],
        true,
    );
    let runs = runs(&line, &text);
    assert_eq!(runs[1].0, marked);
    assert_eq!(runs[1].1, "amiri");
    assert!(runs.iter().all(|(_, _, ids)| !ids.contains(&0)), "{runs:?}");
}

#[test]
fn hebrew_in_a_run_named_calibri_is_drawn_by_a_hebrew_capable_face() {
    let fonts = stack(&[LIBERATION, CARLITO]);
    let text = "\u{05E9}\u{05DC}\u{05D5}\u{05DD}";
    let line = line(&fonts, text, &[span(text, Some("Calibri"), true)], true);
    assert_eq!(line.runs.len(), 1);
    assert_eq!(line.runs[0].font, "liberation");
    assert!(line.runs[0].glyphs.iter().all(|g| g.id != 0));
    assert!(
        line.runs[0].attrs.faux_bold,
        "the face it falls back to is regular: bold is synthesized on it"
    );
}

/// The line breaker measures what is painted.
#[test]
fn the_width_probe_measures_the_face_that_draws() {
    let fonts = stack(&[LIBERATION, AMIRI]);
    let text = "\u{0645}\u{0646} \u{2192} \u{2260} \u{0625}\u{0644}\u{0649}";
    let spans = [span(text, None, false)];
    let line = line(&fonts, text, &spans, true);
    let painted: f32 = line
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter())
        .map(|g| g.x_advance)
        .sum();
    let probed = measure_text(&fonts, text, 0, &spans, ShapingDirection::Rtl, &[]);
    assert!(
        (painted - probed).abs() < 0.01,
        "painted {painted}, probed {probed}"
    );
}

/// Nothing loaded has it: it stays where it is, in one run, undrawn (the
/// PDF export and the font report say so).
#[test]
fn a_character_no_face_has_does_not_split_its_run() {
    let fonts = stack(&[LIBERATION, AMIRI]);
    let text = "ab \u{4E2D}\u{6587}";
    let line = line(&fonts, "abc", &[span("abc", None, false)], false);
    assert_eq!(line.runs.len(), 1);
    let cjk = self::line(&fonts, text, &[span(text, None, false)], false);
    assert!(cjk.runs.iter().all(|r| r.font == "liberation"));
    assert!(!fonts.draws('\u{4E2D}'));
}

/// What a face draws nothing for on purpose is no missing glyph: spaces,
/// joiners, direction marks and the soft hyphen never change the face.
#[test]
fn invisible_characters_never_change_the_face() {
    for c in [
        ' ', '\u{A0}', '\t', '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{AD}',
        '\u{2028}', '\u{202A}', '\u{2066}', '\u{FE0F}', '\u{FFFC}', '\u{061C}',
    ] {
        assert!(!text_pipeline::needs_glyph(c), "U+{:04X}", c as u32);
    }
    for c in [
        'a', '\u{0628}', '\u{064E}', '\u{2192}', '\u{20C1}', '\u{2011}',
    ] {
        assert!(text_pipeline::needs_glyph(c), "U+{:04X}", c as u32);
    }
}
