//! Issue #898 — a formula put into a document, and one changed in it.

use crate::math::MathJustify;
use crate::math_edit::MathEditor;
use crate::recorded::ReviewStamp;
use crate::{
    Block, BlockPath, DocumentTree, FORMULA_LEN, Hyperlink, InlineKind, InlineObject, LogicalPos,
    Paragraph, RevisionKind, SpanStyle, StyleRun, UnderlineStyle,
};
use std::sync::Arc;

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T09:00:00Z",
};

fn formula(linear: &str) -> InlineObject {
    let mut editor = MathEditor::new(false, MathJustify::default());
    editor.insert_linear(linear).unwrap();
    InlineObject {
        at: 0,
        kind: InlineKind::Math {
            formula: Arc::new(editor.close().unwrap().0),
        },
        anchor: None,
        source_xml: Some(format!("<{linear}>").into_bytes()),
        drawing: None,
        look: None,
    }
}

fn document(text: &str) -> DocumentTree {
    let mut doc = DocumentTree::default();
    doc.blocks.push_back(Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    }));
    doc
}

fn at(offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset,
    }
}

/// The formulas of the paragraph: where each one is, what it says, its bytes.
fn formulas(doc: &DocumentTree) -> Vec<(u32, String, String)> {
    let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let mut out = Vec::new();
    for o in &p.inline_objects {
        if let InlineKind::Math { formula } = &o.kind {
            let bytes = String::from_utf8(o.source_xml.clone().unwrap()).unwrap();
            out.push((o.at, formula.linear_text(), bytes));
        }
    }
    out
}

fn revisions(doc: &DocumentTree) -> Vec<(RevisionKind, u32, u32)> {
    let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
    let mut all: Vec<_> = p
        .revisions
        .iter()
        .map(|r| (r.kind, r.start, r.end))
        .collect();
    all.sort_by_key(|r| r.1);
    all
}

#[test]
fn a_formula_goes_in_at_the_caret_with_its_bytes() {
    let (doc, behind) = document("ab")
        .insert_formula_at(&at(1), formula("x"), None)
        .unwrap();
    assert_eq!(behind, at(1 + FORMULA_LEN));
    assert_eq!(formulas(&doc), [(1, "x".into(), "<x>".into())]);
    assert!(revisions(&doc).is_empty());
    let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.text, "a\u{FFFC}b");
    assert!(!doc.formula_has_the_line(&BlockPath::top(0), 1, 1 + FORMULA_LEN));
    assert!(document("").formula_has_the_line(&BlockPath::top(0), 0, 0));
}

#[test]
fn a_changed_formula_stays_where_it_is() {
    let (doc, _) = document("ab")
        .insert_formula_at(&at(1), formula("x"), None)
        .unwrap();
    let (doc, now) = doc
        .with_formula_at(&BlockPath::top(0), 1, formula("y"), None)
        .unwrap();
    assert_eq!(now, 1);
    assert_eq!(formulas(&doc), [(1, "y".into(), "<y>".into())]);
    assert!(
        doc.with_formula_at(&BlockPath::top(0), 0, formula("z"), None)
            .is_none(),
        "no formula starts there"
    );
}

/// Accept gives the changed formula, Reject the old one with its own bytes.
#[test]
fn in_review_mode_a_change_is_a_deletion_and_an_insertion() {
    let (doc, _) = document("ab")
        .insert_formula_at(&at(1), formula("x"), None)
        .unwrap();
    let path = BlockPath::top(0);
    let (once, now) = doc
        .with_formula_at(&path, 1, formula("y"), Some(REVIEW))
        .unwrap();
    assert_eq!(now, 1 + FORMULA_LEN);
    let both = [
        (RevisionKind::Delete, 1, 1 + FORMULA_LEN),
        (RevisionKind::Insert, 1 + FORMULA_LEN, 1 + 2 * FORMULA_LEN),
    ];
    assert_eq!(revisions(&once), both);
    /* The next key changes the reviewer's own copy. */
    let (twice, now) = once
        .with_formula_at(&path, now, formula("z"), Some(REVIEW))
        .unwrap();
    assert_eq!(now, 1 + FORMULA_LEN);
    assert_eq!(revisions(&twice), both);
    let says = |doc: &DocumentTree| formulas(doc).into_iter().map(|f| f.2).collect::<Vec<_>>();
    assert_eq!(says(&twice), ["<x>", "<z>"]);
    let accepted = twice.resolve_all_revisions(true);
    assert_eq!(formulas(&accepted), [(1, "z".into(), "<z>".into())]);
    let rejected = twice.resolve_all_revisions(false);
    assert_eq!(formulas(&rejected), formulas(&doc));
    assert!(revisions(&rejected).is_empty());
}

/// A formula is a word of its text: what is typed behind it goes on as the
/// text in front of it, at the start of the paragraph as the text behind it,
/// and beside nothing but formulas as the paragraph mark.
#[test]
fn text_goes_on_behind_a_formula() {
    let bold = SpanStyle {
        bold: Some(true),
        font_size: Some(14.0),
        ..SpanStyle::default()
    };
    let sized = bold.of_formula();
    let typed = |spans: &[(u32, u32, &SpanStyle)], text: &str, objects: &[u32], to: u32| {
        let mut doc = document(text);
        let p = doc.blocks[0].as_paragraph_mut().unwrap();
        p.spans = spans
            .iter()
            .map(|&(start, end, style)| StyleRun {
                start,
                end,
                style: style.clone(),
            })
            .collect();
        p.inline_objects = objects
            .iter()
            .map(|&at| InlineObject { at, ..formula("x") })
            .collect();
        p.mark_style = Some(Box::new(bold.clone()));
        let shown = p.typing_style_at(to);
        let doc = doc.insert_text(at(to), "new");
        let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!(p.style_at(to), shown, "the ribbon says what comes");
        assert_eq!(p.style_at(to + 2), shown);
        for o in &p.inline_objects {
            let own = p.style_at(o.at);
            assert!(own == sized || own == SpanStyle::default(), "{own:?}");
        }
        shown
    };
    let plain = SpanStyle::default();
    let behind_bold = [(0, 2, &bold), (2, 5, &sized)];
    assert_eq!(typed(&behind_bold, "ab\u{FFFC}", &[2], 5), bold);
    assert_eq!(typed(&behind_bold, "ab\u{FFFC} c", &[2], 5), bold);
    assert_eq!(typed(&[(5, 7, &bold)], "ab\u{FFFC} c", &[2], 5), plain);
    let row = [(0, 1, &bold), (1, 7, &sized)];
    assert_eq!(typed(&row, "a\u{FFFC}\u{FFFC}", &[1, 4], 7), bold);
    assert_eq!(typed(&row, "a\u{FFFC}\u{FFFC}", &[1, 4], 4), bold);
    let in_front = [(0, 3, &sized), (3, 5, &bold)];
    for to in [0, 3] {
        assert_eq!(typed(&in_front, "\u{FFFC} c", &[0], to), bold, "{to}");
        assert_eq!(typed(&[(0, 3, &sized)], "\u{FFFC}", &[0], to), bold, "{to}");
    }
}

/// Behind a formula that ends a link, or stands behind one, no text is linked
/// and none looks it.
#[test]
fn text_behind_a_link_and_a_formula_is_no_link() {
    let link = SpanStyle {
        color: Some([0x11, 0x55, 0xCC, 0xFF]),
        underline: Some(UnderlineStyle::Single),
        bold: Some(true),
        ..SpanStyle::default()
    };
    for end in [2, 5] {
        let mut doc = document("ab\u{FFFC}");
        let p = doc.blocks[0].as_paragraph_mut().unwrap();
        p.spans = vec![StyleRun {
            start: 0,
            end: 2,
            style: link.clone(),
        }];
        p.inline_objects = vec![InlineObject {
            at: 2,
            ..formula("x")
        }];
        p.hyperlinks = vec![Hyperlink {
            start: 0,
            end,
            target: "https://a.example/".into(),
            ..Default::default()
        }];
        let doc = doc.insert_text(at(5), "c");
        let p = doc.paragraph_at_path(&BlockPath::top(0)).unwrap();
        assert_eq!((p.hyperlinks[0].start, p.hyperlinks[0].end), (0, end));
        let typed = p.style_at(5);
        assert_eq!((typed.color, typed.underline), (None, None), "{end}");
        assert_eq!(typed.bold, Some(true), "{end}");
    }
}
