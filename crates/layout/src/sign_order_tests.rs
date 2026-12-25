//! Issue #1449 — signs between an Arabic word or a number and a Latin word, one
//! or several in a row, stand where the order of the line puts them, whatever
//! face or look each has.

use crate::boxes::{LineBox, SpanFx, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use text_pipeline::{
    Alignment, FontStack, LoadedFont, ParagraphBidi, RunOrder, Script, ShapingDirection,
    typed_marks,
};

const PX: f32 = 20.0;

/// The faces the editor starts with, and the ones it shows for Calibri and
/// Times New Roman.
pub(crate) fn stack() -> FontStack {
    let face = |(id, file): (&str, &str)| {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
        let bytes = std::fs::read(format!("{folder}/{file}-Regular.ttf")).expect("a face");
        let font = LoadedFont::parse(id.to_string(), bytes).expect("a face");
        (id.to_string(), Arc::new(font))
    };
    let faces = [
        ("liberation", "LiberationSans"),
        ("amiri", "Amiri"),
        ("noto-naskh", "NotoNaskhArabic"),
        ("carlito", "Carlito"),
        ("liberation-serif", "LiberationSerif"),
    ];
    let faces: HashMap<_, _> = faces.into_iter().map(face).collect();
    FontStack::from_faces(faces, "liberation")
        .with_priority(Script::Latin, &["liberation"])
        .with_priority(Script::Arabic, &["amiri", "noto-naskh"])
        .with_priority(Script::Common, &["liberation", "carlito"])
}

/// What the signs behind the first one have of their own.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Nothing,
    Red,
    Bold,
    Larger,
    AnotherFace,
}

/// What the runs say about their direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Marks {
    /// As the editor stores what is typed.
    AsTyped,
    /// A file whose runs say nothing: they are read from the left.
    Unmarked,
    /// All of it marked `<w:rtl/>`.
    AllMarked,
}

/// The runs of `text` in a paragraph of the direction `base`, in `family`; the
/// bytes `cut` have a look of their own.
fn runs(
    text: &str,
    base: ShapingDirection,
    marks: Marks,
    (cut, look): (Range<usize>, Look),
    family: &str,
) -> Vec<StyleSpan> {
    let typed = typed_marks(text, base);
    let mut out: Vec<(bool, bool, StyleSpan)> = Vec::new();
    for (at, c) in text.char_indices() {
        let end = (at + c.len_utf8()) as u32;
        let special = look != Look::Nothing && cut.contains(&at);
        let rtl = match marks {
            Marks::AsTyped => typed[at].rtl,
            Marks::Unmarked => false,
            Marks::AllMarked => true,
        };
        if let Some((was_rtl, was_special, last)) = out.last_mut()
            && (*was_rtl, *was_special) == (rtl, special)
        {
            last.end = end;
            continue;
        }
        let is = |l: Look| special && look == l;
        let span = StyleSpan {
            start: at as u32,
            end,
            px_size: if is(Look::Larger) { PX * 1.5 } else { PX },
            color: [if is(Look::Red) { 200 } else { 0 }, 0, 0, 255],
            bold: is(Look::Bold),
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: Some(match is(Look::AnotherFace) {
                true => "Amiri".to_string(),
                false => family.to_string(),
            }),
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: SpanFx {
                unkerned: true,
                order: Some(match rtl {
                    true => RunOrder::RightToLeft,
                    false => RunOrder::LeftToRight,
                }),
                ..SpanFx::default()
            },
        };
        out.push((rtl, special, span));
    }
    out.into_iter().map(|(_, _, span)| span).collect()
}

/// [`runs`] of one look.
pub(crate) fn plain_runs(
    text: &str,
    base: ShapingDirection,
    marks: Marks,
    family: &str,
) -> Vec<StyleSpan> {
    runs(text, base, marks, (0..0, Look::Nothing), family)
}

/// Where the characters begin that the line paints, from left to right. A mark
/// or the second letter of a ligature goes with the one in front of it.
fn painted(line: &LineBox) -> Vec<u32> {
    let glyphs = line.runs.iter().flat_map(|run| {
        let start = run.source_range.start;
        run.glyphs.iter().map(move |g| start + g.cluster)
    });
    let mut out: Vec<u32> = glyphs.collect();
    out.dedup();
    out
}

/// Where the characters of `text` begin, from left to right, by the order of
/// the paragraph.
fn ordered(text: &str, base: ShapingDirection, spans: &[StyleSpan]) -> Vec<u32> {
    let said = |s: &StyleSpan| Some((s.start as usize..s.end as usize, s.fx.order?));
    let said: Vec<_> = spans.iter().filter_map(said).collect();
    let line = ParagraphBidi::of_runs(text, base, &said).line(text, 0..text.len());
    let mut out = Vec::new();
    for run in &line.visual_runs {
        let letters = text[run.range.clone()].char_indices();
        let mut at: Vec<u32> = letters.map(|(i, _)| (run.range.start + i) as u32).collect();
        if run.direction == ShapingDirection::Rtl {
            at.reverse();
        }
        out.extend(at);
    }
    out
}

pub(crate) fn laid_out(
    fonts: &FontStack,
    text: &str,
    base: ShapingDirection,
    spans: &[StyleSpan],
) -> LineBox {
    let para = layout_paragraph(ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: base,
        max_width: 10_000.0,
        line_height: 14.0,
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
        hyphenation: None,
        breaks: Default::default(),
        font_line: None,
    });
    assert_eq!(para.lines.len(), 1, "{text}");
    para.lines[0].clone()
}

const SIGNS: [&str; 10] = [" ", "(", "[", "\u{ab}", "\"", "-", "/", "%", "!", "\u{60c}"];

/// Every row of one and two signs, and some of three.
fn rows() -> Vec<Vec<&'static str>> {
    let mut rows: Vec<Vec<&str>> = SIGNS.iter().map(|&s| vec![s]).collect();
    for a in SIGNS {
        rows.extend(SIGNS.iter().map(|&b| vec![a, b]));
    }
    for i in 0..30 {
        rows.push([i, i * 3 + 1, i * 7 + 4].map(|n| SIGNS[n % 10]).to_vec());
    }
    rows
}

#[test]
fn a_row_of_signs_stands_in_the_order_of_its_line() {
    let fonts = stack();
    let (hello, world) = (
        "\u{645}\u{631}\u{62d}\u{628}\u{627}",
        "\u{639}\u{627}\u{644}\u{645}",
    );
    let between = [
        (hello, "abc"),
        ("123", "abc"),
        ("abc", world),
        ("abc", "123"),
        (hello, world),
        ("123", world),
    ];
    let looks = [
        Look::Nothing,
        Look::Red,
        Look::Bold,
        Look::Larger,
        Look::AnotherFace,
    ];
    let marks = [Marks::AsTyped, Marks::AllMarked, Marks::Unmarked];
    let families = ["Liberation Sans", "Liberation Serif", "Carlito"];
    let mut wrong = Vec::new();
    let mut n = 0;
    for (front, behind) in between {
        for signs in rows() {
            for base in [ShapingDirection::Rtl, ShapingDirection::Ltr] {
                /* The faces, the looks and the marks in turn. */
                let (family, look, marks) = (families[n / 2 % 3], looks[n % 5], marks[n % 3]);
                n += 1;
                let text = format!("{hello} {front}{}{behind} {world}!", signs.concat());
                let row = hello.len() + 1 + front.len();
                let row = row..row + signs.concat().len();
                let cut = row.start + signs[0].len()..row.end;
                let spans = runs(&text, base, marks, (cut, look), family);
                let line = laid_out(&fonts, &text, base, &spans);
                let seen = painted(&line);
                let mut right = ordered(&text, base, &spans);
                let sign = |at: &u32| row.contains(&(*at as usize));
                let mut signs = right.iter().filter(|at| sign(at));
                let all = signs.all(|at| seen.contains(at));
                right.retain(|at| seen.contains(at));
                if !all || seen != right {
                    wrong.push(format!("{text:?}, {base:?}, {family}, {look:?}, {marks:?}"));
                }
            }
        }
    }
    let first = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "{} of {n}: {first:#?}", wrong.len());
}
