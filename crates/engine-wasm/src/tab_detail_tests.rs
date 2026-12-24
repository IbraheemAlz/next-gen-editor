//! Issue #884 — Word's print rendering of the finer points of tab stops next
//! to ours: a tab and the word behind it wrap together, and a word longer
//! than a line is cut behind the tab on the next one. The pages are
//! `format_docx::test_fixtures::word_tab_wraps_docx` and its siblings; the
//! first page of tabs is in `tab_layout_tests`, the rules are pinned in
//! `layout::tabs` (`tab_tests.rs`).

use super::tab_layout_tests::{Piece, SCALES, body_paragraphs, engine_at, pieces, read};
use super::*;
use format_docx::test_fixtures::{
    WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS, word_tab_wraps, word_tab_wraps_docx,
};

/// The lines of a laid-out paragraph, as text.
fn lines_of(lines: &[Vec<Piece>]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let pieces: Vec<&str> = l.iter().map(|p| p.text.as_str()).collect();
            pieces.join("\t")
        })
        .collect()
}

/// Which side of the text Word's tab puts in place, and where, twips from the
/// leading margin.
#[derive(Debug, Clone, Copy)]
enum At {
    Start(f32),
    End(f32),
    Centre(f32),
}

/// Per paragraph of [`word_tab_wraps`]: the text Word puts on each line
/// behind the first one, and where it stands. What stands in front of the
/// tab always keeps the first line to itself.
fn word_wraps() -> Vec<Vec<(String, At)>> {
    let m = |n: usize| "m".repeat(n);
    let tab = |n: usize| format!("\t{}", m(n));
    let one = |text: &str, at: At| vec![(text.to_string(), at)];
    vec![
        one("\t12345", At::End(5200.0)),
        /* 8 pt behind the stop: room for one digit. */
        vec![
            ("\t1".into(), At::Start(5040.0)),
            ("2345".into(), At::Start(0.0)),
        ],
        /* Centred on 255 pt it would pass the margin: it ends at it. */
        one("\t12345", At::End(5200.0)),
        one("\t123.45", At::End(5200.0)),
        one("\t12345", At::End(5200.0)),
        one("\t12345", At::End(5020.0)),
        vec![
            (tab(22), At::Start(1440.0)),
            (m(31), At::Start(0.0)),
            (m(7), At::Start(0.0)),
        ],
        vec![(tab(31), At::End(5200.0)), (m(29), At::Start(0.0))],
        vec![
            (tab(26), At::Start(720.0)),
            (m(31), At::Start(0.0)),
            (m(3), At::Start(0.0)),
        ],
        vec![(tab(31), At::Centre(2600.0)), (m(29), At::Start(0.0))],
        vec![(tab(31), At::Start(0.0)), (m(29), At::Start(0.0))],
        vec![
            (tab(22), At::Start(1440.0)),
            (m(31), At::Start(0.0)),
            (m(7), At::Start(0.0)),
        ],
        vec![(m(31), At::Start(0.0)), (m(29), At::Start(0.0))],
    ]
}

/// Every line of the page holds the text Word puts on it, and the text
/// behind each tab stands where Word's does, at every scale.
#[test]
fn a_tab_and_the_word_behind_it_wrap_together_as_in_word() {
    let paragraphs = word_tab_wraps();
    let word = word_wraps();
    assert_eq!(paragraphs.len(), word.len());
    for scale in SCALES {
        let e = engine_at(read(&word_tab_wraps_docx()), scale);
        let laid = body_paragraphs(&e, scale);
        assert_eq!(laid.len(), paragraphs.len());
        for (i, ((p, (_, text)), word)) in laid.iter().zip(&paragraphs).zip(&word).enumerate() {
            let lines = pieces(p, text, scale);
            let label = text.split(['\t', 'm']).next().unwrap_or_default();
            let expected: Vec<String> = std::iter::once(label.to_string())
                .chain(word.iter().map(|(text, _)| text.clone()))
                .collect();
            assert_eq!(lines_of(&lines), expected, "row {i} at {scale}");
            for (line, (text, at)) in lines[1..].iter().zip(word) {
                let piece = line.last().expect("text");
                let (ours, word) = match *at {
                    At::Start(x) => (piece.lo, x),
                    At::End(x) => (piece.hi, x),
                    At::Centre(x) => ((piece.lo + piece.hi) / 2.0, x),
                };
                assert!(
                    (ours - word).abs() < 1.0,
                    "row {i} {text:?} at {scale}: {ours}, Word {at:?}"
                );
                assert!(
                    piece.hi <= WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS as f32 + 1.0,
                    "row {i} {text:?} at {scale}: past the margin, {piece:?}"
                );
            }
        }
    }
}
