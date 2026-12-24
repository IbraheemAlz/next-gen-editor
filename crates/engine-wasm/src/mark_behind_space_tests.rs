//! Issue #1311 — a mark behind a space goes to the next line alone: typed key
//! by key into a narrow cell, and in a column that gives its longest word room.

use super::nav_cursor_tests::{apply, engine_with};
use super::*;
use format_docx::test_fixtures::settings_docx;

const ARABIC: &str = "\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}";
const NBSP: char = '\u{a0}';

/// A table of one cell without margins, `twips` wide, with `text` in it.
fn cell(text: &str, twips: u32, fixed: bool, rtl: bool) -> Engine {
    let layout = if fixed { "fixed" } else { "autofit" };
    let (visual, bidi) = match rtl {
        true => ("<w:bidiVisual/>", "<w:pPr><w:bidi/></w:pPr>"),
        false => ("", ""),
    };
    let body = format!(
        "<w:tbl><w:tblPr>{visual}<w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblLayout w:type=\"{layout}\"/>\
         <w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/>\
         </w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w=\"{twips}\"/></w:tblGrid><w:tr><w:tc>\
         <w:tcPr><w:tcW w:w=\"{twips}\" w:type=\"dxa\"/></w:tcPr><w:p>{bidi}<w:r>\
         <w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
    );
    let bytes = settings_docx(&body, "<w:sectPr/>", "", "");
    engine_with(format_docx::read_docx(&bytes).expect("a document").document)
}

/// How wide the cell is, and the text of its lines.
fn shown(e: &Engine) -> (f32, Vec<String>) {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let table = pages[0].blocks[0].as_table().expect("the table");
    let cell = &table.rows[0].cells[0];
    let doc = e.undo.current();
    let text = &doc.blocks[0].as_table().expect("a table").rows[0].cells[0].blocks[0];
    let text = &text.as_paragraph().expect("text").text;
    let lines = &cell.content[0].as_paragraph().expect("text").lines;
    let ends = lines.iter().skip(1).map(|l| l.source_start as usize);
    let starts = lines.iter().map(|l| l.source_start as usize);
    let ends = ends.chain([text.len()]);
    let lines = starts
        .zip(ends)
        .map(|(from, to)| text[from..to].to_string());
    (cell.size.width, lines.collect())
}

#[test]
fn a_column_is_as_wide_as_the_word_not_as_the_word_and_its_mark() {
    for word in ["word", ARABIC] {
        let width = |text: String| shown(&cell(&text, 60, false, false)).0;
        let alone = width(word.to_string());
        for mark in ["!", ".", "\u{61b}", ")", "/", "\u{bb}"] {
            let near = |got: f32, what: &str| {
                assert!(
                    (got - alone).abs() < 0.05,
                    "{word} {what}{mark}: {got}, {alone}"
                );
            };
            near(width(format!("{word} {mark}")), "a space, ");
            let held = width(format!("{word}{NBSP}{mark}"));
            assert!(
                held > alone + 1.0,
                "{word}, a no-break space, {mark}: {held}"
            );
        }
    }
}

/// `العالم ؛.` in a cell as wide as the word: the two marks stand side by side
/// on the second line, after every key.
#[test]
fn typed_into_a_narrow_cell_the_marks_stay_together() {
    for rtl in [false, true] {
        let (width, _) = shown(&cell(ARABIC, 60, false, rtl));
        let mut e = cell("", (width * 20.0).ceil() as u32 + 10, true, rtl);
        let at = BridgeLogicalPos {
            path: BridgeBlockPath {
                steps: vec![
                    bridge::PathStep::Block { idx: 0 },
                    bridge::PathStep::Cell { row: 0, col: 0 },
                    bridge::PathStep::Block { idx: 0 },
                ],
            },
            offset: 0,
        };
        let (start, end, caret) = (at.clone(), at.clone(), at);
        let range = BridgeLogicalRange { start, end };
        apply(&mut e, Command::SetSelection { range, caret });
        let key = |e: &mut Engine, c: char| {
            let (at, text) = (None, c.to_string());
            apply(e, Command::InsertText { at, text });
        };
        let mut typed = String::new();
        for c in format!("{ARABIC} \u{61b}.").chars() {
            typed.push(c);
            key(&mut e, c);
            let lines: Vec<&str> = typed.split_inclusive(' ').collect();
            assert_eq!(shown(&e).1, lines, "rtl {rtl}");
        }
        /* The next word has no room beside them either. */
        for c in format!(" {ARABIC}").chars() {
            key(&mut e, c);
        }
        let lines = [
            format!("{ARABIC} "),
            "\u{61b}. ".to_string(),
            ARABIC.to_string(),
        ];
        assert_eq!(shown(&e).1, lines, "rtl {rtl}");
    }
}
