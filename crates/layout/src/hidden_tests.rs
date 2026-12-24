//! Issue #857 — a paragraph with hidden text lays out exactly like the
//! paragraph without it, and nothing in the box covers a hidden byte.

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LoadedFont, Script, ShapingDirection};

use crate::boxes::{ParagraphBox, SpanFx, StyleSpan};
use crate::paragraph::{
    FontLinePitch, InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph,
    layout_paragraph_fragment, layout_paragraph_wrapped,
};
use crate::wrap::WrapCutout;

const PX: f32 = 20.0;

fn fonts() -> FontStack {
    let face = |id: &str, bytes: &[u8]| {
        Arc::new(LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
    };
    let mut faces = HashMap::new();
    faces.insert(
        "latin".to_string(),
        face(
            "latin",
            include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
        ),
    );
    faces.insert(
        "amiri".to_string(),
        face(
            "amiri",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    );
    FontStack::from_faces(faces, "latin")
        .with_priority(Script::Arabic, &["amiri"])
        .with_priority(Script::Latin, &["latin"])
}

fn span(start: usize, end: usize) -> StyleSpan {
    StyleSpan {
        start: start as u32,
        end: end as u32,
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
        fx: SpanFx::default(),
    }
}

/// A paragraph from `(text, hidden)` parts: the text with every part, its
/// spans, and the hidden byte ranges. A hidden part is set four times as
/// large, so any of it that is composed shows in the line's height.
fn paragraph(parts: &[(&str, bool)]) -> (String, Vec<StyleSpan>, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut hidden = Vec::new();
    for &(part, hide) in parts {
        let start = text.len();
        text.push_str(part);
        let mut s = span(start, text.len());
        if hide {
            s.fx.hidden = true;
            s.px_size = 4.0 * PX;
            hidden.push((s.start, s.end));
        }
        spans.push(s);
    }
    (text, spans, hidden)
}

/// The same paragraph with the hidden parts left out.
fn visible(parts: &[(&str, bool)]) -> (String, Vec<StyleSpan>) {
    let shown: Vec<(&str, bool)> = parts.iter().copied().filter(|p| !p.1).collect();
    let (text, spans, _) = paragraph(&shown);
    (text, spans)
}

fn config<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    rtl: bool,
    max_width: f32,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: if rtl {
            ShapingDirection::Rtl
        } else {
            ShapingDirection::Ltr
        },
        max_width,
        line_height: 24.0,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 12.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        breaks: Default::default(),
        font_line: Some(FontLinePitch {
            multiple: 1.0,
            at_least: 0.0,
            empty: (18.0, 4.0),
        }),
        hyphenation: None,
    }
}

/// Everything painted: per line its place and size, per glyph its id and
/// advance, in visual order — run seams left out (a hidden run cuts one).
fn painted(p: &ParagraphBox) -> Vec<(String, Vec<(u16, i32)>)> {
    let round = |v: f32| (v * 100.0).round() as i32;
    p.lines
        .iter()
        .map(|l| {
            let place = format!(
                "x{} y{} b{} h{} w{}",
                round(l.origin.x),
                round(l.origin.y),
                round(l.baseline),
                round(l.height),
                round(l.width)
            );
            let glyphs = l
                .runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .map(|g| (g.id, round(g.x_advance)))
                .collect();
            (place, glyphs)
        })
        .collect()
}

/// No run of `p` covers a hidden byte, and the runs cover every other byte
/// of `text` but its line separators.
fn assert_covers_only_visible(p: &ParagraphBox, text: &str, hidden: &[(u32, u32)]) {
    let mut covered = vec![false; text.len()];
    for r in p.lines.iter().flat_map(|l| &l.runs) {
        for b in r.source_range.clone() {
            assert!(
                hidden.iter().all(|&(lo, hi)| b < lo || b >= hi),
                "run {:?} covers the hidden byte {b}",
                r.source_range
            );
            covered[b as usize] = true;
        }
    }
    for (i, c) in text.char_indices() {
        let is_hidden = hidden
            .iter()
            .any(|&(lo, hi)| (lo..hi).contains(&(i as u32)));
        assert_eq!(covered[i], !is_hidden && c != '\u{2028}', "byte {i} {c:?}");
    }
}

/// `parts` lays out like its visible parts alone at every width.
fn assert_like_visible(parts: &[(&str, bool)], rtl: bool) {
    let fonts = fonts();
    let (text, spans, hidden) = paragraph(parts);
    let (plain, plain_spans) = visible(parts);
    for width in [40.0, 75.0, 120.0, 260.0, 900.0] {
        let with = layout_paragraph(config(&fonts, &text, &spans, rtl, width));
        let without = layout_paragraph(config(&fonts, &plain, &plain_spans, rtl, width));
        assert_eq!(painted(&with), painted(&without), "at width {width}");
        assert_eq!(with.size.height, without.size.height);
        assert_covers_only_visible(&with, &text, &hidden);
    }
}

#[test]
fn a_hidden_run_leaves_no_gap_no_height_and_no_break() {
    assert_like_visible(
        &[
            ("AB", false),
            ("a secret with spaces", true),
            ("CD and more words to wrap", false),
        ],
        false,
    );
}

#[test]
fn hidden_text_at_the_edges_and_at_a_wrap_point_changes_nothing() {
    assert_like_visible(
        &[
            ("first ", true),
            ("one two ", false),
            ("hidden words", true),
            ("three four five", false),
            (" the end", true),
        ],
        false,
    );
}

#[test]
fn a_hidden_line_break_breaks_nothing() {
    assert_like_visible(
        &[("one", false), ("\u{2028}x\u{2028}", true), ("two", false)],
        false,
    );
    // A visible one still does.
    let parts = [("one", false), ("x", true), ("\u{2028}two", false)];
    assert_like_visible(&parts, false);
    let fonts = fonts();
    let (text, spans, _) = paragraph(&parts);
    let p = layout_paragraph(config(&fonts, &text, &spans, false, 900.0));
    assert_eq!(p.lines.len(), 2);
}

#[test]
fn arabic_letters_join_across_a_hidden_run() {
    // kaf teh [hidden] alef beh: the teh keeps its medial form.
    assert_like_visible(
        &[
            ("\u{0643}\u{062A}", false),
            ("\u{0633}\u{0631}", true),
            ("\u{0627}\u{0628} \u{0643}\u{062A}\u{0627}\u{0628}", false),
        ],
        true,
    );
}

/// A lam and an alef on both sides of a hidden run keep a glyph each: one
/// ligature would stand for bytes on both sides, the hidden ones between
/// them.
#[test]
fn no_glyph_stands_for_text_on_both_sides_of_a_hidden_run() {
    let fonts = fonts();
    let parts = [("\u{0644}", false), ("secret", true), ("\u{0627}", false)];
    let (text, spans, hidden) = paragraph(&parts);
    let p = layout_paragraph(config(&fonts, &text, &spans, true, 900.0));
    assert_covers_only_visible(&p, &text, &hidden);
    let ranges: Vec<_> = p.lines[0]
        .runs
        .iter()
        .map(|r| (r.source_range.clone(), r.glyphs.len()))
        .collect();
    assert_eq!(
        ranges,
        [(8..10, 1), (0..2, 1)],
        "visual order, one glyph each"
    );
}

#[test]
fn a_paragraph_of_nothing_but_hidden_text_has_one_empty_line() {
    let fonts = fonts();
    let (text, spans, _) = paragraph(&[("all of it is hidden", true)]);
    let p = layout_paragraph(config(&fonts, &text, &spans, false, 60.0));
    assert_eq!(p.lines.len(), 1);
    assert!(p.lines[0].runs.is_empty());
    assert_eq!(p.lines[0].source_start as usize, text.len());
    // As tall as the paragraph mark says, like any empty paragraph.
    let empty = layout_paragraph(config(&fonts, "", &[], false, 60.0));
    assert_eq!(p.size.height, empty.size.height);
    assert_eq!(p.lines[0].origin, empty.lines[0].origin);
}

#[test]
fn a_hidden_picture_takes_no_room() {
    let fonts = fonts();
    let parts = [("A", false), ("\u{FFFC}", true), ("B\u{FFFC}", false)];
    let (text, spans, hidden) = paragraph(&parts);
    let picture = |at: u32, rel: &str| InlineObjectInfo {
        at,
        width_px: 50.0,
        height_px: 80.0,
        kind: InlineObjectInfoKind::Image {
            picture: crate::InlinePicture::Media(rel.into()),
            foot: Default::default(),
        },
    };
    let objects = [picture(1, "hidden"), picture(5, "shown")];
    let mut cfg = config(&fonts, &text, &spans, false, 900.0);
    cfg.inline_objects = &objects;
    let p = layout_paragraph(cfg);
    assert_covers_only_visible(&p, &text, &hidden);
    let drawn: Vec<_> = p.lines[0]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .filter_map(|g| match &g.inline_picture {
            Some(crate::InlinePicture::Media(key)) => Some(key.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, ["shown"]);
}

#[test]
fn a_fragment_behind_hidden_text_is_the_same_line() {
    let fonts = fonts();
    let parts = [
        ("one two ", false),
        ("hidden words", true),
        ("three four five six", false),
    ];
    let (text, spans, _) = paragraph(&parts);
    let whole = layout_paragraph(config(&fonts, &text, &spans, false, 90.0));
    assert!(whole.lines.len() > 2, "wraps");
    let start = whole.lines[1].runs[0].source_range.start as usize;
    let rest = layout_paragraph_fragment(
        config(&fonts, &text, &spans, false, 90.0),
        start..text.len(),
    );
    let ids = |p: &ParagraphBox| painted(p).into_iter().map(|(_, g)| g).collect::<Vec<_>>();
    assert_eq!(ids(&rest), ids(&whole)[1..]);
    assert_eq!(
        rest.lines[0].runs[0].source_range,
        whole.lines[1].runs[0].source_range
    );
}

#[test]
fn text_beside_a_float_wraps_like_its_visible_text() {
    let fonts = fonts();
    let parts = [
        ("one two ", false),
        ("hidden words", true),
        ("three four five six seven eight nine", false),
    ];
    let (text, spans, hidden) = paragraph(&parts);
    let (plain, plain_spans) = visible(&parts);
    let cut = [WrapCutout {
        x0: 60.0,
        x1: 140.0,
        y0: 0.0,
        y1: 40.0,
    }];
    let with = layout_paragraph_wrapped(config(&fonts, &text, &spans, false, 260.0), &cut);
    let without =
        layout_paragraph_wrapped(config(&fonts, &plain, &plain_spans, false, 260.0), &cut);
    assert!(
        !with.paragraph.lines[0].segments.is_empty(),
        "the float cuts"
    );
    assert_eq!(painted(&with.paragraph), painted(&without.paragraph));
    assert_covers_only_visible(&with.paragraph, &text, &hidden);
}
