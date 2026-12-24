//! Issue #1027 — the size and colour of a formula: what its parts agree on is
//! what the span over it says, and what the span says is written into them.

use super::tests::document_xml_of;
use super::*;
use crate::opc::archive::read_docx;
use crate::test_fixtures::formulas::{docx_with_formulas, inline};
use engine::{BlockPath, ClearScope, LogicalPos, RangeTarget, ThemeColorRef};

const FONT: &str = "<w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/>";
const RED: [u8; 4] = [255, 0, 0, 255];

/// `a` over `b` and a letter, as Word writes them: `look` in the formatting of
/// each run and of the fraction's bar.
fn fraction([a, b, bar, letter]: [&str; 4]) -> String {
    let rpr = |look: &str| format!("<w:rPr>{FONT}<w:i/>{look}</w:rPr>");
    let run = |look: &str, t: &str| format!("<m:r>{}<m:t>{t}</m:t></m:r>", rpr(look));
    inline(&format!(
        "<m:f><m:fPr><m:ctrlPr>{}</m:ctrlPr></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>{}",
        rpr(bar),
        run(a, "a"),
        run(b, "b"),
        run(letter, "c"),
    ))
}

/// "a ", the formula, " b".
fn page(formula: &str) -> Vec<u8> {
    let text = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    docx_with_formulas(&format!("<w:p>{}{formula}{}</w:p>", text("a "), text(" b")))
}

fn over_formula(doc: &DocumentTree) -> SpanStyle {
    doc.nth_paragraph(0).expect("paragraph").style_at(2)
}

fn sized(size: f32) -> SpanStyle {
    SpanStyle {
        font_size: Some(size),
        ..SpanStyle::default()
    }
    .with_cs_twins()
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    document_xml_of(&write_docx(archive, doc).expect("write"))
}

const S20: &str = "<w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/>";
const S16: &str = "<w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/>";
/// The size of the text around the formulas.
const S14: &str = "<w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/>";
const IN_RED: &str = "<w:color w:val=\"FF0000\"/>";

#[test]
fn what_all_of_a_formula_says_is_the_formatting_of_its_character() {
    let both = format!("{IN_RED}{S20}");
    let cases = [
        ([""; 4], SpanStyle::default()),
        ([S20; 4], sized(20.0)),
        (
            [&both; 4],
            SpanStyle {
                color: Some(RED),
                ..sized(20.0)
            },
        ),
        /* One part has its own: nothing holds for all of it. */
        ([S20, S14, S20, S20], SpanStyle::default()),
        ([S20, S20, "", S20], SpanStyle::default()),
        ([&both, S20, S20, S20], sized(20.0)),
    ];
    for (looks, says) in cases {
        let formula = fraction(looks);
        let source = page(&formula);
        let archive = read_docx(&source).expect("read");
        assert_eq!(over_formula(&archive.document), says, "{looks:?}");
        /* Neither a save nor an edit beside it touches a byte of it. */
        assert_eq!(saved(&archive, &archive.document), document_xml_of(&source));
        let typed = archive.document.insert_text(at(1), "X");
        let typed = saved(&archive, &typed);
        assert_eq!(
            typed,
            document_xml_of(&source).replace(">a <", ">aX <"),
            "{looks:?}"
        );
    }
}

/// A size or a colour set over the text is written into every part, in its
/// place; nothing else changes, and a reopened file has it.
#[test]
fn a_size_and_a_colour_go_into_every_part() {
    let theme = ThemeColorRef {
        color: "accent1".into(),
        tint: None,
        shade: None,
    };
    let in_theme = SpanStyle {
        color: Some([0x44, 0x72, 0xC4, 255]),
        color_theme: Some(Box::new(theme)),
        ..SpanStyle::default()
    };
    let accent = "<w:color w:val=\"4472C4\" w:themeColor=\"accent1\"/>";
    let red_16 = format!("{IN_RED}{S16}");
    let accent_20 = format!("{accent}{S20}");
    let cases = [
        ([""; 4], sized(16.0), [S16; 4]),
        /* Back to the size of the text: every part has to say it. */
        ([S20; 4], sized(14.0), [S14; 4]),
        ([S20, "", S14, S20], sized(14.0), [S14; 4]),
        /* The colours of the parts stay when only the size is set. */
        ([IN_RED, "", "", ""], sized(16.0), [&red_16, S16, S16, S16]),
        ([S20; 4], in_theme, [&accent_20; 4]),
    ];
    for (from, look, to) in cases {
        let archive = read_docx(&page(&fraction(from))).expect("read");
        let doc = archive.document.apply_style(at(2), at(5), look.clone());
        let xml = saved(&archive, &doc);
        assert!(xml.contains(&fraction(to)), "{from:?}: {xml}");
        let package = write_docx(&archive, &doc).expect("write");
        let again = read_docx(&package).expect("reread");
        let over = over_formula(&again.document);
        assert_eq!(over.half_points(), look.half_points().or(Some(40)));
        /* And it is at rest there. */
        let typed = again.document.insert_text(at(1), "X");
        let once_more = saved(&again, &typed);
        assert!(once_more.contains(&fraction(to)), "{once_more}");
    }
    /* Of a formula that says none it is nothing to say (issue #1199). */
    let source = page(&fraction([""; 4]));
    let archive = read_docx(&source).expect("read");
    let doc = archive.document.apply_style(at(2), at(5), sized(14.0));
    assert_eq!(saved(&archive, &doc), document_xml_of(&source));
}

/// Clear Formatting takes the sizes and colours of the parts too.
#[test]
fn clearing_reaches_into_a_formula() {
    let both = format!("{IN_RED}{S20}");
    let whole = RangeTarget {
        path: BlockPath::top(0),
        lo: 0,
        hi: 7,
        mark: false,
    };
    for looks in [[S20; 4], [&both, "", S14, S20]] {
        let archive = read_docx(&page(&fraction(looks))).expect("read");
        let doc = archive
            .document
            .try_clear_formatting(std::slice::from_ref(&whole), ClearScope::Character, None)
            .expect("there is something to clear");
        let xml = saved(&archive, &doc);
        assert!(xml.contains(&fraction([""; 4])), "{xml}");
        /* Once: then there is nothing left to clear. */
        let again =
            doc.try_clear_formatting(std::slice::from_ref(&whole), ClearScope::Character, None);
        assert!(again.is_none());
    }
}
