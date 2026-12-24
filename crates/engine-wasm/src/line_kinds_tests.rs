//! Issue #1288 — the lines the table of measured fonts does not decide alone:
//! a symbol, a check box, Arabic text in a font nobody has. The numbers are
//! Word's own, read off its PDF (`kinds`, `unknown` and `fonts` of
//! `tools/layout-compare/make_probes.py`).

use super::*;
use format_docx::test_fixtures::docx_with_styles;

/// A run of 24 pt in `font`, for letters of every script.
fn run(font: &str, marks: &str, content: &str) -> String {
    let fonts = format!(
        r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:eastAsia="{font}" w:cs="{font}"/>"#
    );
    let look = format!(r#"{fonts}<w:sz w:val="48"/><w:szCs w:val="48"/>{marks}"#);
    format!("<w:r><w:rPr>{look}</w:rPr>{content}</w:r>")
}

fn text(font: &str, marks: &str, text: &str) -> String {
    run(font, marks, &format!(r#"<w:t xml:space="preserve">{text}</w:t>"#))
}

/// How far the only line of a paragraph of `runs` reaches above and below its
/// baseline, in both directions of the paragraph.
fn room(runs: &str) -> (f32, f32) {
    let of = |direction: &str| {
        let body = format!(r#"<w:p><w:pPr>{direction}</w:pPr>{runs}</w:p>"#);
        let read = format_docx::read_docx(&docx_with_styles(&body, "")).expect("read");
        let mut e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
        e.layout_cfg.as_mut().expect("a config").scale = 1.0;
        let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
        let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.lines.len(), 1);
        let line = &p.lines[0];
        (line.baseline, line.height - line.baseline - line.spare)
    };
    let (ltr, rtl) = (of(""), of("<w:bidi/>"));
    assert!(near(ltr.0, rtl.0) && near(ltr.1, rtl.1), "{ltr:?} {rtl:?}");
    ltr
}

#[track_caller]
fn assert_room(runs: &str, word: (f32, f32)) {
    let got = room(runs);
    let close = |a: f32, b: f32| (a - b).abs() <= 0.25;
    assert!(
        close(got.0, word.0) && close(got.1, word.1),
        "{got:?}, Word {word:?}"
    );
}

/// `<w:sym>` is a letter of the font it names: its line is as high as that
/// font's lines, alone and beside other text. Drawn in it, too, where another
/// stands in for it.
#[test]
fn a_symbol_makes_its_line_as_high_as_its_font() {
    let bullet = |font: &str| {
        run(
            "Courier New",
            "",
            &format!(r#"<w:sym w:font="{font}" w:char="F0B7"/>"#),
        )
    };
    let words = text("Courier New", "", "Hxg");
    assert_room(&words, (20.0, 7.2));
    assert_room(&bullet("Symbol"), (24.13, 5.27));
    assert_room(&(words.clone() + &bullet("Symbol")), (24.13, 7.2));
    assert_room(&bullet("Wingdings"), (21.57, 5.06));
    let arrow = run(
        "Courier New",
        "",
        r#"<w:sym w:font="Times New Roman" w:char="2192"/>"#,
    );
    assert_room(&arrow, (22.41, 5.19));
    /* A font nobody knows: the text's own. */
    assert_room(&bullet("No Such Font"), (20.0, 7.2));
}

/// The box of a content control is a letter of MS Gothic, whose lines Word
/// makes higher than the font asks (its rule for East Asian fonts).
#[test]
fn a_check_box_makes_its_line_as_high_as_in_word() {
    let tick = text("MS Gothic", "", "\u{2610}");
    assert_room(&tick, (24.22, 6.97));
    assert_room(&(tick + &text("Calibri", "", " Yes")), (24.22, 6.97));
}

/// Arabic letters in a font nobody has are Times New Roman's in Word, and so
/// is their line: 1.15 of the size, not the 1.76 of the face the editor would
/// take by itself.
#[test]
fn arabic_in_a_font_nobody_has_is_as_high_as_in_word() {
    let of = |font: &str| text(font, "<w:rtl/>", "\u{646}\u{635}");
    assert_room(&of("Times New Roman"), (22.41, 5.19));
    assert_room(&of("No Such Font"), (22.41, 5.19));
    assert_room(&of("Calibri Light"), (22.85, 6.45));
}
