use super::*;
use crate::boxes::{Point, Size, TableCellBox};
use engine::{BorderStyle, CellBorders};

const W: f32 = 100.0;
const H: f32 = 20.0;

fn stroke(token: &str, sz: u16, rgb: [u8; 3]) -> Option<BorderStroke> {
    Some(BorderStroke {
        style: BorderStyle::from_token(token),
        size_eighth_pt: sz,
        color: Some([rgb[0], rgb[1], rgb[2], 255]),
        ..Default::default()
    })
}

/// A `rows` x `cols` table, every cell `W` x `H` plus its top border, the
/// perimeter `outer` and the lines inside `inner`.
fn grid(
    rows: usize,
    cols: usize,
    outer: &Option<BorderStroke>,
    inner: &Option<BorderStroke>,
) -> TableBox {
    let mut y = 0.0;
    let mut out: Vec<TableRowBox> = Vec::new();
    for r in 0..rows {
        let edge = |at_edge: bool| {
            if at_edge {
                outer.clone()
            } else {
                inner.clone()
            }
        };
        let above = border_room(&edge(r == 0), 1.0);
        let height = H + above;
        let cells = (0..cols)
            .map(|c| TableCellBox {
                origin: Point {
                    x: c as f32 * W,
                    y: 0.0,
                },
                size: Size { width: W, height },
                grid_col: c as u32,
                grid_span: 1,
                v_merge: VMergeRole::None,
                borders: CellBorders {
                    top: edge(r == 0),
                    left: edge(c == 0),
                    bottom: edge(r + 1 == rows),
                    right: edge(c + 1 == cols),
                    ..Default::default()
                },
                shading: None,
                content: Vec::new(),
                padding_left: 0.0,
                padding_top: above,
                padding_right: 0.0,
                padding_bottom: 0.0,
                ..Default::default()
            })
            .collect();
        out.push(TableRowBox {
            origin: Point { x: 0.0, y },
            size: Size {
                width: cols as f32 * W,
                height,
            },
            cells,
            header: false,
            cant_split: false,
            source_row: r as u32,
            exact_height: false,
            border_above: above,
            border_below: border_room(&edge(r + 1 == rows), 1.0),
            ..Default::default()
        });
        y += height;
    }
    close_last_row(&mut out);
    let height = y + out.last().map_or(0.0, TableRowBox::closing);
    TableBox {
        origin: Point::default(),
        size: Size {
            width: cols as f32 * W,
            height,
        },
        columns: vec![W; cols],
        rows: out,
        outer_borders: CellBorders::default(),
        placement_dx: 0.0,
    }
}

type Ink = ([f32; 4], [u8; 3]);

fn painted(t: &TableBox) -> Vec<Ink> {
    let mut out = Vec::new();
    table_border_pieces(t, [0.0, 0.0], BorderUnits::PDF, &mut |p| {
        let (l, t, r, b) = p.rect();
        out.push(([l, t, r, b], [p.color[0], p.color[1], p.color[2]]));
    });
    out
}

/// The colour at a point: what was painted there last.
fn at(ink: &[Ink], x: f32, y: f32) -> Option<[u8; 3]> {
    ink.iter()
        .rev()
        .find(|([l, t, r, b], _)| x > *l && x < *r && y > *t && y < *b)
        .map(|(_, c)| *c)
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

#[test]
fn a_bottom_border_has_room_only_where_the_table_ends() {
    let line = stroke("single", 24, RED);
    let t = grid(3, 2, &line, &line);
    let heights: Vec<f32> = t.rows.iter().map(|r| r.size.height).collect();
    assert_eq!(heights, vec![H + 3.0, H + 3.0, H + 6.0]);
    assert_eq!(t.rows[1].closing(), 0.0);
    assert_eq!(t.rows[1].closing_room(), 3.0);
    assert_eq!(t.rows[2].closing(), 3.0);
    assert_eq!(t.rows[2].cells[0].padding_bottom, 3.0);
    /* Closing twice changes nothing. */
    let mut rows = t.rows.clone();
    close_last_row(&mut rows);
    assert_eq!(rows[2].size.height, H + 6.0);
}

#[test]
fn a_merged_cell_that_ends_with_the_table_closes_with_it() {
    let line = stroke("single", 24, RED);
    let mut t = grid(3, 2, &line, &line);
    let mut rows = t.rows.split_off(0);
    rows[2] = {
        /* Undo the closing of the fixture. */
        let mut r = rows[1].clone();
        r.origin.y = rows[2].origin.y;
        r
    };
    rows[1].cells[0].v_merge = VMergeRole::Restart;
    rows[1].cells[0].size.height = 2.0 * (H + 3.0);
    rows[2].cells[0].v_merge = VMergeRole::Continue;
    close_last_row(&mut rows);
    assert_eq!(rows[1].cells[0].size.height, 2.0 * (H + 3.0) + 3.0);
    assert_eq!(rows[1].cells[0].padding_bottom, 3.0);
    assert_eq!(rows[1].cells[1].size.height, H + 3.0);
}

/// After a page break a row stands under a repeated header row or under
/// nothing: it takes the room of the line that is drawn there.
#[test]
fn a_row_takes_the_room_of_the_line_above_it_on_its_page() {
    let t = grid(3, 2, &stroke("single", 8, RED), &stroke("single", 8, RED));
    let mut header = t.rows[0].clone();
    header.border_below = 3.0;
    let mut row = t.rows[1].clone();
    let sizes = |r: &TableRowBox| {
        let c = &r.cells[1];
        [r.border_above, r.size.height, c.size.height, c.padding_top]
    };
    row.stand_under(Some(&header), 1.0);
    assert_eq!(sizes(&row), [3.0, H + 3.0, H + 3.0, 3.0]);
    row.stand_under(None, 1.0);
    assert_eq!(sizes(&row), [1.0, H + 1.0, H + 1.0, 1.0], "its own line");
    /* An exact height holds its border. Text at the row's bottom stays. */
    row.exact_height = true;
    for (lead, want) in [(0.0, 0.0), (0.5, 0.0), (5.0, 3.0)] {
        let mut row = row.clone();
        let mut text =
            crate::boxes::ParagraphBox::collapsed(W, text_pipeline::ShapingDirection::Ltr);
        text.origin.y = lead;
        row.cells[1].content = vec![crate::boxes::LayoutBlock::Paragraph(text)];
        row.stand_under(Some(&header), 1.0);
        assert_eq!(sizes(&row), [3.0, H + 1.0, H + 1.0, 3.0]);
        assert_eq!(row.cells[1].content[0].origin().y, want, "from {lead}");
    }
}

/// A line stands in the room of its row; a vertical one is centred on its
/// grid line; the frame closes at its outer corners.
#[test]
fn single_lines_fill_their_room() {
    let line = stroke("single", 24, RED);
    let ink = painted(&grid(2, 2, &line, &line));
    /* Verticals: three grid lines, cut by the horizontal ones. */
    let horizontal: Vec<[f32; 4]> = ink
        .iter()
        .map(|i| i.0)
        .filter(|r| r[2] - r[0] > 50.0)
        .collect();
    assert_eq!(
        horizontal,
        vec![
            [-1.5, 0.0, 201.5, 3.0],
            [-1.5, 23.0, 201.5, 26.0],
            [-1.5, 46.0, 201.5, 49.0],
        ]
    );
    let vertical: Vec<[f32; 4]> = ink
        .iter()
        .map(|i| i.0)
        .filter(|r| r[2] - r[0] < 50.0)
        .collect();
    assert_eq!(vertical.len(), 6);
    assert_eq!(vertical[0], [-1.5, 3.0, 1.5, 23.0]);
    assert_eq!(vertical[3], [98.5, 26.0, 101.5, 46.0]);
}

/// Issue #644 — a horizontal line owns the junctions: the inner one runs
/// over the perimeter to its outer edge.
#[test]
fn horizontal_lines_own_the_junctions() {
    let t = grid(
        2,
        2,
        &stroke("single", 24, BLUE),
        &stroke("single", 24, RED),
    );
    let ink = painted(&t);
    assert_eq!(
        at(&ink, -1.0, 24.5),
        Some(RED),
        "the inner line crosses the frame"
    );
    assert_eq!(at(&ink, -1.0, 10.0), Some(BLUE));
    assert_eq!(at(&ink, 100.0, 1.0), Some(BLUE), "the frame is not crossed");
    assert_eq!(at(&ink, 100.0, 10.0), Some(RED));
    /* Inside lines only: they end at the outermost grid lines. */
    let ink = painted(&grid(2, 2, &None, &stroke("single", 24, RED)));
    assert_eq!(at(&ink, 0.5, 21.0), Some(RED));
    assert_eq!(at(&ink, -0.5, 21.0), None);
    assert_eq!(at(&ink, 100.0, 0.5), Some(RED), "from the first row's top");
}

/// Issue #644 — with `double` everywhere every cell shows its own closed
/// rectangle, the gap runs through as a cross, and one closed rectangle
/// goes around the table.
#[test]
fn double_lines_close_around_every_cell() {
    let line = stroke("double", 24, RED);
    let ink = painted(&grid(2, 2, &line, &line));
    /* The junction at (100, 29..38): lines 0..3 and 6..9 across, 95.5..98.5
    and 101.5..104.5 along. */
    let (y, x) = (29.0, 100.0);
    for d in [-20.0, -1.0, 0.0, 1.0, 20.0] {
        assert_eq!(at(&ink, x + d, y + 4.5), None, "gap across at {d}");
        assert_eq!(at(&ink, x, y + 4.5 + d), None, "gap down at {d}");
    }
    for (dx, dy) in [(-3.0, 1.5), (3.0, 1.5), (-3.0, 7.5), (3.0, 7.5)] {
        assert_eq!(at(&ink, x + dx, y + dy), Some(RED), "corner {dx} {dy}");
    }
    /* On the frame: the outer line is whole, the inner one opens into the
    gap of the line that meets it. */
    assert_eq!(at(&ink, 100.0, 1.5), Some(RED), "outer line on top");
    assert_eq!(at(&ink, 100.0, 7.5), None, "inner line parted");
    assert_eq!(at(&ink, -3.0, 33.5), Some(RED), "outer line on the left");
    assert_eq!(at(&ink, 3.0, 33.5), None);
    assert_eq!(at(&ink, -4.0, 0.5), Some(RED), "outer corner");
}

/// Issue #644 — with three lines the middle ones form one connected grid.
#[test]
fn the_middle_lines_are_one_grid() {
    let line = stroke("thinThickThinSmallGap", 24, RED);
    let ink = painted(&grid(2, 2, &line, &line));
    /* 0.75, gap 0.75, 3, gap 0.75, 0.75: 6 pt. The strip of row 2 starts
    at 26, the vertical line at 97. */
    let (y, x) = (26.0, 97.0);
    for i in 0..60 {
        let d = i as f32 * 0.11 + 0.01;
        assert_eq!(at(&ink, x + d, y + 3.0), Some(RED), "across at {d}");
        assert_eq!(at(&ink, x + 3.0, y + d), Some(RED), "down at {d}");
    }
    assert_eq!(
        at(&ink, x + 1.1, y + 1.1),
        None,
        "the small gap turns the corner"
    );
    assert_eq!(
        at(&ink, x + 0.4, y + 0.4),
        Some(RED),
        "and so does the thin line"
    );
    assert_eq!(
        at(&ink, 0.0, y + 3.0),
        Some(RED),
        "the grid reaches the frame"
    );
    assert_eq!(at(&ink, x + 3.0, 1.1), None, "the frame's gap is whole");
}

/// Two cells name different strokes for the line between them: the thicker
/// one is painted, alone.
#[test]
fn the_thicker_stroke_wins_a_shared_line() {
    let mut t = grid(1, 2, &None, &None);
    t.rows[0].cells[0].borders.right = stroke("single", 24, BLUE);
    t.rows[0].cells[1].borders.left = stroke("single", 8, RED);
    let ink = painted(&t);
    assert_eq!(ink, vec![([98.5, 0.0, 101.5, H], BLUE)]);
}

/// Which one that is does not depend on the zoom: at 100 % both are one
/// pixel wide.
#[test]
fn the_choice_between_two_strokes_is_the_same_at_every_zoom() {
    let mut t = grid(1, 2, &None, &None);
    t.rows[0].cells[0].borders.right = stroke("single", 6, BLUE);
    t.rows[0].cells[1].borders.left = stroke("single", 4, RED);
    let colours = |t: &TableBox| {
        [0.5, 4.0 / 3.0, 4.0].map(BorderUnits::screen).map(|units| {
            let mut out = Vec::new();
            table_border_pieces(t, [0.0, 0.0], units, &mut |p| out.push(p.color));
            out
        })
    };
    let blue = vec![[BLUE[0], BLUE[1], BLUE[2], 255]];
    assert_eq!(colours(&t), [blue.clone(), blue.clone(), blue.clone()]);

    /* Equally thick: the darker one, whichever cell names it. */
    const GREY: [u8; 3] = [200, 200, 200];
    t.rows[0].cells[0].borders.right = stroke("single", 4, GREY);
    t.rows[0].cells[1].borders.left = stroke("single", 4, BLUE);
    assert_eq!(colours(&t), [blue.clone(), blue.clone(), blue.clone()]);
    t.rows[0].cells[0].borders.right = stroke("single", 4, BLUE);
    t.rows[0].cells[1].borders.left = stroke("single", 4, GREY);
    assert_eq!(colours(&t), [blue.clone(), blue.clone(), blue]);
}

#[test]
fn a_line_stops_at_a_merged_cell() {
    let line = stroke("double", 8, RED);
    let mut t = grid(2, 2, &line, &line);
    let row = t.rows[1].size.height;
    t.rows[0].cells[0].v_merge = VMergeRole::Restart;
    t.rows[0].cells[0].size.height += row;
    t.rows[0].cells[0].borders.bottom = line.clone();
    t.rows[1].cells[0].v_merge = VMergeRole::Continue;
    let ink = painted(&t);
    let y = t.rows[1].origin.y;
    assert_eq!(
        at(&ink, 50.0, y + 0.5),
        None,
        "nothing across the merged cell"
    );
    assert_eq!(at(&ink, 150.0, y + 0.5), Some(RED));
    for i in 0..30 {
        let d = i as f32 * 0.1 + 0.01;
        assert_eq!(
            at(&ink, 99.0, y + d),
            Some(RED),
            "its own edge is whole at {d}"
        );
    }
}

#[test]
fn a_table_without_borders_paints_and_takes_nothing() {
    let t = grid(3, 3, &None, &None);
    assert!(painted(&t).is_empty());
    assert_eq!(t.size.height, 3.0 * H);
    assert_eq!(border_room(&stroke("none", 24, RED), 2.0), 0.0);
    assert_eq!(cell_inset(5.4, 3.0), 5.4);
    assert_eq!(cell_inset(5.4, 12.0), 6.0);
}
