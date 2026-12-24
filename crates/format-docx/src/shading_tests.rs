//! Issues #1060 / #955 — `<w:shd>` and the theme colours of borders: what
//! they say is read, painted, and written back as it was written.

use crate::test_fixtures::{THEME_ONLY_STYLE, shading_docx, themed_docx};
use crate::{read_docx, write_docx};
use engine::text_ground::NO_COLOR;
use engine::{Block, BlockPath, DocumentTree, LogicalPos, TableRegion};

const ACCENT1: [u8; 4] = [0x44, 0x72, 0xC4, 255];

/// A package whose `document.xml` body is `body`, with Word's theme and a
/// table style whose first row is `head`.
fn package(body: &str, head: &str) -> Vec<u8> {
    let style = format!(
        r#"<w:style w:type="table" w:styleId="Look"><w:name w:val="Look"/><w:tblStylePr w:type="firstRow"><w:tcPr>{head}</w:tcPr></w:tblStylePr></w:style>"#
    );
    themed_docx(body, &style)
}

fn document_xml(bytes: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    let mut part = z.by_name("word/document.xml").expect("the main part");
    let mut s = String::new();
    std::io::Read::read_to_string(&mut part, &mut s).expect("text");
    s
}

const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblStyle w:val="Look"/><w:tblLook w:val="0020" w:firstRow="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/>OWN</w:tcPr><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#;

/// The colours of the two cells of [`TABLE`], `own` in the second.
fn cells(own: &str, head: &str) -> (Option<[u8; 4]>, Option<[u8; 4]>) {
    let bytes = package(&TABLE.replace("OWN", own), head);
    let archive = read_docx(&bytes).expect("reads");
    let source = document_xml(&bytes);
    let saved = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(document_xml(&saved), source, "a zero-edit save");
    let typed = typed_in_the_first_cell(&archive.document);
    let edited = document_xml(&write_docx(&archive, &typed).expect("saves"));
    assert!(own.is_empty() || edited.contains(own), "{edited}");
    let table = archive.document.blocks[0].as_table().expect("a table");
    let format = archive.document.table_format(table);
    let at = |c: usize| format.cell(0, c).expect("a cell").shading;
    (at(0), at(1))
}

fn typed_in_the_first_cell(doc: &DocumentTree) -> DocumentTree {
    let path = BlockPath::top(0)
        .push(engine::PathStep::Cell { row: 0, col: 0 })
        .push(engine::PathStep::Block(0));
    doc.insert_text(LogicalPos { path, offset: 1 }, "x")
}

const THEME_ONLY: &str = r#"<w:shd w:val="clear" w:color="auto" w:themeFill="accent1"/>"#;
const NONE: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="auto"/>"#;

#[test]
fn a_header_row_said_by_the_theme_alone_is_in_the_accent() {
    assert_eq!(cells("", THEME_ONLY), (Some(ACCENT1), Some(ACCENT1)));
    /* A tint: 0x33 of 0xFF of the colour is left (§17.3.2.6), to a rounding. */
    let (tinted, _) = cells(
        "",
        r#"<w:shd w:val="clear" w:color="auto" w:fill="auto" w:themeFill="accent1" w:themeFillTint="33"/>"#,
    );
    let word = [0xD9u8, 0xE2, 0xF3, 255];
    let ours = tinted.unwrap();
    assert!((0..4).all(|i| ours[i].abs_diff(word[i]) <= 2), "{ours:?}");
}

#[test]
fn no_colour_in_a_cell_covers_its_styles_fill_and_nil_does_not() {
    assert_eq!(cells(NONE, THEME_ONLY), (Some(ACCENT1), None));
    let nil = r#"<w:shd w:val="nil"/>"#;
    assert_eq!(cells(nil, THEME_ONLY), (Some(ACCENT1), Some(ACCENT1)));
    /* A cell's own pattern, in either spelling of its colours. */
    let grey = |v: u8| Some([v, v, v, 255]);
    let quarter = r#"<w:shd w:val="pct25" w:color="000000" w:fill="FFFFFF"/>"#;
    assert_eq!(cells(quarter, "").1, grey(191));
    let quarter = r#"<w:shd w:val="pct25" w:color="auto" w:fill="auto"/>"#;
    assert_eq!(cells(quarter, THEME_ONLY).1, grey(191));
    let solid = r#"<w:shd w:val="solid" w:color="auto" w:themeColor="accent1" w:fill="auto"/>"#;
    assert_eq!(cells(solid, "").1, Some(ACCENT1));
}

#[test]
fn a_border_said_by_the_theme_alone_has_its_colour() {
    let line = r#"<w:tcBorders><w:bottom w:val="single" w:sz="8" w:space="0" w:themeColor="accent1"/></w:tcBorders>"#;
    let archive = read_docx(&package(&TABLE.replace("OWN", ""), line)).expect("reads");
    let doc = &archive.document;
    let part = &doc.table_styles["Look"].parts[&TableRegion::FirstRow];
    let raw = part.borders.as_ref().unwrap().bottom.clone().unwrap();
    assert_eq!(raw.color, None);
    let format = doc.table_format(doc.blocks[0].as_table().unwrap());
    let drawn = format.cell(0, 0).unwrap().borders.bottom.clone().unwrap();
    assert_eq!((drawn.color, drawn.color_theme), (Some(ACCENT1), None));
}

#[test]
fn text_and_paragraphs_read_the_same_element_the_same_way() {
    let body = format!(
        r#"<w:p><w:pPr>{THEME_ONLY}</w:pPr><w:r><w:rPr>{THEME_ONLY}</w:rPr><w:t>theme</w:t></w:r><w:r><w:rPr><w:b/>{NONE}</w:rPr><w:t>none</w:t></w:r></w:p><w:p><w:pPr>{NONE}</w:pPr><w:r><w:t>none</w:t></w:r></w:p>"#
    );
    let bytes = package(&body, "");
    let archive = read_docx(&bytes).expect("reads");
    let doc = &archive.document;
    let theme = doc.theme.as_deref();
    let para = |i: usize| doc.blocks[i].as_paragraph().unwrap();
    assert_eq!(para(0).props.shade(theme), Some(ACCENT1.into()));
    assert_eq!(para(0).spans[0].style.shading(theme), Some(ACCENT1));
    assert_eq!(para(0).spans[1].style.bg_color, Some(NO_COLOR));
    assert_eq!(para(1).props.shading, Some(NO_COLOR));
    assert_eq!(para(1).props.shade(theme), None);

    /* Regenerated runs and paragraphs say what they said. */
    let mut edited = doc.clone();
    for i in 0..2u32 {
        let at = LogicalPos {
            path: BlockPath::top(i),
            offset: 2,
        };
        edited = edited.insert_text(at, "x");
    }
    let xml = document_xml(&write_docx(&archive, &edited).expect("saves"));
    assert_eq!(xml.matches(THEME_ONLY).count(), 2, "{xml}");
    assert_eq!(xml.matches(NONE).count(), 2, "{xml}");
    let Block::Paragraph(p) = &edited.blocks[0] else {
        panic!("a paragraph");
    };
    /* Without the source's bytes too: every part of it is in the model. */
    let ours = crate::schema::ct_shd::shd_xml(p.props.shading, p.props.shading_pattern.as_ref());
    assert_eq!(
        ours.as_deref(),
        Some(r#"<w:shd w:val="clear" w:color="auto" w:fill="auto" w:themeFill="accent1"/>"#)
    );
}

/// The fixture page: what each block shows, and that nothing of it changes
/// in a save that changed nothing.
#[test]
fn the_page_of_shading_reads_as_word_shows_it() {
    let bytes = shading_docx();
    let archive = read_docx(&bytes).expect("reads");
    let saved = write_docx(&archive, &archive.document).expect("saves");
    assert_eq!(document_xml(&saved), document_xml(&bytes));
    assert!(THEME_ONLY_STYLE.contains("w:themeFill") && !THEME_ONLY_STYLE.contains("w:fill"));
    let doc = &archive.document;
    let theme = doc.theme.as_deref();
    let shown = |i: usize| doc.blocks[i].as_paragraph().unwrap().props.shade(theme);
    let gold = [0xFF, 0xC0, 0x00, 255];
    assert_eq!((shown(0), shown(1)), (Some(gold.into()), None));
    let format = doc.table_format(doc.blocks[2].as_table().unwrap());
    let fill = |r: usize, c: usize| format.cell(r, c).unwrap().shading;
    assert_eq!((fill(0, 0), fill(0, 1)), (Some(ACCENT1), None));
    assert!(fill(1, 0).is_some() && fill(1, 2).is_none() && fill(2, 0).is_none());
    let format = doc.table_format(doc.blocks[4].as_table().unwrap());
    let lines = |r: usize, c: usize| format.cell(r, c).unwrap().shade_lines;
    for c in 0..6 {
        assert!(lines(0, c).is_none() && lines(1, c).is_some() && lines(2, c).unwrap().thin);
    }
}
