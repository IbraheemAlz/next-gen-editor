//! Issues #1241 / #912 / #1271 / #108 — the lines of a paragraph end at the
//! words Word ends them at: whole paragraphs, beside the line ends of Word's own
//! PDF of them. Excerpts of the probes `justify`, `justify-14`, `justify-more`,
//! `justify-strokes` and `arabic-lines` of `tools/layout-compare`, made by its
//! `make_fixture.py`.

use super::*;

/// For each paragraph of `docx` that has text, in the order of the file: how
/// many characters that are no white space stand in front of each line's end.
fn line_ends(docx: &[u8]) -> Vec<Vec<usize>> {
    let read = format_docx::read_docx(docx).expect("read");
    let mut e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
    e.document_geometry().expect("layout"); // the first pages
    e.do_expand_layout(1.0e6);
    let doc = e.undo.current();
    let mut last = None;
    let mut out: Vec<Vec<usize>> = Vec::new();
    for line in e.document_geometry().expect("layout") {
        let Some(end) = line.runs.iter().map(|r| r.src_end).max() else {
            continue;
        };
        let start = BridgeLogicalPos {
            path: line.path,
            offset: 0,
        };
        let path = to_engine_pos(start).path;
        let text = &doc.paragraph_at_path(&path).expect("a paragraph").text;
        let ink = text[..end as usize].chars().filter(|c| !c.is_whitespace());
        if last.as_ref() != Some(&path) {
            out.push(Vec::new());
            last = Some(path);
        }
        out.last_mut().expect("a paragraph").push(ink.count());
    }
    out
}

/// Times New Roman, Arial and Calibri in columns of many widths, as a document
/// of Word 2013 and of Word 2010; and the line beside a tab, in front of
/// Shift+Enter, with hyphens in its words, two spaces, no-break spaces, two
/// sizes, letters set apart, and in cells. Then the three Kashida values, whose
/// lines wrap when their words fill 100, 90 and 80 % of them; and Arabic text
/// with numbers and Latin words in it, justified and not, in Amiri, which the
/// document Word printed had in it.
///
/// The first three probes as a whole, cut into documents of a few pages, had
/// not one of their 3,334 line ends elsewhere than Word (24 December 2026).
#[test]
fn justified_lines_end_at_the_words_of_words_page() {
    for (name, lines) in [
        ("word_line_ends", 177),
        ("word_line_ends_mode_14", 94),
        ("word_line_ends_more", 130),
        ("word_line_ends_kashida", 26),
        ("word_line_ends_arabic", 132),
    ] {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let file =
            |ending: &str| std::fs::read(format!("{folder}/{name}.{ending}")).expect("a file");
        let ours = line_ends(&file("docx"));
        let word = String::from_utf8(file("txt")).expect("text");
        let number = |n: &str| n.parse().expect("a number");
        let word: Vec<Vec<usize>> = word
            .lines()
            .map(|line| line.split(' ').map(number).collect())
            .collect();
        assert_eq!(ours.len(), word.len(), "{name}: paragraphs");
        for (n, (ours, word)) in ours.iter().zip(&word).enumerate() {
            assert_eq!(ours, word, "{name}, paragraph {n}");
        }
        let wrapped: usize = word.iter().map(|ends| ends.len() - 1).sum();
        assert_eq!(wrapped, lines, "{name}");
    }
}
