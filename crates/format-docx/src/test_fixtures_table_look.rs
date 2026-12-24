/* How tables look and measure (`.claude/rules/tables.md`): small packages
whose numbers can be read off the page. Every line is 12 pt high, no
paragraph has space around it, the text area is 9 026 twips (451.3 pt) wide,
and a table names no style unless its test does. */

use super::settings::{A4_SECT_PR, package_with_settings_and_styles};
use super::*;

/// Lines of 12 pt, 11 pt text, no spacing: the defaults of every document
/// here.
const DEFAULTS: &str = "<w:docDefaults><w:rPrDefault><w:rPr>\
     <w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\" w:cs=\"Amiri\"/>\
     <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>\
     <w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"exact\"/></w:pPr>\
     </w:pPrDefault></w:docDefaults>";

/// `body` in a document saved by the Word whose compatibility mode is
/// `mode` (15 since Word 2013), with the `<w:style>` elements `styles`.
pub fn table_look_docx(body: &str, styles: &str, mode: u8) -> Vec<u8> {
    let settings = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:settings xmlns:w=\"{W_NS}\"><w:compat><w:compatSetting \
         w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" \
         w:val=\"{mode}\"/></w:compat></w:settings>"
    );
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\">{DEFAULTS}{styles}</w:styles>"
    );
    package_with_settings_and_styles(body, A4_SECT_PR, &settings, &styles)
}

/// A paragraph of plain `text`.
pub fn look_para(text: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// A `<w:tc>` with the properties `tc_pr` holding one paragraph.
pub fn look_cell(tc_pr: &str, text: &str) -> String {
    format!("<w:tc><w:tcPr>{tc_pr}</w:tcPr>{}</w:tc>", look_para(text))
}

/// A `<w:tr>` with the properties `tr_pr` around `cells`.
pub fn look_row(tr_pr: &str, cells: &[String]) -> String {
    let tr_pr = match tr_pr {
        "" => String::new(),
        p => format!("<w:trPr>{p}</w:trPr>"),
    };
    format!("<w:tr>{tr_pr}{}</w:tr>", cells.concat())
}

/// A `<w:tbl>` with the properties `tbl_pr` and a column per `grid` width,
/// a paragraph behind it.
pub fn look_table(tbl_pr: &str, grid: &[i32], rows: &[String]) -> String {
    let cols: String = grid
        .iter()
        .map(|w| format!("<w:gridCol w:w=\"{w}\"/>"))
        .collect();
    format!(
        "<w:tbl><w:tblPr>{tbl_pr}</w:tblPr><w:tblGrid>{cols}</w:tblGrid>{}</w:tbl><w:p/>",
        rows.concat()
    )
}

/// Issue #986 — a grid of 100 / 150 / 200 pt whose second row skips the
/// first column and whose third row skips the last one, with the widths Word
/// writes for them.
pub fn skipped_columns_body(tbl_pr: &str) -> String {
    let cell =
        |w: i32, text: &str| look_cell(&format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"), text);
    look_table(
        tbl_pr,
        &[2000, 3000, 4000],
        &[
            look_row("", &[cell(2000, "a1"), cell(3000, "b1"), cell(4000, "c1")]),
            look_row(
                "<w:gridBefore w:val=\"1\"/><w:wBefore w:w=\"2000\" w:type=\"dxa\"/>",
                &[cell(3000, "b2"), cell(4000, "c2")],
            ),
            look_row(
                "<w:gridAfter w:val=\"1\"/><w:wAfter w:w=\"4000\" w:type=\"dxa\"/>\
                 <w:cantSplit/>",
                &[cell(2000, "a3"), cell(3000, "b3")],
            ),
        ],
    )
}

/// Issue #877 — `rows` rows of two 75 pt columns whose cells keep 2 pt from
/// every edge of their place in the grid (`<w:tblCellSpacing w:w="40"/>`):
/// 1 pt red outer borders, blue inner ones, margins of 5.4 pt at the sides.
pub fn spaced_cells_body(tbl_pr: &str, rows: usize) -> String {
    let rows: Vec<String> = (1..=rows)
        .map(|n| look_row("", &[look_cell("", &format!("a{n}")), look_cell("", "b")]))
        .collect();
    let tbl_pr = format!(
        "{tbl_pr}<w:tblCellSpacing w:w=\"40\" w:type=\"dxa\"/>{}{LOOK_MARGINS}",
        look_borders(8, 8)
    );
    look_table(&tbl_pr, &[1500, 1500], &rows)
}

/// `<w:tblBorders>` with single lines: the outer ones `outer` eighths of a
/// point thick and red, the inner ones `inner` and blue; none for 0.
pub fn look_borders(outer: u16, inner: u16) -> String {
    let edge = |name: &str, sz: u16, color: &str| match sz {
        0 => String::new(),
        _ => {
            format!("<w:{name} w:val=\"single\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"{color}\"/>")
        }
    };
    let outer = |name| edge(name, outer, "FF0000");
    let inner = |name| edge(name, inner, "0000FF");
    format!(
        "<w:tblBorders>{}{}{}{}{}{}</w:tblBorders>",
        outer("top"),
        outer("left"),
        outer("bottom"),
        outer("right"),
        inner("insideH"),
        inner("insideV")
    )
}

/// The cell margins Word gives a table it inserts: 5.4 pt at the sides.
pub const LOOK_MARGINS: &str = "<w:tblCellMar><w:left w:w=\"108\" w:type=\"dxa\"/>\
     <w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar>";
