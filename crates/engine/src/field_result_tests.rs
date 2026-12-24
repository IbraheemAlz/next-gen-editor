//! Issues #1131 / #1132 — what belongs to a corrected result, and which
//! fields say their value by themselves. The keys: `caret_in_result_tests.rs`
//! of engine-wasm.

use super::*;
use crate::{Block, CharacterStyles, Hyperlink, SpanStyle};

fn plain(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

fn revision(start: u32, end: u32, kind: RevisionKind) -> Revision {
    Revision {
        start,
        end,
        kind,
        author: "Reviewer".into(),
        date: String::new(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

fn local(start: u32, end: u32, code: &str) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    }
}

/// `At ` and a date, `of` behind it.
fn dated(code: &str) -> Paragraph {
    Paragraph {
        fields: vec![local(3, 13, code)],
        ..plain("At 01/02/2020 of")
    }
}

fn results(p: &Paragraph) -> Vec<(&str, bool)> {
    let text = |f: &Field| &p.text[f.start as usize..f.end as usize];
    p.fields.iter().map(|f| (text(f), f.is_by_hand())).collect()
}

fn put_in(p: &Paragraph, at: u32, text: &str, edge: ResultEdge) -> Paragraph {
    let doc = DocumentTree::from_blocks([Block::Paragraph(p.clone())]);
    let at = LogicalPos::new(BlockPath::top(0), at);
    let doc = doc.insert_text(at.clone(), text);
    let doc = doc.with_text_in_result(&at, text.len() as u32, edge, true);
    doc.nth_paragraph(0).expect("it").clone()
}

/// Text inside a result makes it one by hand, text beside it does not. Only a
/// field that says its value by itself has to remember it.
#[test]
fn a_letter_inside_a_date_makes_it_one_by_hand() {
    let typed = |code: &str, at: u32| {
        let mut p = dated(code);
        p.insert_inheriting(at, "9", &CharacterStyles::new());
        p
    };
    for code in ["DATE \\@ \"dd/MM/yyyy\"", "time", "FILENAME \\p", "AUTHOR"] {
        assert_eq!(results(&typed(code, 3)), [("01/02/2020", false)], "{code}");
        assert_eq!(results(&typed(code, 5)), [("019/02/2020", true)], "{code}");
        assert_eq!(results(&typed(code, 13)), [("01/02/2020", false)], "{code}");
        let p = dated(code).delete_text(3, 5);
        assert_eq!(results(&p), [("/02/2020", true)], "{code}");
        assert_eq!(p.self_updating_fields().count(), 0);
    }
    for code in ["PAGE", "NUMPAGES", "REF Alpha \\h", "SEQ Figure"] {
        assert_eq!(results(&typed(code, 5)), [("019/02/2020", false)], "{code}");
        assert_eq!(typed(code, 5).self_updating_fields().count(), 1);
    }
}

/// The end of a result a deletion leaves the caret at.
#[test]
fn a_deletion_inside_a_result_leaves_the_caret_in_it() {
    use ResultEdge::{End, Start};
    let p = dated("DATE");
    let edge = |from, to, struck| p.result_edge(from, to, struck);
    assert_eq!(edge(3, 5, Struck::Gone), Some((Start, 0)));
    assert_eq!(edge(11, 13, Struck::Gone), Some((End, 0)));
    /* In the middle, over an end, beside it, all of it, nothing. */
    for (from, to) in [(5, 6), (2, 5), (11, 14), (0, 3), (13, 14), (3, 13), (4, 4)] {
        assert_eq!(edge(from, to, Struck::Gone), None, "{from}..{to}");
    }
    /* Tracked: the caret is on one side of what stays. */
    assert_eq!(edge(3, 5, Struck::Behind), Some((Start, 0)));
    assert_eq!(edge(3, 5, Struck::InFront), None);
    assert_eq!(edge(11, 13, Struck::Behind), None);
    assert_eq!(edge(11, 13, Struck::InFront), Some((End, 0)));

    let mut words = plain("on 24 December 2026.");
    words.fields = vec![local(3, 19, "DATE")];
    assert_eq!(words.result_edge(5, 19, Struck::Gone), Some((End, 2)));

    /* What is left of a result is struck out already: nothing is left. */
    let mut struck = dated("DATE");
    struck.revisions = vec![revision(5, 13, RevisionKind::Delete)];
    assert_eq!(struck.result_edge(3, 5, Struck::Behind), None);
}

#[test]
fn behind_the_last_word_of_a_correction_the_text_is_the_documents() {
    assert_eq!(correcting_part("2027", 0), (4, 0));
    assert_eq!(correcting_part("2027 is", 0), (4, 0));
    assert_eq!(correcting_part("May 2027 is", 1), (8, 0));
    assert_eq!(correcting_part("May ", 2), (4, 1));
    assert_eq!(correcting_part("مايو ٢٠٢٧", 1), (17, 0));
    assert_eq!(correcting_part(" ", 0), (0, 0));
}

/// A correction at an end is part of the result, of a result around it and of
/// the link over it, and looks like the result.
#[test]
fn a_correction_at_an_end_goes_into_the_result() {
    let mut p = dated("DATE").set_style(
        3,
        13,
        SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        },
    );
    p.hyperlinks = vec![Hyperlink {
        start: 3,
        end: 13,
        ..Hyperlink::default()
    }];
    let p = p.delete_text(3, 5);
    let start = put_in(&p, 3, "24", ResultEdge::Start);
    assert_eq!(start.text, "At 24/02/2020 of");
    assert_eq!(results(&start), [("24/02/2020", true)]);
    assert_eq!(
        (start.hyperlinks[0].start, start.hyperlinks[0].end),
        (3, 13)
    );
    assert_eq!(start.style_at(3).bold, Some(true));
    assert_eq!(start.style_at(2).bold, None);

    let p = dated("DATE").delete_text(11, 13);
    let end = put_in(&p, 11, "27", ResultEdge::End);
    assert_eq!(end.text, "At 01/02/2027 of");
    assert_eq!(results(&end), [("01/02/2027", true)]);
}

/// A page shows and a save writes the value of a field but for one somebody
/// corrected, in review mode too (issue #1131).
#[test]
fn a_change_inside_a_result_is_not_written_over() {
    let over = |start, end, kind| {
        let mut p = dated("DATE");
        p.revisions = vec![revision(start, end, kind)];
        p.self_updating_fields().count()
    };
    use RevisionKind::{Delete, FormatChange, Insert};
    assert_eq!(over(5, 6, Insert), 0);
    assert_eq!(over(3, 5, Delete), 0);
    assert_eq!(over(0, 5, Delete), 0, "over an end of it");
    assert_eq!(over(3, 13, Insert), 1, "a field somebody put in");
    assert_eq!(over(0, 3, Insert), 1, "beside it");
    assert_eq!(over(5, 6, FormatChange), 1);
}

/// An update forgets every correction, in every story.
#[test]
fn an_update_forgets_the_corrections() {
    let p = dated("DATE").delete_text(3, 5);
    let dated = || Block::Paragraph(p.clone());
    let mut doc = DocumentTree::from_blocks([dated()]).with_updated_header_part("h", vec![dated()]);
    let by_hand = |d: &DocumentTree| {
        let stories = d.stories();
        let blocks = stories.iter().flat_map(|(_, blocks)| blocks.iter());
        let fields = blocks.filter_map(|b| b.as_paragraph());
        let fields = fields.flat_map(|p| &p.fields);
        fields.filter(|f| f.is_by_hand()).count()
    };
    assert_eq!(by_hand(&doc), 2);
    doc = doc.without_corrections().expect("two");
    assert_eq!(by_hand(&doc), 0);
    assert!(doc.without_corrections().is_none(), "nothing to do");
    let kept = doc.nth_paragraph(0).expect("it");
    assert_eq!(
        (kept.text.as_str(), &kept.fields[0].source),
        ("At /02/2020 of", &None)
    );
}
