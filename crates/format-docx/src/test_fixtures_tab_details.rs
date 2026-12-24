//! Issues #884 / #881 — the details of tab stops Word was measured at, one
//! page per group: what a tab takes along to the next line, and where a word
//! longer than a line is cut behind it ([`word_tab_wraps_docx`]); numbers with
//! grouped thousands behind a decimal stop ([`decimal_tabs_docx`]). The engine
//! tests (`tab_detail_tests`) carry the positions read off Word's print
//! rendering (Word for the web, Reading View, 2026-12-24).
//!
//! Arial 10 pt throughout: Liberation Sans has its advances.

use super::settings::{A4_SECT_PR, package_with_settings, tabbed_para, word_settings};

/// The run properties of every page of this file.
const ARIAL_10: &str = "<w:rPr><w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>\
                        <w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>";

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
