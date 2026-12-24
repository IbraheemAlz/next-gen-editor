//! Issue #1175 — the lines of a table that the mouse drags, on the model.

use super::*;

fn doc() -> (DocumentTree, BlockPath) {
    let path = BlockPath::top(0);
    let doc = DocumentTree::from_text("after").insert_table(path.clone(), 3, 3);
    (doc, path)
}

fn table<'d>(doc: &'d DocumentTree, path: &BlockPath) -> &'d Table {
    doc.table_at_path(path).unwrap()
}

fn assert_in_step(t: &Table) {
    for row in &t.rows {
        for (i, start, span) in row_extents(row) {
            let sum: i32 = t.grid[start..start + span].iter().sum();
            assert_eq!(row.cells[i].props.width, Some(CellWidth::Dxa(sum)));
        }
    }
}

fn with_width(doc: &DocumentTree, path: &BlockPath, width: Option<CellWidth>) -> DocumentTree {
    doc.try_mutate_table(path.clone(), |t| {
        t.props.width = width;
        true
    })
    .unwrap()
}

#[test]
fn a_line_between_two_columns_moves_width_from_one_to_the_other() {
    let (doc, path) = doc();
    for width in [None, Some(CellWidth::Pct(5000)), Some(CellWidth::Dxa(9000))] {
        let doc = with_width(&doc, &path, width);
        let out = doc
            .try_move_column_line(&path, 0, 600, &[3000, 3000, 3000])
            .unwrap();
        let t = table(&out, &path);
        assert_eq!(t.grid, [3600, 2400, 3000]);
        assert_eq!(t.props.width, width, "the table keeps its own width");
        assert_in_step(t);
        let back = out
            .try_move_column_line(&path, 0, -600, &[3600, 2400, 3000])
            .unwrap();
        assert_eq!(table(&back, &path).grid, [3000, 3000, 3000]);
    }
}

#[test]
fn the_last_line_makes_the_last_column_and_the_table_wider() {
    let (doc, path) = doc();
    for (width, then) in [
        (None, None),
        (Some(CellWidth::Auto), Some(CellWidth::Auto)),
        (Some(CellWidth::Pct(5000)), Some(CellWidth::Dxa(9600))),
        (Some(CellWidth::Dxa(9000)), Some(CellWidth::Dxa(9600))),
    ] {
        let doc = with_width(&doc, &path, width);
        let out = doc
            .try_move_column_line(&path, 2, 600, &[3000, 3000, 3000])
            .unwrap();
        let t = table(&out, &path);
        assert_eq!(t.grid, [3000, 3000, 3600]);
        assert_eq!(t.props.width, then);
        assert_in_step(t);
    }
}

#[test]
fn no_column_is_dragged_away() {
    let (doc, path) = doc();
    let grid = |by: i32, col: u32, from: [i32; 3]| {
        let out = doc.try_move_column_line(&path, col, by, &from);
        out.map_or(from.to_vec(), |d| table(&d, &path).grid.clone())
    };
    assert_eq!(grid(i32::MIN, 0, [3000, 3000, 3000]), [216, 5784, 3000]);
    assert_eq!(grid(i32::MAX, 0, [3000, 3000, 3000]), [5784, 216, 3000]);
    assert_eq!(grid(i32::MIN, 2, [3000, 3000, 3000]), [3000, 3000, 216]);
    /* One that is narrower than that does not jump. */
    assert_eq!(grid(-50, 0, [100, 3000, 3000]), [100, 3000, 3000]);
    assert_eq!(grid(50, 0, [100, 3000, 3000]), [150, 2950, 3000]);
    let wide = grid(i32::MAX, 2, [3000, 3000, 3000]);
    assert_eq!(wide[2], MAX_POINT_FIELD_TWIPS);
    assert!(doc.try_move_column_line(&path, 3, 100, &[]).is_none());
}

#[test]
fn merged_cells_and_skipped_columns_follow_the_grid() {
    let (doc, path) = doc();
    let doc = doc.merge_cells(path.clone(), 0, 0, 0, 1);
    let out = doc
        .try_move_column_line(&path, 1, -500, &[3000, 3000, 3000])
        .unwrap();
    let t = table(&out, &path);
    assert_eq!(t.grid, [3000, 2500, 3500]);
    assert_eq!(t.rows[0].cells[0].props.width, Some(CellWidth::Dxa(5500)));
    assert_in_step(t);
    assert_eq!(out.table_shape_defects(), 0);
    /* The journal's form: nothing to move, the widths it left. */
    let again = doc.try_move_column_line(&path, 1, 0, &[3000, 2500, 3500]);
    assert_eq!(table(&again.unwrap(), &path), t);
    assert!(
        out.try_move_column_line(&path, 1, 0, &[3000, 2500, 3500])
            .is_none()
    );
}

#[test]
fn a_row_gets_the_height_it_was_dragged_to() {
    let (doc, path) = doc();
    let out = doc.try_set_row_height(&path, 1, 900).unwrap();
    let height = |d: &DocumentTree, r: usize| table(d, &path).rows[r].props.height;
    assert_eq!(height(&out, 1), Some(RowHeight::AtLeast { twips: 900 }));
    assert_eq!(height(&out, 0), None);
    assert!(out.try_set_row_height(&path, 1, 900).is_none());
    let exact = out
        .try_mutate_table(path.clone(), |t| {
            t.rows.get_mut(1).unwrap().props.height = Some(RowHeight::Exact { twips: 400 });
            true
        })
        .unwrap();
    let out = exact.try_set_row_height(&path, 1, i32::MIN).unwrap();
    assert_eq!(height(&out, 1), Some(RowHeight::Exact { twips: 1 }));
    assert!(doc.try_set_row_height(&path, 9, 900).is_none());
}
