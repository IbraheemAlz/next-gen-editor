//! Issue #1080 — the vertical alignment of a section by Page Setup, under
//! review, and in a document of a build that did not know it.

use crate::*;

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Ada",
    date: "2026-12-24T09:00:00Z",
};

/// Two sections, a paragraph each.
fn doc() -> DocumentTree {
    let paragraph = |text: &str, section_end| {
        Block::Paragraph(Paragraph {
            text: text.into(),
            section_end,
            ..Paragraph::default()
        })
    };
    let mut doc = DocumentTree::from_text("");
    doc.blocks = [
        paragraph("one", Some(Box::default())),
        paragraph("two", None),
    ]
    .into_iter()
    .collect();
    doc
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn change(v_align: PageVAlign) -> PageSetupChange {
    PageSetupChange {
        v_align: Some(v_align),
        ..PageSetupChange::default()
    }
}

fn sections(doc: &DocumentTree) -> Vec<Section> {
    doc.effective_sections()
}

fn aligned(doc: &DocumentTree) -> Vec<PageVAlign> {
    sections(doc).iter().map(|s| s.v_align).collect()
}

use PageVAlign::{Bottom, Center, Top};

#[test]
fn every_value_has_its_token_and_a_strange_one_is_the_default() {
    for v in PageVAlign::ALL {
        assert_eq!(PageVAlign::from_token(v.token()), v);
    }
    for token in ["", "middle", "Center", "distribute"] {
        assert_eq!(PageVAlign::from_token(token), Top, "{token:?}");
    }
}

#[test]
fn page_setup_aligns_the_sections_it_is_for() {
    let doc = doc();
    let set = |doc: &DocumentTree, at: SectionScope, v| {
        doc.try_set_page_setup_at(at, &change(v)).expect("room")
    };
    let first = set(&doc, at(0).into(), Center).expect("changed");
    assert_eq!(aligned(&first), [Center, Top]);
    assert!(set(&first, at(0).into(), Center).is_none(), "no undo step");
    assert!(set(&doc, at(1).into(), Top).is_none(), "it is there");
    let all = set(&first, SectionScope::Document, Bottom).expect("changed");
    assert_eq!(aligned(&all), [Bottom, Bottom]);
    /* Another part of Page Setup leaves it. */
    let turned = PageSetupChange {
        landscape: Some(true),
        ..PageSetupChange::default()
    };
    let turned = all.try_set_page_setup_at(at(0), &turned).expect("room");
    assert_eq!(aligned(&turned.expect("changed")), [Bottom, Bottom]);
}

#[test]
fn a_recorded_change_is_rejected_exactly() {
    let doc = doc();
    let centered = doc.try_set_page_setup_at(at(0), &change(Center));
    let centered = centered.expect("room").expect("changed");
    let recorded = centered.settle_section_changes(&doc, Some(REVIEW));
    assert_eq!(recorded.revision_entries().len(), 1);
    let resolved = |accept| recorded.resolve_all_revisions(accept);
    assert_eq!(aligned(&resolved(true)), [Center, Top]);
    let rejected = resolved(false);
    assert_eq!(sections(&rejected), sections(&doc));
    /* Back to the top by hand: nothing is left to decide. */
    let back = recorded.try_set_page_setup_at(at(0), &change(Top));
    let back = back.expect("room").expect("changed");
    let back = back.settle_section_changes(&recorded, Some(REVIEW));
    assert!(back.revision_entries().is_empty());
}

#[test]
fn sections_are_completed_wherever_they_stand() {
    let mut doc = doc();
    doc.complete_sections(|s| s.v_align = Center);
    assert_eq!(aligned(&doc), [Center, Center]);
    let same = sections(&doc);
    doc.complete_sections(|_| {});
    assert_eq!(sections(&doc), same);
}
