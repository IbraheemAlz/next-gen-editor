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
    assert!(!f.cell(2, 0).unwrap().regions.contains(TableRegion::Band1Vert));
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
