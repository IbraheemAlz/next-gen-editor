//! Every number here is read from a PDF Word made (`tools/layout-compare`,
//! probes `lines` and `page-end`): how far a line reaches above and below its
//! baseline, in points, on Word's grid of a quarter point. The probe is set in
//! Arial, whose metrics Liberation Sans has.

use std::collections::HashMap;
use std::sync::Arc;

use text_pipeline::{Alignment, FontStack, LoadedFont, ShapingDirection};

use crate::InlinePicture;
use crate::boxes::{LayoutBlock, ParagraphBox, SpanFx, StyleSpan};
use crate::marker::ListMarker;
use crate::paginate::PageGeometry;
use crate::paragraph::{
    FontLinePitch, InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph,
};

/// What two places read off the grid may differ by.
const GRID: f32 = 0.27;

const OBJECT: char = '\u{FFFC}';

fn fonts() -> FontStack {
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    let font = LoadedFont::parse("latin".into(), bytes.to_vec()).expect("font");
    FontStack::from_faces(HashMap::from([("latin".into(), Arc::new(font))]), "latin")
}

fn span(start: usize, end: usize, size: f32) -> StyleSpan {
    StyleSpan {
        start: start as u32,
        end: end as u32,
        px_size: size,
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

/// A paragraph of runs `(text, size)`, its mark 12 pt, single-spaced.
struct Para {
    runs: Vec<(&'static str, f32)>,
    mark: f32,
    multiple: f32,
    at_least: f32,
    exactly: Option<f32>,
    /// The size of the bullet in front of it.
    bullet: Option<f32>,
    width: f32,
    raised: f32,
}

fn para(runs: &[(&'static str, f32)]) -> Para {
    Para {
        runs: runs.to_vec(),
        mark: 12.0,
        multiple: 1.0,
        at_least: 0.0,
        exactly: None,
        bullet: None,
        width: 1000.0,
        raised: 0.0,
    }
}

impl Para {
    fn lay_out(&self) -> ParagraphBox {
        let fonts = fonts();
        let metrics = fonts.face("latin").expect("face").line_metrics();
        let (mut text, mut spans) = (String::new(), Vec::new());
        for (run, size) in &self.runs {
            let from = text.len();
            text.push_str(run);
            spans.push(span(from, text.len(), *size));
        }
        if let Some(last) = spans.last_mut() {
            last.fx.raise_px = self.raised;
        }
        let objects: Vec<InlineObjectInfo> = text
            .match_indices(OBJECT)
            .map(|(at, _)| InlineObjectInfo {
                at: at as u32,
                width_px: 40.0,
                height_px: 40.0,
                kind: InlineObjectInfoKind::Image {
                    picture: InlinePicture::Media("rId9".into()),
                    foot: Default::default(),
                },
            })
            .collect();
        let bullet = self.bullet.map(|size| ListMarker {
            spans: vec![span(0, "\u{2022}".len(), size)],
            ..ListMarker::from("\u{2022}")
        });
        let hanging = if bullet.is_some() { 18.0 } else { 0.0 };
        layout_paragraph(ParagraphConfig {
            text: &text,
            fonts: &fonts,
            inline_objects: &objects,
            spans: &spans,
            base_direction: ShapingDirection::Ltr,
            max_width: self.width,
            line_height: self.exactly.unwrap_or(99.0),
            line_height_exact: self.exactly.is_some(),
            alignment: Alignment::Start,
            indent_start_px: 2.0 * hanging,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: hanging,
            marker_text: bullet,
            px_size_for_marker: 12.0,
            tab_stops_px: &[],
            default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
            breaks: Default::default(),
            font_line: self.exactly.is_none().then_some(FontLinePitch {
                multiple: self.multiple,
                at_least: self.at_least,
                empty: metrics.scaled(self.mark),
            }),
            hyphenation: None,
        })
    }

    /// `(above, below)` the baseline of every line.
    #[track_caller]
    fn is(&self, above: f32, below: f32) {
        let laid = self.lay_out();
        assert!(!laid.lines.is_empty());
        for (n, line) in laid.lines.iter().enumerate() {
            let got = (line.baseline, line.height - line.baseline);
            let near = |a: f32, b: f32| (a - b).abs() < GRID;
            assert!(
                near(got.0, above) && near(got.1, below),
                "line {n}: {got:?}, Word ({above}, {below})"
            );
        }
    }
}

/// The text of a line stands where it stands in single spacing, and the extra
/// space is below it, under the last line too. Less than single cuts the line
/// on both sides.
#[test]
fn a_multiple_adds_its_space_below_the_text() {
    let words = "auto Hxg one two three four five six seven eight nine ten eleven";
    for (multiple, above, below) in [
        (240.0, 11.25, 2.5),
        (259.0, 11.5, 3.42),
        (276.0, 11.25, 4.67),
        (360.0, 11.25, 9.42),
        (480.0, 11.25, 16.33),
        (216.0, 10.17, 2.25),
        (168.0, 7.92, 1.75),
    ] {
        let lines = Para {
            multiple: multiple / 240.0,
            width: 200.0,
            ..para(&[(words, 12.0)])
        };
        assert!(lines.lay_out().lines.len() > 1);
        lines.is(above, below);
    }
}

#[test]
fn exactly_puts_the_baseline_at_four_fifths() {
    for (height, above, below) in [
        (8.0, 6.5, 1.5),
        (12.0, 9.5, 2.5),
        (14.0, 11.25, 2.75),
        (20.0, 16.0, 4.0),
        (30.0, 24.0, 6.0),
    ] {
        for runs in [&[("exact Hxg", 12.0)][..], &[]] {
            Para {
                exactly: Some(height),
                ..para(runs)
            }
            .is(above, below);
        }
    }
}

#[test]
fn at_least_adds_what_is_missing_above_the_text() {
    for (height, above) in [(10.0, 11.25), (16.0, 13.5), (30.0, 27.5)] {
        Para {
            at_least: height,
            ..para(&[("least Hxg", 12.0)])
        }
        .is(above, 2.5);
    }
}

/// Only an empty paragraph is as high as its mark.
#[test]
fn the_mark_counts_in_no_paragraph_with_text() {
    for mark in [6.0, 11.0, 20.0, 48.0] {
        Para {
            mark,
            ..para(&[("mark Hxg", 8.0)])
        }
        .is(7.4, 1.75);
    }
    Para {
        mark: 20.0,
        ..para(&[])
    }
    .is(18.75, 4.25);
}

#[test]
fn white_space_makes_no_line_higher() {
    for runs in [
        &[("space Hxg", 8.0), (" ", 20.0)][..],
        &[("space Hxg", 8.0), (" ", 20.0), ("after", 8.0)],
        &[("tab Hxg", 8.0), ("\t", 20.0), ("after", 8.0)],
    ] {
        para(runs).is(7.5, 1.75);
    }
    /* Where there is nothing else the paragraph mark makes the line. */
    para(&[("  ", 20.0)]).is(11.25, 2.5);
}

/// A line between two breaks, or of blanks and a break, is as high as the
/// break that ends it; behind the last one the paragraph mark counts.
#[test]
fn a_line_without_text_is_as_high_as_its_break() {
    let lines = |runs| -> Vec<(f32, f32)> {
        let laid = para(runs).lay_out();
        let room = |l: &crate::LineBox| (l.baseline, l.height - l.baseline);
        laid.lines.iter().map(room).collect()
    };
    let (word, sign, mark) = ((22.5, 5.0), (7.4, 1.75), (11.25, 2.5));
    for (runs, wanted) in [
        (
            &[("Hxg", 24.0), ("\u{2028}\u{2028}", 8.0), ("Hxg", 24.0)][..],
            &[word, sign, word][..],
        ),
        (
            &[("   ", 24.0), ("\u{2028}", 8.0), ("Hxg", 24.0)],
            &[sign, word],
        ),
        (&[("Hxg", 24.0), ("\u{2028}", 8.0)], &[word, mark]),
    ] {
        let got = lines(runs);
        let near =
            |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < GRID && (b - d).abs() < GRID;
        assert!(
            got.len() == wanted.len() && got.iter().zip(wanted).all(|(&g, &w)| near(g, w)),
            "{runs:?}: {got:?}, Word {wanted:?}"
        );
    }
}

#[test]
fn the_largest_text_of_a_line_makes_it() {
    Para {
        multiple: 1.5,
        ..para(&[("small Hxg ", 8.0), ("large Hxg", 24.0)])
    }
    .is(22.74, 18.75);
    Para {
        raised: 6.0,
        ..para(&[("raised Hxg", 12.0), ("up", 12.0)])
    }
    .is(17.24, 2.53);
}

/// Moved text leaves no room behind where nothing else stands.
#[test]
fn text_that_is_moved_takes_its_line_along() {
    for (raised, above, below) in [(6.0, 28.5, 0.0), (-6.0, 16.5, 11.0)] {
        Para {
            raised,
            ..para(&[("Hxg", 24.0)])
        }
        .is(above, below);
    }
}

/// Forty points of picture above the baseline; the multiple counts on the
/// text beside it. Alone on its line nothing is below the baseline but the
/// extra space, which the size of its run gives (11 pt here).
#[test]
fn a_picture_stands_on_the_baseline() {
    let beside = [("picture Hxg \u{FFFC}", 12.0)];
    para(&beside).is(40.0, 2.5);
    let half_more = |runs| Para {
        multiple: 1.5,
        ..para(runs)
    };
    half_more(&beside).is(40.0, 9.48);
    half_more(&[("\u{FFFC}", 11.0)]).is(40.0, 6.25);
}

/// A picture smaller than a line of its run stands at the bottom of one: in a
/// resume of Word's a decorative line of no height takes 13.3 pt in Segoe UI
/// 10, in a brochure one of 17 pt takes 34.5 in Arial 30.
#[test]
fn a_small_picture_alone_takes_a_line() {
    para(&[("\u{FFFC}", 36.0)]).is(41.4, 0.0);
    let half_more = Para {
        multiple: 1.5,
        ..para(&[("\u{FFFC}", 36.0)])
    };
    half_more.is(41.4, 20.7);
}

/// A bullet of 24 pt lifts the line, and hangs below it without counting.
#[test]
fn a_bullet_counts_above_the_baseline_only() {
    let words = "marker Hxg one two three four five six seven eight nine ten";
    for (size, above) in [(24.0, 22.52), (6.0, 11.25)] {
        let item = Para {
            bullet: Some(size),
            width: 200.0,
            ..para(&[(words, 12.0)])
        }
        .lay_out();
        let near = |a: f32, b: f32| (a - b).abs() < GRID;
        assert!(near(item.lines[0].baseline, above), "{:?}", item.lines[0]);
        for (n, line) in item.lines.iter().enumerate() {
            assert!(near(line.height - line.baseline, 2.5), "line {n}: {line:?}");
            assert!(n == 0 || near(line.baseline, 11.25), "line {n}: {line:?}");
        }
    }
}

/// How many of eight one-line paragraphs stay on a page that has room for five
/// of them and `part` of a single line, and where the last one's baseline and
/// its end are. `boxed`: each has a border of its own (half a point, 1 pt from
/// the text), in two colours in turn, so that they do not join.
fn on_the_first_page(multiple: f32, after: f32, part: f32, boxed: bool) -> (usize, f32, f32) {
    let line = Para {
        multiple,
        ..para(&[("1 of 480 0 0.95", 12.0)])
    }
    .lay_out();
    let in_a_box = |n: usize| {
        let edge = Some(engine::BorderStroke {
            style: engine::BorderStyle::Single,
            size_eighth_pt: 4,
            color: Some([0, 0, [0, 255][n % 2], 255]),
            color_theme: None,
            space_pt: Some(1),
            shadow: false,
            frame: false,
        });
        let strokes = engine::CellBorders {
            top: edge.clone(),
            left: edge.clone(),
            bottom: edge.clone(),
            right: edge,
            ..Default::default()
        };
        let mut line = line.clone();
        line.set_borders(crate::ParagraphBorders::new(&strokes, [0.0; 2], 1.0));
        line
    };
    let single = 12.0 * 2355.0 / 2048.0;
    let edges = if boxed { 2.0 * 1.5 } else { 0.0 };
    let room = 5.0 * (single * multiple + after + edges) + part * single;
    let geometry = PageGeometry {
        width: 595.0,
        height: 72.0 + room + 72.0,
        margins: crate::Margins::uniform(72.0),
        header_offset: 0.0,
        footer_offset: 0.0,
        exact: Default::default(),
    };
    let mut pages = crate::Paginator::new(
        geometry,
        Default::default(),
        Default::default(),
        false,
        false,
    );
    for n in 0..8 {
        let line = if boxed { in_a_box(n) } else { line.clone() };
        pages.push_block(LayoutBlock::Paragraph(line), 0.0, after);
    }
    let first = pages.finish().swap_remove(0);
    let last = first.blocks.last().expect("a line").as_paragraph();
    let last = last.expect("a paragraph");
    let top = 72.0 + last.origin.y;
    let line = &last.lines[0];
    let baseline = top + line.origin.y + line.baseline;
    (first.blocks.len(), baseline, top + last.size.height)
}

/// Word keeps a line on the page as long as its text has room there: the extra
/// space of its spacing and the space after it hang over the margin.
#[test]
fn a_page_may_end_in_the_space_below_its_last_line() {
    for (multiple, after, part, lines, baseline) in [
        (2.0, 0.0, 0.95, 5, 193.74),
        (2.0, 0.0, 1.05, 6, 221.23),
        (2.0, 0.0, 1.95, 6, 221.23),
        (1.5, 0.0, 0.95, 5, 165.95),
        (1.5, 0.0, 1.05, 6, 186.74),
        (1.0, 0.0, 0.95, 5, 138.46),
        (1.0, 10.0, 0.95, 5, 178.45),
        (1.0, 10.0, 1.05, 6, 202.24),
        (2.0, 10.0, 0.95, 5, 233.73),
        (2.0, 10.0, 1.05, 6, 271.22),
    ] {
        let (n, at, _) = on_the_first_page(multiple, after, part, false);
        assert_eq!(n, lines, "x {multiple}, {after} after, {part} of a line");
        assert!((at - baseline).abs() < 2.0 * GRID, "{at}, Word {baseline}");
    }
}

/// A border below the last line hangs along with the extra space: Word draws
/// it 10 pt under the end of the text area.
#[test]
fn a_border_hangs_with_the_space_above_it() {
    for (part, lines, baseline, border) in [
        (0.95, 5, 207.3, 225.08),
        (1.05, 5, 207.3, 225.08),
        (1.45, 6, 237.8, 255.58),
        (1.95, 6, 237.8, 255.58),
    ] {
        let (n, at, end) = on_the_first_page(2.0, 0.0, part, true);
        assert_eq!(n, lines, "{part} of a line");
        assert!((at - baseline).abs() < 2.0 * GRID, "{at}, Word {baseline}");
        assert!((end - border).abs() < 3.0 * GRID, "{end}, Word {border}");
    }
}
