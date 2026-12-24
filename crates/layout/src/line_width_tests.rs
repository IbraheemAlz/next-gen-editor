//! The width each line is broken in, end to end through
//! [`layout_paragraph`]:
//!
//! * issue #760 — the first line of a paragraph is broken (and justified)
//!   in the content width minus its first-line indent (plus its hanging
//!   indent), every later line — soft-break lines included — in the whole
//!   content width; the float-wrap composer agrees; an empty paragraph's
//!   placeholder line sits at the first-line indent like a text line;
//! * issue #767 — an in-line picture's U+FFFC sentinel measures the
//!   picture's reserved width in the breaker's width probe exactly as on
//!   the built line, so a line holding a picture never overflows the
//!   column (a floating picture still reserves nothing).

use crate::boxes::{ComplexScriptAttrs, LineBox, ParagraphBox, StyleSpan};
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph,
    layout_paragraph_wrapped,
};
use crate::wrap::WrapCutout;
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const PX: f32 = 10.0;

fn stack() -> FontStack {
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
        "naskh".to_string(),
        face(
            "naskh",
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
        ),
    );
    FontStack::from_faces(faces, "latin")
}

fn span(len: usize) -> StyleSpan {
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
        font_family: None,
        caps_transform: false,
        baseline_shift_px: 0.0,
        cs: None,
        fx: Default::default(),
    }
}

/// The knobs these tests turn; everything else is a plain paragraph.
#[derive(Clone, Copy)]
struct Knobs {
    max_width: f32,
    dir: ShapingDirection,
    alignment: Alignment,
    start: f32,
    first_line: f32,
    hanging: f32,
}

impl Knobs {
    fn ltr(max_width: f32) -> Self {
        Knobs {
            max_width,
            dir: ShapingDirection::Ltr,
            alignment: Alignment::Start,
            start: 0.0,
            first_line: 0.0,
            hanging: 0.0,
        }
    }
}

fn config<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    objects: &'a [InlineObjectInfo],
    k: Knobs,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: objects,
        spans,
        base_direction: k.dir,
        max_width: k.max_width,
        line_height: 14.0,
        line_height_exact: false,
        alignment: k.alignment,
        indent_start_px: k.start,
        indent_end_px: 0.0,
        first_line_indent_px: k.first_line,
        hanging_indent_px: k.hanging,
        marker_text: None,
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: Default::default(),
        font_line: None,
    }
}

fn lay(fonts: &FontStack, text: &str, objects: &[InlineObjectInfo], k: Knobs) -> ParagraphBox {
    let spans = [span(text.len())];
    layout_paragraph(config(fonts, text, &spans, objects, k))
}

/// Byte range of line `i`.
fn line_range(para: &ParagraphBox, i: usize) -> (usize, usize) {
    let l = &para.lines[i];
    let start = l.source_start as usize;
    let end = l
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    (start, end)
}

fn line_texts<'a>(text: &'a str, para: &ParagraphBox) -> Vec<&'a str> {
    (0..para.lines.len())
        .map(|i| {
            let (s, e) = line_range(para, i);
            &text[s..e]
        })
        .collect()
}

/// Physical `(left, right)` extent of a line's INK — every glyph except
/// the spaces it ends with (they hang, #702) — in paragraph-box px.
fn ink_extent(line: &LineBox, text: &str) -> (f32, f32) {
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    let ink_end = start + text[start..end].trim_end_matches(' ').len();
    let mut pen = line.origin.x;
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            if at < ink_end {
                lo = lo.min(pen);
                hi = hi.max(pen + g.x_advance);
            }
            pen += g.x_advance;
        }
    }
    (lo, hi)
}

const EPS: f32 = 0.05;

fn prose() -> String {
    (0..60)
        .map(|i| format!("word{}", i % 10))
        .collect::<Vec<_>>()
        .join(" ")
}

/* ---------------- issue #760: the first line's own width -------------- */

/// The measured case of the issue: a 100 px first-line indent in a 300 px
/// column. The first line starts at the indent AND ends inside the column
/// (it used to be filled to 300 px from the indent: ink to ~390 px); the
/// other lines use the whole column.
#[test]
fn a_first_line_indent_narrows_the_first_line() {
    let fonts = stack();
    let text = prose();
    let k = Knobs {
        first_line: 100.0,
        ..Knobs::ltr(300.0)
    };
    let para = lay(&fonts, &text, &[], k);
    assert!(para.lines.len() >= 4, "{:?}", line_texts(&text, &para));
    let (l0, r0) = ink_extent(&para.lines[0], &text);
    assert!(
        (l0 - 100.0).abs() < EPS,
        "first line starts at the indent: {l0}"
    );
    assert!(
        r0 <= 300.0 + EPS,
        "first line overflows the column: ink to {r0}"
    );
    for (i, line) in para.lines.iter().enumerate().skip(1) {
        let (l, r) = ink_extent(line, &text);
        assert!(l.abs() < EPS, "line {i} starts at the margin: {l}");
        assert!(r <= 300.0 + EPS, "line {i} overflows: {r}");
    }
    /* The narrower first line still fills: no more room than one word. */
    let word = 40.0;
    assert!(r0 > 300.0 - word, "first line under-filled: ink to {r0}");
}

/// A start indent and a first-line indent together: the first line sits
/// at `start + firstLine` and ends inside the column.
#[test]
fn a_first_line_indent_on_top_of_a_start_indent_stays_inside_the_column() {
    let fonts = stack();
    let text = prose();
    let k = Knobs {
        start: 50.0,
        first_line: 80.0,
        ..Knobs::ltr(320.0)
    };
    let para = lay(&fonts, &text, &[], k);
    let (l0, r0) = ink_extent(&para.lines[0], &text);
    assert!((l0 - 130.0).abs() < EPS, "{l0}");
    assert!(r0 <= 320.0 + EPS, "first line overflows: ink to {r0}");
    let (l1, _) = ink_extent(&para.lines[1], &text);
    assert!((l1 - 50.0).abs() < EPS, "{l1}");
}

/// A hanging indent (no list marker) WIDENS the first line: it starts left
/// of the body indent and is filled to the column's right edge — it used
/// to be broken at the body width and end `hanging` short of it.
#[test]
fn a_hanging_indent_widens_the_first_line() {
    let fonts = stack();
    let text = prose();
    let k = Knobs {
        start: 100.0,
        hanging: 100.0,
        ..Knobs::ltr(300.0)
    };
    let para = lay(&fonts, &text, &[], k);
    let (l0, r0) = ink_extent(&para.lines[0], &text);
    assert!(
        l0.abs() < EPS,
        "the first line hangs out to the margin: {l0}"
    );
    assert!(r0 <= 300.0 + EPS, "{r0}");
    assert!(
        r0 > 300.0 - 40.0,
        "the first line is filled to the column, not to the body width: {r0}"
    );
    for (i, line) in para.lines.iter().enumerate().skip(1) {
        let (l, r) = ink_extent(line, &text);
        assert!((l - 100.0).abs() < EPS, "line {i}: {l}");
        assert!(r <= 300.0 + EPS, "line {i}: {r}");
    }
}

/// Right to left: the first-line indent insets the RIGHT (leading) edge;
/// the first line's ink stays inside `[0, 300 - 100]`.
#[test]
fn an_rtl_first_line_indent_narrows_the_first_line_from_the_right() {
    let fonts = stack();
    let text = (0..40)
        .map(|i| ["كتاب", "قلم", "مدرسة", "بيت"][i % 4])
        .collect::<Vec<_>>()
        .join(" ");
    let k = Knobs {
        dir: ShapingDirection::Rtl,
        first_line: 100.0,
        ..Knobs::ltr(300.0)
    };
    let para = lay(&fonts, &text, &[], k);
    assert!(para.lines.len() >= 3);
    let (l0, r0) = ink_extent_rtl(&para.lines[0], &text);
    assert!(
        r0 <= 200.0 + EPS,
        "first line runs into the indent: ink to {r0}"
    );
    assert!(l0 >= -EPS, "first line overflows the left margin: {l0}");
    assert!(
        r0 > 200.0 - EPS,
        "the first line's leading edge is the indent: {r0}"
    );
    let (_, r1) = ink_extent_rtl(&para.lines[1], &text);
    assert!((r1 - 300.0).abs() < EPS, "{r1}");
}

/// RTL ink extent: the hanging spaces are the line's visually LEFTMOST
/// glyphs, every other glyph is ink.
fn ink_extent_rtl(line: &LineBox, text: &str) -> (f32, f32) {
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start);
    let ink_end = start + text[start..end].trim_end_matches(' ').len();
    let mut pen = line.origin.x;
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for run in &line.runs {
        for g in &run.glyphs {
            let at = (run.source_range.start + g.cluster) as usize;
            if at < ink_end && g.x_advance > 0.0 {
                lo = lo.min(pen);
                hi = hi.max(pen + g.x_advance);
            }
            pen += g.x_advance;
        }
    }
    (lo, hi)
}

/// Justified: the first line is stretched to `[indent, column]`, not to
/// `[indent, indent + column]`.
#[test]
fn a_justified_first_line_is_stretched_to_its_own_width() {
    let fonts = stack();
    let text = prose();
    let k = Knobs {
        alignment: Alignment::Justify,
        first_line: 100.0,
        ..Knobs::ltr(300.0)
    };
    let para = lay(&fonts, &text, &[], k);
    let (l0, r0) = ink_extent(&para.lines[0], &text);
    assert!((l0 - 100.0).abs() < EPS, "{l0}");
    assert!(
        (r0 - 300.0).abs() < 0.5,
        "justified first line ends at {r0}"
    );
    let (l1, r1) = ink_extent(&para.lines[1], &text);
    assert!(l1.abs() < EPS && (r1 - 300.0).abs() < 0.5, "{l1}..{r1}");
}

/// The first-line width belongs to the paragraph's FIRST line only: a line
/// that a soft break starts (Shift+Enter, U+2028) has the whole column.
#[test]
fn a_line_after_a_soft_break_has_the_whole_column() {
    let fonts = stack();
    let text = format!("short\u{2028}{}", prose());
    let k = Knobs {
        first_line: 100.0,
        ..Knobs::ltr(300.0)
    };
    let para = lay(&fonts, &text, &[], k);
    let (l1, r1) = ink_extent(&para.lines[1], &text);
    assert!(l1.abs() < EPS, "{l1}");
    assert!(
        r1 > 300.0 - 40.0,
        "the soft-break line is filled to the column: {r1}"
    );
    assert!(r1 <= 300.0 + EPS, "{r1}");
}

/// The float-wrap composer and the plain one break the first line in the
/// same width: a cutout far below the paragraph changes no line.
#[test]
fn the_wrap_composer_breaks_the_first_line_like_the_plain_one() {
    let fonts = stack();
    let text = prose();
    let spans = [span(text.len())];
    let k = Knobs {
        first_line: 100.0,
        ..Knobs::ltr(300.0)
    };
    let plain = layout_paragraph(config(&fonts, &text, &spans, &[], k));
    let far = [WrapCutout {
        x0: 0.0,
        x1: 50.0,
        y0: 10_000.0,
        y1: 10_100.0,
    }];
    let wrapped = layout_paragraph_wrapped(config(&fonts, &text, &spans, &[], k), &far);
    assert!(wrapped.degraded.is_none());
    assert_eq!(
        line_texts(&text, &plain),
        line_texts(&text, &wrapped.paragraph)
    );
}

/* ---------------- issue #767: an in-line picture's width -------------- */

fn image(at: usize, width: f32) -> InlineObjectInfo {
    InlineObjectInfo {
        at: at as u32,
        width_px: width,
        height_px: 20.0,
        kind: InlineObjectInfoKind::Image {
            picture: crate::InlinePicture::Media("rId9".into()),
        },
    }
}

/// The reproduction of the issue: `ab ￼ cd` with a 300 px picture in a
/// 200 px column was ONE 365 px line. The picture now takes its width in
/// the fit test: `ab`, the picture alone (overflowing, it cannot be cut;
/// its space hangs), `cd`.
#[test]
fn a_picture_wider_than_the_column_goes_on_its_own_line() {
    let fonts = stack();
    let text = "ab \u{FFFC} cd";
    let objects = [image(3, 300.0)];
    let para = lay(&fonts, text, &objects, Knobs::ltr(200.0));
    assert_eq!(
        line_texts(text, &para),
        ["ab ", "\u{FFFC} ", "cd"],
        "the picture is broken around"
    );
    let picture = para.lines[1]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .find(|g| g.inline_picture.is_some())
        .expect("the picture glyph");
    assert!((picture.x_advance - 300.0).abs() < EPS);
}

/// A picture that fits beside the words before it shares their line, and
/// the word after it — which no longer fits — wraps.
#[test]
fn the_word_after_a_picture_wraps_when_the_picture_fills_the_line() {
    let fonts = stack();
    let text = "ab \u{FFFC} cd";
    let ab = lay(&fonts, "ab ", &[], Knobs::ltr(1.0e6)).lines[0].width;
    /* Room for `ab `, the picture and a sliver: not for ` cd`. */
    let max = 200.0;
    let pic = max - ab - 2.0;
    let objects = [image(3, pic)];
    let para = lay(&fonts, text, &objects, Knobs::ltr(max));
    assert_eq!(line_texts(text, &para), ["ab \u{FFFC} ", "cd"]);
    for (i, line) in para.lines.iter().enumerate() {
        let (_, r) = ink_extent(line, text);
        assert!(r <= max + EPS, "line {i} overflows the column: {r}");
    }
}

/// A FLOATING picture reserves no width: its anchor takes no room in the
/// line, so the words around it stay on one line.
#[test]
fn a_floating_picture_reserves_no_width() {
    let fonts = stack();
    let text = "ab \u{FFFC} cd";
    let objects = [InlineObjectInfo {
        at: 3,
        width_px: 300.0,
        height_px: 20.0,
        kind: InlineObjectInfoKind::FloatingImage {
            picture: crate::InlinePicture::Media("rId9".into()),
            spec: crate::boxes::FloatSpec {
                h_frame: engine::HRelativeFrom::Column,
                h_offset: crate::boxes::FloatOffsetPx::Px(0.0),
                v_frame: engine::VRelativeFrom::Paragraph,
                v_offset: crate::boxes::FloatOffsetPx::Px(0.0),
                simple_pos: None,
                z_order: 1,
                behind_doc: false,
                hidden: false,
            },
            wrap: Default::default(),
        },
    }];
    let para = lay(&fonts, text, &objects, Knobs::ltr(200.0));
    assert_eq!(para.lines.len(), 1, "{:?}", line_texts(text, &para));
}

/// An EMPTY paragraph's placeholder line is its first line: the caret rests
/// where typed text would start — at the first-line indent (LTR), with the
/// right edge inset by it (RTL), out at the hanging indent.
#[test]
fn an_empty_paragraph_line_sits_at_the_first_line_indent() {
    let fonts = stack();
    let ltr = lay(
        &fonts,
        "",
        &[],
        Knobs {
            start: 30.0,
            first_line: 40.0,
            ..Knobs::ltr(300.0)
        },
    );
    assert!(
        (ltr.lines[0].origin.x - 70.0).abs() < EPS,
        "{}",
        ltr.lines[0].origin.x
    );
    let rtl = lay(
        &fonts,
        "",
        &[],
        Knobs {
            dir: ShapingDirection::Rtl,
            first_line: 40.0,
            ..Knobs::ltr(300.0)
        },
    );
    assert!(
        (rtl.lines[0].origin.x - 260.0).abs() < EPS,
        "{}",
        rtl.lines[0].origin.x
    );
    let hanging = lay(
        &fonts,
        "",
        &[],
        Knobs {
            start: 50.0,
            hanging: 20.0,
            ..Knobs::ltr(300.0)
        },
    );
    assert!(
        (hanging.lines[0].origin.x - 30.0).abs() < EPS,
        "{}",
        hanging.lines[0].origin.x
    );
}

/* ---------------- a neutral segment is measured as it is painted ------- */

/// A script-neutral dash between Arabic words is painted in the complex
/// set (`szCs`) by `build_line`, because the Arabic run around it absorbs
/// it. The width probe used to measure it in the Latin set (`sz`), so with
/// `szCs` larger than `sz` every line was filled by less than it painted and
/// ran past the column. Here the Latin size is 8 px and the complex size
/// 16 px; every wrapped line's ink must still fit the column.
#[test]
fn neutral_segment_between_arabic_words_measures_in_painted_class() {
    let fonts = stack();
    let word = "\u{0643}\u{062A}\u{0627}\u{0628}";
    let text = vec![word; 30].join(" - ");
    let mut rtl_span = span(text.len());
    rtl_span.px_size = 8.0;
    rtl_span.cs = Some(ComplexScriptAttrs {
        px_size: 16.0,
        baseline_shift_px: 0.0,
        bold: false,
        italic: false,
        font_family: None,
        whole_span: false,
    });
    let spans = [rtl_span];
    let max_width = 220.0;
    let para = layout_paragraph(config(
        &fonts,
        &text,
        &spans,
        &[],
        Knobs {
            dir: ShapingDirection::Rtl,
            ..Knobs::ltr(max_width)
        },
    ));
    assert!(para.lines.len() >= 5, "{:?}", line_texts(&text, &para));
    for (i, line) in para.lines.iter().enumerate() {
        let (lo, hi) = ink_extent(line, &text);
        assert!(
            hi - lo <= max_width + EPS,
            "line {i} {:?} paints {} px in a {max_width} px column",
            &text[line_range(&para, i).0..line_range(&para, i).1],
            hi - lo
        );
    }
}
