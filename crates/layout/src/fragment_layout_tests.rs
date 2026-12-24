//! Issue #460 — `layout_paragraph_fragment`: the lines of a paragraph that
//! moved into a column of another width, laid out exactly as they sit
//! inside the whole paragraph.

use crate::boxes::{LineBox, ParagraphBox, StyleSpan};
use crate::paragraph::{ParagraphConfig, layout_paragraph, layout_paragraph_fragment};
use std::collections::HashMap;
use std::sync::Arc;
use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

const PX: f32 = 10.0;
const TEXT: &str = "Uneven columns wrap every fragment of a paragraph to the width of \
the column it lands in, exactly as Word lays a narrow column next to a wide one, \
and a continuation never carries the first line indent of its paragraph again.";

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

fn cfg<'a>(
    fonts: &'a FontStack,
    text: &'a str,
    spans: &'a [StyleSpan],
    max_width: f32,
    alignment: Alignment,
) -> ParagraphConfig<'a> {
    ParagraphConfig {
        text,
        fonts,
        inline_objects: &[],
        spans,
        base_direction: ShapingDirection::Ltr,
        max_width,
        line_height: 14.0,
        line_height_exact: false,
        alignment,
        indent_start_px: 6.0,
        indent_end_px: 4.0,
        first_line_indent_px: 24.0,
        hanging_indent_px: 0.0,
        marker_text: Some("1.".to_string()),
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        hyphenation: None,
        breaks: Default::default(),
        font_line: None,
    }
}

fn range(l: &LineBox) -> (u32, u32) {
    let s = l
        .runs
        .iter()
        .map(|r| r.source_range.start)
        .min()
        .unwrap_or(l.source_start);
    let e = l
        .runs
        .iter()
        .map(|r| r.source_range.end)
        .max()
        .unwrap_or(l.source_start);
    (s, e)
}

fn ranges(p: &ParagraphBox) -> Vec<(u32, u32)> {
    p.lines.iter().map(range).collect()
}

/// At the paragraph's own width a fragment reproduces the whole
/// paragraph's lines: the tail from line 2 (no first-line indent, no
/// marker) and the head through line 2 (its last line still justified —
/// it ends mid-paragraph).
#[test]
fn a_fragment_at_the_same_width_reproduces_its_lines() {
    let fonts = stack();
    let spans = [span(TEXT.len())];
    let whole = layout_paragraph(cfg(&fonts, TEXT, &spans, 220.0, Alignment::Justify));
    assert!(whole.lines.len() >= 5, "{}", whole.lines.len());
    assert!(whole.marker.is_some());
    let r = ranges(&whole);

    let tail = layout_paragraph_fragment(
        cfg(&fonts, TEXT, &spans, 220.0, Alignment::Justify),
        r[2].0 as usize..TEXT.len(),
    );
    assert_eq!(ranges(&tail), r[2..].to_vec());
    assert!(
        tail.marker.is_none(),
        "only the first fragment has the marker"
    );
    for (a, b) in tail.lines.iter().zip(&whole.lines[2..]) {
        assert_eq!(a.origin.x, b.origin.x, "no first-line indent");
        assert_eq!(a.width, b.width, "justified alike");
    }

    let head = layout_paragraph_fragment(
        cfg(&fonts, TEXT, &spans, 220.0, Alignment::Justify),
        0..r[2].1 as usize,
    );
    assert_eq!(ranges(&head), r[..3].to_vec());
    assert!(head.marker.is_some());
    for (a, b) in head.lines.iter().zip(&whole.lines[..3]) {
        assert_eq!(a.origin.x, b.origin.x);
        assert_eq!(a.width, b.width, "the head's last line is justified too");
    }
}

/// At another width the fragment covers exactly its bytes, re-broken.
#[test]
fn a_fragment_at_another_width_rewraps_only_its_bytes() {
    let fonts = stack();
    let spans = [span(TEXT.len())];
    let narrow = layout_paragraph(cfg(&fonts, TEXT, &spans, 160.0, Alignment::Start));
    let r = ranges(&narrow);
    let from = r[3].0 as usize;
    let wide = layout_paragraph_fragment(
        cfg(&fonts, TEXT, &spans, 400.0, Alignment::Start),
        from..TEXT.len(),
    );
    let w = ranges(&wide);
    assert_eq!(w.first().unwrap().0 as usize, from);
    assert_eq!(w.last().unwrap().1 as usize, TEXT.len());
    assert!(w.len() < r.len() - 3, "the wide column holds more per line");
    for pair in w.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "lines in order: {pair:?}");
    }
    let x0 = wide.lines[0].origin.x;
    assert!(
        wide.lines.iter().all(|l| l.origin.x == x0),
        "a continuation's lines all start at the indent"
    );
    assert_eq!(wide.size.width, 400.0);
}

/// Soft breaks: a fragment that opens on a blank soft-break line keeps
/// it, and one that ends right before it does not take it.
#[test]
fn soft_break_lines_belong_to_the_fragment_they_sit_in() {
    let fonts = stack();
    let text = "first line\u{2028}\u{2028}third line";
    let spans = [span(text.len())];
    let whole = layout_paragraph(cfg(&fonts, text, &spans, 400.0, Alignment::Start));
    let r = ranges(&whole);
    assert_eq!(r.len(), 3, "{r:?}");
    let from_blank = layout_paragraph_fragment(
        cfg(&fonts, text, &spans, 300.0, Alignment::Start),
        r[1].0 as usize..text.len(),
    );
    assert_eq!(ranges(&from_blank), r[1..].to_vec());
    let head = layout_paragraph_fragment(
        cfg(&fonts, text, &spans, 300.0, Alignment::Start),
        0..r[0].1 as usize,
    );
    assert_eq!(ranges(&head), r[..1].to_vec());
}
