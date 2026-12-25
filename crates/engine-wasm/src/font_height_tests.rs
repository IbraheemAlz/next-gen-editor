//! Issue #1288 — a line is as high as in the font the document names, also
//! where nobody here stands in for that font. The numbers are Word's own: read
//! off its PDF (`fonts` and `report` of `tools/layout-compare`).

use super::*;
use format_docx::test_fixtures::{docx_with_styles, list_document, web_numbering_xml};

/// Baseline to baseline of two lines of 24 pt, and of the empty paragraph
/// behind them, whose mark is in the same font.
fn steps(e: &Engine) -> (f32, f32) {
    let at = lines(e);
    (at[1].0, at[2].0)
}

fn in_font(fonts: &str, text: &str, marks: &str) -> Vec<u8> {
    let look = format!(r#"<w:rFonts {fonts}/><w:sz w:val="48"/><w:szCs w:val="48"/>{marks}"#);
    let line = format!(r#"<w:p><w:r><w:rPr>{look}</w:rPr><w:t>{text}</w:t></w:r></w:p>"#);
    let empty = format!(r#"<w:p><w:pPr><w:rPr>{look}</w:rPr></w:pPr></w:p>"#);
    docx_with_styles(&(line.repeat(2) + &empty), "")
}

/// Two lines of 24 pt in one paragraph; Word's places have a grid of 0.25 pt.
#[test]
fn a_line_in_a_font_nobody_replaces_is_as_high_as_in_word() {
    for (family, word) in [
        ("Aptos", 29.5),
        ("Aptos Display", 29.25),
        ("Verdana", 29.25),
        ("Tahoma", 29.0),
        ("Trebuchet MS", 28.0),
        ("Garamond", 27.0),
        ("Palatino Linotype", 32.25),
        ("Book Antiqua", 29.75),
        ("Century Gothic", 29.5),
        ("Consolas", 28.25),
        ("Cambria", 28.0),
    ] {
        let fonts = format!(r#"w:ascii="{family}" w:hAnsi="{family}""#);
        let (text, mark) = steps(&open(&in_font(&fonts, "one", "")));
        assert!((text - word).abs() <= 0.25, "{family}: {text}");
        assert!(near(text, mark), "{family}: {text}, empty {mark}");
    }
    /* One nobody has either is Cambria there. */
    let unknown = r#"w:ascii="No Such Font" w:hAnsi="No Such Font""#;
    let (text, _) = steps(&open(&in_font(unknown, "one", "")));
    assert!((text - 28.14).abs() <= 0.05, "{text}");
}

/// Arabic letters in a font that has none are another font's, in Word too:
/// Arial's in Verdana, Times New Roman's in Garamond, Courier New's in
/// Consolas. An Arabic font keeps its own lines.
#[test]
fn arabic_in_a_latin_font_is_as_high_as_the_font_word_takes() {
    for (family, em) in [
        ("Verdana", 1.1499),
        ("Garamond", 1.1499),
        ("Consolas", 1.1328),
        ("Arabic Typesetting", 1.1396),
        ("Dubai", 1.688),
    ] {
        let fonts = format!(r#"w:cs="{family}""#);
        let docx = in_font(&fonts, "\u{628}", "<w:rtl/>");
        let read = format_docx::read_docx(&docx).expect("read");
        let e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
        let (text, mark) = steps(&e);
        assert!(near(text, 24.0 * em), "{family}: {text}, {}", 24.0 * em);
        assert!(near(text, mark), "{family}: {text}, empty {mark}");
    }
}

/// Word's bullet is a letter of the font Symbol, which is higher than the
/// text's: two items of one line, 11 pt, spacing 1.08, stand 15.0 pt apart in
/// Word (14.5 without the bullet). The same in a right-to-left list.
#[test]
fn a_line_behind_words_bullet_is_as_high_as_in_word() {
    let look =
        r#"<w:rPr><w:rFonts w:ascii="Candara" w:hAnsi="Candara"/><w:sz w:val="22"/></w:rPr>"#;
    let item = |of: &str| {
        format!(
            r#"<w:p><w:pPr>{of}<w:spacing w:before="0" w:after="0" w:line="259" w:lineRule="auto"/>{look}</w:pPr><w:r>{look}<w:t>one</w:t></w:r></w:p>"#
        )
    };
    let list = r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>"#;
    let right_to_left = format!("{list}<w:bidi/>");
    let step = |of: &str| {
        let docx = list_document(&item(of).repeat(2), &web_numbering_xml());
        lines(&open(&docx))[1].0
    };
    let (plain, bullet) = (step(""), step(list));
    assert!((plain - 14.5).abs() < 0.05, "{plain}");
    assert!((bullet - 15.0).abs() <= 0.125, "{bullet}");
    assert!(near(step(&right_to_left), bullet), "{bullet}");
}
