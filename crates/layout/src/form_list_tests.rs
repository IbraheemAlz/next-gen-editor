//! Issue #1014 — the chosen entry of a legacy drop-down list is set like any
//! text: every script in its own face, a mixed entry in its reading order.
//! For the caret it stays one object.

use super::check_box_tests::{PX, face, lay_with, object, span};
use super::*;
use crate::boxes::StyleSpan;
use std::collections::HashMap;

/// The object alone: its line reads as its paragraph does.
const TEXT: &str = "\u{FFFC}";

fn fonts() -> FontStack {
    let latin = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let arabic = include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf");
    let faces = [face("latin", latin), face("naskh", arabic)];
    FontStack::from_faces(HashMap::from(faces), "latin")
}

fn list(entry: &str) -> [InlineObjectInfo; 1] {
    [object(
        0,
        InlineObjectInfoKind::FormText { text: entry.into() },
    )]
}

fn whole(fx: impl Fn(&mut StyleSpan)) -> StyleSpan {
    let mut whole = span(TEXT.len());
    fx(&mut whole);
    whole
}

/// The runs of the entry, from left to right; the width the filler measured
/// is the width the line has.
fn set(entry: &str, span: StyleSpan, rtl: bool) -> Vec<VisualRun> {
    let objects = list(entry);
    let spans = [span];
    let para = lay_with(&fonts(), TEXT, &objects, &spans, rtl);
    let line = &para.lines[0];
    let around = line.runs[0].direction;
    let probe = measure_text(&fonts(), TEXT, 0, &spans, around, &objects, None);
    let width = line.width;
    assert!((probe - width).abs() < 0.01, "{probe} vs {width}");
    assert!(line.runs.iter().all(|r| r.source_range == (0..3)));
    line.runs.to_vec()
}

fn spelled(runs: &[VisualRun]) -> Vec<(&str, &str)> {
    let part = |r: &'_ VisualRun| r.glyphs[0].inline_footnote_marker.is_some();
    assert!(runs.iter().all(part));
    runs.iter()
        .map(|r| {
            let text = r.glyphs[0].inline_footnote_marker.as_deref().unwrap_or("");
            (r.font.as_str(), text)
        })
        .collect()
}

#[test]
fn each_script_of_an_entry_has_its_face_and_its_place() {
    for rtl in [false, true] {
        let runs = set("الرياض Riyadh", whole(|_| {}), rtl);
        let parts = spelled(&runs);
        /* What is read first stands at the line's own start. */
        let mut read = parts.clone();
        if rtl {
            read.reverse();
        }
        let text: String = read.iter().map(|(_, part)| *part).collect();
        assert_eq!(text, "الرياض Riyadh", "{parts:?}");
        let part = |(face, text): (&'static str, &str), of: (&str, &str)| {
            assert_eq!((of.0, of.1.trim()), (face, text), "{parts:?}");
        };
        part(("naskh", "الرياض"), read[0]);
        part(("latin", "Riyadh"), read[read.len() - 1]);
        let glyphs = || runs.iter().flat_map(|r| &r.glyphs);
        assert!(glyphs().all(|g| g.id != 0), "nothing is missing");
        /* One stop, at the edge a reader comes from. */
        let stops: Vec<usize> = glyphs()
            .enumerate()
            .filter(|(_, g)| !g.synthetic)
            .map(|(i, _)| i)
            .collect();
        let want = if rtl { glyphs().count() - 1 } else { 0 };
        assert_eq!(stops, [want], "{rtl}");
    }
}

/// The run says how its text reads (`<w:rtl/>`), in a list's entry too.
#[test]
fn an_entry_reads_as_its_run_says() {
    let order = |order| whole(move |s: &mut StyleSpan| s.fx.order = Some(order));
    let text = "Riyadh الرياض";
    let ltr = set(text, order(RunOrder::LeftToRight), false);
    assert!(spelled(&ltr)[0].1.starts_with("Riyadh"));
    let rtl = set(text, order(RunOrder::RightToLeft), false);
    assert_eq!(spelled(&rtl)[0].1.trim(), "الرياض");
}

/// Capitals, letter spacing and scale reach the entry as they reach a word.
#[test]
fn an_entry_takes_the_look_of_a_word() {
    let ids = |runs: &[VisualRun]| -> Vec<u16> {
        runs.iter().flat_map(|r| &r.glyphs).map(|g| g.id).collect()
    };
    let width = |runs: &[VisualRun]| line_advance(runs);
    let plain = set("North", whole(|_| {}), false);
    let capitals = set("North", whole(|s| s.caps_transform = true), false);
    assert_eq!(ids(&capitals), ids(&set("NORTH", whole(|_| {}), false)));
    let spaced = set("North", whole(|s| s.fx.spacing_px = 3.0), false);
    assert!((width(&spaced) - width(&plain) - 15.0).abs() < 0.01);
    let wide = set("North", whole(|s| s.fx.x_scale = 2.0), false);
    assert!((width(&wide) - 2.0 * width(&plain)).abs() < 0.01);
}

/// A list without entries is nothing to see, and still a place for the caret.
#[test]
fn a_list_without_an_entry_is_one_stop() {
    for rtl in [false, true] {
        let runs = set("", whole(|_| {}), rtl);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].glyphs.len(), 1);
        let glyph = &runs[0].glyphs[0];
        assert!(!glyph.synthetic && glyph.id == 0 && glyph.x_advance == 0.0);
        assert_eq!(runs[0].attrs.px_size, PX);
    }
}
