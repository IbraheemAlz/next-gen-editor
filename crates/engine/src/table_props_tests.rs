//! Issue #864 — Table Properties, distribute and AutoFit on the model.

use super::*;

fn doc() -> (DocumentTree, BlockPath) {
    let path = BlockPath::top(0);
    let doc = DocumentTree::from_text("after").insert_table(path.clone(), 3, 3);
    (doc, path)
}

fn table<'d>(doc: &'d DocumentTree, path: &BlockPath) -> &'d Table {
    doc.table_at_path(path).unwrap()
}

/// Every cell states the grid columns it spans.
fn assert_in_step(t: &Table) {
    for row in &t.rows {
        for (i, start, span) in row_extents(row) {
            let sum: i32 = t.grid[start..start + span].iter().sum();
            assert_eq!(row.cells[i].props.width, Some(CellWidth::Dxa(sum)));
        }
    }
}

#[test]
fn one_edit_sets_every_tab_of_the_dialog_and_the_same_again_changes_nothing() {
    let (doc, path) = doc();
    let edit = TablePropsEdit {
        alignment: Some(Alignment::Center),
        indent_twips: Some(200),
        rows: Some(RowPropsEdit {
            rows: (0, 0),
            header: Some(true),
            cant_split: Some(true),
            height: Some(RowHeight::AtLeast { twips: 600 }),
        }),
        columns: Some(ColumnPropsEdit {
            cols: (1, 1),
            width: CellWidth::Dxa(1000),
        }),
        cells: Some(CellPropsEdit {
            rect: GridRect {
                top: 1,
                left: 0,
                bottom: 1,
                right: 1,
            },
            v_align: Some(VerticalAlign::Bottom),
        }),
        ..TablePropsEdit::default()
    };
    let before = table(&doc, &path).grid.clone();
    let out = doc.try_edit_table_props(&path, &edit).unwrap();
    let t = table(&out, &path);
    assert_eq!(t.props.alignment, Some(Alignment::Center));
    assert_eq!(t.props.indent_twips, 200);
    assert!(t.rows[0].props.header && t.rows[0].props.cant_split);
    assert_eq!(t.rows[1].props.height, None);
    assert_eq!(t.grid, vec![before[0], 1000, before[2]]);
    assert_in_step(t);
    assert_eq!(t.rows[1].cells[1].props.v_align, VerticalAlign::Bottom);
    assert_eq!(t.rows[1].cells[2].props.v_align, VerticalAlign::Top);
    assert!(out.try_edit_table_props(&path, &edit).is_none());
    /* What the dialog shows for the two first rows. */
    let shared = t.shared_props(GridRect {
        top: 0,
        left: 0,
        bottom: 1,
        right: 0,
    });
    assert_eq!(shared.header, None, "mixed");
    assert_eq!(shared.v_align, None, "mixed");
    assert_eq!(shared.column_width, Some(CellWidth::Dxa(before[0])));
}

#[test]
fn distributed_columns_share_their_width_and_a_merged_cell_keeps_the_grid() {
    let (doc, path) = doc();
    let doc = doc.merge_cells(path.clone(), 0, 0, 0, 1);
    let total: i32 = table(&doc, &path).grid[..2].iter().sum();
    let last = table(&doc, &path).grid[2];
    let out = doc
        .try_distribute_columns(&path, (0, 1), &[1000, total - 1000, last])
        .unwrap_or_else(|| doc.clone());
    let t = table(&out, &path);
    assert_eq!(t.grid.iter().sum::<i32>(), total + last);
    assert!((t.grid[0] - t.grid[1]).abs() <= 1);
    assert_eq!(t.grid[2], last);
    assert_in_step(t);
    assert_eq!(out.table_shape_defects(), 0);
    let grid = t.grid.clone();
    assert!(out.try_distribute_columns(&path, (0, 1), &grid).is_none());
}

#[test]
fn distributed_rows_share_their_height_and_an_exact_row_stays_exact() {
    let (doc, path) = doc();
    let doc = doc
        .try_edit_table_props(
            &path,
            &TablePropsEdit {
                rows: Some(RowPropsEdit {
                    rows: (1, 1),
                    height: Some(RowHeight::Exact { twips: 900 }),
                    ..RowPropsEdit::default()
                }),
                ..TablePropsEdit::default()
            },
        )
        .unwrap();
    let out = doc
        .try_distribute_rows(&path, (0, 2), &[300, 900, 600])
        .unwrap();
    let t = table(&out, &path);
    assert_eq!(
        t.rows[0].props.height,
        Some(RowHeight::AtLeast { twips: 600 })
    );
    assert_eq!(
        t.rows[1].props.height,
        Some(RowHeight::Exact { twips: 600 })
    );
    assert_eq!(t.rows[2].props.height, t.rows[0].props.height);
    /* Without a measured layout there is nothing to share. */
    assert!(doc.try_distribute_rows(&path, (0, 2), &[]).is_none());
}

#[test]
fn autofit_spells_what_word_does() {
    let (doc, path) = doc();
    let contents = doc
        .try_autofit_table(&path, AutoFit::Contents, &[])
        .unwrap();
    let t = table(&contents, &path);
    assert_eq!(t.props.width, Some(CellWidth::Auto));
    assert!(
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.props.width == Some(CellWidth::Auto))
    );
    assert!(
        contents
            .try_autofit_table(&path, AutoFit::Contents, &[])
            .is_none()
    );
    let window = contents
        .try_autofit_table(&path, AutoFit::Window, &[500, 700, 800])
        .unwrap();
    let t = table(&window, &path);
    assert_eq!(t.props.width, Some(CellWidth::Pct(5000)));
    assert!(t.grid[0] < t.grid[1] && t.grid[1] < t.grid[2]);
    assert_in_step(t);
    let fixed = contents
        .try_autofit_table(&path, AutoFit::Fixed, &[500, 700, 800])
        .unwrap();
    let t = table(&fixed, &path);
    assert_eq!(t.props.layout, TableLayout::Fixed);
    assert_eq!(t.grid, vec![500, 700, 800]);
    assert_in_step(t);
}
