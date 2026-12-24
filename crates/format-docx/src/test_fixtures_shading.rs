//! Issues #1060 / #955 — a page of shading: colours only the theme says,
//! patterns, and "no colour" over a style's fill.

use super::{package_with_styles, theme_settings_xml, with_theme_parts, word_default_theme_xml};

/// `body` under `styles`, with Word's stock theme (accent 1 is `4472C4`).
pub fn themed_docx(body: &str, styles: &str) -> Vec<u8> {
    with_theme_parts(
        &package_with_styles(body, "", styles),
        &word_default_theme_xml(),
        Some(&theme_settings_xml()),
    )
}

/// A table style that names every colour by the theme alone, as some
/// producers write it: a header row in accent 1, bands in a tint of it, lines
/// in it.
pub const THEME_ONLY_STYLE: &str = r#"<w:style w:type="table" w:styleId="ThemeOnly"><w:name w:val="Theme Only"/><w:tblPr><w:tblStyleRowBandSize w:val="1"/><w:tblBorders><w:top w:val="single" w:sz="8" w:space="0" w:themeColor="accent1"/><w:bottom w:val="single" w:sz="8" w:space="0" w:themeColor="accent1"/><w:insideH w:val="single" w:sz="8" w:space="0" w:themeColor="accent1"/></w:tblBorders></w:tblPr><w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr><w:shd w:val="clear" w:color="auto" w:themeFill="accent1"/></w:tcPr></w:tblStylePr><w:tblStylePr w:type="band1Horz"><w:tcPr><w:shd w:val="clear" w:color="auto" w:themeFill="accent1" w:themeFillTint="33"/></w:tcPr></w:tblStylePr></w:style><w:style w:type="paragraph" w:styleId="Boxed"><w:name w:val="Boxed"/><w:pPr><w:shd w:val="clear" w:color="auto" w:themeFill="accent4"/></w:pPr></w:style>"#;

/// Word's "No Color".
pub const NO_COLOR_SHD: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="auto"/>"#;

/// One row of cells, each with its own properties and text.
fn row(width: u32, cells: &[(String, &str)]) -> String {
    let cells: String = cells
        .iter()
        .map(|(pr, text)| {
            format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>{pr}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
            )
        })
        .collect();
    format!("<w:tr>{cells}</w:tr>")
}

fn table(pr: &str, columns: usize, width: u32, rows: &str) -> String {
    let grid = format!(r#"<w:gridCol w:w="{width}"/>"#).repeat(columns);
    format!(r#"<w:tbl><w:tblPr>{pr}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl><w:p/>"#)
}

/// The text of the page's paragraphs; an empty one is behind each table.
pub const SHADING_TEXTS: [&str; 8] = [
    "The style shades it.",
    "The style shades it, the paragraph says no color.",
    "",
    "",
    "A quarter of black.",
    "Thin lines in accent 6.",
    "فقرة مظللة بخطوط أفقية",
    "accent 1 and half red",
];

/// The page (module docs).
pub fn shading_docx() -> Vec<u8> {
    let plain = |t: &'static str| (String::new(), t);
    let none = |t: &'static str| (NO_COLOR_SHD.to_owned(), t);
    let styled = table(
        r#"<w:tblStyle w:val="ThemeOnly"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="0420" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#,
        3,
        3000,
        &[
            row(
                3000,
                &[plain("accent 1"), none("no color"), plain("accent 1")],
            ),
            row(3000, &[plain("tinted"), plain("tinted"), none("no color")]),
            row(3000, &[plain("plain"), plain("plain"), plain("plain")]),
        ]
        .concat(),
    );
    let pattern = |val: &'static str| {
        let shd = format!(r#"<w:shd w:val="{val}" w:color="4472C4" w:fill="FFF2CC"/>"#);
        (shd, val)
    };
    let patterns: String = [
        ["pct5", "pct12", "pct25", "pct50", "pct75", "solid"],
        [
            "horzStripe",
            "vertStripe",
            "diagStripe",
            "reverseDiagStripe",
            "horzCross",
            "diagCross",
        ],
        [
            "thinHorzStripe",
            "thinVertStripe",
            "thinDiagStripe",
            "thinReverseDiagStripe",
            "thinHorzCross",
            "thinDiagCross",
        ],
    ]
    .iter()
    .map(|vals| row(1500, &vals.map(pattern)))
    .collect();
    let patterns = table(
        r#"<w:tblW w:w="0" w:type="auto"/><w:tblBorders><w:insideH w:val="single" w:sz="4" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:color="auto"/></w:tblBorders>"#,
        6,
        1500,
        &patterns,
    );
    let paragraph = |pr: &str, runs: &str| format!("<w:p><w:pPr>{pr}</w:pPr>{runs}</w:p>");
    let run = |pr: &str, text: &str| {
        format!(r#"<w:r><w:rPr>{pr}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let body = [
        paragraph(r#"<w:pStyle w:val="Boxed"/>"#, &run("", "The style shades it.")),
        paragraph(
            &format!(r#"<w:pStyle w:val="Boxed"/>{NO_COLOR_SHD}"#),
            &run("", "The style shades it, the paragraph says no color."),
        ),
        styled,
        patterns,
        paragraph(
            r#"<w:shd w:val="pct25" w:color="auto" w:fill="FFFFFF"/>"#,
            &run("", "A quarter of black."),
        ),
        paragraph(
            r#"<w:shd w:val="thinDiagStripe" w:color="auto" w:themeColor="accent6" w:fill="auto"/>"#,
            &run("", "Thin lines in accent 6."),
        ),
        paragraph(
            r#"<w:bidi/><w:shd w:val="thinHorzStripe" w:color="ED7D31" w:fill="FFFFFF"/>"#,
            &run("<w:rtl/>", "فقرة مظللة بخطوط أفقية"),
        ),
        paragraph(
            "",
            &[
                run(r#"<w:shd w:val="clear" w:color="auto" w:themeFill="accent1"/>"#, "accent 1"),
                run("", " and "),
                run(r#"<w:shd w:val="pct50" w:color="FF0000" w:fill="FFFF00"/>"#, "half red"),
            ]
            .concat(),
        ),
    ]
    .concat();
    themed_docx(&body, THEME_ONLY_STYLE)
}
