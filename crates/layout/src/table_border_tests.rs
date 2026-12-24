use super::*;
use crate::border_paint::border_pieces;
use crate::boxes::{Point, Size, TableCellBox};
use crate::{BorderEdge, BorderSide, PatternBudget};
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
/// table's perimeter `outer` and its lines inside `inner`.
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
                table_lines: [true; 2],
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
            border_opening: border_room(outer, 1.0),
            border_closing: border_room(outer, 1.0),
            ..Default::default()
        });
        y += height;
    }
    let outer_borders = CellBorders {
        top: outer.clone(),
        left: outer.clone(),
        bottom: outer.clone(),
        right: outer.clone(),
        ..Default::default()
    };
    close_last_row(&mut out, &outer_borders);
    let height = y + out.last().map_or(0.0, TableRowBox::closing);
    TableBox {
        origin: Point::default(),
        size: Size {
            width: cols as f32 * W,
            height,
        },
        columns: vec![W; cols],
        rows: out,
        outer_borders,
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
    close_last_row(&mut rows, &t.outer_borders);
    assert_eq!(rows[2].size.height, H + 6.0);
}

/// Issue #923 — cut by a page, the part above closes with the table's bottom
/// border and the part below opens with its top border, each with the room of
/// it; a cell's own border stays its own.
#[test]
fn a_page_break_shows_the_tables_outer_borders() {
    let (red, blue) = (stroke("single", 24, RED), stroke("single", 8, BLUE));
    let own = stroke("single", 16, [0, 128, 0]);
    let t = grid(4, 2, &red, &blue);
    let mut rows = t.rows.clone();
    rows[1].cells[1].borders.bottom = own.clone();
    rows[1].cells[1].table_lines[1] = false;
    let mut below = rows.split_off(2);
    close_last_row(&mut rows, &t.outer_borders);
    assert_eq!(rows[1].cells[0].borders.bottom, red);
    assert_eq!(rows[1].cells[1].borders.bottom, own);
    assert_eq!(rows[1].size.height, H + 1.0 + 3.0);
    assert_eq!(rows[0].cells[0].borders.bottom, blue, "only at the cut");

    let sizes = |r: &TableRowBox| [r.size.height, r.border_above, r.cells[0].padding_top];
    assert_eq!(sizes(&below[0]), [H + 1.0, 1.0, 1.0]);
    let continued = below[0].clone();
    below[0].open(&t.outer_borders);
    assert_eq!(below[0].cells[0].borders.top, red);
    assert_eq!(sizes(&below[0]), [H + 3.0, 3.0, 3.0]);
    /* Under a repeated header row the line between two rows stays. */
    let mut under = continued;
    under.stand_under(&t.rows[0], 1.0);
    assert_eq!(under.cells[0].borders.top, blue);
    assert_eq!(sizes(&under), [H + 1.0, 1.0, 1.0]);
}

/// Issue #877 — cells that stand apart: the frame is centred on the outer
/// grid lines at the sides and inside the table's height, every cell has its
/// own four lines inside its box.
#[test]
fn cells_that_stand_apart_have_boxes_of_their_own() {
    let mut t = grid(1, 2, &stroke("single", 16, RED), &None);
    t.size.height = 40.0;
    t.rows[0].spaced = true;
    t.rows[0].size.height = 40.0;
    for (i, c) in t.rows[0].cells.iter_mut().enumerate() {
        c.size.height = 40.0;
        c.gap = crate::boxes::CellGap {
            left: [5.0, 2.0][i],
            top: 6.0,
            right: [2.0, 5.0][i],
            bottom: 6.0,
        };
        c.borders = CellBorders {
            top: stroke("single", 8, BLUE),
            left: stroke("single", 8, BLUE),
            bottom: stroke("single", 8, BLUE),
            right: stroke("single", 8, BLUE),
            ..Default::default()
        };
    }
    let ink = painted(&t);
    let of = |colour: [u8; 3]| -> Vec<[f32; 4]> {
        ink.iter().filter(|i| i.1 == colour).map(|i| i.0).collect()
    };
    assert_eq!(
        of(RED),
        vec![
            [-1.0, 0.0, 201.0, 2.0],
            [-1.0, 0.0, 1.0, 40.0],
            [199.0, 0.0, 201.0, 40.0],
            [-1.0, 38.0, 201.0, 40.0],
        ]
    );
    assert_eq!(
        of(BLUE)[..4],
        [
            [5.0, 6.0, 98.0, 7.0],
            [5.0, 6.0, 6.0, 34.0],
            [97.0, 6.0, 98.0, 34.0],
            [5.0, 33.0, 98.0, 34.0],
        ]
    );
    assert_eq!(of(BLUE)[4], [102.0, 6.0, 195.0, 7.0]);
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
    close_last_row(&mut rows, &t.outer_borders);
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
    row.stand_under(&header, 1.0);
    assert_eq!(sizes(&row), [3.0, H + 3.0, H + 3.0, 3.0]);
    row.open(&t.outer_borders);
    assert_eq!(
        sizes(&row),
        [1.0, H + 1.0, H + 1.0, 1.0],
        "the table's line"
    );
    /* An exact height holds its border. Text at the row's bottom stays. */
    row.exact_height = true;
    for (lead, want) in [(0.0, 0.0), (0.5, 0.0), (5.0, 3.0)] {
        let mut row = row.clone();
        let mut text =
            crate::boxes::ParagraphBox::collapsed(W, text_pipeline::ShapingDirection::Ltr);
        text.origin.y = lead;
        row.cells[1].content = vec![crate::boxes::LayoutBlock::Paragraph(text)];
        row.stand_under(&header, 1.0);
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

/// `n` rows of one cell under a row of `cols` cells.
fn wide_over_tall(cols: usize, n: usize) -> TableBox {
    let mut t = grid(1, cols, &None, &None);
    let below = grid(n, 1, &None, &None);
    t.rows.extend(below.rows.into_iter().map(|mut r| {
        r.origin.y += H;
        r
    }));
    t
}

/// Issue #1020 — what the painter keeps of a table follows its cells, not
/// its rows times its columns.
#[test]
fn a_wide_and_tall_table_keeps_only_its_own_lines() {
    let mut t = wide_over_tall(1000, 13_000);
    assert!(
        Grid::new(&t, BorderUnits::PDF).is_none(),
        "no border at all"
    );
    let line = stroke("single", 8, RED);
    t.rows[5_000].cells[0].borders.top = line.clone();
    t.rows[0].cells[999].borders.right = line;
    let g = Grid::new(&t, BorderUnits::PDF).unwrap();
    let kept = |lists: &[Vec<(u32, u32)>]| lists.iter().map(Vec::len).sum::<usize>();
    assert_eq!(g.strokes.0.len(), 1);
    assert_eq!(g.across.iter().map(Vec::len).sum::<usize>(), 1);
    assert_eq!((kept(&g.down), kept(&g.cells)), (1, 13_001));
    let ys = 5_000.0 * H;
    assert_eq!(
        painted(&t),
        [
            ([99_999.5, 0.0, 100_000.5, H], RED),
            ([0.0, ys, W, ys + 1.0], RED),
        ]
    );
}

/// Where the cells above and below a boundary disagree about where one ends,
/// every stretch of it has the line that outranks the other there.
#[test]
fn lines_of_cells_that_do_not_line_up_meet_on_one_boundary() {
    let (thin, thick) = (stroke("single", 8, RED), stroke("single", 24, BLUE));
    let mut t = grid(2, 3, &None, &None);
    /* Above: one cell over the first two columns. */
    t.rows[0].cells.remove(1);
    t.rows[0].cells[0].size.width = 2.0 * W;
    t.rows[0].cells[0].borders.bottom = thin.clone();
    t.rows[1].cells[1].borders.top = thick.clone();
    t.rows[1].cells[2].borders.top = thin;
    assert_eq!(
        painted(&t),
        [
            ([0.0, H, W, H + 1.0], RED),
            ([W, H, 2.0 * W, H + 3.0], BLUE),
            ([2.0 * W, H, 3.0 * W, H + 1.0], RED),
        ]
    );
}

/// Issue #1020 — ten thousand wavy lines on one page: the first ones are
/// waves, and when the page has had its pieces the rest are solid.
#[test]
fn a_page_of_wavy_lines_stays_within_its_budget() {
    let wave = stroke("wave", 6, RED);
    let t = grid(13_000, 1, &None, &wave);
    let budget = PatternBudget::page();
    let mut pieces = Vec::new();
    table_border_pieces(&t, [0.0; 2], BorderUnits::PDF.within(&budget), &mut |p| {
        pieces.push(p.rect());
    });
    assert!(budget.ran_out());
    let solid = pieces.iter().filter(|r| r.2 - r.0 == W).count();
    assert!(pieces.len() - solid <= PatternBudget::PAGE);
    assert!(pieces.len() - solid > PatternBudget::PAGE * 9 / 10);
    /* No line is lost. */
    assert_eq!(solid + (pieces.len() - solid) / 200, 12_999);
    assert!(pieces.last().is_some_and(|r| r.2 - r.0 == W));
}

/// `rows` x `cols` cells of `w` x `h`, all edges `line`, laid out at `scale`
/// from `(x, y)`: what the painter draws.
fn on_screen(
    line: &Option<BorderStroke>,
    [rows, cols]: [usize; 2],
    [w, h]: [f32; 2],
    [x, y]: [f32; 2],
    scale: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let mut t = grid(rows, cols, line, line);
    for (r, row) in t.rows.iter_mut().enumerate() {
        row.origin.y = r as f32 * h * scale;
        for (c, cell) in row.cells.iter_mut().enumerate() {
            cell.origin.x = c as f32 * w * scale;
            cell.size = Size {
                width: w * scale,
                height: h * scale,
            };
        }
    }
    let mut out = Vec::new();
    table_border_pieces(&t, [x, y], BorderUnits::screen(scale), &mut |p| {
        out.push(p.rect());
    });
    out
}

/// Issue #989 — every line of a table covers whole pixels, all of them the
/// same number, wherever the rows and columns fall.
#[test]
fn the_lines_of_a_table_are_equally_thick_on_screen() {
    for scale in [1.0_f32, 1.1, 4.0 / 3.0, 1.6, 2.0, 8.0 / 3.0, 3.3] {
        for (token, sz) in [("single", 4), ("single", 12), ("double", 4)] {
            let line = stroke(token, sz, RED);
            let width = (f32::from(sz) / 8.0 * scale).round().max(1.0);
            let rects = on_screen(&line, [10, 3], [50.3, 13.37], [72.4, 71.65], scale);
            assert!(rects.len() >= 11 + 4);
            for (l, t, r, b) in rects {
                assert!([l, t, r, b].iter().all(|v| v.fract() == 0.0));
                assert_eq!((r - l).min(b - t), width, "{token} {sz} at {scale}");
            }
        }
    }
}

/// Issue #989 — the dots of a thin dotted line are pixels of its colour with
/// pixels of paper between them.
#[test]
fn the_dots_of_a_thin_line_are_whole_pixels() {
    for scale in [1.0_f32, 1.15, 4.0 / 3.0, 2.0] {
        let line = stroke("dotted", 4, RED);
        let rects = on_screen(&line, [3, 2], [50.3, 13.37], [72.4, 71.65], scale);
        /* The last line drawn runs across. */
        let last = *rects.last().unwrap();
        let on_it = rects.iter().filter(|r| (r.1, r.3) == (last.1, last.3));
        let dots: Vec<_> = on_it.collect();
        assert!(dots.len() > 40);
        for two in dots.windows(2) {
            let (dot, next) = (two[0], two[1]);
            assert!(dot.0.fract() == 0.0 && dot.2 - dot.0 == 1.0, "{dot:?}");
            assert_eq!(next.0 - dot.0, 2.0, "a pixel of paper between them");
        }
    }
}

/// Issue #953 — two backgrounds that touch leave no pixel free, and one that
/// ends in the middle of a line ends under that line.
#[test]
fn backgrounds_meet_under_the_line_between_them() {
    for scale in [1.0_f32, 1.1, 4.0 / 3.0, 1.6, 2.0, 8.0 / 3.0] {
        let units = BorderUnits::screen(scale);
        for i in 0..400 {
            let x = f64::from(72.4_f32 * scale + i as f32 * 0.137);
            /* The same edge out of two sums. */
            for (end, begin) in [(x, x + 1e-4), (x + 1e-4, x), (x, x)] {
                let left = units.fill([x - 20.0, 0.0, end, 9.0]);
                let right = units.fill([begin, 0.0, x + 20.0, 9.0]);
                assert!(left[2] >= right[0], "at {x}: {left:?} {right:?}");
                assert!((left[2] - x).abs() < 0.52 && (right[0] - x).abs() < 0.52);
                for sz in [2, 4, 8, 12, 24] {
                    let line = stroke("single", sz, RED).unwrap();
                    let edge = BorderEdge {
                        stroke: &line,
                        side: BorderSide::Left,
                        line: [x as f32, 0.0, x as f32, 9.0],
                        meets: [None, None],
                    };
                    border_pieces(edge, units, &mut |p| {
                        let (l, _, r, _) = p.rect();
                        let on = f64::from(l)..=f64::from(r);
                        assert!(on.contains(&left[2]) && on.contains(&right[0]));
                    });
                }
            }
        }
    }
}
