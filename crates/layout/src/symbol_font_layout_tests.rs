//! Issue #730 — the symbol-font code pages in the line composer: a run set
//! in Symbol / Wingdings that no loaded face answers to draws the Unicode
//! character each code stands for (one caret stop per code, the stored
//! bytes as its source range), a list marker no face draws paints the
//! visible stand-in, and a stack that DOES hold a face of that name
//! shapes the text exactly as stored.

use super::*;
use crate::boxes::StyleSpan;
use engine::run_content::UNKNOWN_SYMBOL;
use std::collections::HashMap;
use std::sync::Arc;

const PX: f32 = 10.0;
const LIBERATION: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");

fn stack_with(extra: &[&str]) -> FontStack {
    let face = |id: &str| {
        Arc::new(text_pipeline::LoadedFont::parse(id.into(), LIBERATION.to_vec()).expect("font"))
    };
    let mut faces = HashMap::new();
    faces.insert("latin".to_string(), face("latin"));
    for id in extra {
        faces.insert((*id).to_string(), face(id));
    }
    FontStack::from_faces(faces, "latin")
}

fn span(len: usize, family: Option<&str>) -> StyleSpan {
    StyleSpan {
        start: 0,
        end: len as u32,
        px_size: PX,
        color: [0, 0, 0, 255],
        bold: false,
        italic: false,
        underline: engine::UnderlineStyle::None,
        strike: false,
        bg_color: None,
        font_family: family.map(str::to_string),
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

fn lay(
    fonts: &FontStack,
    text: &str,
    family: Option<&str>,
    marker: Option<&str>,
    max_width: f32,
) -> ParagraphBox {
    layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans: &[span(text.len(), family)],
        base_direction: ShapingDirection::Ltr,
        max_width,
        line_height: 14.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 36.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 18.0,
        marker_text: marker.map(Into::into),
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: Default::default(),
        font_line: None,
    })
}

/// The run of `para`'s first line whose source range is `range`.
fn run_at(para: &ParagraphBox, range: std::ops::Range<u32>) -> &VisualRun {
    para.lines[0]
        .runs
        .iter()
        .find(|r| r.source_range == range)
        .unwrap_or_else(|| {
            panic!(
                "no run over {range:?}: {:?}",
                para.lines[0]
                    .runs
                    .iter()
                    .map(|r| r.source_range.clone())
                    .collect::<Vec<_>>()
            )
        })
}

/// Acceptance (#730): Word's default bullet — a run in Symbol whose text is
/// U+F0B7 — paints the bullet glyph (the unmapped private-use code has no
/// glyph in any shipped face), as ONE caret stop over its three stored
/// bytes. The rest of the run is in the same face, so a bare `x` is the
/// glyph at Symbol's 0x78 — xi — as in Word.
#[test]
fn a_symbol_run_draws_the_bullet_its_code_stands_for() {
    let fonts = stack_with(&[]);
    let latin = fonts.face("latin").unwrap();
    let bullet = latin.glyph_id('\u{2022}').expect("Liberation has a bullet");
    assert!(latin.glyph_id('\u{F0B7}').is_none());
    let text = "\u{F0B7} x";
    let para = lay(&fonts, text, Some("symbol"), None, 1000.0);
    let run = run_at(&para, 0..3);
    assert_eq!(run.glyphs.len(), 1);
    assert_eq!(run.glyphs[0].id, bullet);
    assert_eq!(
        run.glyphs[0].cluster, 0,
        "the caret stop is the code's start"
    );
    assert!(run.glyphs[0].x_advance > 0.0 && !run.glyphs[0].synthetic);
    assert_eq!(run.font, "latin");
    /* The rest is in Symbol too: the space stays, `x` is xi. */
    let rest: Vec<u16> = para.lines[0]
        .runs
        .iter()
        .filter(|r| r.source_range.start >= 3)
        .flat_map(|r| r.glyphs.iter().map(|g| g.id))
        .collect();
    assert_eq!(
        rest,
        [' ', '\u{03BE}']
            .map(|c| latin.glyph_id(c).unwrap())
            .to_vec()
    );
    /* The width probe agrees with what the line shapes. */
    let measured = measure_text(
        &fonts,
        text,
        0,
        &[span(text.len(), Some("symbol"))],
        ShapingDirection::Ltr,
        &[],
        None,
    );
    assert!(
        (measured - para.lines[0].width).abs() < 0.01,
        "probe {measured} vs line {}",
        para.lines[0].width
    );
}

/// The same text in any other face, or in none, is the private-use code:
/// it is not read through the table, so no bullet — issue #861: the visible
/// stand-in, like any character no face draws. A loaded face NAMED Symbol
/// shapes the code as stored (its own cmap decides).
#[test]
fn only_an_unloaded_symbol_font_is_read_through_the_table() {
    let text = "\u{F0B7}";
    let stand_in = |fonts: &FontStack| {
        let latin = fonts.face("latin").unwrap();
        vec![latin.glyph_id(UNKNOWN_SYMBOL).expect("stand-in glyph")]
    };
    let ids = |para: &ParagraphBox| -> Vec<u16> {
        para.lines[0]
            .runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id))
            .collect()
    };
    for family in [None, Some("Courier New"), Some("Calibri")] {
        let fonts = stack_with(&[]);
        let para = lay(&fonts, text, family, None, 1000.0);
        assert_eq!(ids(&para), stand_in(&fonts), "{family:?}");
        assert_eq!(para.lines[0].runs[0].reads_as, None);
    }
    let fonts = stack_with(&["symbol"]);
    let para = lay(&fonts, text, Some("symbol"), None, 1000.0);
    let run = para.lines[0].runs.first().expect("run");
    assert_eq!(run.font, "symbol", "the loaded face shapes it");
    assert_eq!(ids(&para), stand_in(&fonts), "its cmap has no U+F0B7");
}

/// A mapped character no loaded face draws (a Wingdings arrowhead, the
/// shipped faces have no Dingbats) paints the visible stand-in — like a
/// `<w:sym>` — and each code is its own caret stop even in a run of
/// several.
#[test]
fn a_symbol_with_no_glyph_in_any_face_draws_the_stand_in() {
    let fonts = stack_with(&[]);
    let latin = fonts.face("latin").unwrap();
    assert!(latin.glyph_id('\u{27A2}').is_none());
    let stand_in = latin.glyph_id(UNKNOWN_SYMBOL).expect("stand-in glyph");
    let text = "\u{F0D8}\u{F0A7}";
    let para = lay(&fonts, text, Some("Wingdings"), None, 1000.0);
    let arrow = run_at(&para, 0..3);
    assert_eq!(arrow.glyphs[0].id, stand_in);
    /* U+F0A7 in Wingdings is the small square, which Liberation draws. */
    let square = run_at(&para, 3..6);
    assert_eq!(square.glyphs[0].id, latin.glyph_id('\u{25AA}').unwrap());
    /* A bare ASCII code in the face reads as the glyph at that code. */
    let bare = lay(&fonts, "l", Some("wingdings"), None, 1000.0);
    assert_eq!(
        run_at(&bare, 0..1).glyphs[0].id,
        latin.glyph_id('\u{25CF}').unwrap(),
        "Wingdings `l` is the black circle"
    );
}

/// A marker character no loaded face draws paints the stand-in instead of
/// vanishing, and the marker's text stays the character itself (the PDF
/// structure tree reads it); one the face draws is untouched.
#[test]
fn a_marker_no_face_draws_paints_the_stand_in() {
    let fonts = stack_with(&[]);
    let latin = fonts.face("latin").unwrap();
    let draws = |marker: &str| {
        let para = lay(&fonts, "item", None, Some(marker), 1000.0);
        let m = para.marker.expect("marker");
        assert_eq!(m.text, marker);
        let glyphs = m.line.runs.iter().flat_map(|r| &r.glyphs);
        glyphs.map(|g| g.id).collect::<Vec<_>>()
    };
    assert_eq!(draws("\u{2022}"), vec![latin.glyph_id('\u{2022}').unwrap()]);
    assert_eq!(draws("\u{25AA}"), vec![latin.glyph_id('\u{25AA}').unwrap()]);
    assert_eq!(
        draws("\u{2714}"),
        vec![latin.glyph_id(UNKNOWN_SYMBOL).unwrap()]
    );
    assert_eq!(
        draws("1."),
        ['1', '.'].map(|c| latin.glyph_id(c).unwrap()).to_vec()
    );
}
