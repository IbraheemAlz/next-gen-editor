//! What a `.docx` says about how a table looks survives a save: byte for
//! byte while nobody touches it, and beside an edit of the same properties
//! (`.claude/rules/tables.md`).

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::*;
use engine::{BlockPath, CellWidth, DocumentTree, Table};

/// `body` read, and its `document.xml`.
fn open(body: &str) -> (String, DocxArchive) {
    let bytes = table_look_docx(body, "", 15);
    (document_xml_of(&bytes), read_docx(&bytes).expect("reads"))
}

fn table(doc: &DocumentTree) -> &Table {
    doc.table_at_path(&BlockPath::top(0)).expect("a table")
}

/// `edit` made to the first table of `archive`, saved.
fn saved(archive: &DocxArchive, edit: impl FnOnce(&mut Table)) -> String {
    let mut doc = archive.document.clone();
    let Some(engine::Block::Table(t)) = doc.blocks.get_mut(0) else {
        panic!("a table");
    };
    edit(t);
    t.dirty = true;
    document_xml_of(&write_docx(archive, &doc).expect("saves"))
}

#[test]
fn skipped_columns_are_read_and_an_untouched_table_saves_byte_for_byte() {
    let (source, archive) = open(&skipped_columns_body(""));
    let t = table(&archive.document);
    let gaps = |r: usize| {
        let p = &t.rows[r].props;
        (
            (p.grid_before, p.width_before),
            (p.grid_after, p.width_after),
        )
    };
    let none = (0, None);
    assert_eq!(gaps(0), (none, none));
    assert_eq!(gaps(1), ((1, Some(CellWidth::Dxa(2000))), none));
    assert_eq!(gaps(2), (none, (1, Some(CellWidth::Dxa(4000)))));
    let again = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(document_xml_of(&again), source);
}

#[test]
fn a_row_edit_keeps_the_skipped_columns_as_they_were_written() {
    let (source, archive) = open(&skipped_columns_body(""));
    /* Only the new property is written into the row's `<w:trPr>`. */
    let xml = saved(&archive, |t| t.rows[1].props.header = true);
    let before = "<w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"2000\" w:type=\"dxa\"/>";
    assert_eq!(
        xml,
        source.replacen(before, &format!("{before}<w:tblHeader/>"), 1)
    );
    /* New widths are written where the old ones stood. */
    let xml = saved(&archive, |t| {
        t.rows[1].props.width_before = Some(CellWidth::Dxa(1500));
        t.rows[2].props.grid_after = 0;
        t.rows[2].props.width_after = None;
    });
    let want = source
        .replacen("<w:wBefore w:w=\"2000\"", "<w:wBefore w:w=\"1500\"", 1)
        .replacen(
            "<w:gridAfter w:val=\"1\"/><w:wAfter w:w=\"4000\" w:type=\"dxa\"/>",
            "",
            1,
        );
    assert_eq!(xml, want);
}

/// ECMA-376 §17.4.14 / §17.4.15 — a count the grid has no room for is
/// ignored; the file keeps what it says until the row is edited.
#[test]
fn skipped_columns_the_grid_has_no_room_for_are_ignored() {
    let rows = [
        look_row(
            "<w:gridBefore w:val=\"2\"/><w:wBefore w:w=\"500\" w:type=\"dxa\"/>",
            &[look_cell("", "a"), look_cell("", "b")],
        ),
        look_row(
            "<w:gridAfter w:val=\"300\"/>",
            &[look_cell("", "c"), look_cell("", "d")],
        ),
        look_row("<w:gridBefore w:val=\"-1\"/>", &[look_cell("", "e")]),
    ];
    let (source, archive) = open(&look_table("", &[1000, 1000], &rows));
    let t = table(&archive.document);
    for row in &t.rows {
        assert_eq!((row.props.grid_before, row.props.grid_after), (0, 0));
        assert_eq!(row.props.width_before, None);
    }
    let again = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(document_xml_of(&again), source);
}

/// Issue #877 — `<w:tblCellSpacing>` of a table and of a row.
#[test]
fn cell_spacing_is_read_kept_and_written_where_it_changes() {
    let row = "<w:trPr><w:cantSplit/><w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/></w:trPr>";
    let body = spaced_cells_body("", 2).replacen("<w:tr>", &format!("<w:tr>{row}"), 1);
    let (source, archive) = open(&body);
    let t = table(&archive.document);
    assert_eq!(t.props.cell_spacing, Some(CellWidth::Dxa(40)));
    assert_eq!(t.rows[0].props.cell_spacing, Some(CellWidth::Dxa(60)));
    assert_eq!(t.rows[1].props.cell_spacing, None);
    let again = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(document_xml_of(&again), source);

    /* Another property of the table and of the row. */
    let xml = saved(&archive, |t| {
        t.props.indent_twips = 300;
        t.rows[0].props.header = true;
    });
    let spacing = "<w:tblCellSpacing w:w=\"40\" w:type=\"dxa\"/>";
    let in_row = "<w:tblCellSpacing w:w=\"60\" w:type=\"dxa\"/>";
    let want = source
        .replacen(
            spacing,
            &format!("{spacing}<w:tblInd w:w=\"300\" w:type=\"dxa\"/>"),
            1,
        )
        .replacen(in_row, &format!("<w:tblHeader/>{in_row}"), 1);
    assert_eq!(xml, want);

    /* The spacing itself. */
    let xml = saved(&archive, |t| {
        t.props.cell_spacing = None;
        t.rows[0].props.cell_spacing = Some(CellWidth::Dxa(80));
    });
    let want = source
        .replacen(spacing, "", 1)
        .replacen("w:w=\"60\"", "w:w=\"80\"", 1);
    assert_eq!(xml, want);
}
