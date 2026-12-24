//! Issue #660 — how a table is set, changed with review mode on: the whole
//! life of the record ([`crate::review_record_tests`]) for every command that
//! sets a table, its rows, its columns or its cells another way, and for the
//! records a file from Word brings.

use crate::review_record_tests::{A4, check, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{
    CellFill, CellMarginSides, CellMarginsPatch, CellTextDirection, CellVerticalAlignment,
    ErrorKind, HeaderFooterArea, TableAlignment, TableAutoFit, TableAxis, TableCellsPatch,
    TableColumnsPatch, TableLine, TablePropertiesPatch, TableRowHeight, TableRowsPatch,
    TableStyleOptions, TableWidth,
};
use format_docx::test_fixtures as fixtures;

fn block(idx: u32) -> BridgePathStep {
    BridgePathStep::Block { idx }
}

fn at(steps: &[BridgePathStep]) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: steps.to_vec(),
    }
}

/// Three rows and three columns as Word writes them: a style, a look, a row
/// of its own height, a cell of its own colour.
pub(super) fn grid() -> String {
    let cell = |row: usize, col: usize| {
        let own = match (row, col) {
            (1, 1) => {
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFF2CC\" \
                       w:themeFill=\"accent4\" w:themeFillTint=\"33\"/>"
            }
            (2, 0) => "<w:noWrap/><w:vAlign w:val=\"center\"/>",
            _ => "",
        };
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"3005\" w:type=\"dxa\"/>{own}</w:tcPr>\
             <w:p w:rsidR=\"00A{row}{col}\"><w:r><w:t>r{row}c{col}</w:t></w:r></w:p></w:tc>"
        )
    };
    let row = |row: usize| {
        let own = match row {
            1 => "<w:trPr><w:trHeight w:val=\"400\"/></w:trPr>",
            _ => "",
        };
        let cells: String = (0..3).map(|col| cell(row, col)).collect();
        format!("<w:tr w:rsidR=\"00C{row}\" w:rsidTr=\"00D{row}\">{own}{cells}</w:tr>")
    };
    let rows: String = (0..3).map(row).collect();
    format!(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         <w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" \
         w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"3005\"/><w:gridCol w:w=\"3005\"/><w:gridCol w:w=\"3006\"/>\
         </w:tblGrid>{rows}</w:tbl>"
    )
}

/// The table between two paragraphs.
fn page() -> Vec<u8> {
    let body = format!("{}{}{}", p("Before."), grid(), p("After."));
    fixtures::settings_docx(&body, A4, "", "")
}

const BLUE: bridge::Color = bridge::Color {
    r: 0x15,
    g: 0x60,
    b: 0x82,
    a: 0xFF,
};

fn shading(table: &[BridgePathStep], row: u32, col: u32, color: Option<bridge::Color>) -> Command {
    Command::SetCellShading {
        table_path: at(table),
        row,
        col,
        color,
    }
}

fn style(table: &[BridgePathStep], id: Option<&str>) -> Command {
    Command::ApplyTableStyle {
        table_path: at(table),
        style_id: id.map(str::to_owned),
    }
}

fn set(table: &[BridgePathStep], patch: TablePropertiesPatch) -> Command {
    Command::SetTableProperties {
        table_path: at(table),
        patch,
    }
}

const DOUBLE: bridge::BridgeBorderStroke = bridge::BridgeBorderStroke {
    style: bridge::BridgeBorderStyle::Double,
    size_eighth_pt: 12,
    color: Some(BLUE),
    space_pt: None,
    shadow: None,
};

fn borders(table: &[BridgePathStep], row: u32, col: u32) -> Command {
    let thick = DOUBLE;
    Command::SetCellBorders {
        table_path: at(table),
        row,
        col,
        borders: bridge::BridgeCellBorders {
            top: Some(thick.clone()),
            bottom: Some(thick),
            ..Default::default()
        },
    }
}

fn rows(patch: TableRowsPatch) -> TablePropertiesPatch {
    TablePropertiesPatch {
        rows: Some(patch),
        ..Default::default()
    }
}

fn cells(patch: TableCellsPatch) -> TablePropertiesPatch {
    TablePropertiesPatch {
        cells: Some(patch),
        ..Default::default()
    }
}

/// The first two rows and the last two columns.
fn corner() -> TableCellsPatch {
    TableCellsPatch {
        from_row: 0,
        from_col: 1,
        to_row: 1,
        to_col: 2,
        ..Default::default()
    }
}

/// Every command that sets a table another way, each with something to do.
fn commands(table: &[BridgePathStep]) -> Vec<(&'static str, Command)> {
    let patch = TablePropertiesPatch::default;
    let distribute = |axis, measured: &[i32]| Command::DistributeTable {
        table_path: at(table),
        axis,
        from: 0,
        to: 2,
        measured: measured.to_vec(),
    };
    let autofit = |mode| Command::AutoFitTable {
        table_path: at(table),
        mode,
        measured: vec![2000, 3000, 4000],
    };
    let dragged = |line, measured: &[i32]| Command::MoveTableLine {
        table_path: at(table),
        line,
        by: 300,
        measured: measured.to_vec(),
    };
    vec![
        ("a colour", shading(table, 0, 2, Some(BLUE))),
        ("another colour", shading(table, 1, 1, Some(BLUE))),
        ("no colour", shading(table, 1, 1, None)),
        ("borders", borders(table, 2, 1)),
        ("a style", style(table, Some("GridTable4-Accent1"))),
        ("no style", style(table, None)),
        (
            "right to left",
            set(
                table,
                TablePropertiesPatch {
                    bidi_visual: Some(true),
                    ..patch()
                },
            ),
        ),
        (
            "the table tab",
            set(
                table,
                TablePropertiesPatch {
                    alignment: Some(TableAlignment::Center),
                    indent_pt: Some(12.0),
                    width: Some(TableWidth::Points { points: 300.0 }),
                    cell_margins: Some(CellMarginSides {
                        start: Some(9.0),
                        end: Some(9.0),
                        ..Default::default()
                    }),
                    ..patch()
                },
            ),
        ),
        (
            "the style options",
            set(
                table,
                TablePropertiesPatch {
                    style_options: Some(TableStyleOptions {
                        total_row: true,
                        ..Default::default()
                    }),
                    ..patch()
                },
            ),
        ),
        (
            "a heading row",
            set(
                table,
                rows(TableRowsPatch {
                    header: Some(true),
                    ..Default::default()
                }),
            ),
        ),
        (
            "row heights",
            set(
                table,
                rows(TableRowsPatch {
                    to: 2,
                    allow_break: Some(false),
                    height: Some(TableRowHeight::Exactly { points: 30.0 }),
                    ..Default::default()
                }),
            ),
        ),
        (
            "a column's width",
            set(
                table,
                TablePropertiesPatch {
                    columns: Some(TableColumnsPatch {
                        from: 1,
                        to: 1,
                        width: Some(TableWidth::Points { points: 72.0 }),
                    }),
                    ..patch()
                },
            ),
        ),
        (
            "cells aligned",
            set(
                table,
                cells(TableCellsPatch {
                    vertical: Some(CellVerticalAlignment::Bottom),
                    horizontal: Some(BridgeAlignment::End),
                    ..corner()
                }),
            ),
        ),
        (
            "the cell tab",
            set(
                table,
                cells(TableCellsPatch {
                    fill: Some(CellFill::Color { color: BLUE }),
                    margins: Some(CellMarginsPatch::Own {
                        margins: CellMarginSides {
                            top: Some(4.0),
                            ..Default::default()
                        },
                    }),
                    ..corner()
                }),
            ),
        ),
        (
            "text that runs up, and a line across",
            set(
                table,
                cells(TableCellsPatch {
                    text_direction: Some(CellTextDirection::Up),
                    borders: Some(bridge::BridgeCellBorders {
                        tl2br: Some(DOUBLE),
                        ..Default::default()
                    }),
                    ..corner()
                }),
            ),
        ),
        ("even rows", distribute(TableAxis::Rows, &[400, 900, 400])),
        (
            "even columns",
            distribute(TableAxis::Columns, &[2000, 3000, 4000]),
        ),
        ("fitted to the content", autofit(TableAutoFit::Contents)),
        ("fitted to the page", autofit(TableAutoFit::Window)),
        ("fixed widths", autofit(TableAutoFit::Fixed)),
        (
            "a line between two columns",
            dragged(TableLine::BehindColumn { col: 0 }, &[2000, 3000, 4000]),
        ),
        (
            "the line under a row",
            dragged(TableLine::UnderRow { row: 1 }, &[400]),
        ),
    ]
}

#[track_caller]
fn run(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

#[test]
fn every_way_to_set_a_table_is_recorded() {
    for (what, cmd) in commands(&[block(1)]) {
        println!("{what}");
        check(&page(), &|e| run(e, cmd.clone()));
    }
}

/// What differs between the places a table can stand in: whose record it is.
fn some_commands(table: &[BridgePathStep]) -> Vec<(&'static str, Command)> {
    let some = ["a colour", "a style", "a heading row", "a column's width"];
    let mut commands = commands(table);
    commands.retain(|(what, _)| some.contains(what));
    assert_eq!(commands.len(), some.len());
    commands
}

#[test]
fn a_table_in_a_cell_and_one_in_a_header_are_recorded_alike() {
    let outer = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"9016\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"9016\" \
         w:type=\"dxa\"/></w:tcPr>{}{}</w:tc></w:tr></w:tbl>{}",
        grid(),
        p("Inside."),
        p("After.")
    );
    let nested = fixtures::settings_docx(&outer, A4, "", "");
    let inner = [block(0), BridgePathStep::Cell { row: 0, col: 0 }, block(0)];
    for (what, cmd) in some_commands(&inner) {
        println!("in a cell: {what}");
        check(&nested, &|e| run(e, cmd.clone()));
    }
    let mut header = parts(&fixtures::page_margins_docx(1440, 1440, 1, 0));
    let xml = header.get_mut("word/header1.xml").unwrap();
    xml.truncate(xml.find("<w:p>").unwrap());
    *xml += &format!("{}<w:p/></w:hdr>", grid());
    let entries = header.iter().map(|(n, x)| (n.as_str(), x.as_bytes()));
    let source = fixtures::zip_entries(entries.collect());
    for (what, cmd) in some_commands(&[block(0)]) {
        println!("in a header: {what}");
        check(&source, &|e| {
            let area = HeaderFooterArea::Header;
            let (page, slot) = (0, None);
            run(e, Command::EnterHeaderFooter { page, area, slot });
            run(e, cmd.clone());
        });
    }
}

/// One record says how it was at first, whatever comes behind it; and what is
/// as it was at first has none.
#[test]
fn a_second_change_belongs_to_the_first_record_and_the_way_back_drops_it() {
    let table = [block(1)];
    let source = page();
    let mut e = open(&source);
    let before = parts(&save(&mut e));
    track(&mut e, true);
    let records = |e: &Engine| e.undo.stored().revision_entries().len();
    run(&mut e, shading(&table, 0, 2, Some(BLUE)));
    let red = bridge::Color { r: 0xC0, ..BLUE };
    run(&mut e, shading(&table, 0, 2, Some(red)));
    assert_eq!(records(&e), 1, "one cell, one record");
    run(&mut e, borders(&table, 0, 2));
    assert_eq!(records(&e), 2, "its lower line is the next cell's too");
    run(&mut e, style(&table, Some("GridTable4-Accent1")));
    assert_eq!(records(&e), 3, "the table's own beside them");
    /* The table names "Table Grid", which its file does not define, and shows
    no lines. With them it is not as it was (#1331). */
    run(&mut e, style(&table, Some("TableGrid")));
    assert_eq!(records(&e), 3, "it has lines now");
    run(&mut e, Command::RejectAllRevisions);
    track(&mut e, false);
    /* The definitions of the styles stay. */
    let document = "word/document.xml";
    assert_eq!(parts(&save(&mut e))[document], before[document], "rejected");
    /* Without review mode a change of what is recorded makes no new record,
    and the way back still takes the old one. */
    let mut e = open(&source);
    track(&mut e, true);
    run(&mut e, shading(&table, 0, 2, Some(BLUE)));
    track(&mut e, false);
    run(&mut e, shading(&table, 0, 1, Some(BLUE)));
    assert_eq!(records(&e), 1, "nothing is recorded with review mode off");
    run(&mut e, shading(&table, 0, 2, None));
    assert_eq!(records(&e), 0, "as it was at first");
    /* The way back to a style that is defined. */
    let mut e = open(&source);
    run(&mut e, style(&table, Some("GridTable1Light")));
    track(&mut e, true);
    run(&mut e, style(&table, Some("GridTable4-Accent1")));
    assert_eq!(records(&e), 1);
    run(&mut e, style(&table, Some("GridTable1Light")));
    assert_eq!(records(&e), 0, "the style is as it was");
}

/// Issue #488 — columns and merged cells cannot be recorded: refused in words,
/// nothing changed, and free again without review mode.
#[test]
fn what_no_record_can_say_is_refused() {
    let table = || at(&[block(1)]);
    let shapes = [
        Command::InsertColumn {
            table_path: table(),
            col: 0,
            side: bridge::InsertSide::After,
        },
        Command::DeleteColumn {
            table_path: table(),
            col: 0,
        },
        Command::MergeCells {
            table_path: table(),
            from_row: 0,
            from_col: 0,
            to_row: 1,
            to_col: 1,
        },
        Command::SplitCell {
            table_path: table(),
            row: 0,
            col: 0,
        },
        Command::SplitCells {
            table_path: table(),
            from_row: 0,
            from_col: 0,
            to_row: 0,
            to_col: 0,
            columns: 2,
            rows: 1,
            merge_first: false,
        },
    ];
    let mut e = open(&page());
    let before = parts(&save(&mut e));
    for cmd in shapes {
        track(&mut e, true);
        let evt = apply(&mut e, cmd.clone());
        let Event::Error { kind, message, .. } = &evt else {
            panic!("{cmd:?}: {evt:?}")
        };
        assert_eq!(*kind, Some(ErrorKind::CannotTrackChange), "{message}");
        assert!(message.contains("turn off Track Changes"), "{message}");
        assert!(!e.undo.can_undo(), "{cmd:?}");
        track(&mut e, false);
        assert_eq!(parts(&save(&mut e)), before, "{cmd:?}");
    }
}

/// Issue #1062 — what a row says over its table. The place it has for itself
/// is in its properties, so it is recorded; no record here holds the rest
/// (`<w:tblPrEx>`): a command that would change it is refused, any other is
/// recorded and leaves it alone.
#[test]
fn a_row_with_table_settings_of_its_own_goes_with_its_table_or_says_why_not() {
    const HEIGHT: &str = "<w:trPr><w:trHeight w:val=\"400\"/></w:trPr>";
    const PLACED: &str = "<w:trPr><w:trHeight w:val=\"400\"/><w:jc w:val=\"right\"/></w:trPr>";
    const INDENT: &str = "<w:tblPrEx><w:tblInd w:w=\"1440\" w:type=\"dxa\"/></w:tblPrEx>";
    let with = |row: &str| {
        let body = format!(
            "{}{}{}",
            p("Before."),
            grid().replace(HEIGHT, row),
            p("After.")
        );
        fixtures::settings_docx(&body, A4, "", "")
    };
    let table = [block(1)];
    let centred = || {
        let alignment = Some(TableAlignment::Center);
        set(
            &table,
            TablePropertiesPatch {
                alignment,
                ..Default::default()
            },
        )
    };
    check(&with(PLACED), &|e| run(e, centred()));

    let source = with(&format!("{INDENT}{HEIGHT}"));
    let mut e = open(&source);
    let before = parts(&save(&mut e));
    track(&mut e, true);
    let evt = apply(&mut e, centred());
    let Event::Error { kind, message, .. } = &evt else {
        panic!("{evt:?}")
    };
    assert_eq!(*kind, Some(ErrorKind::CannotTrackChange), "{message}");
    assert!(!e.undo.can_undo());
    track(&mut e, false);
    assert_eq!(parts(&save(&mut e)), before);

    let taller = TableRowsPatch {
        from: 1,
        to: 1,
        height: Some(TableRowHeight::AtLeast { points: 50.0 }),
        ..Default::default()
    };
    check(&source, &|e| run(e, set(&table, rows(taller.clone()))));
}

/// The pane's rows and Previous / Next: one change per table, author and time,
/// with the place of each record.
#[test]
fn the_pane_lists_the_records_of_a_table_as_one_change() {
    let table = [block(1)];
    let mut e = open(&page());
    track(&mut e, true);
    let patch = TablePropertiesPatch {
        alignment: Some(TableAlignment::Center),
        cells: Some(TableCellsPatch {
            fill: Some(CellFill::Color { color: BLUE }),
            ..corner()
        }),
        ..Default::default()
    };
    run(&mut e, set(&table, patch));
    let rows = revision_rows(e.undo.stored());
    let said: Vec<_> = rows
        .iter()
        .map(|r| (r.kind, r.formatted, r.row, r.depth, r.block))
        .collect();
    let of = |row| ("format", Some("table"), row, 1, 1);
    let cells = [0, 0, 1, 1].map(|row| of(Some(row)));
    assert_eq!(said, [&[of(None)][..], &cells[..]].concat());
    assert!(rows.iter().all(|r| r.change == rows[0].change));
    assert_eq!(e.undo.stored().changes().len(), 1);
    /* What a crash leaves behind has them too. */
    let bytes = e.snapshot_bytes().unwrap();
    let mut again = open(&page());
    again.restore_from_bytes(&bytes).unwrap();
    let restored = revision_rows(again.undo.stored());
    let ids = |rows: &[RevisionOut]| rows.iter().map(|r| r.revision_id).collect::<Vec<_>>();
    assert_eq!(ids(&restored), ids(&rows));
}
