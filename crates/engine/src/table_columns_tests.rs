//! Issue #924 — the columns of a fixed-layout table whose grid does not fit
//! its cells.

use crate::*;

/// Rows of `(gridSpan, stated twips)`, `0` for a cell that states nothing.
fn table(grid: &[i32], rows: &[&[(u8, i32)]]) -> Table {
    let cell = |&(grid_span, twips): &(u8, i32)| TableCell {
        props: CellProperties {
            grid_span,
            width: (twips > 0).then_some(CellWidth::Dxa(twips)),
            ..Default::default()
        },
        blocks: vec![Block::Paragraph(Paragraph {
            text: "x".into(),
            ..Default::default()
        })],
        ..Default::default()
    };
    Table {
        grid: grid.to_vec(),
        props: TableProperties {
            layout: TableLayout::Fixed,
            ..Default::default()
        },
        rows: rows
            .iter()
            .map(|cells| TableRow {
                cells: cells.iter().map(cell).collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

const ROOM: i32 = 9000;

fn columns(t: &Table) -> Vec<i32> {
    t.fixed_columns(ROOM).into_owned()
}

/// The probe's table and its relatives: the cells say how wide they are.
#[test]
fn a_grid_that_does_not_fit_the_cells_gives_way_to_them() {
    let two = &[(1, 2500), (1, 2500)][..];
    assert_eq!(columns(&table(&[5000], &[two])), [2500, 2500]);
    assert_eq!(columns(&table(&[], &[two])), [2500, 2500]);
    assert_eq!(columns(&table(&[0, 0], &[two])), [2500, 2500]);
    /* The grid says something else. */
    assert_eq!(columns(&table(&[1000, 4000], &[two])), [2500, 2500]);
    /* A cell over two columns leaves the second one what the first does not
    take. */
    let rows: [&[_]; 2] = [&[(2, 5000), (1, 800)], &[(1, 1200), (1, 0), (1, 800)]];
    assert_eq!(columns(&table(&[], &rows)), [1200, 3800, 800]);
}

/// A grid the cells agree with is taken as it is, to the bit: Word rounds.
#[test]
fn a_grid_the_cells_agree_with_stays() {
    for rows in [
        &[&[(1, 2500), (1, 2500)][..]][..],
        &[&[(1, 2513), (1, 2489)]],
        &[&[(1, 0), (1, 0)]],
        &[&[(2, 5000)], &[(1, 2500), (1, 0)]],
    ] {
        let t = table(&[2502, 2498], rows);
        assert!(matches!(
            t.fixed_columns(ROOM),
            std::borrow::Cow::Borrowed([2502, 2498])
        ));
    }
}

/// Columns nobody gave a width share what is left of the table.
#[test]
fn columns_without_a_width_share_the_rest() {
    let t = table(&[], &[&[(1, 3000), (1, 0), (1, 0)]]);
    assert_eq!(columns(&t), [3000, 3000, 3000]);
    let mut t = table(&[3000], &[&[(1, 3000), (1, 0)]]);
    t.props.width = Some(CellWidth::Dxa(5000));
    assert_eq!(columns(&t), [3000, 2000]);
    /* Never nothing at all. */
    t.props.width = Some(CellWidth::Dxa(3000));
    assert_eq!(columns(&t), [3000, 216]);
    /* A share is of the table. */
    let mut t = table(&[], &[&[(1, 1), (1, 1)]]);
    t.props.width = Some(CellWidth::Pct(2500));
    t.rows[0].cells[0].props.width = Some(CellWidth::Pct(1000));
    t.rows[0].cells[1].props.width = Some(CellWidth::Pct(4000));
    assert_eq!(columns(&t), [900, 3600]);
    assert_eq!(columns(&table(&[], &[&[(1, 0); 3]])), [3000; 3]);
}

/// The text area of a cell the grid does not know is the cell's.
#[test]
fn a_picture_fits_into_a_cell_the_grid_does_not_know() {
    let mut doc = DocumentTree::from_text("");
    let mut t = table(&[5000], &[&[(1, 2500), (1, 3000)]]);
    t.props.cell_margins = CellMargins::STOCK;
    doc.blocks = [Block::Table(t)].into_iter().collect();
    let at = |col| {
        let cell = BlockPath::top(0).push(PathStep::Cell { row: 0, col });
        doc.text_area_at(&cell.push(PathStep::Block(0)))
            .width_twips()
    };
    assert_eq!((at(0), at(1)), (Some(2500 - 216), Some(3000 - 216)));
}

/// An edited table takes the grid it is shown with: the new column lands
/// beside the second cell, and the file says how wide each one is.
#[test]
fn an_edited_table_gets_the_grid_it_is_shown_with() {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = [Block::Table(table(&[5000], &[&[(1, 2500), (1, 2500)]]))]
        .into_iter()
        .collect();
    let path = BlockPath::top(0);
    let grid = |d: &DocumentTree| d.table_at_path(&path).unwrap().grid.clone();
    /* A command that changes nothing leaves the grid. */
    assert!(doc.try_mutate_table(path.clone(), |_| false).is_none());
    assert_eq!(grid(&doc), [5000]);
    let wider = doc.insert_column(path.clone(), 2);
    assert_eq!(grid(&wider).len(), 3);
    assert_eq!(wider.table_at_path(&path).unwrap().rows[0].cells.len(), 3);
}
