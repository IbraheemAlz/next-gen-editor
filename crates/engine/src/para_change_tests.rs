//! Issue #382 — a paragraph's tracked property change
//! (`ParaProperties::change`): listed, accepted, rejected.

use crate::{
    Alignment, BlockPath, DocumentTree, GrabBag, ParaProperties, ParaPropsChange, ParagraphStyle,
    Revision, RevisionKind, RevisionSlot,
};

const CHANGE_XML: &[u8] = b"<w:pPrChange w:id=\"7\" w:author=\"Ann\"><w:pPr><w:pStyle w:val=\"Quote\"/><w:jc w:val=\"right\"/></w:pPr></w:pPrChange>";
const MARK_RPR: &[u8] = b"<w:rPr><w:b/></w:rPr>";
const FRAME: &[u8] = b"<w:framePr w:w=\"2880\"/>";

/// "changed": centred now (no style); before the change a right-aligned
/// `Quote` paragraph with a frame. The mark's `<w:rPr>` rides the bag.
fn doc() -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["changed".to_string(), "plain".to_string()]);
    doc.styles.insert(
        "Quote".into(),
        ParagraphStyle {
            id: "Quote".into(),
            name: "Quote".into(),
            para: ParaProperties {
                indent: crate::Indent {
                    start_twips: 720,
                    ..crate::Indent::default()
                },
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        },
    );
    let mut blocks = doc.blocks.clone();
    if let Some(crate::Block::Paragraph(p)) = blocks.get_mut(0) {
        let direct = ParaProperties {
            alignment: Some(Alignment::Center),
            grab_bag: Some(Box::new(GrabBag {
                fragments: vec![MARK_RPR.to_vec(), CHANGE_XML.to_vec()],
            })),
            change: Some(Box::new(ParaPropsChange {
                revision: Revision {
                    start: 0,
                    end: 0,
                    kind: RevisionKind::FormatChange,
                    author: "Ann".into(),
                    date: String::new(),
                    id: Some(7),
                    prev_attrs: None,
                    move_name: None,
                },
                style_id: Some("Quote".into()),
                props: ParaProperties {
                    alignment: Some(Alignment::End),
                    grab_bag: Some(Box::new(GrabBag {
                        fragments: vec![FRAME.to_vec()],
                    })),
                    ..ParaProperties::default()
                },
                list_item: None,
            })),
            ..ParaProperties::default()
        };
        p.props = direct.clone();
        p.direct_overrides = direct;
    }
    doc.blocks = blocks;
    doc
}

fn bag(p: &ParaProperties) -> Vec<Vec<u8>> {
    GrabBag::fragments_of(&p.grab_bag).to_vec()
}

#[test]
fn the_change_is_listed_once_after_the_text_revisions() {
    let d = doc();
    assert!(d.has_revisions());
    let entries = d.revision_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].at.path, BlockPath::top(0));
    assert_eq!(entries[0].at.slot, RevisionSlot::Props);
    assert_eq!(entries[0].revision.author, "Ann");
    assert_eq!(d.revision_by_id(entries[0].id), Some(entries[0].at.clone()));
}

#[test]
fn accept_keeps_the_properties_and_drops_record_and_element() {
    let d = doc().resolve_all_revisions(true);
    assert!(!d.has_revisions());
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::Center));
    assert!(p.props_change().is_none() && p.props.change.is_none());
    assert_eq!(bag(&p.direct_overrides), vec![MARK_RPR.to_vec()]);
    assert_eq!(bag(&p.props), vec![MARK_RPR.to_vec()]);
    assert!(p.dirty);
}

#[test]
fn reject_restores_style_properties_and_unmodeled_children() {
    let d = doc().resolve_all_revisions(false);
    assert!(!d.has_revisions());
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.style_id.as_deref(), Some("Quote"));
    assert_eq!(p.props.alignment, Some(Alignment::End));
    assert_eq!(p.props.indent.start_twips, 720, "re-cascaded through Quote");
    assert!(p.props_change().is_none() && p.props.change.is_none());
    /* The recorded frame comes back; the MARK's run properties stay. */
    assert_eq!(
        bag(&p.direct_overrides),
        vec![FRAME.to_vec(), MARK_RPR.to_vec()]
    );
    assert_eq!(bag(&p.props), bag(&p.direct_overrides));
}

#[test]
fn a_single_resolution_by_id_touches_only_that_paragraph() {
    let d = doc();
    let at = d.revision_entries()[0].at.clone();
    let rejected = d.resolve_revision(&at, false).expect("resolved");
    assert_eq!(
        rejected.nth_paragraph(0).unwrap().props.alignment,
        Some(Alignment::End)
    );
    let (a, b) = (
        rejected.nth_paragraph(1).unwrap(),
        d.nth_paragraph(1).unwrap(),
    );
    assert_eq!(
        (&a.props, &a.style_id, a.dirty),
        (&b.props, &b.style_id, b.dirty)
    );
}

#[test]
fn edits_keep_the_record_on_the_paragraph() {
    /* A later untracked property edit merges over the direct properties:
    the record (the state before the TRACKED change) stays. */
    let d = doc();
    let p = d.nth_paragraph(0).unwrap();
    let merged = p.direct_overrides.clone().merged_with(ParaProperties {
        alignment: Some(Alignment::Justify),
        ..ParaProperties::default()
    });
    assert!(merged.change.is_some());
    /* A style chain never contributes one. */
    let cascaded = ParaProperties::cascade([&ParaProperties::default(), &p.direct_overrides]);
    assert_eq!(cascaded.change, p.direct_overrides.change);
}

#[test]
fn bounds_repair_reaches_the_recorded_properties() {
    let mut d = doc();
    let mut blocks = d.blocks.clone();
    if let Some(crate::Block::Paragraph(p)) = blocks.get_mut(0) {
        let c = p.direct_overrides.change.as_deref_mut().unwrap();
        c.props.indent.start_twips = 9_000_000;
    }
    d.blocks = blocks;
    assert!(crate::first_point_field_beyond_bound(&d).is_some());
    assert!(d.repair_bounds() > 0);
    assert_eq!(crate::first_point_field_beyond_bound(&d), None);
}

/// A change record whose recorded properties hold `levels - 1` more
/// records, built inside out (no recursion).
fn change_chain(levels: usize) -> ParaProperties {
    let mut props = ParaProperties {
        alignment: Some(Alignment::End),
        ..ParaProperties::default()
    };
    for i in 0..levels {
        props = ParaProperties {
            alignment: Some(Alignment::Center),
            change: Some(Box::new(ParaPropsChange {
                revision: Revision {
                    start: 0,
                    end: 0,
                    kind: RevisionKind::FormatChange,
                    author: format!("level {i}"),
                    date: String::new(),
                    id: None,
                    prev_attrs: None,
                    move_name: None,
                },
                style_id: None,
                props,
                list_item: None,
            })),
            ..ParaProperties::default()
        };
    }
    props
}

/// Issue #378 — the model's change record is one level deep (a recorded
/// `<w:pPr>` holds no change). A snapshot carrying a chain (corrupt or
/// hostile: no door writes one) decodes to that one level — the nested
/// records are skipped untyped, so the decoder's typed recursion never
/// follows the chain — and the outer record keeps what it recorded.
#[test]
fn a_snapshot_never_decodes_a_change_inside_a_change() {
    let built = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| crate::snapshot::encode(&change_chain(60)).expect("encode"))
        .expect("spawn")
        .join()
        .expect("join");
    let decoded: ParaProperties = crate::snapshot::decode(&built).expect("decodes").payload;
    let change = decoded.change.as_deref().expect("the outer record stays");
    assert_eq!(change.revision.author, "level 59");
    assert_eq!(change.props.alignment, Some(Alignment::Center));
    assert!(change.props.change.is_none(), "no second typed level");
    /* The guard is per decode: a sibling record decodes again. */
    let again: ParaProperties = crate::snapshot::decode(&built).expect("decodes").payload;
    assert!(again.change.is_some());
    /* A single record round-trips whole. */
    let one = crate::snapshot::encode(&change_chain(1)).expect("encode");
    let back: ParaProperties = crate::snapshot::decode(&one).expect("decodes").payload;
    assert_eq!(
        back.change.as_deref().map(|c| c.props.alignment),
        Some(Some(Alignment::End))
    );
}
