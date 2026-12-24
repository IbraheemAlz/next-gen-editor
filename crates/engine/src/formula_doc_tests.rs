//! Issue #898 — a formula put into a document, and one changed in it.

use crate::math::MathJustify;
use crate::math_edit::MathEditor;
use crate::recorded::ReviewStamp;
use crate::{
    Block, BlockPath, DocumentTree, FORMULA_LEN, InlineKind, InlineObject, LogicalPos, Paragraph,
    RevisionKind,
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
