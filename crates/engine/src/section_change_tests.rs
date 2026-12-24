//! Issue #967 — the change recorded of a section (`section_change`): what is
//! recorded, and that a decision leaves exactly one of the two documents.

use super::*;

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer A",
    date: "2026-12-24T09:00:00Z",
};

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// `one` ends an A5 section of two columns with a header of its own; `two` and
/// `three` are in the A4 one behind it. Both sections were read from a file.
fn doc() -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(["one", "two", "three"].map(String::from));
    let refs = HeaderFooterRefs {
        default: Some("rId7".into()),
        ..HeaderFooterRefs::default()
    };
    let first = SectionProps {
        geometry: PageGeometry::from_twips(8391, 11906, 720, 720, 720, 720, 360, 360),
        header_refs: refs,
        columns: ColumnSpec::equal(2, 18.0),
        section_type: SectionType::OddPage,
        source_xml: Some(b"<w:sectPr>first</w:sectPr>".to_vec()),
        ..SectionProps::default()
    };
    let _ = mutate_paragraph_in_top(&mut d.blocks, &BlockPath::top(0), |p| {
        p.section_end = Some(Box::new(first));
    });
    d.body_section.source_xml = Some(b"<w:sectPr>last</w:sectPr>".to_vec());
    d
}

fn sections(d: &DocumentTree) -> Vec<SectionProps> {
    d.section_props().cloned().collect()
}

/// The sections `d` has records of.
fn recorded(d: &DocumentTree) -> Vec<usize> {
    let changed = d.section_props().map(|s| s.change.is_some());
    (0..)
        .zip(changed)
        .filter_map(|(i, c)| c.then_some(i))
        .collect()
}

fn resolved(d: &DocumentTree, accept: bool) -> DocumentTree {
    let done = d.resolve_all_revisions(accept);
    assert!(!done.has_revisions());
    done
}

type Edit = fn(&DocumentTree) -> Option<DocumentTree>;

/// Every command that changes sections, on the first one.
const EDITS: [(&str, Edit); 7] = [
    ("margins", |d| {
        d.try_set_section_margins_at(pos(0, 0), 36.0, 40.0, 44.0, 48.0)
    }),
    ("orientation", |d| {
        d.try_set_section_orientation_at(pos(0, 0), true)
    }),
    ("columns", |d| {
        d.try_set_section_columns_at(pos(0, 0), ColumnSpec::equal(3, 12.0), Some(true))
    }),
    ("direction", |d| {
        d.try_set_section_direction_at(pos(0, 0), true)
    }),
    ("title page", |d| {
        d.try_set_section_title_pg_at(pos(0, 0), true)
    }),
    ("line numbers", |d| {
        d.try_set_line_numbering_at(&pos(0, 0), Some(LineNumberingPatch::default()))
    }),
    ("page borders", |d| {
        let patch = PageBordersPatch {
            style: Some(BorderStyle::Double),
            sides: Some(BorderSides {
                top: true,
                left: true,
                bottom: true,
                right: true,
            }),
            ..PageBordersPatch::default()
        };
        d.try_set_page_borders_at(&pos(0, 0), &patch, PageBorderScope::Document)
    }),
];

#[test]
fn rejecting_restores_the_section_and_accepting_keeps_the_change() {
    let before = doc();
    for (what, edit) in EDITS {
        let plain = edit(&before).expect(what);
        let after = plain.settle_section_changes(&before, Some(REVIEW));
        let changed = recorded(&after);
        let expected = if what == "page borders" {
            vec![0, 1]
        } else {
            vec![0]
        };
        assert_eq!(changed, expected, "{what}");
        assert_eq!(after.revision_entries().len(), changed.len(), "{what}");
        let entry = &after.revision_entries()[0];
        assert_eq!(entry.at.slot, RevisionSlot::Section, "{what}");
        assert_eq!(entry.revision.author, REVIEW.author, "{what}");
        assert_eq!(
            sections(&resolved(&after, false)),
            sections(&before),
            "{what}"
        );
        assert_eq!(
            sections(&resolved(&after, true)),
            sections(&plain),
            "{what}"
        );
        /* Without review nothing is recorded. */
        let unrecorded = plain.settle_section_changes(&before, None);
        assert_eq!(sections(&unrecorded), sections(&plain), "{what}");
    }
}

#[test]
fn one_record_of_how_it_was_at_first() {
    let before = doc();
    let mut d = before.clone();
    for (what, edit) in EDITS {
        let next = edit(&d).expect(what);
        d = next.settle_section_changes(&d, Some(REVIEW));
    }
    assert_eq!(recorded(&d), [0, 1]);
    assert_eq!(sections(&resolved(&d, false)), sections(&before));
    /* Going on without review keeps it, too. */
    let next = d
        .try_set_section_margins_at(pos(0, 0), 20.0, 20.0, 20.0, 20.0)
        .expect("changed");
    let d = next.settle_section_changes(&d, None);
    assert_eq!(recorded(&d), [0, 1]);
    assert_eq!(sections(&resolved(&d, false)), sections(&before));
}

#[test]
fn a_section_that_is_as_it_was_again_has_no_change() {
    for review in [Some(REVIEW), None] {
        let before = doc();
        let turned = before
            .try_set_section_orientation_at(pos(2, 0), true)
            .expect("turned")
            .settle_section_changes(&before, Some(REVIEW));
        assert_eq!(recorded(&turned), [1]);
        let entry = &turned.revision_entries()[0];
        assert_eq!(entry.at.slot, RevisionSlot::BodySection);
        let back = turned
            .try_set_section_orientation_at(pos(2, 0), false)
            .expect("turned back")
            .settle_section_changes(&turned, review);
        assert_eq!(sections(&back), sections(&before), "{review:?}");
    }
}

#[test]
fn which_header_a_section_shows_is_no_change_of_it() {
    let before = doc();
    let role = HeaderFooterRole::First;
    let linked = before.set_section_hf_ref_at(pos(0, 0), true, role, Some("rId9"));
    let d = linked.settle_section_changes(&before, Some(REVIEW));
    assert!(recorded(&d).is_empty());
    /* One put in while a change is pending stays when it is rejected. */
    let d = before
        .try_set_section_title_pg_at(pos(0, 0), true)
        .expect("changed")
        .settle_section_changes(&before, Some(REVIEW));
    let d = d.set_section_hf_ref_at(pos(0, 0), true, role, Some("rId9"));
    let back = resolved(&d, false);
    assert_eq!(sections(&back), sections(&linked));
}

#[test]
fn a_change_is_gone_to_where_its_section_ends_and_decided_alone() {
    let before = doc();
    let (_, borders) = EDITS[6];
    let d = borders(&before)
        .expect("borders")
        .settle_section_changes(&before, Some(REVIEW));
    let changes = d.changes();
    let at: Vec<_> = changes.iter().map(|c| (&c.start, &c.end)).collect();
    let (first, last) = (pos(0, 3), pos(2, 5));
    assert_eq!(at, [(&first, &first), (&last, &last)]);
    let body = StoryRef::body();
    let found = d.change_at(&body, &last).expect("where the section ends");
    assert_eq!(found.ids, changes[1].ids);
    assert!(d.change_at(&body, &pos(1, 1)).is_none());
    let (one, _) = d.resolve_changes(&changes[0].ids, false).expect("rejected");
    assert_eq!(recorded(&one), [1]);
    assert_eq!(sections(&one)[0], sections(&before)[0]);
    /* A selection decides about a section when its end is in it. */
    let within = d.range_targets(&pos(1, 0), &pos(2, 5));
    assert!(d.resolve_changes_in(&body, &within, false).is_none());
    let whole = d.range_targets_with_end_mark(&pos(1, 0), &pos(2, 5), true);
    let (one, _) = d.resolve_changes_in(&body, &whole, false).expect("one");
    assert_eq!(recorded(&one), [0]);
}

#[test]
fn a_rejected_break_leaves_the_section_beginning_as_it_did() {
    let before = doc();
    for kind in [SectionType::Continuous, SectionType::NextPage] {
        let (a, date) = (REVIEW.author, REVIEW.date);
        let broken = before.tracked_insert_section_break_at(pos(0, 1), kind, a, date);
        assert_eq!(sections(&broken).len(), 3);
        assert_eq!(sections(&resolved(&broken, false)), sections(&before));
        /* Whatever else was changed in the meantime, before and behind it. */
        for (what, edit) in EDITS {
            let d = edit(&broken)
                .expect(what)
                .settle_section_changes(&broken, Some(REVIEW));
            assert_eq!(sections(&resolved(&d, false)), sections(&before), "{what}");
            let d = edit(&before)
                .expect(what)
                .settle_section_changes(&before, Some(REVIEW))
                .tracked_insert_section_break_at(pos(0, 1), kind, a, date);
            let both = recorded(&d);
            assert!(both.starts_with(&[0, 1]), "each half was changed: {what}");
            assert_eq!(sections(&resolved(&d, false)), sections(&before), "{what}");
            /* The section's own change rejected, the break still stands. */
            let ids: Vec<u32> = d
                .revision_entries()
                .iter()
                .filter(|e| e.revision.kind == RevisionKind::FormatChange)
                .map(|e| e.id)
                .collect();
            let (d, _) = d.resolve_changes(&ids, false).expect(what);
            assert_eq!(sections(&d)[1].section_type, kind, "{what}");
        }
    }
}

#[test]
fn a_record_inside_a_record_is_not_read() {
    let d = EDITS[0].1(&doc())
        .expect("changed")
        .settle_section_changes(&doc(), Some(REVIEW));
    let mut props = sections(&d)[0].clone();
    let good = rmp_serde::to_vec_named(&props).expect("encode");
    let read: SectionProps = rmp_serde::from_slice(&good).expect("decode");
    assert_eq!(read, props);
    let inner = props.change.clone();
    if let Some(change) = &mut props.change {
        change.before.change = inner;
    }
    let bad = rmp_serde::to_vec_named(&props).expect("encode");
    let read: SectionProps = rmp_serde::from_slice(&bad).expect("decode");
    assert_eq!(read, sections(&d)[0]);
}
