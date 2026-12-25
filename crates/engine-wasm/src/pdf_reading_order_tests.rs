//! Issue #1321 — the structure tree of a tagged PDF tells every text of a
//! document in the order it is read (`test_support::structure_tree`), whatever
//! makes the text up.

use super::formula_tests::open;
use super::pdf_semantics_tests::{export, semantics_engine};
use super::*;
use format_docx::test_fixtures::formulas as omml;
use format_pdf::test_support::structure_tree;

/// A right-to-left paragraph of a file.
fn rtl(runs: &str) -> String {
    format!("<w:p><w:pPr><w:bidi/></w:pPr>{runs}</w:p>")
}

fn run(format: &str, text: &str) -> String {
    format!("<w:r><w:rPr><w:rtl/>{format}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn told(body: &str) -> Vec<(String, String)> {
    structure_tree(&export(&open(body), format_pdf::PdfProfile::Ua1))
}

fn as_told(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter().map(|&(e, t)| (e.into(), t.into())).collect()
}

/// Bold words, a tab, a break and a symbol stand in one line with the rest.
#[test]
fn a_line_of_many_runs_is_one_text() {
    let line = [
        run("", "هذه "),
        run("<w:b/><w:bCs/>", "كلمة مهمة"),
        run("<w:color w:val=\"FF0000\"/>", " جدا"),
        "<w:r><w:tab/></w:r>".into(),
        run("", "ثم سطر"),
        "<w:r><w:br/></w:r>".into(),
        run("", "جديد 15%"),
        "<w:r><w:sym w:font=\"Symbol\" w:char=\"F0B7\"/></w:r>".into(),
    ];
    assert_eq!(
        told(&rtl(&line.concat())),
        as_told(&[("P", "هذه كلمة مهمة جدا ثم سطر جديد 15%•")])
    );
}

/// The text behind a formula comes behind it, on its own line and on the lines
/// after it, though the line paints it first.
#[test]
fn a_formula_is_told_between_its_words() {
    let behind = "وهذا شرح طويل للمعادلة ".repeat(8);
    let line = run("", "إذا كان ")
        + &omml::inline(&omml::fraction("", &omml::run("a"), &omml::run("b")))
        + &run("", &format!(" {}", behind.trim_end()));
    let body = rtl(&line);
    let e = open(&body);
    let pages = e.build_pages(1.0, false, None).expect("lays out").0;
    let lines = pages[0].blocks[0].as_paragraph().unwrap().lines.len();
    assert!(lines > 1, "precondition: {lines} lines");
    assert_eq!(
        told(&body),
        as_told(&[
            ("P/Span", "إذا كان "),
            ("P/Formula", "a/b"),
            ("P/Span", &format!(" {}", behind.trim_end())),
        ])
    );
}

/// Every text of the sample documents is told, letters stretched to fill a
/// line, a table from the right, a text box and notes among them.
#[test]
fn the_sample_documents_are_told_whole() {
    let samples =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/tier-a");
    let squeezed = |s: &str| -> String {
        let seen = |c: &char| !c.is_whitespace() && !c.is_control();
        s.chars().filter(seen).collect()
    };
    let mut arabic = 0;
    for entry in std::fs::read_dir(samples).expect("the samples") {
        let path = entry.expect("a sample").path();
        if path.extension().is_none_or(|x| x != "docx") {
            continue;
        }
        let mut e = semantics_engine();
        let bytes = std::fs::read(&path).expect("reads");
        let evt = e.load_docx_bytes(&bytes, "LoadDocx", None);
        assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
        let tree = structure_tree(&export(&e, format_pdf::PdfProfile::Ua1));
        let all: String = tree.iter().map(|(_, text)| squeezed(text)).collect();
        let mut texts: Vec<String> = Vec::new();
        for b in e.undo.current().blocks.iter() {
            engine::for_each_paragraph_nested([b], &mut |_, p| texts.push(squeezed(&p.text)));
        }
        /* A picture or the number of a note stands at a place of its own. */
        for text in texts.iter().flat_map(|t| t.split('\u{FFFC}')) {
            arabic += usize::from(text.contains('ا'));
            assert!(all.contains(text), "{path:?}: «{text}» in «{all}»");
        }
    }
    assert!(arabic > 2, "precondition: Arabic among them: {arabic}");
}
