//! What a row says of its cells beside their borders and widths (issue #624),
//! over files built in memory.

use engine::{Block, CellTextDirection, CellWidth, Table};

use crate::describe::assert_survives_a_save;
use crate::test_builder::{DocSpec, Para, build, sprm};
use crate::{NotImported, read_doc};

/// The table of a document with `rows`, each two cells with the row's
/// modifiers, after a save.
#[track_caller]
fn table(rows: &[Vec<u8>]) -> Table {
    let mut paragraphs = Vec::new();
    for row in rows {
        for text in ["one", "two"] {
            paragraphs.push(Para::cell(text, Vec::new()));
        }
        let mut tap = sprm::def_table(&[0, 2000, 4000], &[]);
        tap.extend(row);
        paragraphs.push(Para::row_end(tap));
    }
    paragraphs.push(Para::plain("After"));
    let import = read_doc(&build(&DocSpec::new(paragraphs))).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    let d = assert_survives_a_save(&import.document);
    match d.blocks.iter().next() {
        Some(Block::Table(t)) => Table::clone(t),
        other => panic!("a table, not {other:?}"),
    }
}

/// The table's spacing is the first row's; a row with another one, or none,
/// says so itself.
#[test]
fn cells_keep_their_distance() {
    let t = table(&[
        sprm::cell_spacing(60),
        sprm::cell_spacing(60),
        sprm::cell_spacing(15),
        Vec::new(),
    ]);
    assert_eq!(t.props.cell_spacing, Some(CellWidth::Dxa(60)));
    let own: Vec<_> = t.rows.iter().map(|r| r.props.cell_spacing).collect();
    let row = |tw| Some(CellWidth::Dxa(tw));
    assert_eq!(own, [None, None, row(15), row(0)]);
}

#[test]
fn text_of_a_cell_keeps_its_direction_and_its_line() {
    let t = table(&[
        [sprm::text_flow(0, 1, 1), sprm::fit_in_one_line(1)].concat(),
        /* No cell of the row is meant, or no direction there is. */
        [sprm::text_flow(7, 9, 3), sprm::text_flow(0, 2, 99)].concat(),
    ]);
    let looks: Vec<_> = t
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.props.text))
        .collect();
    assert_eq!(looks[0].direction, Some(CellTextDirection::TbRl));
    assert_eq!((looks[0].fit, looks[0].no_wrap), (None, None));
    assert_eq!(looks[1].direction, None);
    assert_eq!((looks[1].fit, looks[1].no_wrap), (Some(true), Some(true)));
    assert!(looks[2..].iter().all(|l| l.is_silent()));
}
