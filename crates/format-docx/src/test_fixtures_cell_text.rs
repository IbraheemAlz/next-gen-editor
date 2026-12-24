//! Issue #1061 — a page of cells whose text is turned, may not wrap or fills
//! its cell; issue #1062 — one of rows that differ from their table.

use super::docx_with_body;

const LINES: &str = r#"<w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="808080"/><w:left w:val="single" w:sz="4" w:space="0" w:color="808080"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="808080"/><w:right w:val="single" w:sz="4" w:space="0" w:color="808080"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="808080"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="808080"/></w:tblBorders>"#;
const MARGINS: &str = r#"<w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar>"#;

fn cell(pr: &str, text: &str) -> String {
    let rtl = text.chars().any(|c| ('\u{600}'..'\u{700}').contains(&c));
    let (paragraph, run) = if rtl {
        ("<w:pPr><w:bidi/></w:pPr>", "<w:rPr><w:rtl/></w:rPr>")
    } else {
        ("", "")
    };
    format!(
        r#"<w:tc><w:tcPr>{pr}</w:tcPr><w:p>{paragraph}<w:r>{run}<w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

fn row(cells: &[(&str, &str)]) -> String {
    let cells: String = cells.iter().map(|(pr, text)| cell(pr, text)).collect();
    format!("<w:tr>{cells}</w:tr>")
}

fn table(layout: &str, columns: &[u32], rows: &str) -> String {
    let grid: String = columns
        .iter()
        .map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#))
        .collect();
    format!(
        "<w:tbl><w:tblPr>{LINES}{layout}{MARGINS}</w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl><w:p/>"
    )
}

/// The page (module docs): a head row that runs up over narrow columns beside
/// a side head that runs down, turned text aligned and in Arabic, a line that
/// may not wrap, and text that fills its cells.
pub fn cell_text_docx() -> Vec<u8> {
    const UP: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="D9E2F3"/><w:textDirection w:val="btLr"/><w:vAlign w:val="center"/>"#;
    const DOWN: &str = r#"<w:textDirection w:val="tbRl"/>"#;
    const HEAD: &str = r#"<w:vMerge w:val="restart"/><w:shd w:val="clear" w:color="auto" w:fill="1F3864"/><w:textDirection w:val="tbRl"/><w:vAlign w:val="center"/>"#;
    const BELOW: &str = "<w:vMerge/>";
    const FIT: &str = r#"<w:tcW w:w="2400" w:type="dxa"/><w:tcFitText/>"#;
    let fixed = r#"<w:tblLayout w:type="fixed"/>"#;
    let scores = [
        row(&[
            (HEAD, "Regions of the year"),
            ("", "Region"),
            (UP, "First quarter"),
            (UP, "Second quarter"),
            (UP, "Third quarter"),
            (UP, "Fourth quarter"),
        ]),
        row(&[
            (BELOW, ""),
            ("", "North"),
            ("", "12"),
            ("", "15"),
            ("", "9"),
            ("", "21"),
        ]),
        row(&[
            (BELOW, ""),
            ("", "South"),
            ("", "7"),
            ("", "11"),
            ("", "14"),
            ("", "18"),
        ]),
    ]
    .concat();
    let aligned = |v: &str| format!(r#"{DOWN}<w:vAlign w:val="{v}"/>"#);
    let turned = format!(
        "<w:tr><w:trPr><w:trHeight w:val=\"2000\" w:hRule=\"exact\"/></w:trPr>{}{}{}{}</w:tr>",
        cell(DOWN, "Down the cell, line after line to the left"),
        cell(&aligned("center"), "In the middle"),
        cell(&aligned("bottom"), "At the left"),
        cell(r#"<w:textDirection w:val="btLr"/>"#, "نص يدور داخل الخلية"),
    );
    docx_with_body(
        &[
            table(fixed, &[500, 1500, 600, 600, 600, 600], &scores),
            table(fixed, &[1800, 1800, 1800, 1800], &turned),
            table(
                "",
                &[1500, 7500],
                &row(&[
                    ("<w:noWrap/>", "This line keeps together, however long"),
                    ("", "and the text of the other cell goes on in the room that is left, on as many lines as it needs"),
                ]),
            ),
            table(
                fixed,
                &[2400, 2400, 2400],
                &row(&[
                    (FIT, "wide"),
                    (FIT, "Much more text than there is room"),
                    (FIT, "كلمة"),
                ]),
            ),
        ]
        .concat(),
    )
}

/// Of row 1 of [`row_exceptions_docx`]: lines, a fill and margins of its own.
pub const OWN_LOOK: &str = r#"<w:tblPrEx><w:tblBorders><w:top w:val="single" w:sz="12" w:space="0" w:color="0000FF"/><w:left w:val="single" w:sz="12" w:space="0" w:color="0000FF"/><w:bottom w:val="single" w:sz="12" w:space="0" w:color="0000FF"/><w:right w:val="single" w:sz="12" w:space="0" w:color="0000FF"/><w:insideH w:val="single" w:sz="12" w:space="0" w:color="0000FF"/><w:insideV w:val="single" w:sz="12" w:space="0" w:color="0000FF"/></w:tblBorders><w:shd w:val="clear" w:color="auto" w:fill="FFF2CC"/><w:tblCellMar><w:left w:w="400" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="0000"/></w:tblPrEx>"#;
/// Of row 2: an inch further in.
pub const OWN_INDENT: &str = r#"<w:tblPrEx><w:tblInd w:w="1440" w:type="dxa"/></w:tblPrEx>"#;

/// A page of two tables of the same six rows, the second one from right to
/// left: a plain row, [`OWN_LOOK`], [`OWN_INDENT`], one of two cells in the
/// middle, one at the far edge, a plain one.
pub fn row_exceptions_docx() -> Vec<u8> {
    const LINE: &str = r#"w:val="single" w:sz="4" w:space="0" w:color="FF0000"/>"#;
    let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
        .iter()
        .map(|side| format!("<w:{side} {LINE}"))
        .collect();
    /* Unequal, so that the line inside the row in the middle is not in the
    middle of the page, a pixel column A4 pictures miss (issue #1256). */
    const COLUMNS: [u32; 3] = [1800, 1400, 2200];
    let row = |pr: &str, texts: &[&str]| {
        let cells: String = COLUMNS
            .iter()
            .zip(texts)
            .map(|(w, t)| cell(&format!(r#"<w:tcW w:w="{w}" w:type="dxa"/>"#), t))
            .collect();
        format!("<w:tr>{pr}{cells}</w:tr>")
    };
    let rows = [
        row("", &["plain", "plain", "plain"]),
        row(OWN_LOOK, &["own lines", "own fill", "own margin"]),
        row(OWN_INDENT, &["an inch", "further", "in"]),
        row(
            r#"<w:trPr><w:gridAfter w:val="1"/><w:jc w:val="center"/></w:trPr>"#,
            &["in the", "middle"],
        ),
        row(
            r#"<w:trPr><w:jc w:val="right"/></w:trPr>"#,
            &["at", "the far", "edge"],
        ),
        row("", &["plain", "plain", "plain"]),
    ]
    .concat();
    let table = |more: &str| {
        format!(
            r#"<w:tbl><w:tblPr>{more}<w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type="fixed"/>{MARGINS}</w:tblPr><w:tblGrid>{}</w:tblGrid>{rows}</w:tbl><w:p/>"#,
            COLUMNS
                .map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#))
                .concat()
        )
    };
    docx_with_body(&[table(""), table("<w:bidiVisual/>")].concat())
}
