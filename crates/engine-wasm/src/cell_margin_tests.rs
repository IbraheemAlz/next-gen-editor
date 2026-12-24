//! Issue #919 — the margins of a table's cells and of one cell, set through
//! `SetTableProperties`, read back, saved and taken back.

use super::review_record_tests::{assert_same_package, open, parts, save};
use super::table_delete_command_tests::{at, select, source};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{
    CellMarginSides, CellMarginsPatch, ErrorKind, TableCellsPatch, TablePropertiesPatch,
    TablePropertiesReport,
};

fn sides(top: f32, start: f32, bottom: f32, end: f32) -> CellMarginSides {
    CellMarginSides {
        top: Some(top),
        start: Some(start),
        bottom: Some(bottom),
        end: Some(end),
    }
}

fn set(e: &mut Engine, patch: TablePropertiesPatch) -> Event {
    let table_path = BridgeBlockPath::top(1);
    apply(e, Command::SetTableProperties { table_path, patch })
}

/// Margins for the cells of row 1, columns 0 and 1.
fn two_cells(margins: CellMarginsPatch) -> TablePropertiesPatch {
    TablePropertiesPatch {
        cells: Some(TableCellsPatch {
            from_row: 1,
            from_col: 0,
            to_row: 1,
            to_col: 1,
            margins: Some(margins),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn report(e: &mut Engine) -> TablePropertiesReport {
    match apply(e, Command::GetTableProperties) {
        Event::TableProperties { table: Some(t) } => t,
        other => panic!("{other:?}"),
    }
}

fn document(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

/// What `<name>` holds in `xml`, every time it stands there.
fn all<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (from, to) = (format!("<{name}>"), format!("</{name}>"));
    xml.split(from.as_str())
        .skip(1)
        .map(|rest| rest.split(to.as_str()).next().unwrap_or(""))
        .collect()
}

#[test]
fn the_tables_margins_change_on_the_sides_named_and_every_cell_follows() {
    let mut e = open(&source());
    select(&mut e, at(1, 0, 0), at(1, 0, 0));
    let before = parts(&save(&mut e));
    let shown = report(&mut e);
    assert_eq!(shown.default_margins, sides(0.0, 0.0, 0.0, 0.0));
    assert_eq!(
        (shown.margins, shown.own_margins),
        (shown.default_margins, Some(false))
    );

    let depth = e.undo.depth();
    let patch = TablePropertiesPatch {
        cell_margins: Some(CellMarginSides {
            start: Some(18.0),
            top: Some(3.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    set(&mut e, patch.clone());
    assert_eq!(e.undo.depth(), depth + 1);
    let now = report(&mut e);
    assert_eq!(now.default_margins, sides(3.0, 18.0, 0.0, 0.0));
    assert_eq!(
        (now.margins, now.own_margins),
        (now.default_margins, Some(false))
    );

    let xml = document(&mut e);
    let table = all(&xml, "w:tblCellMar");
    assert_eq!(table.len(), 1, "{xml}");
    assert!(
        table[0].contains("w:w=\"360\"") && table[0].contains("w:w=\"60\""),
        "{table:?}"
    );
    assert!(
        !table[0].contains("bottom"),
        "a side nobody named: {table:?}"
    );
    assert!(!xml.contains("w:tcMar"));

    /* The same again is no step. */
    set(&mut e, patch);
    assert_eq!(e.undo.depth(), depth + 1);
    apply(&mut e, Command::Undo);
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn cells_get_margins_of_their_own_and_lose_them_again() {
    let mut e = open(&source());
    select(&mut e, at(1, 0, 0), at(1, 1, 0));
    let before = parts(&save(&mut e));
    let own = sides(1.0, 2.0, 3.0, 4.5);
    let depth = e.undo.depth();
    set(&mut e, two_cells(CellMarginsPatch::Own { margins: own }));
    assert_eq!(e.undo.depth(), depth + 1);
    let now = report(&mut e);
    assert_eq!((now.margins, now.own_margins), (own, Some(true)));
    assert_eq!(now.default_margins, sides(0.0, 0.0, 0.0, 0.0));

    let saved = save(&mut e);
    let xml = document(&mut e);
    assert_eq!(all(&xml, "w:tcMar").len(), 2, "{xml}");
    assert!(
        all(&xml, "w:tcMar")
            .iter()
            .all(|m| m.contains("w:w=\"90\""))
    );
    let mut again = open(&saved);
    select(&mut again, at(1, 0, 0), at(1, 1, 0));
    assert_eq!(report(&mut again).margins, own, "after a reopen");

    /* One cell of the two takes another start: they do not agree on it. */
    let mut one = two_cells(CellMarginsPatch::Own {
        margins: CellMarginSides {
            start: Some(9.0),
            ..Default::default()
        },
    });
    if let Some(cells) = &mut one.cells {
        cells.to_col = 0;
    }
    set(&mut e, one);
    let mixed = report(&mut e);
    assert_eq!(mixed.margins, CellMarginSides { start: None, ..own });
    assert_eq!(mixed.own_margins, Some(true));

    /* "Same as the whole table" leaves nothing of it in the file. */
    set(&mut e, two_cells(CellMarginsPatch::Table));
    assert_eq!(report(&mut e).own_margins, Some(false));
    assert_same_package(&before, &parts(&save(&mut e)), "the table's again");
    let depth = e.undo.depth();
    set(&mut e, two_cells(CellMarginsPatch::Table));
    assert_eq!(e.undo.depth(), depth, "nothing to take off");
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    assert_same_package(&before, &parts(&save(&mut e)), "undone");
}

#[test]
fn a_margin_word_does_not_take_is_refused_and_changes_nothing() {
    let mut e = open(&source());
    let depth = e.undo.depth();
    for bad in [-1.0, 1585.0, f32::NAN] {
        let margins = CellMarginSides {
            end: Some(bad),
            ..Default::default()
        };
        let table = TablePropertiesPatch {
            cell_margins: Some(margins),
            ..Default::default()
        };
        for patch in [table, two_cells(CellMarginsPatch::Own { margins })] {
            let evt = set(&mut e, patch);
            assert!(
                matches!(
                    &evt,
                    Event::Error {
                        kind: Some(ErrorKind::OutOfRange | ErrorKind::InvalidArgument),
                        ..
                    }
                ),
                "{bad}: {evt:?}"
            );
        }
    }
    assert_eq!(e.undo.depth(), depth);
}
