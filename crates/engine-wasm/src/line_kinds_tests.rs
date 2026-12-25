//! Issue #1288 — the lines the table of measured fonts does not decide alone:
//! a symbol, a check box, raised letters, a line without text, text in a font
//! nobody has. The numbers are Word's own, read off its PDF (`kinds`,
//! `unknown`, `raised` and `fonts` of `tools/layout-compare/make_probes.py`).

use super::*;
use format_docx::test_fixtures::{
    document_xml_with_body, docx_with_styles, list_document, package_with_document_xml,
};

/// A run of 24 pt in `font`, for letters of every script.
fn run(font: &str, marks: &str, content: &str) -> String {
    sized(24, font, marks, content)
}

fn sized(points: u32, font: &str, marks: &str, content: &str) -> String {
    let fonts = format!(
        r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:eastAsia="{font}" w:cs="{font}"/>"#
    );
    let size = points * 2;
    let look = format!(r#"{fonts}<w:sz w:val="{size}"/><w:szCs w:val="{size}"/>{marks}"#);
    format!("<w:r><w:rPr>{look}</w:rPr>{content}</w:r>")
}

fn text(font: &str, marks: &str, text: &str) -> String {
    run(
        font,
        marks,
        &format!(r#"<w:t xml:space="preserve">{text}</w:t>"#),
    )
}

/// The lines of the first paragraph of `docx`.
fn first_lines(docx: &[u8]) -> Vec<LineBox> {
    let read = format_docx::read_docx(docx).expect("read");
    let mut e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
    e.take_document_fonts();
    e.layout_cfg.as_mut().expect("a config").scale = 1.0;
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let p = pages[0].blocks[0].as_paragraph().expect("a paragraph");
    p.lines.clone()
}

/// The lines of a paragraph of `runs` with the properties `ppr`.
fn lines_of(ppr: &str, runs: &str) -> Vec<LineBox> {
    let body = format!(r#"<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>"#);
    first_lines(&docx_with_styles(&body, ""))
}

/// The only line of such a paragraph.
fn line(ppr: &str, runs: &str) -> LineBox {
    let lines = lines_of(ppr, runs);
    assert_eq!(lines.len(), 1);
    lines[0].clone()
}

/// How far that line reaches above and below its baseline, in both directions
/// of the paragraph.
fn room(runs: &str) -> (f32, f32) {
    let of = |direction: &str| {
        let line = line(direction, runs);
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
    /* In a font nobody has: Cambria's, as for text in it. */
    assert_room(&bullet("No Such Font"), (22.8, 5.33));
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

/// The number of an Arabic list item in such a font stands in the font of its
/// Latin text, Cambria: its ascent counts, its descent does not (issue #886).
#[test]
fn a_number_in_a_font_nobody_has_is_as_high_as_in_cambria() {
    let numbering = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#;
    let step = |list: &str| {
        let words = text("No Such Font", "<w:rtl/>", "\u{646}\u{635}");
        let mark = words.split("<w:t").next().unwrap_or_default();
        let mark = mark.trim_start_matches("<w:r>");
        let spacing = r#"<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/>"#;
        let item = format!("<w:p><w:pPr>{list}<w:bidi/>{spacing}{mark}</w:pPr>{words}</w:p>");
        lines(&open(&list_document(&item.repeat(2), numbering)))[1].0
    };
    let plain = step("");
    assert!((plain - 27.6).abs() <= 0.05, "{plain}");
    let numbered = step(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#);
    assert!((numbered - 22.8 - 5.19).abs() <= 0.15, "{numbered}");
}

/// Letters that say another size than the text they belong to have the room
/// of that text: raised ones, also alone in a line, and small capitals.
#[test]
fn small_letters_have_the_room_of_their_text() {
    let raised = r#"<w:vertAlign w:val="superscript"/>"#;
    let arial = (22.5, 5.08);
    assert_room(&text("Arial", raised, "2"), arial);
    assert_room(&text("Arial", "<w:smallCaps/>", "small letters"), arial);
    let beside = text("Arial", "", "Hxg") + &text("Verdana", raised, "2");
    assert_room(&beside, (24.12, 5.08));
}

/// A sign the text's font does not have is Segoe UI Symbol's in Word, and the
/// line has the room of both fonts (`kinds-more`); a drawn box, an arrow or a
/// formula sign comes from a font no higher than the text's.
#[test]
fn a_sign_from_another_font_brings_its_room() {
    let line = |sign: &str| text("Calibri", "", &format!("Hxg {sign}"));
    for sign in [
        "\u{2610}",
        "\u{2714}",
        "\u{2605}",
        "\u{2709}",
        "\u{27A2}",
        "\u{1F600}",
    ] {
        assert_room(&line(sign), (25.9, 6.45));
    }
    for sign in ["\u{25CF}", "\u{25A0}", "\u{25C6}", "\u{2192}", "\u{21D2}"] {
        assert_room(&line(sign), (22.85, 6.45));
    }
    let arabic = |sign: &str| {
        let words = format!("\u{646}\u{635} {sign}");
        text("Traditional Arabic", "<w:rtl/>", &words)
    };
    assert_room(&arabic("\u{2713}"), (25.9, 12.0));
    assert_room(&arabic("\u{25CF}"), (23.86, 12.0));
}

/// Digits in a run marked right-to-left are drawn in the font of its Latin
/// text, and so is the room they take when nothing else is in the line.
#[test]
fn digits_of_marked_text_have_the_room_of_the_latin_font() {
    let run = |content: &str| {
        let fonts = r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Traditional Arabic"/>"#;
        let look = format!(r#"{fonts}<w:sz w:val="48"/><w:szCs w:val="48"/><w:rtl/>"#);
        format!("<w:r><w:rPr>{look}</w:rPr><w:t>{content}</w:t></w:r>")
    };
    assert_room(&run("2026"), (22.5, 5.08));
    assert_room(&run("12:30"), (22.5, 5.08));
    assert_room(&run("50%"), (23.86, 12.0));
    assert_room(&run("Hxg"), (23.86, 12.0));
}

/// Text moved off the baseline takes its room along: nothing below it is left
/// where it stood.
#[test]
fn moved_text_takes_its_room_along() {
    let up = r#"<w:position w:val="12"/>"#;
    let down = r#"<w:position w:val="-12"/>"#;
    assert_room(&text("Arial", up, "Hxg"), (28.5, 0.0));
    let beside = |marks: &str| text("Arial", "", "Hxg") + &text("Arial", marks, "Hxg");
    assert_room(&beside(up), (28.5, 5.08));
    assert_room(&beside(down), (22.5, 11.08));
}

/// A line without text is as high as the sign that ends it: the break of 8 pt
/// between words of 24, the paragraph mark behind blanks of 24.
#[test]
fn a_line_without_text_is_as_high_as_the_sign_that_ends_it() {
    let words = text("Arial", "", "Hxg");
    let gap = sized(8, "Arial", "", "<w:br/>").repeat(2);
    let heights = |lines: Vec<LineBox>| -> Vec<f32> {
        let tenths = lines.iter().map(|l| (l.height * 10.0).round() / 10.0);
        tenths.collect()
    };
    let lines = lines_of("", &(words.clone() + &gap + &words));
    assert_eq!(heights(lines), [27.6, 9.2, 27.6]);
    let small = sized(8, "Arial", "", "");
    let mark = small.trim_start_matches("<w:r>").trim_end_matches("</w:r>");
    let blanks = text("Arial", "", "   ");
    assert_eq!(heights(lines_of(mark, &blanks)), [9.2]);
    assert_eq!(
        heights(lines_of(&format!("<w:bidi/>{mark}"), &blanks)),
        [9.2]
    );
}

/// What the document's font table says of a font nobody has decides whose
/// lines its text gets (`unknown`): 24 pt Latin and Arabic text.
#[test]
fn a_font_nobody_has_gets_the_lines_word_gives_it() {
    let (cambria, calibri) = ((22.8, 5.33), (22.75, 6.5));
    let (arial, times) = ((22.5, 5.08), (22.41, 5.19));
    for (says, latin, arabic) in [
        ("", cambria, times),
        (r#"<w:family w:val="roman"/>"#, cambria, times),
        (r#"<w:family w:val="swiss"/>"#, calibri, calibri),
        (r#"<w:altName w:val="Verdana"/>"#, (24.12, 5.04), arial),
        (
            r#"<w:charset w:val="B2"/><w:family w:val="auto"/>"#,
            arial,
            arial,
        ),
    ] {
        let row = match says {
            "" => String::new(),
            _ => format!(r#"<w:font w:name="House Font">{says}</w:font>"#),
        };
        let table = format!(
            r#"<w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{row}</w:fonts>"#
        );
        for (marks, words, word) in [("", "Hxg", latin), ("<w:rtl/>", "\u{646}\u{635}", arabic)] {
            let body = format!("<w:p>{}</w:p>", text("House Font", marks, words));
            let docx = package_with_document_xml(
                &document_xml_with_body(&body),
                &[("word/fontTable.xml", table.as_bytes())],
            );
            let line = &first_lines(&docx)[0];
            let got = (line.baseline, line.height - line.baseline - line.spare);
            let near = (got.0 - word.0).abs() <= 0.25 && (got.1 - word.1).abs() <= 0.25;
            assert!(near, "{says:?} {words}: {got:?}, Word {word:?}");
        }
    }
}

/// The bold file of Traditional Arabic has lines of its own, 2095 and 1044 of
/// 2048: a heading of 32 pt reaches 32.75 and 16.25 in Word. Those of the other
/// fonts are as high as the regular ones.
#[test]
fn bold_text_has_the_lines_of_the_bold_file() {
    let of = |font: &str, marks: &str, words: &str| {
        room(&sized(32, font, marks, &format!("<w:t>{words}</w:t>")))
    };
    let (letters, arabic) = ("Hxg", "\u{646}\u{635}");
    for (marks, words) in [("<w:b/>", letters), ("<w:bCs/><w:rtl/>", arabic)] {
        let got = of("Traditional Arabic", marks, words);
        assert!(near(got.0, 32.73) && near(got.1, 16.31), "{words}: {got:?}");
    }
    for font in ["Sakkal Majalla", "Cambria", "Georgia", "Verdana", "Arial"] {
        for (bold, regular, words) in [
            ("<w:b/>", "", letters),
            ("<w:bCs/><w:rtl/>", "<w:rtl/>", arabic),
        ] {
            let (bold, regular) = (of(font, bold, words), of(font, regular, words));
            let same = near(bold.0, regular.0) && near(bold.1, regular.1);
            assert!(same, "{font} {words}: {bold:?} {regular:?}");
        }
    }
}

/// The letters of a font whose own are another size, or stand elsewhere, than
/// most fonts' (`raised-more`, 24 pt): their size, how far up and down.
#[test]
fn a_font_with_script_letters_of_its_own_has_them() {
    for (font, size, up, down) in [
        ("Aptos", 14.5, 8.5, 2.0),
        ("Palatino Linotype", 14.5, 6.5, 0.0),
        ("Dubai", 14.5, 8.5, 2.0),
        ("MS Gothic", 14.5, 9.5, 3.0),
        ("Garamond", 14.5, 8.5, 2.5),
        ("Century Gothic", 15.5, 6.0, 1.5),
        ("Courier New", 15.5, 7.0, 2.0),
        ("Segoe UI", 15.5, 9.0, 2.5),
    ] {
        assert_script_letters(font, 24, size, (up, down));
    }
}

/// Raised and lowered letters beside text of `points` in `font`: their size
/// and how far they stand off the baseline, where Word's numbers have a grid of
/// half a point. The line stays as high as without them.
#[track_caller]
fn assert_script_letters(font: &str, points: u32, size: f32, word: (f32, f32)) {
    let letter = |marks: &str| sized(points, font, marks, "<w:t>H</w:t>");
    let raised = letter(r#"<w:vertAlign w:val="superscript"/>"#);
    let lowered = letter(r#"<w:vertAlign w:val="subscript"/>"#);
    let plain = letter("");
    let line = line("", &(plain.clone() + &raised + &plain + &lowered));
    let looks = line.runs.iter().map(|r| r.attrs);
    let looks: Vec<(f32, f32)> = looks.map(|a| (a.px_size, a.baseline_shift_px)).collect();
    let [_, (raised_size, up), _, (lowered_size, down)] = looks[..] else {
        panic!("{font} {points}: {looks:?}");
    };
    assert_eq!((raised_size, lowered_size), (size, size), "{font} {points}");
    let near = (up - word.0).abs() <= 0.6 && (-down - word.1).abs() <= 0.6;
    assert!(near, "{font} {points}: up {up}, down {down}, Word {word:?}");
    let all = plain.clone() + &raised + &lowered;
    assert_eq!(room(&all), room(&plain), "{font}");
}

/// Raised and lowered letters of 12, 24 and 48 pt text in six fonts
/// (`raised`).
#[test]
fn raised_and_lowered_letters_stand_as_in_word() {
    for (font, word) in [
        ("Arial", [(4.5, 0.5), (8.5, 2.0), (16.5, 3.5)]),
        ("Times New Roman", [(4.5, 1.0), (8.5, 2.0), (17.5, 3.5)]),
        ("Calibri", [(4.0, 1.0), (8.0, 2.0), (16.5, 4.5)]),
        ("Verdana", [(4.5, 1.0), (8.5, 2.0), (17.0, 3.5)]),
        ("Cambria", [(3.0, 1.0), (6.0, 2.0), (12.0, 3.5)]),
        ("Georgia", [(3.0, 1.0), (6.5, 2.0), (12.5, 3.5)]),
    ] {
        for ((points, size), place) in [(12, 8.0), (24, 15.5), (48, 31.0)].into_iter().zip(word) {
            assert_script_letters(font, points, size, place);
        }
    }
}

/// The large and the small letters of raised small capitals stand on one line,
/// as far up as raised letters without small capitals (`kinds-more`).
#[test]
fn raised_small_capitals_stand_on_one_line() {
    let raised = r#"<w:vertAlign w:val="superscript"/>"#;
    let small = format!("<w:smallCaps/>{raised}");
    for font in ["Calibri", "Arial"] {
        let shifts = |marks: &str| {
            let runs = line("", &text(font, marks, "Hxg")).runs;
            let shift = |run: &layout::VisualRun| run.attrs.baseline_shift_px;
            runs.iter().map(shift).collect::<Vec<_>>()
        };
        let [plain] = shifts(raised)[..] else {
            panic!("one run");
        };
        assert_eq!(shifts(&small), [plain, plain], "{font}");
    }
}
