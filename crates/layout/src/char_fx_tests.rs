//! Issue #855 — character spacing, scale and position in the layout. The
//! numbers are Word's rules (see `engine::CharAdvanced`).

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LoadedFont, Script, ShapingDirection};

use crate::boxes::{LineBox, ParagraphBox, SpanFx, StyleSpan};
use crate::paragraph::{FontLinePitch, ParagraphConfig, layout_paragraph};

const PX: f32 = 20.0;
const ARABIC: &str = "\u{0628}\u{064E}\u{064A}\u{062A}\u{0646}\u{0627}";

fn fonts() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        let font = LoadedFont::parse(id.into(), bytes.to_vec()).expect("font");
        (id.to_string(), Arc::new(font))
    };
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let amiri = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf");
    let faces = HashMap::from([face("latin", latin), face("amiri", amiri)]);
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["amiri"])
        .with_priority(Script::Latin, &["latin"])
}

/// `parts` laid out as one paragraph, each part with its effects.
fn lay_out(parts: &[(&str, SpanFx)], max_width: f32, alignment: Alignment) -> ParagraphBox {
    let mut text = String::new();
    let mut spans = Vec::new();
    for &(part, fx) in parts {
        let start = text.len() as u32;
        text.push_str(part);
        spans.push(StyleSpan {
            start,
            end: text.len() as u32,
            px_size: PX,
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
            fx,
        });
    }
    let rtl = text_pipeline::first_strong_direction(&text) == Some(ShapingDirection::Rtl);
    layout_paragraph(ParagraphConfig {
        text: &text,
        fonts: &fonts(),
        inline_objects: &[],
        spans: &spans,
        base_direction: if rtl {
            ShapingDirection::Rtl
        } else {
            ShapingDirection::Ltr
        },
        max_width,
        line_height: 24.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: Some(FontLinePitch {
            multiple: 1.5,
            at_least: 0.0,
            empty: (0.0, 0.0),
        }),
        hyphenation: None,
    })
}

fn spaced(px: f32) -> SpanFx {
    SpanFx {
        spacing_px: px,
        ..SpanFx::default()
    }
}

fn scaled(x_scale: f32) -> SpanFx {
    SpanFx {
        x_scale,
        ..SpanFx::default()
    }
}

fn raised(raise_px: f32) -> SpanFx {
    SpanFx {
        raise_px,
        ..SpanFx::default()
    }
}

const WIDE: f32 = 4000.0;

fn line(text: &str, fx: SpanFx) -> LineBox {
    lay_out(&[(text, fx)], WIDE, Alignment::Start).lines[0].clone()
}

fn width(l: &LineBox) -> f32 {
    let glyphs = l.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.map(|g| g.x_advance).sum()
}

fn ids(l: &LineBox) -> Vec<u16> {
    let glyphs = l.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.map(|g| g.id).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn spacing_follows_every_character_the_last_one_included() {
    let plain = line("ab cd", SpanFx::default());
    for amount in [3.0, -1.0] {
        let l = line("ab cd", spaced(amount));
        assert!(near(width(&l), width(&plain) + 5.0 * amount), "{amount}");
        assert_eq!(ids(&l), ids(&plain));
    }
}

#[test]
fn no_character_is_condensed_past_its_own_width() {
    for text in ["ab cd", ARABIC] {
        let l = line(text, spaced(-500.0));
        assert!(near(width(&l), 0.0), "{}", width(&l));
        assert_eq!(ids(&l), ids(&line(text, SpanFx::default())));
    }
}

#[test]
fn arabic_letters_stay_joined_and_part_with_real_gaps() {
    let plain = line(ARABIC, SpanFx::default());
    let l = line(ARABIC, spaced(3.0));
    // The same joined shapes, no Tatweel between them.
    assert_eq!(ids(&l), ids(&plain));
    // One gap per letter; the fatha rides on its beh.
    assert!(near(width(&l), width(&plain) + 5.0 * 3.0));
    // The gap opens on the left of each letter: seen from the right edge,
    // the first letter stands where it did.
    let from_right = |l: &LineBox| {
        let glyphs = &l.runs[0].glyphs;
        let mut pen = 0.0;
        let mut out = Vec::new();
        for g in glyphs {
            out.push(pen + g.x_offset - width(l));
            pen += g.x_advance;
        }
        out
    };
    let (a, b) = (from_right(&plain), from_right(&l));
    let last = a.len() - 1;
    assert!(near(a[last], b[last]), "{a:?} {b:?}");
    assert!(near(a[0] - b[0], 4.0 * 3.0), "{a:?} {b:?}");
}

#[test]
fn scale_widens_the_advances_and_keeps_the_height() {
    let of = |fx| lay_out(&[("wide", fx)], WIDE, Alignment::Start);
    let (plain, l) = (of(SpanFx::default()), of(scaled(1.5)));
    assert!(near(width(&l.lines[0]), width(&plain.lines[0]) * 1.5));
    assert_eq!(l.size.height, plain.size.height);
    assert_eq!(l.lines[0].runs[0].attrs.fx.x_scale, 1.5);
}

#[test]
fn a_raised_run_makes_its_line_taller_by_the_raise_on_top_of_the_spacing() {
    let fx = SpanFx::default();
    let of = |raise| {
        lay_out(
            &[("on ", fx), ("off", raised(raise))],
            WIDE,
            Alignment::Start,
        )
    };
    let plain = of(0.0);
    let (up, down) = (of(6.0), of(-6.0));
    // The multiple (1.5 here) does not multiply it.
    assert!(near(up.size.height, plain.size.height + 6.0));
    assert!(near(down.size.height, plain.size.height + 6.0));
    // Raised: the room is above; lowered: below.
    assert!(near(up.lines[0].baseline, plain.lines[0].baseline + 6.0));
    assert!(near(down.lines[0].baseline, plain.lines[0].baseline));
    let shift = |p: &ParagraphBox| p.lines[0].runs[1].attrs.baseline_shift_px;
    assert_eq!((shift(&up), shift(&down)), (6.0, -6.0));
}

#[test]
fn a_spaced_paragraph_breaks_and_justifies_by_what_it_paints() {
    let text = "the quick brown fox jumps over the lazy dog again and again";
    for fx in [spaced(4.0), scaled(1.7)] {
        let plain = lay_out(&[(text, SpanFx::default())], 300.0, Alignment::Start);
        let p = lay_out(&[(text, fx)], 300.0, Alignment::Start);
        assert!(p.lines.len() > plain.lines.len());
        for l in &p.lines {
            let ink: f32 = width(l);
            assert!(ink <= 300.0 + 20.0, "a line of {ink}");
        }
        let j = lay_out(&[(text, fx)], 300.0, Alignment::Justify);
        assert_eq!(j.lines.len(), p.lines.len());
    }
}
