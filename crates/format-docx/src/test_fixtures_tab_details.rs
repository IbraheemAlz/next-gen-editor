//! Issue #884 — the details of tab stops Word was measured at, one page per
//! group: what a tab takes along to the next line, and where a word longer
//! than a line is cut behind it ([`word_tab_wraps_docx`]). The engine tests
//! (`tab_detail_tests`) carry the positions read off Word's print rendering
//! of the same page (Word for the web, Reading View, 2026-12-24).
//!
//! Arial 10 pt throughout: Liberation Sans has its advances.

use super::settings::{package_with_settings, tabbed_para, word_settings};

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
