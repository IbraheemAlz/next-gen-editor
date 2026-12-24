//! Issue #356 — conditional table-style formatting reaches the layout and
//! the paint: the fixture (`format_docx::test_fixtures::
//! banded_table_style_docx`, a "Grid Table 4"-shaped style, `<w:tblLook>`
//! first row + first column, no column bands) lays its header row out
//! shaded, white and bold, its first band rows shaded, its first column
//! bold, every edge from the style — with NO direct cell / run formatting
//! in the model. The table cache keys on the style: warm == cold, and a
//! style change re-lays the table.

use super::*;
use format_docx::test_fixtures::{
    BANDED_BAND_FILL, BANDED_GRID_COLOR, BANDED_HEADER_FILL, BANDED_TABLE_ROWS,
    BANDED_TABLE_STYLE_ID, banded_table_style_docx,
};
use render::scene::{DisplayCmd, DisplayList};
use table_cache::TABLE_CACHE_HITS;

const WHITE: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

fn fixture_doc() -> DocumentTree {
    format_docx::read_docx(&banded_table_style_docx())
        .expect("read")
        .document
}

fn layout_of(engine: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = engine.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn table_of(pages: &[PageBox]) -> &TableBox {
    pages[0]
        .blocks
        .iter()
        .find_map(|b| match b {
            LayoutBlock::Table(t) => Some(t),
            LayoutBlock::Paragraph(_) => None,
        })
        .expect("the fixture's table")
}

/// Every laid run of cell `(row, col)`.
fn runs_of(t: &TableBox, row: usize, col: usize) -> Vec<&layout::VisualRun> {
    t.rows[row].cells[col]
        .content
        .iter()
        .filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(_) => None,
        })
        .flat_map(|p| p.lines.iter().flat_map(|l| l.runs.iter()))
        .collect()
}

/// `(bold, colour)` of cell `(row, col)`'s text — every run agrees.
fn text_look(t: &TableBox, row: usize, col: usize) -> (bool, [u8; 4]) {
    let runs = runs_of(t, row, col);
    assert!(!runs.is_empty(), "cell ({row},{col}) laid no run");
    let first = (runs[0].attrs.faux_bold, runs[0].attrs.color);
    for r in &runs {
        assert_eq!(
            (r.attrs.faux_bold, r.attrs.color),
            first,
            "cell ({row},{col})"
        );
    }
    first
}

/// Fills of `rgba` at least `min` px in both directions (cell
/// backgrounds, not border strokes).
fn big_fills(scene: &DisplayList, rgba: [u8; 4], min: f64) -> usize {
    scene
        .cmds
        .iter()
        .filter(|c| {
            matches!(c, DisplayCmd::FillRect { rect, paint }
                if paint.solid_rgba8() == Some(rgba)
                    && rect.y1 - rect.y0 >= min
                    && rect.x1 - rect.x0 >= min)
        })
        .count()
}

#[test]
fn header_row_shading_bold_and_banded_rows_come_from_the_table_style() {
    let engine = tests::test_engine_with_doc(fixture_doc());
    let pages = layout_of(&engine);
    let t = table_of(&pages);
    assert_eq!(t.rows.len(), BANDED_TABLE_ROWS.len());
    let black = [0, 0, 0, 255];

    /* The header row: the `firstRow` fill, white bold text. */
    for c in 0..3 {
        assert_eq!(
            t.rows[0].cells[c].shading,
            Some(BANDED_HEADER_FILL),
            "header {c}"
        );
        assert_eq!(text_look(t, 0, c), (true, WHITE), "header {c}");
    }
    /* Banded rows: rows 1 and 3 are `band1Horz` (counting after the
    header), 2 and 4 are not shaded. `noVBand`: no column bands. */
    for (r, fill) in [
        (1, Some(BANDED_BAND_FILL)),
        (2, None),
        (3, Some(BANDED_BAND_FILL)),
        (4, None),
    ] {
        for c in 0..3 {
            assert_eq!(t.rows[r].cells[c].shading, fill, "row {r} col {c}");
        }
        /* The first column is bold, the others plain. */
        assert_eq!(text_look(t, r, 0), (true, black), "row {r} first column");
        assert_eq!(text_look(t, r, 1), (false, black), "row {r} col 1");
    }

    /* Borders: the header's own (dark) edges; the body edge under it is
    the header's (a cell border beats the table's insideH); the body grid
    is the style's table borders, the perimeter folded into the cells. */
    let head = &t.rows[0].cells[1].borders;
    assert_eq!(
        head.top.as_ref().and_then(|s| s.color),
        Some(BANDED_HEADER_FILL)
    );
    assert_eq!(
        head.bottom.as_ref().and_then(|s| s.color),
        Some(BANDED_HEADER_FILL)
    );
    assert_eq!(
        head.left.as_ref().map(|s| s.style.clone()),
        Some(engine::BorderStyle::None),
        "insideV nil between header cells"
    );
    assert_eq!(t.rows[1].cells[1].borders.top, None);
    let body = &t.rows[2].cells[1].borders;
    for edge in [&body.top, &body.left, &body.bottom, &body.right] {
        assert_eq!(edge.as_ref().and_then(|s| s.color), Some(BANDED_GRID_COLOR));
    }
    assert_eq!(
        t.rows[4].cells[2]
            .borders
            .right
            .as_ref()
            .and_then(|s| s.color),
        Some(BANDED_GRID_COLOR),
        "the table perimeter"
    );
    /* What closes the table at a page cut (issue #923). */
    let closing = t.outer_borders.bottom.as_ref();
    assert_eq!(closing.and_then(|s| s.color), Some(BANDED_GRID_COLOR));

    /* The paint: three header fills, six band fills, white glyph runs. */
    let scene = render::scene::build_document_scene(&pages, 0.0);
    assert_eq!(big_fills(&scene, BANDED_HEADER_FILL, 8.0), 3);
    assert_eq!(big_fills(&scene, BANDED_BAND_FILL, 8.0), 6);
    let white_runs = scene
        .cmds
        .iter()
        .filter(|c| matches!(c, DisplayCmd::DrawGlyphRun(g) if g.paint.solid_rgba8() == Some(WHITE) && g.faux_bold))
        .count();
    assert!(
        white_runs >= 3,
        "a white bold run per header cell: {white_runs}"
    );
}

#[test]
fn without_the_style_the_same_table_is_plain() {
    let mut doc = fixture_doc();
    doc.table_styles.clear();
    let engine = tests::test_engine_with_doc(doc);
    let pages = layout_of(&engine);
    let t = table_of(&pages);
    for r in 0..BANDED_TABLE_ROWS.len() {
        for c in 0..3 {
            assert_eq!(t.rows[r].cells[c].shading, None);
            assert_eq!(t.rows[r].cells[c].borders, engine::CellBorders::default());
            assert_eq!(text_look(t, r, c), (false, [0, 0, 0, 255]), "({r},{c})");
        }
    }
}

/// The table cache keys on the style: a repaint is a verified hit equal
/// to the cold layout, and a change to the style table (here: the header
/// part removed) re-lays the table instead of serving the old box.
#[test]
fn the_table_cache_keys_on_the_style() {
    let _strict = StrictLayoutNotes::on();
    let mut engine = tests::test_engine_with_doc(fixture_doc());
    let cold = layout_of(&engine);
    TABLE_CACHE_HITS.with(|n| n.set(0));
    let warm = layout_of(&engine);
    assert_eq!(
        TABLE_CACHE_HITS.with(std::cell::Cell::get),
        1,
        "a verified hit"
    );
    assert_eq!(
        layout::geometry_fingerprint(&warm),
        layout::geometry_fingerprint(&cold)
    );
    assert_eq!(
        format!("{:?}", render::scene::build_document_scene(&warm, 0.0).cmds),
        format!("{:?}", render::scene::build_document_scene(&cold, 0.0).cmds),
        "warm == cold"
    );

    let mut restyled = engine.undo.current().clone();
    restyled
        .table_styles
        .get_mut(BANDED_TABLE_STYLE_ID)
        .expect("style")
        .parts
        .remove(&engine::TableRegion::FirstRow);
    engine.undo.push(restyled);
    TABLE_CACHE_HITS.with(|n| n.set(0));
    let pages = layout_of(&engine);
    assert_eq!(TABLE_CACHE_HITS.with(std::cell::Cell::get), 0, "re-laid");
    let t = table_of(&pages);
    assert_eq!(t.rows[0].cells[1].shading, None);
    assert_eq!(text_look(t, 0, 1), (false, [0, 0, 0, 255]));
}

/// The table cache keys on the cell paragraphs AS THEY LAY OUT under the
/// layer: a paragraph style that starts restating a document default the
/// layer overrides (Normal's colour = the docDefaults' black) leaves the
/// model paragraph's own key unchanged, yet the header text turns from
/// the layer's white to the style's black — the table is re-laid, never
/// served the white box.
#[test]
fn the_table_cache_keys_on_the_layered_cell_paragraphs() {
    let _strict = StrictLayoutNotes::on();
    let black = [0, 0, 0, 255];
    let mut doc = fixture_doc();
    doc.style_run_defaults.color = Some(black);
    let mut engine = tests::test_engine_with_doc(doc);
    let cold = layout_of(&engine);
    assert_eq!(text_look(table_of(&cold), 0, 1), (true, WHITE));

    let mut restyled = engine.undo.current().clone();
    restyled.styles.get_mut("Normal").expect("Normal").run.color = Some(black);
    engine.undo.push(restyled);
    TABLE_CACHE_HITS.with(|n| n.set(0));
    let pages = layout_of(&engine);
    assert_eq!(TABLE_CACHE_HITS.with(std::cell::Cell::get), 0, "re-laid");
    assert_eq!(
        text_look(table_of(&pages), 0, 1),
        (true, black),
        "the paragraph style beats the table style (§17.7.2)"
    );
}

/// The a11y mirror reads the effective formatting: the header row and
/// the first column bold, the other body cells plain.
#[test]
fn the_accessibility_mirror_reads_the_style_layer() {
    let engine = tests::test_engine_with_doc(fixture_doc());
    let nodes = engine.build_a11y_nodes();
    let table = nodes
        .iter()
        .find_map(|n| match n {
            A11yNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("the table");
    let bold = |r: usize, c: usize| -> Vec<bool> {
        let cell = &table.rows[r].cells[c];
        cell.nodes
            .iter()
            .filter_map(|n| match n {
                A11yNode::Paragraph(p) => Some(p),
                _ => None,
            })
            .flat_map(|p| p.runs.iter().map(|run| run.bold))
            .collect()
    };
    assert_eq!(bold(0, 1), vec![true], "header");
    assert_eq!(bold(2, 0), vec![true], "first column");
    assert_eq!(bold(2, 1), vec![false], "body");
}

/// Issue #356 — a "Table Grid" table (Word for the web's markup, the
/// default table of every Word document): the style's BASE
/// `<w:tblBorders>` draw the whole grid — every cell its four edges,
/// perimeter and inside, auto (black) — and its base `<w:pPr>` lays the
/// cell paragraphs out on single lines (`line="240"`) where the body's
/// paragraphs keep the docDefaults' 1.08. Without the style the same
/// table draws nothing and its cell lines take 1.08 too.
#[test]
fn table_grid_draws_the_whole_grid_and_single_spaces_its_cells() {
    use format_docx::test_fixtures::{TABLE_GRID_ROWS, table_grid_docx};
    let black = [0, 0, 0, 255];
    let read = || {
        format_docx::read_docx(&table_grid_docx())
            .expect("read")
            .document
    };
    let line_heights = |pages: &[PageBox]| -> (f32, f32) {
        let body = pages[0]
            .blocks
            .iter()
            .find_map(|b| match b {
                LayoutBlock::Paragraph(p) => Some(p.lines[0].height),
                LayoutBlock::Table(_) => None,
            })
            .expect("the intro");
        let cell = match &table_of(pages).rows[0].cells[0].content[0] {
            LayoutBlock::Paragraph(p) => p.lines[0].height,
            LayoutBlock::Table(_) => panic!("a paragraph"),
        };
        (body, cell)
    };
    /* Thin black fills: the border strokes. */
    let strokes = |pages: &[PageBox]| {
        render::scene::build_document_scene(pages, 0.0)
            .cmds
            .iter()
            .filter(|c| {
                matches!(c, DisplayCmd::FillRect { rect, paint }
                    if paint.solid_rgba8() == Some(black)
                        && (rect.y1 - rect.y0).min(rect.x1 - rect.x0) <= 2.0)
            })
            .count()
    };

    let engine = tests::test_engine_with_doc(read());
    let pages = layout_of(&engine);
    let t = table_of(&pages);
    assert_eq!(t.rows.len(), TABLE_GRID_ROWS.len());
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let b = &cell.borders;
            for edge in [&b.top, &b.left, &b.bottom, &b.right] {
                let s = edge.as_ref().expect("every edge");
                assert_eq!(s.style, engine::BorderStyle::Single, "({r},{c})");
                assert_eq!(s.color, None, "auto");
            }
        }
    }
    /* Paint: every line once (issue #875) — for 3 x 2 cells four across
    the table and, between them, three down each row. */
    assert_eq!(strokes(&pages), 4 + 3 * 3);
    let (body, cell) = line_heights(&pages);
    assert!(
        (cell / body - 240.0 / 259.0).abs() < 0.01,
        "single-spaced cells: body {body}, cell {cell}"
    );

    let mut plain = read();
    plain.table_styles.clear();
    let engine = tests::test_engine_with_doc(plain);
    let pages = layout_of(&engine);
    assert_eq!(strokes(&pages), 0, "no style, no grid");
    let (body, cell) = line_heights(&pages);
    assert!(
        (cell - body).abs() < 0.01,
        "docDefaults' 1.08: {body} vs {cell}"
    );
}

/// Issues #356 × #731 — a table style whose base `<w:pPr>` carries
/// `<w:bidi/>` lays its cell paragraphs out right-to-left, and the
/// accessibility mirror reports the same direction for them (one
/// resolution, `paragraph_base_direction`, fed by the cell's layer); the
/// body paragraphs around the table stay left-to-right.
#[test]
fn a_table_style_bidi_sets_its_cells_direction_in_layout_and_the_mirror() {
    let mut doc = fixture_doc();
    doc.table_styles
        .get_mut(BANDED_TABLE_STYLE_ID)
        .expect("style")
        .parts
        .get_mut(&engine::TableRegion::WholeTable)
        .expect("whole-table part")
        .para
        .direction = Some(engine::TextDirection::Rtl);
    let engine = tests::test_engine_with_doc(doc);
    let pages = layout_of(&engine);
    let t = table_of(&pages);
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let LayoutBlock::Paragraph(p) = &cell.content[0] else {
                panic!("a paragraph");
            };
            assert_eq!(p.direction, ShapingDirection::Rtl, "cell ({r},{c})");
        }
    }
    let LayoutBlock::Paragraph(intro) = &pages[0].blocks[0] else {
        panic!("the intro");
    };
    assert_eq!(intro.direction, ShapingDirection::Ltr);

    let nodes = engine.build_a11y_nodes();
    let table = nodes
        .iter()
        .find_map(|n| match n {
            A11yNode::Table(t) => Some(t),
            _ => None,
        })
        .expect("the table");
    for row in &table.rows {
        for cell in &row.cells {
            for n in &cell.nodes {
                if let A11yNode::Paragraph(p) = n {
                    assert_eq!(p.resolved_direction, bridge::Direction::Rtl);
                }
            }
        }
    }
    /* The caret's paragraph direction (the visual-arrow flip) too. */
    let cell = engine_to_bridge_path(engine::BlockPath {
        steps: vec![
            engine::PathStep::Block(1),
            engine::PathStep::Cell { row: 2, col: 1 },
            engine::PathStep::Block(0),
        ],
    });
    assert_eq!(engine.paragraph_direction_at(&cell), ShapingDirection::Rtl);
    assert_eq!(
        engine.paragraph_direction_at(&engine_to_bridge_path(engine::BlockPath::top(0))),
        ShapingDirection::Ltr
    );
}
