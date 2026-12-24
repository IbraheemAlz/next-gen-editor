//! Issues #884 / #881 — Word's print rendering of the finer points of tab
//! stops next to ours: a tab and the word behind it wrap together, and a word
//! longer than a line is cut behind the tab on the next one; a decimal stop
//! aligns the document's own decimal sign. The pages are
//! `format_docx::test_fixtures::word_tab_wraps_docx` and its siblings; the
//! first page of tabs is in `tab_layout_tests`, the rules are pinned in
//! `layout::tabs` (`tab_tests.rs`).

use super::tab_layout_tests::{
    Piece, SCALES, body_paragraphs, engine_at, one_cell_table, pieces, read,
};
use super::*;
use format_docx::test_fixtures::{
    DECIMAL_TAB_TWIPS, WORD_TAB_WRAPS_TEXT_WIDTH_TWIPS, decimal_tabs_docx, word_tab_wraps,
    word_tab_wraps_docx,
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

/* ------------------------------------------------------------------ */
/* The decimal sign (issue #881)                                        */

/// The advance of `text` in Arial 10 pt, twips: what the tests below put
/// right of a decimal stop.
fn arial_width(text: &str) -> f32 {
    let em = |c: char| match c {
        '0'..='9' | 'g' => 0.556_15,
        '.' | ',' | ' ' => 0.277_83,
        'k' => 0.5,
        other => panic!("no width for {other:?}"),
    };
    text.chars().map(em).sum::<f32>() * 200.0
}

/// Where the decimals of `number` (`sign` in front of them) start, twips.
fn sign_at(number: &Piece, sign: char) -> f32 {
    let (_, decimals) = number.text.split_once(sign).expect("a decimal sign");
    number.hi - arial_width(decimals) - arial_width(&sign.to_string())
}

/// `1,234.50` and `12.50` stand with their points on the stop in an English
/// document, `1.234,50` and `12,50` with their commas in a German one. (The
/// first mark of either kind used to stand there.)
#[test]
fn a_decimal_stop_aligns_the_documents_own_decimal_sign() {
    for sign in ['.', ','] {
        let doc = read(&decimal_tabs_docx(sign));
        for scale in SCALES {
            let e = engine_at(doc.clone(), scale);
            let laid = body_paragraphs(&e, scale);
            assert_eq!(laid.len(), 2);
            for (i, p) in laid.iter().enumerate() {
                let text = &doc.nth_paragraph(i as u32).expect("a paragraph").text;
                let number = &pieces(p, text, scale)[0][1];
                let at = sign_at(number, sign);
                assert!(
                    (at - DECIMAL_TAB_TWIPS as f32).abs() < 1.0,
                    "{:?} at {scale}: {at}",
                    number.text
                );
            }
        }
    }
}

/// A document without the setting goes by the language of its text.
#[test]
fn a_document_without_a_decimal_sign_goes_by_its_language() {
    for (language, sign) in [(None, '.'), (Some("de-DE"), ','), (Some("en-GB"), '.')] {
        let mut doc = read(&decimal_tabs_docx(sign));
        doc.settings.decimal_symbol = None;
        doc.style_run_defaults.lang = language.map(|tag| {
            Box::new(engine::Lang {
                val: Some(tag.into()),
                bidi: None,
            })
        });
        let text = doc.nth_paragraph(0).expect("a paragraph").text.clone();
        let laid = body_paragraphs(&engine_at(doc, 1.0), 1.0);
        let at = sign_at(&pieces(&laid[0], &text, 1.0)[0][1], sign);
        assert!((at - 3000.0).abs() < 1.0, "{language:?}: {at}");
    }
}

/// The sign is an input of the layout caches: another document's paragraph
/// with the same text and stops, in the body and in a cell, is laid out by
/// its own sign.
#[test]
fn another_documents_decimal_sign_is_not_served_from_the_layout_caches() {
    let doc = |sign: Option<char>| {
        let mut doc = DocumentTree::from_text("");
        let stop = engine::TabStop {
            position_pt: 100.0,
            kind: engine::TabKind::Decimal,
            leader: engine::TabLeader::None,
        };
        let mut paragraph = engine::Paragraph {
            text: "\t1,234.50".into(),
            ..Default::default()
        };
        paragraph.props.tab_stops = vec![stop];
        let mut table = one_cell_table("");
        if let engine::Block::Table(t) = &mut table {
            t.rows[0].cells[0].blocks = vec![engine::Block::Paragraph(paragraph.clone())];
        }
        doc.blocks = [table, engine::Block::Paragraph(paragraph)]
            .into_iter()
            .collect();
        doc.settings.decimal_symbol = sign;
        doc
    };
    let layout = |e: &Engine| {
        let _strict = StrictLayoutNotes::on();
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        layout::geometry_fingerprint(&pages)
    };
    let mut e = engine_at(doc(None), 1.0);
    let point = layout(&e);
    e.undo = UndoStack::new(doc(Some(',')), UNDO_CAP);
    let warm = layout(&e);
    assert_ne!(warm, point, "the comma stands on the stop");
    assert_eq!(warm, layout(&engine_at(doc(Some(',')), 1.0)));
}
