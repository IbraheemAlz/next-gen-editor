//! Issue #858 — the line a display formula stands on: it is the formula's
//! alone, and the formula is as wide as what a float or an indent leaves of
//! it.

use super::MathBox;
use super::tests::{PX, set_in, stacks};
use crate::boxes::{LineBox, StyleSpan};
use crate::paragraph::{
    InlineObjectInfo, InlineObjectInfoKind, ParagraphConfig, layout_paragraph_wrapped,
};
use crate::wrap::WrapCutout;
use format_docx::test_fixtures::formulas as omml;
use std::sync::Arc;
use text_pipeline::{Alignment, ShapingDirection};

const WIDTH: f32 = 2000.0;

/// A float over the first 600 of the column's height, from `x0` to `x1`.
fn float(x0: f32, x1: f32) -> [WrapCutout; 1] {
    [WrapCutout {
        x0,
        x1,
        y0: 0.0,
        y1: 600.0,
    }]
}

/// The lines of `text`, whose every object is the display formula `content`.
fn lines(
    text: &str,
    [jc, content]: [&str; 2],
    marker: Option<&str>,
    cuts: &[WrapCutout],
) -> Vec<LineBox> {
    let fonts = &stacks()[0];
    let xml = omml::display(jc, &omml::run(content));
    let set = Arc::new(set_in(fonts, &xml, WIDTH));
    let objects: Vec<_> = text
        .match_indices('\u{FFFC}')
        .map(|(at, _)| InlineObjectInfo {
            at: at as u32,
            width_px: set.width,
            height_px: set.ascent + set.descent,
            kind: InlineObjectInfoKind::Math(set.clone()),
        })
        .collect();
    let spans = [StyleSpan {
        start: 0,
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
        fx: Default::default(),
    }];
    let config = ParagraphConfig {
        text,
        fonts,
        inline_objects: &objects,
        spans: &spans,
        base_direction: ShapingDirection::Ltr,
        max_width: WIDTH,
        line_height: PX,
        line_height_exact: false,
        alignment: Alignment::Start,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: marker.map(str::to_owned),
        px_size_for_marker: PX,
        tab_stops_px: &[],
        default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
        font_line: None,
        hyphenation: None,
        breaks: Default::default(),
    };
    layout_paragraph_wrapped(config, cuts).paragraph.lines
}

fn formula(line: &LineBox) -> &MathBox {
    let mut formulas = line.runs.iter().filter_map(|r| r.math.as_deref());
    formulas.next().expect("a formula on the line")
}

/// It stands in the room beside a float, where its justification puts it
/// there. One that is too wide for that room goes below the float.
#[test]
fn a_display_formula_stands_beside_a_float() {
    for (jc, lead) in [("left", 0.0), ("", 0.5), ("right", 1.0)] {
        let beside = lines("\u{FFFC}", [jc, "x+y"], None, &float(-1.0, 800.0));
        let set = formula(&beside[0]);
        assert_eq!((beside.len(), beside[0].origin.y), (1, 0.0));
        assert_eq!((beside[0].origin.x, beside[0].width), (800.0, 1200.0));
        assert_eq!(set.width, 1200.0);
        assert!(set.slack > 800.0 && set.slack < 1100.0, "{}", set.slack);
        let x = set.runs[0].glyphs[0].x;
        assert!((x - set.slack * lead).abs() < 0.01, "{jc}: {x}");
    }
    let wide = lines(
        "\u{FFFC}",
        ["", "a+b+c+d+e+f+g+h+i"],
        None,
        &float(-1.0, 800.0),
    );
    assert_eq!((wide.len(), wide[0].origin.x), (1, 0.0));
    assert!(wide[0].origin.y >= 600.0 && wide[0].width == WIDTH);
}

/// Whatever room is left beside it, before it and behind it: nothing else
/// stands on its line.
#[test]
fn the_line_of_a_display_formula_is_its_own() {
    let starts = |lines: &[LineBox]| lines.iter().map(|l| l.source_start).collect::<Vec<_>>();
    let text = "to \u{FFFC}  \u{FFFC}so";
    let laid = lines(text, ["", "x"], None, &[]);
    assert_eq!(starts(&laid), [0, 3, 8, 11]);
    assert!(laid[0].width < 3.0 * PX && laid[3].width < 3.0 * PX);
    for line in &laid[1..3] {
        assert_eq!(formula(line).width, WIDTH);
    }
    /* A float in the middle of the column leaves room on both sides. */
    let split = lines("\u{FFFC}so", ["", "x"], None, &float(900.0, 1100.0));
    assert_eq!(starts(&split), [0, 3]);
    assert_eq!(formula(&split[0]).width, 900.0);
    assert!(split[1].origin.y >= split[0].height && split[1].origin.x == 0.0);
}

/// The number of a list item without a gutter stands in front of it: it takes
/// what is left of the line.
#[test]
fn a_display_formula_leaves_the_room_of_its_list_number() {
    let laid = lines("\u{FFFC}", ["", "x"], Some("1."), &[]);
    assert_eq!(laid.len(), 1);
    let (x, width) = (laid[0].origin.x, formula(&laid[0]).width);
    assert!(x > 0.5 * PX, "{x}");
    assert!((x + width - WIDTH).abs() < 0.01, "{x} and {width}");
}
