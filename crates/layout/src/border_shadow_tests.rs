//! Issue #1170 — Word's settings "Shadow" (`w:shadow`) and "3-D"
//! (`w:frame`): where they show and where they do not.

use super::*;
use crate::boxes::{LayoutBlock, PageBorderBox, ParaFlow, ParagraphBox, Point, Size};
use crate::para_border::{ParagraphBorders, paragraph_decor};
use engine::BorderStyle;
use text_pipeline::ShapingDirection;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// `points` thick, with a shadow.
fn cast(token: &str, points: u16) -> BorderStroke {
    BorderStroke {
        style: BorderStyle::from_token(token),
        size_eighth_pt: points * 8,
        shadow: true,
        ..Default::default()
    }
}

fn all(s: &BorderStroke) -> CellBorders {
    CellBorders {
        top: Some(s.clone()),
        left: Some(s.clone()),
        bottom: Some(s.clone()),
        right: Some(s.clone()),
        ..Default::default()
    }
}

/// What the four `edges` of a box around `[100, 100, 300, 200]` fill, the
/// lines first and the shadow of each side after them.
fn filled(edges: &CellBorders, trail: BorderSide, units: BorderUnits) -> Vec<([f32; 4], [u8; 4])> {
    let mut out = Vec::new();
    for edge in box_edges([100.0, 100.0, 300.0, 200.0], edges) {
        box_edge_pieces(edge, trail, units, &mut |p| {
            let (l, t, r, b) = p.rect();
            out.push(([l, t, r, b], p.color));
        });
    }
    out
}

fn areas(edges: &CellBorders, trail: BorderSide) -> Vec<[f32; 4]> {
    let filled = filled(edges, trail, BorderUnits::PDF);
    filled.into_iter().map(|(area, _)| area).collect()
}

#[test]
fn a_shadow_lies_below_the_box_and_on_the_side_its_reading_ends() {
    let edges = all(&cast("single", 2));
    let box_and_shadow = areas(&edges, BorderSide::Right);
    let lines = [
        [99.0, 99.0, 301.0, 101.0],
        [99.0, 99.0, 101.0, 201.0],
        [299.0, 99.0, 301.0, 201.0],
    ];
    assert_eq!(box_and_shadow[..3], lines, "top, left, right");
    /* As thick as the line, begun that far behind the corner, closed. */
    assert_eq!(box_and_shadow[3], [301.0, 101.0, 303.0, 203.0]);
    assert_eq!(box_and_shadow[4], [99.0, 199.0, 301.0, 201.0], "bottom");
    assert_eq!(box_and_shadow[5], [101.0, 201.0, 303.0, 203.0]);
    assert_eq!(box_and_shadow.len(), 6);

    /* A right-to-left paragraph has it the other way round. */
    let mirrored = areas(&edges, BorderSide::Left);
    assert!(mirrored.contains(&[97.0, 101.0, 99.0, 203.0]));
    assert!(mirrored.contains(&[97.0, 201.0, 299.0, 203.0]));
    assert_eq!(mirrored.len(), 6);
}

#[test]
fn a_shadow_is_one_band_in_the_colour_of_the_border() {
    let mut double = cast("double", 1);
    double.color = Some(RED);
    let red = filled(&all(&double), BorderSide::Right, BorderUnits::PDF);
    /* Two lines on each side and one band on two of them, 3 pt thick. */
    assert_eq!(red.len(), 10);
    assert!(red.iter().all(|(_, color)| *color == RED));
    assert!(red.contains(&([301.5, 101.5, 304.5, 204.5], RED)));
    assert!(red.contains(&([101.5, 201.5, 304.5, 204.5], RED)));

    let dots = all(&cast("dotted", 2));
    let dotted = filled(&dots, BorderSide::Right, BorderUnits::PDF);
    assert!(dotted.contains(&([301.0, 101.0, 303.0, 203.0], BLACK)));
}

#[test]
fn on_a_screen_a_shadow_covers_whole_pixels() {
    for scale in [1.0, 1.333, 1.75, 2.6667] {
        for token in ["single", "double", "thinThickSmallGap"] {
            let units = BorderUnits::screen(scale);
            for (area, _) in filled(&all(&cast(token, 1)), BorderSide::Right, units) {
                assert!(
                    area.iter().all(|v| v.fract() == 0.0),
                    "{token} {scale}: {area:?}"
                );
            }
        }
    }
}

#[test]
fn a_side_without_a_line_or_without_a_shadow_ends_it_there() {
    /* A line alone has its shadow from end to end. */
    let s = cast("single", 2);
    let line = CellBorders {
        bottom: Some(s.clone()),
        ..Default::default()
    };
    let alone = [[100.0, 199.0, 300.0, 201.0], [100.0, 201.0, 300.0, 203.0]];
    assert_eq!(areas(&line, BorderSide::Right), alone);
    /* No shadow on the right: the one below ends with the box. */
    let plain = BorderStroke {
        shadow: false,
        ..s.clone()
    };
    let edges = CellBorders {
        right: Some(plain.clone()),
        ..all(&s)
    };
    let one = areas(&edges, BorderSide::Right);
    assert!(one.contains(&[101.0, 201.0, 301.0, 203.0]));
    assert_eq!(one.len(), 5);
    /* On top, on the left and between two paragraphs it says nothing. */
    let edges = CellBorders {
        top: Some(s.clone()),
        left: Some(s.clone()),
        ..all(&plain)
    };
    assert_eq!(areas(&edges, BorderSide::Right).len(), 4);
}

/// The lines and gaps across a vertical edge at `x`, first to last.
fn across(areas: &[[f32; 4]], x: std::ops::Range<f32>) -> Vec<(f32, f32)> {
    let upright = areas.iter().filter(|a| a[3] - a[1] > a[2] - a[0]);
    let mut out: Vec<(f32, f32)> = upright
        .filter(|a| x.contains(&a[0]))
        .map(|a| (a[0], a[2]))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[test]
fn a_3d_box_turns_its_lines_over_where_its_reading_ends() {
    /* Word paints `thinThickSmallGap` thick, thin on every side. */
    let mut s = cast("thinThickSmallGap", 3);
    s.shadow = false;
    let plain = areas(&all(&s), BorderSide::Right);
    let left = [(97.75, 100.75), (101.5, 102.25)];
    assert_eq!(across(&plain, 90.0..110.0), left);
    assert_eq!(
        across(&plain, 290.0..310.0),
        left.map(|(a, b)| (a + 200.0, b + 200.0))
    );

    s.frame = true;
    let frame = areas(&all(&s), BorderSide::Right);
    assert_eq!(across(&frame, 90.0..110.0), left);
    assert_eq!(
        across(&frame, 290.0..310.0),
        [(297.75, 298.5), (299.25, 302.25)]
    );
    /* The thick line runs around the box on the outside, closed. */
    for outer in [
        [97.75, 97.75, 302.25, 100.75],
        [97.75, 97.75, 100.75, 202.25],
        [299.25, 97.75, 302.25, 202.25],
        [97.75, 199.25, 302.25, 202.25],
    ] {
        assert!(frame.contains(&outer), "{outer:?} in {frame:?}");
    }
    let mirrored = areas(&all(&s), BorderSide::Left);
    assert_eq!(
        across(&mirrored, 290.0..310.0),
        left.map(|(a, b)| (a + 200.0, b + 200.0))
    );

    /* A line that is the same from both sides looks the same. */
    let mut even = cast("double", 1);
    even.shadow = false;
    let before = areas(&all(&even), BorderSide::Right);
    even.frame = true;
    assert_eq!(areas(&all(&even), BorderSide::Right), before);
}

#[test]
fn the_box_of_a_page_has_its_shadow_and_a_table_has_none() {
    let s = cast("single", 2);
    let page = PageBorderBox {
        origin: Point { x: 100.0, y: 100.0 },
        size: Size {
            width: 200.0,
            height: 100.0,
        },
        edges: all(&s),
        behind: false,
    };
    let mut out = Vec::new();
    page.pieces(0.0, BorderUnits::PDF, &mut |p| out.push(p.rect()));
    assert!(out.contains(&(301.0, 101.0, 303.0, 203.0)));
    assert!(out.contains(&(101.0, 201.0, 303.0, 203.0)));

    let mut table = 0;
    box_pieces(
        [100.0, 100.0, 300.0, 200.0],
        &all(&s),
        BorderUnits::PDF,
        &mut |_| table += 1,
    );
    assert_eq!(table, 4);
}

/// The areas a lone paragraph 400 wide and 20 high fills around itself.
fn around(direction: ShapingDirection, clip: Option<(f32, f32)>) -> Vec<[f32; 4]> {
    let mut p = ParagraphBox {
        origin: Point::default(),
        size: Size {
            width: 400.0,
            height: 20.0,
        },
        lines: Vec::new(),
        direction,
        marker: None,
        source_paragraph_id: 1,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: ParaFlow::default(),
        review_mark: None,
        source: None,
    };
    let strokes = all(&BorderStroke {
        space_pt: Some(4),
        ..cast("single", 2)
    });
    p.set_borders(ParagraphBorders::new(&strokes, [0.0; 2], 1.0));
    let blocks = [LayoutBlock::Paragraph(p)];
    let mut out = Vec::new();
    for edge in paragraph_decor(&blocks, 0, BorderUnits::PDF, clip).edges {
        edge.pieces([0.0; 2], BorderUnits::PDF, &mut |p| {
            let (l, t, r, b) = p.rect();
            out.push([l, t, r, b]);
        });
    }
    out
}

#[test]
fn a_paragraph_of_a_cell_keeps_its_shadow_inside_the_cell() {
    let free = around(ShapingDirection::Ltr, None);
    /* The box is 4 pt from the text all around: outside it ends at 406. */
    assert!(free.contains(&[406.0, 2.0, 408.0, 34.0]), "{free:?}");
    assert!(free.contains(&[-4.0, 32.0, 408.0, 34.0]), "{free:?}");
    let arabic = around(ShapingDirection::Rtl, None);
    assert!(arabic.contains(&[-8.0, 2.0, -6.0, 34.0]), "{arabic:?}");
    assert!(arabic.contains(&[-8.0, 32.0, 404.0, 34.0]), "{arabic:?}");
    /* Room for the line, not for its shadow. */
    let tight = around(ShapingDirection::Ltr, Some((-10.0, 407.0)));
    assert_eq!(tight.len(), free.len() - 1);
    assert!(tight.contains(&[-4.0, 32.0, 406.0, 34.0]), "{tight:?}");
    assert!(tight.iter().all(|a| a[2] <= 407.0));
}
