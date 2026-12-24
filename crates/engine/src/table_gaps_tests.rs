//! Issue #986 — rows that skip grid columns, through the table commands,
//! the style resolver, the selection rectangle and the clipboard.

use super::*;

const GRID: [i32; 3] = [2000, 3000, 4000];

/// A 3 x 3 table over [`GRID`] whose middle row skips the first column and
/// whose last row skips the last one; the cells are named `r-c` by the grid
/// column they stand on.
fn doc() -> (DocumentTree, BlockPath) {
    let path = BlockPath::top(0);
    let doc = DocumentTree::from_text("after")
        .insert_table(path.clone(), 3, 3)
        .try_mutate_table(path.clone(), |t| {
            t.grid = GRID.to_vec();
            t.rows[1].cells.remove(0);
            t.rows[1].props.grid_before = 1;
            t.rows[1].props.width_before = Some(CellWidth::Dxa(2000));
            t.rows[2].cells.remove(2);
            t.rows[2].props.grid_after = 1;
            t.rows[2].props.width_after = Some(CellWidth::Dxa(4000));
            for (r, row) in t.rows.iter_mut().enumerate() {
                for (i, start, span) in row_extents(&row.clone()) {
                    let cell = &mut row.cells[i];
                    cell.props.width = Some(CellWidth::Dxa(GRID[start..start + span].iter().sum()));
                    cell.blocks = vec![Block::Paragraph(Paragraph {
                        text: format!("{r}-{start}"),
                        ..Paragraph::default()
                    })];
                }
            }
            true
        })
        .unwrap();
    (doc, path)
}

fn table<'d>(doc: &'d DocumentTree, path: &BlockPath) -> &'d Table {
    doc.table_at_path(path).unwrap()
}

fn text(cell: &TableCell) -> String {
    let texts = cell.blocks.iter().filter_map(Block::as_paragraph);
    texts.map(|p| p.text.as_str()).collect::<Vec<_>>().join("|")
}

/// Per row: columns skipped in front, `(text, span)` of each cell, columns
/// skipped behind.
type Shape = Vec<(u8, Vec<(String, u8)>, u8)>;

fn shape(t: &Table) -> Shape {
    let cells = |r: &TableRow| {
        let cells = r.cells.iter();
        cells
            .map(|c| (text(c), c.props.grid_span.max(1)))
            .collect::<Vec<_>>()
    };
    t.rows
        .iter()
        .map(|r| (r.props.grid_before, cells(r), r.props.grid_after))
        .collect()
}

fn cells(of: &[(&str, u8)]) -> Vec<(String, u8)> {
    of.iter().map(|(t, s)| (t.to_string(), *s)).collect()
}

/// Every cell and every skipped part states the grid columns it covers, and
/// the table has no defect.
fn assert_in_step(doc: &DocumentTree, t: &Table) {
    for (r, row) in t.rows.iter().enumerate() {
        let sum = |start: usize, n: usize| -> i32 { t.grid[start..start + n].iter().sum() };
        for (i, start, span) in row.grid_extents() {
            let stated = row.cells[i].props.width;
            assert_eq!(stated, Some(CellWidth::Dxa(sum(start, span))), "{r} {i}");
        }
        let (before, after) = (row.props.grid_before.into(), row.props.grid_after.into());
        let stated = |n: usize, w: Option<CellWidth>, at: usize| {
            assert_eq!(w, (n > 0).then(|| CellWidth::Dxa(sum(at, n))), "row {r}");
        };
        stated(before, row.props.width_before, 0);
        stated(after, row.props.width_after, row.cells_end());
        assert_eq!(row.grid_columns(), t.grid.len(), "row {r}");
    }
    assert_eq!(t.ragged_row_count(), 0);
    assert_eq!(doc.table_shape_defects(), 0);
}

#[test]
fn a_cell_stands_behind_the_columns_its_row_skips() {
    let (doc, path) = doc();
    let t = table(&doc, &path);
    assert_in_step(&doc, t);
    let at = |r, col| t.cell_at_grid(r, col);
    assert_eq!([at(1, 0), at(1, 1), at(1, 2)], [None, Some(0), Some(1)]);
    assert_eq!([at(2, 0), at(2, 1), at(2, 2)], [Some(0), Some(1), None]);
    let region = t.cell_region(1, 1).unwrap();
    assert_eq!((region.left, region.right), (2, 2));
}

#[test]
fn a_column_inserted_among_skipped_columns_is_skipped_too() {
    let (doc, path) = doc();
    /* Behind the first column: the middle row skips two now, the others get
    a cell. The two columns share the old one's width. */
    let out = doc.insert_column_beside(path.clone(), 0, true);
    let t = table(&out, &path);
    assert_eq!(t.grid, [1000, 1000, 3000, 4000]);
    assert_eq!(
        shape(t),
        [
            (0, cells(&[("0-0", 1), ("", 1), ("0-1", 1), ("0-2", 1)]), 0),
            (2, cells(&[("1-1", 1), ("1-2", 1)]), 0),
            (0, cells(&[("2-0", 1), ("", 1), ("2-1", 1)]), 1),
        ]
    );
    assert_in_step(&out, t);
    /* In front of the second one: the middle row has a cell there. */
    let out = doc.insert_column_beside(path.clone(), 1, false);
    let t = table(&out, &path);
    assert_eq!(
        shape(t)[1],
        (1, cells(&[("", 1), ("1-1", 1), ("1-2", 1)]), 0)
    );
    assert_in_step(&out, t);
    /* At the end: the last row skips the new column as well. */
    let out = doc.insert_column_beside(path.clone(), 2, true);
    let t = table(&out, &path);
    assert_eq!(shape(t)[2], (0, cells(&[("2-0", 1), ("2-1", 1)]), 2));
    assert_in_step(&out, t);
}

#[test]
fn deleting_a_skipped_column_takes_no_cell() {
    let (doc, path) = doc();
    let out = doc.delete_column(path.clone(), 0);
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 4000]);
    assert_eq!(
        shape(t),
        [
            (0, cells(&[("0-1", 1), ("0-2", 1)]), 0),
            (0, cells(&[("1-1", 1), ("1-2", 1)]), 0),
            (0, cells(&[("2-1", 1)]), 1),
        ]
    );
    assert_in_step(&out, t);
    let out = doc.delete_column(path.clone(), 2);
    let t = table(&out, &path);
    assert_eq!(shape(t)[2], (0, cells(&[("2-0", 1), ("2-1", 1)]), 0));
    assert_in_step(&out, t);
}

#[test]
fn a_new_row_skips_what_the_row_beside_it_skips() {
    let (doc, path) = doc();
    /* Below the middle row, then above the first one. */
    let out = doc.insert_row(path.clone(), 2);
    let t = table(&out, &path);
    assert_eq!(shape(t)[2], (1, cells(&[("", 1), ("", 1)]), 0));
    assert_in_step(&out, t);
    let out = doc.insert_row(path.clone(), 0);
    let t = table(&out, &path);
    assert_eq!(shape(t)[0], (0, cells(&[("", 1), ("", 1), ("", 1)]), 0));
}

#[test]
fn a_merge_takes_in_the_skipped_columns_it_covers() {
    let (doc, path) = doc();
    let whole = GridRect {
        top: 0,
        left: 0,
        bottom: 1,
        right: 2,
    };
    let out = doc.merge_cells(path.clone(), 0, 0, 1, 2);
    let t = table(&out, &path);
    assert_eq!(shape(t)[1].0, 0, "the merged cell stands there");
    assert_eq!(t.cell_region(0, 0), Some(whole));
    assert_eq!(text(&t.rows[0].cells[0]), "0-0|0-1|0-2|1-1|1-2");
    assert_in_step(&out, t);
    /* The skipped column of the last row, reached from the row above. */
    let out = doc.merge_cells(path.clone(), 1, 1, 2, 2);
    let t = table(&out, &path);
    assert_eq!(shape(t)[1].0, 1);
    assert_eq!(shape(t)[2].2, 0);
    assert_in_step(&out, t);
}

#[test]
fn a_merge_over_a_row_without_a_cell_there_is_refused() {
    let (doc, path) = doc();
    /* Column 0 of all three rows: the middle row has no cell on it. */
    let refused = table(&doc, &path).check_merge_rect(0, 0, 2, 0);
    assert!(
        matches!(refused, Err(TableError::ColOutOfRange { .. })),
        "{refused:?}"
    );
    /* With nothing below the hole there is nothing to hold together. */
    assert!(table(&doc, &path).check_merge_rect(0, 0, 1, 1).is_ok());
    let out = doc.merge_cells(path.clone(), 0, 0, 1, 1);
    assert_eq!(out.table_shape_defects(), 0);
}

#[test]
fn a_split_finds_the_merged_rows_behind_their_skipped_columns() {
    let (doc, path) = doc();
    let doc = doc.merge_cells(path.clone(), 0, 1, 2, 1);
    assert_eq!(table(&doc, &path).cell_region(0, 1).unwrap().bottom, 2);
    let out = doc.split_cell(path.clone(), 0, 1);
    let t = table(&out, &path);
    let merged = t.rows.iter().flat_map(|r| &r.cells);
    assert!(
        merged
            .into_iter()
            .all(|c| c.props.v_merge == VMergeRole::None)
    );
    assert_in_step(&out, t);
}

#[test]
fn widths_follow_the_columns_the_cells_stand_on() {
    let (doc, path) = doc();
    let out = doc
        .try_distribute_columns(&path, (0, 2), &[2000, 3000, 4000])
        .unwrap();
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 3000, 3000]);
    assert_in_step(&out, t);
    assert_eq!(shape(t), shape(table(&doc, &path)));
    /* A second time there is nothing to do. */
    assert!(
        out.try_distribute_columns(&path, (0, 2), &[3000, 3000, 3000])
            .is_none()
    );
    for mode in [AutoFit::Fixed, AutoFit::Window] {
        let out = doc
            .try_autofit_table(&path, mode, &[2500, 3000, 3500])
            .unwrap();
        let t = table(&out, &path);
        assert_eq!(shape(t), shape(table(&doc, &path)), "{mode:?}");
        if mode == AutoFit::Fixed {
            assert_in_step(&out, t);
        }
    }
}

#[test]
fn the_sides_of_a_row_have_the_table_s_outer_lines() {
    let (doc, path) = doc();
    let stroke = |c: [u8; 4]| BorderStroke {
        color: Some(c),
        ..BorderStroke::default()
    };
    let (outer, inner) = (stroke([255, 0, 0, 255]), stroke([0, 0, 255, 255]));
    let mut t = table(&doc, &path).clone();
    t.props.table_style_id = None;
    t.props.borders = Some(CellBorders {
        top: Some(outer.clone()),
        left: Some(outer.clone()),
        bottom: Some(outer.clone()),
        right: Some(outer.clone()),
        inside_h: Some(inner.clone()),
        inside_v: Some(inner.clone()),
        ..CellBorders::default()
    });
    let format = resolve_table_format(&t, &std::collections::HashMap::new());
    let sides = |r: usize, c: usize| {
        let b = &format.cell(r, c).unwrap().borders;
        (b.left.clone().unwrap(), b.right.clone().unwrap())
    };
    assert_eq!(sides(1, 0), (outer.clone(), inner.clone()));
    assert_eq!(sides(1, 1), (inner.clone(), outer.clone()));
    assert_eq!(sides(2, 0), (outer.clone(), inner.clone()));
    assert_eq!(sides(2, 1), (inner, outer));
}

#[test]
fn a_copied_table_keeps_the_skipped_columns() {
    let (doc, path) = doc();
    let whole = std::slice::from_ref(&doc.blocks[0]);
    let html = crate::html::to_clipboard_html(whole, &doc).html;
    let mut empty = DocumentTree::from_text("");
    let mut target = crate::html::HtmlTarget::new(&empty);
    let pasted = crate::html::from_html_blocks_into(&html, &mut target);
    let _ = target.finish();
    empty.blocks = pasted.into_iter().collect();
    let t = empty.blocks.iter().find_map(Block::as_table).unwrap();
    let t0 = table(&doc, &path);
    assert_eq!(shape(t), shape(t0));
    assert_in_step(&empty, t);
}

/// Word marks the columns a row skips in its own HTML, with a paragraph in
/// them. Skipped columns stand at the ends of a row: between cells they are
/// a cell.
#[test]
fn a_table_copied_in_word_keeps_its_skipped_columns() {
    let skip = |n: u8| {
        format!(
            "<td colspan={n} style='border:none;mso-cell-special:placeholder;\
             padding:0in 0in 0in 0in'><p class=MsoNormal>&nbsp;</td>"
        )
    };
    let html = format!(
        "<table><tr><td rowspan=2>a</td><td>b</td><td>c</td><td>d</td></tr>\
         <tr>{}<td>e</td></tr><tr>{}<td>f</td>{}</tr></table>",
        skip(2),
        skip(1),
        skip(2)
    );
    let blocks = crate::html::from_html_blocks(&html);
    let t = blocks[0].as_table().unwrap();
    assert_eq!(
        shape(t),
        [
            (0, cells(&[("a", 1), ("b", 1), ("c", 1), ("d", 1)]), 0),
            (0, cells(&[("", 1), ("", 2), ("e", 1)]), 0),
            (1, cells(&[("f", 1)]), 2),
        ]
    );
    assert_eq!(
        t.rows[2].props.width_after,
        Some(CellWidth::Dxa(t.grid[2] + t.grid[3]))
    );
}

/// The rows below a merged one have no cell for it, so nobody would skip its
/// columns there: it is a cell.
#[test]
fn a_merged_placeholder_is_a_cell() {
    let html = "<table><tr><td rowspan=2 style='mso-cell-special:placeholder'></td>\
                <td>b</td></tr><tr><td>e</td></tr></table>";
    let blocks = crate::html::from_html_blocks(html);
    let t = blocks[0].as_table().unwrap();
    assert_eq!(
        shape(t),
        [
            (0, cells(&[("", 1), ("b", 1)]), 0),
            (0, cells(&[("", 1), ("e", 1)]), 0),
        ]
    );
    assert_eq!(t.rows[1].cells[0].props.v_merge, VMergeRole::Continue);
}

#[test]
fn a_copied_column_keeps_only_its_own_skipped_part() {
    let (doc, path) = doc();
    let t = table(&doc, &path);
    let targets = doc.cell_rect_targets(&path, (0, 2), (0, 1));
    let slice = doc.slice_targets(&targets);
    let cut = slice.iter().find_map(Block::as_table).unwrap();
    assert_eq!(
        shape(cut),
        [
            (0, cells(&[("0-0", 1), ("0-1", 1)]), 0),
            (1, cells(&[("1-1", 1)]), 0),
            (0, cells(&[("2-0", 1), ("2-1", 1)]), 0),
        ]
    );
    assert_eq!(cut.grid, t.grid[..2]);
}

#[test]
fn a_snapshot_holds_skipped_columns_to_the_column_limit() {
    let (doc, path) = doc();
    let mut doc = doc
        .try_mutate_table(path.clone(), |t| {
            t.rows[1].props.grid_before = 200;
            t.rows[1].props.width_before = Some(CellWidth::Dxa(i32::MAX));
            true
        })
        .unwrap();
    assert!(doc.repair_bounds() >= 2);
    let props = &table(&doc, &path).rows[1].props;
    assert_eq!(u32::from(props.grid_before), MAX_TABLE_COLS);
}
