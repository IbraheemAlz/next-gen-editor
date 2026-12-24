//! Issues #884 / #881 / #882 / #880 — the details of tab stops Word was
//! measured at, one page per group: what a tab takes along to the next line,
//! and where a word longer than a line is cut behind it
//! ([`word_tab_wraps_docx`]); numbers with grouped thousands behind a decimal
//! stop ([`decimal_tabs_docx`]); columns of numbers in table cells
//! ([`word_number_cells_docx`]); bar stops ([`word_bars_docx`]). The engine
//! tests (`tab_detail_tests`) carry the positions read off Word's print
//! rendering (Word for the web, Reading View, 2026-12-24).
//!
//! Arial 10 pt throughout: Liberation Sans has its advances.

use super::settings::{A4_SECT_PR, package_with_settings, tabbed_para, word_settings};

/// The run properties of every page of this file.
const ARIAL_10: &str = "<w:rPr><w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>\
                        <w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>";

/// A4 with 1000-twip margins.
const NARROW_MARGINS: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
                              <w:pgMar w:top=\"1000\" w:right=\"1000\" w:bottom=\"1000\" \
                              w:left=\"1000\" w:header=\"500\" w:footer=\"500\" \
                              w:gutter=\"0\"/></w:sectPr>";

/// `<w:tabs>` with one stop of kind `kind` at `twips`.
fn one_stop(kind: &str, twips: u32) -> String {
    format!("<w:tabs><w:tab w:val=\"{kind}\" w:pos=\"{twips}\"/></w:tabs>")
}

/// The text width of [`word_tab_wraps_docx`], twips.
pub const WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS: i32 = 5200;

/// The paragraphs of [`word_tab_wraps_docx`]: `<w:pPr>` content and text.
///
/// Six lines that are almost full (247.9 pt of 260) before a tab, whose text
/// does not fit behind it: a right, a left, a center, a decimal stop, a
/// right stop in a right-to-left paragraph, and a right stop so far in that
/// the line's own text ends 3 pt in front of it. Then a word of 60 `m`
/// (500 pt) behind a tab behind `abc`, for every kind of stop, right-to-left,
/// and behind a space instead.
pub fn word_tab_wraps() -> Vec<(String, String)> {
    let full = format!("{} yyyy", ["xxxx"; 10].join(" "));
    let long = "m".repeat(60);
    let mut paragraphs: Vec<(String, String)> = [
        (one_stop("right", 5200), "12345"),
        (one_stop("left", 5040), "12345"),
        (one_stop("center", 5100), "12345"),
        (one_stop("decimal", 5100), "123.45"),
        (one_stop("right", 5200) + "<w:bidi/>", "12345"),
        (one_stop("right", 5020), "12345"),
    ]
    .into_iter()
    .map(|(ppr, text)| (ppr, format!("{full}\t{text}")))
    .collect();
    paragraphs.extend(
        [
            one_stop("left", 1440),
            one_stop("right", 5200),
            String::new(),
            one_stop("center", 2600),
            one_stop("decimal", 2600),
            one_stop("left", 1440) + "<w:bidi/>",
        ]
        .into_iter()
        .map(|ppr| (ppr, format!("abc\t{long}"))),
    );
    paragraphs.push((String::new(), format!("abc {long}")));
    paragraphs
}

/// Issue #884 — [`word_tab_wraps`] on a page with a column of 260 pt.
pub fn word_tab_wraps_docx() -> Vec<u8> {
    let body: String = word_tab_wraps()
        .iter()
        .map(|(ppr, text)| tabbed_para(ppr, ARIAL_10, text))
        .collect();
    let sect_pr = "<w:sectPr><w:pgSz w:w=\"6000\" w:h=\"12000\"/>\
                   <w:pgMar w:top=\"400\" w:right=\"400\" w:bottom=\"400\" w:left=\"400\" \
                   w:header=\"200\" w:footer=\"200\" w:gutter=\"0\"/></w:sectPr>";
    package_with_settings(&body, sect_pr, &word_settings("", "", 720))
}

/// The decimal stop of [`decimal_tabs_docx`], twips.
pub const DECIMAL_TAB_TWIPS: u32 = 3000;

/// Issue #881 — two numbers behind a decimal stop in a document whose
/// `<w:decimalSymbol>` is `sign`: `1,234.50` above `12.50`, or `1.234,50`
/// above `12,50`.
pub fn decimal_tabs_docx(sign: char) -> Vec<u8> {
    let group = if sign == ',' { '.' } else { ',' };
    let body: String = [format!("\t1{group}234{sign}50"), format!("\t12{sign}50")]
        .iter()
        .map(|text| tabbed_para(&one_stop("decimal", DECIMAL_TAB_TWIPS), ARIAL_10, text))
        .collect();
    let settings = word_settings("", "", 720).replace(
        "<w:decimalSymbol w:val=\".\"/>",
        &format!("<w:decimalSymbol w:val=\"{sign}\"/>"),
    );
    package_with_settings(&body, A4_SECT_PR, &settings)
}

/// Issue #882 — the rows of [`word_number_cells_docx`]: the same text in
/// every cell of a row.
pub const NUMBER_CELL_TEXTS: [&str; 6] = ["1,234.50", "12.5", "7", "abc", "-3.25", "5 kg"];

/// The width of its cells, twips: they have no padding.
pub const NUMBER_CELL_TWIPS: u32 = 1600;

/// A column of [`word_number_cells_docx`]: the tab stops `(kind, twips)` of its
/// paragraphs, the properties behind them, and what stands in front of their
/// text.
pub type NumberColumn = (&'static [(&'static str, u32)], &'static str, &'static str);

/// Its columns. The last two are those of a table of their own.
pub const NUMBER_CELL_COLUMNS: [NumberColumn; 8] = [
    (&[("decimal", 1000)], "", ""),
    (&[("left", 400), ("decimal", 1000)], "", ""),
    (&[("decimal", 600), ("decimal", 1200)], "", ""),
    (&[("decimal", 1000)], "<w:jc w:val=\"center\"/>", ""),
    (&[("decimal", 1000)], "", "\t"),
    (&[("decimal", 300)], "", ""),
    (&[("decimal", 1000)], "<w:bidi/>", ""),
    (&[("decimal", 1000)], "<w:jc w:val=\"right\"/>", ""),
];

/// Issue #882 — [`NUMBER_CELL_TEXTS`] in cells whose paragraphs hold a decimal
/// tab stop, and no tab but where the column says so.
pub fn word_number_cells_docx() -> Vec<u8> {
    let table = |columns: &[NumberColumn]| {
        let width = NUMBER_CELL_TWIPS as usize * columns.len();
        let grid = format!("<w:gridCol w:w=\"{NUMBER_CELL_TWIPS}\"/>").repeat(columns.len());
        let rows: String = NUMBER_CELL_TEXTS
            .iter()
            .map(|text| {
                let cells: String = columns
                    .iter()
                    .map(|(stops, behind, before)| {
                        let stops: String = stops
                            .iter()
                            .map(|(kind, at)| format!("<w:tab w:val=\"{kind}\" w:pos=\"{at}\"/>"))
                            .collect();
                        let ppr = format!("<w:tabs>{stops}</w:tabs>{behind}");
                        let p = tabbed_para(&ppr, ARIAL_10, &format!("{before}{text}"));
                        format!(
                            "<w:tc><w:tcPr><w:tcW w:w=\"{NUMBER_CELL_TWIPS}\" w:type=\"dxa\"/>\
                             </w:tcPr>{p}</w:tc>"
                        )
                    })
                    .collect();
                format!("<w:tr>{cells}</w:tr>")
            })
            .collect();
        format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"{width}\" w:type=\"dxa\"/>\
             <w:tblLayout w:type=\"fixed\"/><w:tblCellMar>\
             <w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/>\
             </w:tblCellMar></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>"
        )
    };
    let (first, second) = NUMBER_CELL_COLUMNS.split_at(6);
    let between = tabbed_para("", ARIAL_10, "");
    let body = format!("{}{between}{}{between}", table(first), table(second));
    package_with_settings(&body, NARROW_MARGINS, &word_settings("", "", 720))
}

/// Issue #880 — where the bar of [`word_bars_docx`] stands, twips.
pub const BAR_TWIPS: u32 = 2000;

/// Issue #880 — paragraphs with a bar tab stop: three lines with spacing
/// around them, a plain one, one with tabs to real stops on both sides of the
/// bar; then one without a bar, a right-to-left one, and one in a table cell.
pub fn word_bars_docx() -> Vec<u8> {
    let bar = one_stop("bar", BAR_TWIPS);
    let spacing = |before: u32, after: u32| {
        format!(
            "<w:spacing w:before=\"{before}\" w:after=\"{after}\" w:line=\"280\" \
             w:lineRule=\"exact\"/>"
        )
    };
    let para = |ppr: String, text: &str| tabbed_para(&ppr, ARIAL_10, text);
    let real_stops = format!(
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"1200\"/>\
         <w:tab w:val=\"bar\" w:pos=\"{BAR_TWIPS}\"/><w:tab w:val=\"left\" w:pos=\"2800\"/></w:tabs>{}",
        spacing(200, 0)
    );
    let body = [
        para(
            format!("{bar}{}", spacing(200, 200)),
            "first 1</w:t><w:br/><w:t>first 2</w:t><w:br/><w:t>first 3",
        ),
        para(
            format!("{bar}{}", spacing(0, 0)),
            "second paragraph that is long enough to run through the bar line",
        ),
        para(real_stops, "third\tx\ty"),
        para(spacing(0, 0), "no bar"),
        para(format!("{bar}<w:bidi/>{}", spacing(0, 0)), "from the right"),
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>\
         </w:tblPr><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>"
            .to_string(),
        para(format!("{bar}{}", spacing(0, 0)), "in a cell"),
        "</w:tc></w:tr></w:tbl>".to_string(),
        para(spacing(0, 0), ""),
    ]
    .concat();
    package_with_settings(&body, NARROW_MARGINS, &word_settings("", "", 720))
}
