//! Issue #356 — a table formatted by a banded table style: a Word
//! "Grid Table 4"-shaped style (whole-table borders, a shaded header row
//! with white bold text and its own borders, banded rows and columns, a
//! bold first column, a double rule over the last row) applied through
//! `<w:tblStyle>` + `<w:tblLook>` (both spellings). The table itself
//! carries NO direct formatting beyond widths: every shade, border and
//! bold run comes from the style. Hand-written OOXML in Word's own shape
//! (A4, 1-inch margins, an empty `Normal`, `TableNormal` as the default
//! table style, Word's `<w:cnfStyle>` bits on the header row); the source
//! of `tools/roundtrip`'s `banded_table_style.docx`, the format-docx /
//! engine-wasm resolver and layout pins and the
//! `table-style-conditional.spec.ts` e2e.

use super::{W_NS, rels, zip_entries};

/// The top-level paragraphs around the table (the manifest asserts them;
/// the cell paragraphs are not top-level).
pub const BANDED_TABLE_TEXTS: [&str; 2] = [
    "Quarterly figures by region",
    "Source: the regional offices.",
];

/// The table's rows, header first: five rows × three columns.
pub const BANDED_TABLE_ROWS: [[&str; 3]; 5] = [
    ["Region", "Q1", "Q2"],
    ["North", "10", "20"],
    ["South", "30", "40"],
    ["East", "50", "60"],
    ["West", "70", "80"],
];

/// The style's id (`<w:tblStyle w:val>`).
pub const BANDED_TABLE_STYLE_ID: &str = "GridTable4-Accent1";
/// The header row's fill (the `firstRow` part's `<w:shd w:fill>`).
pub const BANDED_HEADER_FILL: [u8; 4] = [0x44, 0x72, 0xC4, 0xFF];
/// The odd row / column bands' fill (`band1Horz` / `band1Vert`).
pub const BANDED_BAND_FILL: [u8; 4] = [0xD9, 0xE2, 0xF3, 0xFF];
/// The whole-table border colour (`<w:tblBorders>`).
pub const BANDED_GRID_COLOR: [u8; 4] = [0x8E, 0xAA, 0xDB, 0xFF];

/// `word/styles.xml`: Word 2013+ docDefaults (11 pt, 8 pt after, 1.08
/// lines), an empty default `Normal`, `TableNormal` (default table style:
/// cell margins only) and the banded style.
pub const BANDED_TABLE_STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr>",
    "<w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\" w:cs=\"Amiri\"/>",
    "<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>",
    "<w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>",
    "</w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\">",
    "<w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
    "<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/>",
    "<w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/>",
    "<w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/>",
    "<w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>",
    "<w:style w:type=\"table\" w:styleId=\"GridTable4-Accent1\"><w:name w:val=\"Grid Table 4 Accent 1\"/>",
    "<w:basedOn w:val=\"TableNormal\"/><w:uiPriority w:val=\"49\"/>",
    "<w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
    "<w:tblPr><w:tblStyleRowBandSize w:val=\"1\"/><w:tblStyleColBandSize w:val=\"1\"/><w:tblBorders>",
    "<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "<w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "<w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "<w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "<w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"8EAADB\"/>",
    "</w:tblBorders></w:tblPr>",
    "<w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/><w:bCs/><w:color w:val=\"FFFFFF\"/></w:rPr>",
    "<w:tblPr/><w:tcPr><w:tcBorders>",
    "<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"4472C4\"/>",
    "<w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"4472C4\"/>",
    "<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"4472C4\"/>",
    "<w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"4472C4\"/>",
    "<w:insideH w:val=\"nil\"/><w:insideV w:val=\"nil\"/></w:tcBorders>",
    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"4472C4\"/></w:tcPr></w:tblStylePr>",
    "<w:tblStylePr w:type=\"lastRow\"><w:rPr><w:b/><w:bCs/></w:rPr><w:tblPr/><w:tcPr><w:tcBorders>",
    "<w:top w:val=\"double\" w:sz=\"4\" w:space=\"0\" w:color=\"4472C4\"/></w:tcBorders></w:tcPr></w:tblStylePr>",
    "<w:tblStylePr w:type=\"firstCol\"><w:rPr><w:b/><w:bCs/></w:rPr></w:tblStylePr>",
    "<w:tblStylePr w:type=\"lastCol\"><w:rPr><w:b/><w:bCs/></w:rPr></w:tblStylePr>",
    "<w:tblStylePr w:type=\"band1Vert\"><w:tblPr/><w:tcPr>",
    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"D9E2F3\"/></w:tcPr></w:tblStylePr>",
    "<w:tblStylePr w:type=\"band1Horz\"><w:tblPr/><w:tcPr>",
    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"D9E2F3\"/></w:tcPr></w:tblStylePr>",
    "</w:style>",
    "</w:styles>",
);

/// One cell of [`banded_table_style_docx`]'s table.
fn cell(text: &str) -> String {
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"3005\" w:type=\"dxa\"/></w:tcPr>\
         <w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p></w:tc>"
    )
}

/// The `<w:body>` blocks of [`banded_table_style_docx`]: the intro, the
/// table (`<w:tblLook>` in both spellings: first row, first column, no
/// column bands; Word's `<w:cnfStyle>` on the header row), the closing
/// paragraph.
pub fn banded_table_body() -> String {
    let [intro, closing] = BANDED_TABLE_TEXTS;
    let mut rows = String::new();
    for (i, row) in BANDED_TABLE_ROWS.iter().enumerate() {
        let tr_pr = if i == 0 {
            "<w:trPr><w:cnfStyle w:val=\"100000000000\" w:firstRow=\"1\" w:lastRow=\"0\" \
             w:firstColumn=\"0\" w:lastColumn=\"0\" w:oddVBand=\"0\" w:evenVBand=\"0\" \
             w:oddHBand=\"0\" w:evenHBand=\"0\" w:firstRowFirstColumn=\"0\" \
             w:firstRowLastColumn=\"0\" w:lastRowFirstColumn=\"0\" w:lastRowLastColumn=\"0\"/></w:trPr>"
        } else {
            ""
        };
        rows.push_str(&format!(
            "<w:tr>{tr_pr}{}{}{}</w:tr>",
            cell(row[0]),
            cell(row[1]),
            cell(row[2])
        ));
    }
    format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{intro}</w:t></w:r></w:p>\
         <w:tbl><w:tblPr><w:tblStyle w:val=\"{BANDED_TABLE_STYLE_ID}\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         <w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" \
         w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"3005\"/><w:gridCol w:w=\"3005\"/><w:gridCol w:w=\"3006\"/></w:tblGrid>\
         {rows}</w:tbl>\
         <w:p><w:r><w:t xml:space=\"preserve\">{closing}</w:t></w:r></w:p>"
    )
}

/// Issue #356 — the package: [`banded_table_body`] under an A4 section,
/// [`BANDED_TABLE_STYLES_XML`] as `word/styles.xml`.
pub fn banded_table_style_docx() -> Vec<u8> {
    styled_package(&banded_table_body(), BANDED_TABLE_STYLES_XML)
}

/// A minimal package: `body` under an A4 section with 1-inch margins,
/// `styles_xml` as `word/styles.xml`.
fn styled_package(body: &str, styles_xml: &str) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
    )]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles_xml.as_bytes()),
    ])
}

/* ------------------------------------------------------------------ */
/* Issue #356 — the default table of every Word document: "Table Grid"  */
/* ------------------------------------------------------------------ */

/// The top-level paragraphs around the Table Grid table.
pub const TABLE_GRID_TEXTS: [&str; 2] = ["A table as Word inserts it", "After the table."];

/// The Table Grid table's rows: three rows × two columns.
pub const TABLE_GRID_ROWS: [[&str; 2]; 3] = [["A1", "B1"], ["A2", "B2"], ["A3", "B3"]];

/// `word/styles.xml` of [`table_grid_docx`]: Word 2013+ docDefaults
/// (11 pt, 8 pt after, 1.08 lines), an empty default `Normal`,
/// `TableNormal` and `TableGrid` exactly as Word for the web writes them —
/// `TableGrid`'s ONLY formatting is its base `<w:pPr>` (no space after,
/// single lines) and its base `<w:tblBorders>` (every edge, inside edges
/// included, single 1/2 pt with NO colour: auto); it has no conditional
/// part at all.
pub const TABLE_GRID_STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr>",
    "<w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\" w:cs=\"Amiri\"/>",
    "<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>",
    "<w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>",
    "</w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>",
    "<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\">",
    "<w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
    "<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/>",
    "<w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/>",
    "<w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/>",
    "<w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>",
    "<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:basedOn w:val=\"TableNormal\"/>",
    "<w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
    "<w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\"/><w:left w:val=\"single\" w:sz=\"4\"/>",
    "<w:bottom w:val=\"single\" w:sz=\"4\"/><w:right w:val=\"single\" w:sz=\"4\"/>",
    "<w:insideH w:val=\"single\" w:sz=\"4\"/><w:insideV w:val=\"single\" w:sz=\"4\"/></w:tblBorders>",
    "<w:tblCellMar/></w:tblPr><w:tcPr/></w:style>",
    "</w:styles>",
);

/// The `<w:body>` blocks of [`table_grid_docx`]: the intro, a Table Grid
/// table (`<w:tblLook>` as Word for the web writes it: `06A0` + the
/// attributes, first row / first column on, no bands — none of which
/// Table Grid formats), the closing paragraph. No direct cell formatting
/// beyond widths.
pub fn table_grid_body() -> String {
    let [intro, closing] = TABLE_GRID_TEXTS;
    let cell = |text: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"4508\" w:type=\"dxa\"/></w:tcPr>\
             <w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"
        )
    };
    let rows: String = TABLE_GRID_ROWS
        .iter()
        .map(|[a, b]| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b)))
        .collect();
    format!(
        "<w:p><w:r><w:t>{intro}</w:t></w:r></w:p>\
         <w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         <w:tblLook w:val=\"06A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" \
         w:lastColumn=\"0\" w:noHBand=\"1\" w:noVBand=\"1\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4508\"/><w:gridCol w:w=\"4508\"/></w:tblGrid>\
         {rows}</w:tbl>\
         <w:p><w:r><w:t>{closing}</w:t></w:r></w:p>"
    )
}

/// Issue #356 — the package: [`table_grid_body`] under an A4 section,
/// [`TABLE_GRID_STYLES_XML`] as `word/styles.xml`. Built here from the
/// markup Word for the web writes (no downloaded file, no docProps).
pub fn table_grid_docx() -> Vec<u8> {
    styled_package(&table_grid_body(), TABLE_GRID_STYLES_XML)
}

/// [`table_grid_docx`] as an Arabic Word writes it: the same styles by the
/// same English names, under ids of its own.
pub fn localized_table_grid_docx() -> Vec<u8> {
    let local = |x: &str| {
        x.replace("\"TableNormal\"", "\"a1\"")
            .replace("\"TableGrid\"", "\"a3\"")
    };
    styled_package(&local(&table_grid_body()), &local(TABLE_GRID_STYLES_XML))
}
