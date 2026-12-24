//! Issues #1241 / #912 — the lines of justified text end at the words Word ends
//! them at: whole paragraphs, beside the line ends of Word's own PDF of them.
//! Excerpts of the probes `justify`, `justify-14` and `justify-more` of
//! `tools/layout-compare`, made by its `make_fixture.py`.

use super::*;

/// For each paragraph of `docx` that has text, in the order of the file: how
/// many characters that are no white space stand in front of each line's end.
fn line_ends(docx: &[u8]) -> Vec<Vec<usize>> {
    let read = format_docx::read_docx(docx).expect("read");
    let e = crate::font_substitution_tests::engine_with_editor_faces(read.document);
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

/// The lines of `<name>.docx` in `folder` that end elsewhere than those of
/// Word's page (`<name>.txt`), said in words, and how many lines wrap.
fn beside_word(folder: &str, name: &str) -> (Vec<String>, usize) {
    let file = |ending: &str| std::fs::read(format!("{folder}/{name}.{ending}")).expect("a file");
    let ours = line_ends(&file("docx"));
    let word = String::from_utf8(file("txt")).expect("text");
    let number = |n: &str| n.parse().expect("a number");
    let word: Vec<Vec<usize>> = word
        .lines()
        .map(|line| line.split(' ').map(number).collect())
        .collect();
    assert_eq!(ours.len(), word.len(), "{name}: paragraphs");
    let wrapped = word.iter().map(|ends| ends.len() - 1).sum();
    let pairs = ours.iter().zip(&word).enumerate();
    let other = pairs.filter(|(_, (ours, word))| ours != word);
    let said = other.map(|(n, (ours, word))| format!("{name}, {n}: {ours:?}, in Word {word:?}"));
    (said.collect(), wrapped)
}

/// Times New Roman, Arial and Calibri in columns of many widths, as a document
/// of Word 2013 and of Word 2010; and the line beside a tab, in front of
/// Shift+Enter, with hyphens in its words, two spaces, no-break spaces, two
/// sizes, letters set apart, and in cells.
#[test]
fn justified_lines_end_at_the_words_of_words_page() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    for (name, lines) in [
        ("word_line_ends", 177),
        ("word_line_ends_mode_14", 94),
        ("word_line_ends_more", 130),
    ] {
        let (other, wrapped) = beside_word(folder, name);
        assert_eq!(other, Vec::<String>::new());
        assert_eq!(wrapped, lines, "{name}");
    }
}

/// The probes as a whole: `NGE_WORD_ENDS` names a folder of such pairs of files.
#[test]
#[ignore = "needs the documents and Word's PDFs of them"]
fn whole_probes() {
    let folder = std::env::var("NGE_WORD_ENDS").expect("a folder");
    for name in ["nge-92-justify", "nge-93-justify-14", "nge-96-justify-more"] {
        let (other, wrapped) = beside_word(&folder, name);
        println!("{}", other.join("\n"));
        println!(
            "{name}: {wrapped} lines wrap, {} paragraphs differ",
            other.len()
        );
    }
}
