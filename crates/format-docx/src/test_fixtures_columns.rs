//! Issue #460 — uneven text columns, in Word's own shape (A4, 1-inch
//! margins, 11 pt docDefaults): the source of `tools/roundtrip`'s
//! `uneven_columns.docx`, the engine-wasm column tests and the
//! `uneven-columns.spec.ts` e2e.
//!
//! Page 1 is a left-to-right section of THREE uneven columns with the line
//! between (`w:sep`): 90 pt, 180 pt and 145.3 pt wide, 18 pt apart. Page 2
//! is a right-to-left section (`<w:bidi/>`) of Word's "Right" preset — a
//! 271.3 pt column, 36 pt, a 144 pt column — so its FIRST column is the
//! wide one on the right. Both sections hold enough short-word text to
//! reach every column.

use super::page_decor::package_with_sect_extra;

/// `<w:cols>` of section 1 (page 1): three uneven columns with the line
/// between them. 1800 + 360 + 3600 + 360 + 2906 = 9026 twips, A4's text
/// width at 1-inch margins.
pub const COLUMNS_LTR_COLS: &str = "<w:cols w:num=\"3\" w:sep=\"1\" w:space=\"360\" \
w:equalWidth=\"0\"><w:col w:w=\"1800\" w:space=\"360\"/><w:col w:w=\"3600\" \
w:space=\"360\"/><w:col w:w=\"2906\"/></w:cols>";

/// `<w:cols>` + `<w:bidi/>` of section 2 (page 2): Word's "Right" preset
/// in a right-to-left section. 5426 + 720 + 2880 = 9026 twips.
pub const COLUMNS_RTL_SECT: &str = "<w:cols w:num=\"2\" w:space=\"720\" \
w:equalWidth=\"0\"><w:col w:w=\"5426\" w:space=\"720\"/><w:col w:w=\"2880\"/>\
</w:cols><w:bidi/>";

/// Short words only (at most five letters at 11 pt, under 30 pt), so a
/// full line ends within a word of its column's edge.
const WORDS: [&str; 16] = [
    "lorem", "ipsum", "dolor", "sit", "amet", "nunc", "vitae", "magna", "justo", "felis", "porta",
    "lacus", "orci", "nibh", "quam", "elit",
];

/// `count` words of the cycle starting at word `from`, capitalised first.
fn words(from: usize, count: usize) -> String {
    let mut s = String::new();
    for i in 0..count {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(WORDS[(from + i) % WORDS.len()]);
    }
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => s,
    }
}

/// The six paragraphs of section 1, then the seven of section 2 (each ~520
/// characters; the first of each section opens with a marker word).
pub fn uneven_columns_texts() -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..6 {
        let body = words(i * 7, 90);
        out.push(if i == 0 {
            format!("Leftmost {body}.")
        } else {
            format!("{body}.")
        });
    }
    for i in 0..7 {
        let body = words(i * 5 + 3, 90);
        out.push(if i == 0 {
            format!("Rightmost {body}.")
        } else {
            format!("{body}.")
        });
    }
    out
}

/// Number of paragraphs in section 1 of [`uneven_columns_docx`].
pub const UNEVEN_COLUMNS_SECTION_1: usize = 6;

fn para(text: &str, sect_pr: Option<&str>) -> String {
    let ppr = sect_pr.map_or(String::new(), |s| format!("<w:pPr>{s}</w:pPr>"));
    format!("<w:p>{ppr}<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// Issue #460 — the two-section uneven-columns document (see the module
/// docs).
pub fn uneven_columns_docx() -> Vec<u8> {
    let texts = uneven_columns_texts();
    let section_1 = format!(
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>{COLUMNS_LTR_COLS}</w:sectPr>"
    );
    let body: String = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            para(
                t,
                (i + 1 == UNEVEN_COLUMNS_SECTION_1).then_some(section_1.as_str()),
            )
        })
        .collect();
    package_with_sect_extra(&body, COLUMNS_RTL_SECT)
}
