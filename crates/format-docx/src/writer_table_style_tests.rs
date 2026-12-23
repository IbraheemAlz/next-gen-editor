//! Issue #356 — a table formatted by a banded table style
//! (`banded_table_style.docx`): the reader mirrors the table styles and
//! the table's `<w:tblLook>`, the resolver formats the cells from them,
//! and the writer stays byte-neutral — a zero-edit save is byte-identical
//! on both save paths, and an edited header cell regenerates to exactly
//! source + insert (no inherited bold / colour / shading materialised).

use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::{
    BANDED_BAND_FILL, BANDED_HEADER_FILL, BANDED_TABLE_ROWS, BANDED_TABLE_STYLE_ID,
    BANDED_TABLE_STYLES_XML, banded_table_style_docx,
};
use engine::{BlockPath, GrabBag, LogicalPos, PathStep, TableLook, TableRegion};

fn entry(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut f = zip.by_name(name).expect(name);
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).expect("utf8");
    s
}

fn open() -> DocxArchive {
    read_docx(&banded_table_style_docx()).expect("read fixture")
}

fn cell_path(row: u32, col: u32) -> BlockPath {
    BlockPath {
        steps: vec![
            PathStep::Block(1),
            PathStep::Cell { row, col },
            PathStep::Block(0),
        ],
    }
}

#[test]
fn table_styles_and_the_tbl_look_are_read_and_resolved() {
    let archive = open();
    let doc = &archive.document;
    let style = &doc.table_styles[BANDED_TABLE_STYLE_ID];
    assert_eq!(style.based_on.as_deref(), Some("TableNormal"));
    assert!(!style.is_default);
    assert!(doc.table_styles["TableNormal"].is_default);
    assert!(
        !doc.styles.contains_key(BANDED_TABLE_STYLE_ID),
        "no paragraph style"
    );
    let table = doc.blocks[1].as_table().expect("the table");
    assert_eq!(
        table.props.table_style_id.as_deref(),
        Some(BANDED_TABLE_STYLE_ID)
    );
    assert_eq!(
        table.props.look,
        Some(TableLook {
            first_row: true,
            first_column: true,
            no_v_band: true,
            ..Default::default()
        })
    );
    /* No direct cell formatting: everything comes from the style. */
    for row in &table.rows {
        for cell in &row.cells {
            assert!(cell.props.shading.is_none() && cell.props.borders.is_none());
        }
    }
    let f = doc.table_format(table);
    assert_eq!(f.rows.len(), BANDED_TABLE_ROWS.len());
    for c in 0..3 {
        let head = f.cell(0, c).unwrap();
        assert!(head.regions.contains(TableRegion::FirstRow));
        assert_eq!(head.shading, Some(BANDED_HEADER_FILL));
        let run = &f.layer(0, c).unwrap().run;
        assert_eq!(run.bold, Some(true), "header cell {c}");
        assert_eq!(run.color, Some([255, 255, 255, 255]));
    }
    /* Rows 1 and 3 are the first band (row counting after the header). */
    assert_eq!(f.cell(1, 1).unwrap().shading, Some(BANDED_BAND_FILL));
    assert_eq!(f.cell(2, 1).unwrap().shading, None);
    assert_eq!(f.cell(3, 2).unwrap().shading, Some(BANDED_BAND_FILL));
    /* `noVBand`: no column band anywhere; the first column is bold. */
    assert!(
        !f.cell(2, 0)
            .unwrap()
            .regions
            .contains(TableRegion::Band1Vert)
    );
    assert_eq!(f.layer(2, 0).unwrap().run.bold, Some(true));
    assert_eq!(f.layer(2, 1).unwrap().run.bold, None);
    /* The `<w:cnfStyle>` Word wrote rides the header row's bag, unread. */
    assert!(
        GrabBag::fragments_of(&table.rows[0].props.grab_bag)
            .iter()
            .any(|f| f.starts_with(b"<w:cnfStyle"))
    );
    /* The caret read-back's cascade sees the layer. */
    assert_eq!(doc.run_cascade_at(&cell_path(0, 1), None).bold, Some(true));
    assert_eq!(doc.run_cascade_at(&cell_path(2, 1), None).bold, None);
    assert_eq!(
        doc.run_cascade_at(&BlockPath::top(0), None).bold,
        None,
        "outside the table"
    );
    /* The cell paragraphs' model stays the paragraph cascade alone. */
    let p = doc.paragraph_at_path(&cell_path(0, 0)).unwrap();
    assert_eq!(p.props.spacing.after_twips, 160, "docDefaults, not baked");
    assert!(p.spans.iter().all(|s| s.style.bold.is_none()));
}

#[test]
fn a_zero_edit_save_is_byte_identical() {
    let source = banded_table_style_docx();
    let archive = read_docx(&source).expect("read");
    let saved = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(
        entry(&saved, "word/document.xml"),
        entry(&source, "word/document.xml")
    );
    assert_eq!(entry(&saved, "word/styles.xml"), BANDED_TABLE_STYLES_XML);
    let ui = save_docx(&archive.document).expect("save");
    assert_eq!(
        entry(&ui, "word/document.xml"),
        entry(&source, "word/document.xml")
    );
    assert_eq!(entry(&ui, "word/styles.xml"), BANDED_TABLE_STYLES_XML);
}

/// Typing into a header cell (bold + white + shaded by the style)
/// regenerates the table with exactly the inserted text: the inherited
/// conditional formatting is never written as direct formatting, and the
/// re-read resolves the same.
#[test]
fn an_edited_header_cell_gains_no_inherited_formatting() {
    let archive = open();
    let edited = archive.document.insert_text(
        LogicalPos {
            path: cell_path(0, 1),
            offset: 2,
        },
        " total",
    );
    let bytes = write_docx(&archive, &edited).expect("write");
    let xml = entry(&bytes, "word/document.xml");
    let source = entry(&banded_table_style_docx(), "word/document.xml");
    assert_eq!(
        xml,
        source.replacen(">Q1<", ">Q1 total<", 1),
        "source + insert, nothing else"
    );
    assert_eq!(entry(&bytes, "word/styles.xml"), BANDED_TABLE_STYLES_XML);
    let reread = read_docx(&bytes).expect("re-read");
    let table = reread.document.blocks[1].as_table().unwrap();
    let f = reread.document.table_format(table);
    assert_eq!(f.layer(0, 1).unwrap().run.bold, Some(true));
}

/// Issue #356 — the default table of every Word document: a "Table Grid"
/// table as Word for the web writes it. The style formats through its
/// BASE properties only (no `<w:tblStylePr>`): its `<w:tblBorders>` give
/// every cell all four edges (perimeter and inside, colour auto), its
/// `<w:pPr>` takes the cell paragraphs to single lines with no space
/// after — through the `basedOn` chain (`TableNormal`); the model holds
/// none of it, and a zero-edit save is byte-identical.
#[test]
fn table_grid_formats_through_its_base_properties() {
    use crate::test_fixtures::{TABLE_GRID_ROWS, TABLE_GRID_STYLES_XML, table_grid_docx};
    use engine::{BorderStyle, LineHeight};
    let source = table_grid_docx();
    let archive = read_docx(&source).expect("read");
    let doc = &archive.document;
    let style = &doc.table_styles["TableGrid"];
    assert_eq!(style.based_on.as_deref(), Some("TableNormal"));
    let tb = style.table_borders.as_ref().expect("tblBorders");
    for edge in [
        &tb.top,
        &tb.left,
        &tb.bottom,
        &tb.right,
        &tb.inside_h,
        &tb.inside_v,
    ] {
        let s = edge.as_ref().expect("every edge");
        assert_eq!(
            (s.style.clone(), s.size_eighth_pt, s.color),
            (BorderStyle::Single, 4, None)
        );
    }
    let whole = &style.parts[&TableRegion::WholeTable];
    assert_eq!(whole.para.spacing.after_twips, 0);
    assert_eq!(
        whole.para.line_height,
        Some(LineHeight::Auto { twips: 240 })
    );
    assert_eq!(style.parts.len(), 1, "no conditional part");

    let table = doc.blocks[1].as_table().expect("the table");
    let look = table.props.look.expect("tblLook");
    assert!(look.first_row && look.first_column && look.no_h_band && look.no_v_band);
    let f = doc.table_format(table);
    for (r, row) in TABLE_GRID_ROWS.iter().enumerate() {
        for c in 0..row.len() {
            let cell = f.cell(r, c).expect("cell");
            for edge in [
                &cell.borders.top,
                &cell.borders.left,
                &cell.borders.bottom,
                &cell.borders.right,
            ] {
                assert_eq!(
                    edge.as_ref().map(|s| s.style.clone()),
                    Some(BorderStyle::Single),
                    "cell ({r},{c})"
                );
            }
            assert_eq!(cell.shading, None);
            let layer = f.layer(r, c).expect("the base pPr reaches every cell");
            assert_eq!(layer.para.spacing.after_twips, 0);
            assert_eq!(
                layer.para.line_height,
                Some(LineHeight::Auto { twips: 240 })
            );
            assert_eq!(layer.run, engine::SpanStyle::default());
        }
    }
    /* The model keeps the paragraph cascade alone (docDefaults). */
    let p = doc
        .paragraph_at_path(&cell_path(0, 0))
        .expect("cell paragraph");
    assert_eq!(p.props.spacing.after_twips, 160);
    assert_eq!(p.props.line_height, Some(LineHeight::Auto { twips: 259 }));

    let saved = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(
        entry(&saved, "word/document.xml"),
        entry(&source, "word/document.xml")
    );
    assert_eq!(entry(&saved, "word/styles.xml"), TABLE_GRID_STYLES_XML);
    let ui = save_docx(&archive.document).expect("save");
    assert_eq!(
        entry(&ui, "word/document.xml"),
        entry(&source, "word/document.xml")
    );
}

/// Issue #725 — a row and a column inserted into the banded table are
/// written with no `<w:tcBorders>` / `<w:shd>`: like the cells around
/// them, they take the table style's formatting, and a re-read resolves
/// the new row's edges to the style's grid colour.
#[test]
fn inserted_rows_and_columns_write_no_direct_cell_formatting() {
    use crate::test_fixtures::BANDED_GRID_COLOR;
    let archive = open();
    let table = BlockPath::top(1);
    let edited = archive
        .document
        .insert_row(table.clone(), 3)
        .insert_column_beside(table, 1, true);
    let bytes = write_docx(&archive, &edited).expect("write");
    let xml = entry(&bytes, "word/document.xml");
    assert!(!xml.contains("<w:tcBorders>"), "no direct cell borders");
    assert!(!xml.contains("<w:shd "), "no direct cell shading");
    let reread = read_docx(&bytes).expect("re-read");
    let t = reread.document.blocks[1].as_table().expect("table");
    assert_eq!(t.rows.len(), BANDED_TABLE_ROWS.len() + 1);
    let f = reread.document.table_format(t);
    for c in 0..4 {
        let b = &f.cell(3, c).expect("new row").borders;
        assert_eq!(
            b.left.as_ref().and_then(|s| s.color),
            Some(BANDED_GRID_COLOR),
            "new row, cell {c}"
        );
    }
}
