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

/* ===================================================================
Issue #662 — paragraph-level commands made with review mode on record
the paragraph's `<w:pPrChange>` through ONE recorder
(`DocumentTree::paragraph_command` / `settle_paragraph_changes`).
=================================================================== */

const ME: &str = "Reviewer";
const WHEN: &str = "2026-12-23T00:00:00Z";

fn stamp() -> Option<crate::ReviewStamp<'static>> {
    Some(crate::ReviewStamp {
        author: ME,
        date: WHEN,
    })
}

fn pos(block: u32, offset: u32) -> crate::LogicalPos {
    crate::LogicalPos::new(BlockPath::top(block), offset)
}

/// Two plain paragraphs and a `Quote` style (indented).
fn plain() -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(["one".to_string(), "two".to_string()]);
    d.styles.insert(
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
    d
}

/// Run the paragraph command `f` over paragraph `block` the way the
/// editor does (the ONE recorder), with or without review mode.
fn command(
    d: &DocumentTree,
    block: u32,
    review: Option<crate::ReviewStamp<'_>>,
    f: impl FnOnce(&DocumentTree, crate::LogicalPos, crate::LogicalPos) -> Option<DocumentTree>,
) -> DocumentTree {
    d.paragraph_command(pos(block, 0), pos(block, 0), review, f)
        .unwrap_or_else(|| d.clone())
}

fn centre(d: &DocumentTree, block: u32, review: Option<crate::ReviewStamp<'_>>) -> DocumentTree {
    command(d, block, review, |d, s, e| {
        Some(d.set_alignment(s, e, Alignment::Center))
    })
}

/// What a rejection must give back: the style, the direct properties, the
/// list binding (and the resolved view).
fn state(
    p: &crate::Paragraph,
) -> (
    Option<String>,
    ParaProperties,
    ParaProperties,
    Option<crate::ListItem>,
) {
    let mut direct = p.direct_overrides.clone();
    direct.change = None;
    let mut props = p.props.clone();
    props.change = None;
    (p.style_id.clone(), direct, props, p.list_item)
}

#[test]
fn a_tracked_alignment_records_the_paragraph_as_it_was() {
    let d = plain();
    let t = centre(&d, 0, stamp());
    let p = t.nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::Center));
    let c = p.props_change().expect("the change is recorded");
    assert_eq!(c.revision.kind, RevisionKind::FormatChange);
    assert_eq!(
        (c.revision.author.as_str(), c.revision.date.as_str()),
        (ME, WHEN)
    );
    assert_eq!(c.revision.id, None, "an engine-made record has no w:id yet");
    assert_eq!(c.props.alignment, None, "recorded: no alignment of its own");
    assert_eq!(c.style_id, None);
    assert_eq!(p.props.change, p.direct_overrides.change, "props carry it");
    /* Listed once, as a paragraph-formatting row. */
    let entries = t.revision_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].at.slot, RevisionSlot::Props);
    assert_eq!(entries[0].at.path, BlockPath::top(0));
    /* The other paragraph is untouched. */
    assert!(t.nth_paragraph(1).unwrap().props_change().is_none());
}

#[test]
fn without_review_mode_nothing_is_recorded() {
    let t = centre(&plain(), 0, None);
    assert_eq!(
        t.nth_paragraph(0).unwrap().props.alignment,
        Some(Alignment::Center)
    );
    assert!(!t.has_revisions());
}

#[test]
fn a_paragraph_the_command_leaves_alone_records_nothing() {
    let d = centre(&plain(), 0, None);
    /* Already centred: no property changes, no record. */
    let t = centre(&d, 0, stamp());
    assert!(!t.has_revisions());
}

#[test]
fn a_second_change_keeps_the_original_record() {
    let d = plain();
    let t = centre(&d, 0, stamp());
    let t = command(&t, 0, stamp(), |d, s, e| {
        Some(d.set_paragraph_style(s, e, Some("Quote".into())))
    });
    let t = command(&t, 0, stamp(), |d, s, e| {
        Some(d.set_paragraph_indent(s, e, 72.0, 0.0, 0.0))
    });
    let p = t.nth_paragraph(0).unwrap();
    let c = p.props_change().expect("one record");
    assert_eq!(c.style_id, None, "the ORIGINAL style");
    assert_eq!(c.props.alignment, None);
    assert_eq!(c.props.indent, crate::Indent::default());
    assert_eq!(t.revision_entries().len(), 1);
    /* Reject: exactly the paragraph it was. */
    let rejected = t.resolve_all_revisions(false);
    assert!(!rejected.has_revisions());
    assert_eq!(
        state(rejected.nth_paragraph(0).unwrap()),
        state(d.nth_paragraph(0).unwrap())
    );
}

#[test]
fn returning_to_the_recorded_properties_drops_the_record() {
    let d = plain();
    let t = command(&d, 0, stamp(), |d, s, e| {
        Some(d.set_paragraph_indent(s, e, 36.0, 0.0, 0.0))
    });
    assert!(t.has_revisions());
    /* Tracked or not, the indent going back is no change any more. */
    for review in [None, stamp()] {
        let back = command(&t, 0, review, |d, s, e| {
            Some(d.set_paragraph_indent(s, e, 0.0, 0.0, 0.0))
        });
        assert!(!back.has_revisions(), "review {review:?}");
        let p = back.nth_paragraph(0).unwrap();
        assert!(p.props_change().is_none() && p.props.change.is_none());
    }
}

#[test]
fn accept_keeps_and_reject_restores_every_paragraph_command() {
    let mut d = plain();
    /* Paragraph 1 starts in a list, so the level change and "list off"
    have something to act on. */
    d = d
        .toggle_list_on_range_joining(
            pos(1, 0),
            pos(1, 0),
            crate::numbering::ListSynthesisKind::Bullet,
            None,
        )
        .0
        .expect("in a list");
    let stroke = crate::BorderStroke {
        style: crate::BorderStyle::Single,
        size_eighth_pt: 8,
        color: None,
        space_pt: None,
        shadow: false,
        frame: false,
    };
    type Cmd =
        Box<dyn Fn(&DocumentTree, crate::LogicalPos, crate::LogicalPos) -> Option<DocumentTree>>;
    let commands: Vec<(&str, u32, Cmd)> = vec![
        (
            "align",
            0,
            Box::new(|d, s, e| Some(d.set_alignment(s, e, Alignment::Justify))),
        ),
        (
            "direction",
            0,
            Box::new(|d, s, e| Some(d.set_direction(s, e, crate::TextDirection::Rtl))),
        ),
        (
            "indent",
            0,
            Box::new(|d, s, e| Some(d.set_paragraph_indent(s, e, 18.0, 9.0, -12.0))),
        ),
        (
            "tabs",
            0,
            Box::new(|d, s, e| {
                Some(d.set_tab_stops(
                    s,
                    e,
                    vec![crate::TabStopPatch {
                        position_pt: 144.0,
                        kind: crate::TabKind::Right,
                        leader: None,
                    }],
                ))
            }),
        ),
        (
            "style",
            0,
            Box::new(|d, s, e| Some(d.set_paragraph_style(s, e, Some("Quote".into())))),
        ),
        (
            "line spacing",
            0,
            Box::new(|d, s, e| Some(d.set_line_spacing(s, e, 2.0))),
        ),
        (
            "shading",
            0,
            Box::new(|d, s, e| Some(d.set_paragraph_shading(s, e, Some([255, 255, 0, 255])))),
        ),
        (
            "borders",
            0,
            Box::new(move |d, s, e| {
                Some(d.set_paragraph_borders(
                    s,
                    e,
                    Some(crate::CellBorders {
                        top: Some(stroke.clone()),
                        bottom: Some(stroke.clone()),
                        ..Default::default()
                    }),
                ))
            }),
        ),
        (
            "list on",
            0,
            Box::new(|d, s, e| {
                d.toggle_list_on_range_joining(
                    s,
                    e,
                    crate::numbering::ListSynthesisKind::Number,
                    None,
                )
                .0
            }),
        ),
        (
            "list level",
            1,
            Box::new(|d, s, e| d.try_change_list_level_on_range(s, e, 1)),
        ),
        (
            "list off",
            1,
            Box::new(|d, s, e| d.try_clear_list_item_on_range(s, e)),
        ),
    ];
    for (name, block, f) in &commands {
        let t = command(&d, *block, stamp(), f);
        let p = t.nth_paragraph(*block).unwrap();
        assert!(p.props_change().is_some(), "{name}: recorded");
        assert_eq!(t.revision_entries().len(), 1, "{name}: one row");
        let accepted = t.resolve_all_revisions(true);
        assert!(!accepted.has_revisions(), "{name}: accepted");
        assert_eq!(
            state(accepted.nth_paragraph(*block).unwrap()),
            state(p),
            "{name}: accept keeps the change"
        );
        let rejected = t.resolve_all_revisions(false);
        assert!(!rejected.has_revisions(), "{name}: rejected");
        assert_eq!(
            state(rejected.nth_paragraph(*block).unwrap()),
            state(d.nth_paragraph(*block).unwrap()),
            "{name}: reject restores the paragraph"
        );
    }
}

#[test]
fn a_change_read_from_the_file_is_the_record_that_stays() {
    /* `doc()`'s paragraph carries Ann's record (a right-aligned `Quote`
    paragraph); a tracked edit by someone else keeps it (and its bag
    element) — one record, the original. */
    let d = doc();
    let t = command(&d, 0, stamp(), |d, s, e| {
        Some(d.set_line_spacing(s, e, 1.5))
    });
    let p = t.nth_paragraph(0).unwrap();
    let c = p.props_change().expect("kept");
    assert_eq!(c.revision.author, "Ann");
    assert_eq!(c.style_id.as_deref(), Some("Quote"));
    assert_eq!(
        bag(&p.direct_overrides),
        vec![MARK_RPR.to_vec(), CHANGE_XML.to_vec()]
    );
}

#[test]
fn rejecting_list_off_gives_back_the_styles_list_not_a_direct_one() {
    /* A paragraph in the list its STYLE binds (`List Bullet`); a tracked
    "list off" writes Word's direct removal (`numId` 0). Rejecting it must
    bring the style's list back as the style's — never baked in as the
    paragraph's own `<w:numPr>`. */
    let mut d = plain();
    let item = crate::ListItem { num_id: 3, ilvl: 0 };
    d.styles.insert(
        "ListBullet".into(),
        ParagraphStyle {
            id: "ListBullet".into(),
            name: "List Bullet".into(),
            para: ParaProperties {
                list_item: Some(item.into()),
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        },
    );
    let d = d.set_paragraph_style(pos(0, 0), pos(0, 0), Some("ListBullet".into()));
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(
        (p.list_item, p.direct_overrides.list_item),
        (Some(item), None)
    );
    let t = command(&d, 0, stamp(), |d, s, e| {
        d.try_clear_list_item_on_range(s, e)
    });
    let p = t.nth_paragraph(0).unwrap();
    assert_eq!(p.list_item, None);
    assert!(p.props_change().is_some());
    let rejected = t.resolve_all_revisions(false);
    let p = rejected.nth_paragraph(0).unwrap();
    assert_eq!(p.list_item, Some(item), "back in the style's list");
    assert_eq!(p.direct_overrides.list_item, None, "not as a direct numPr");
    assert_eq!(p.direct_list_binding(), None);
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

/// Issue #662 × #747 — the RUN half of a tracked style application:
/// `ApplyStyle` resets the direct character formatting covering most of
/// the paragraph (`Gal` typed at 28 pt, its mark too). With review mode on
/// that reset records each changed run's / the mark's old formatting (the
/// `ApplyFormatting` recorders: the bold word records its own bold 28 pt),
/// so Reject restores the 28 pt with the style; text the reset left alone
/// records nothing.
#[test]
fn a_tracked_style_application_records_the_formatting_it_resets() {
    let size = |pt: f32| crate::SpanStyle {
        font_size: Some(pt),
        font_size_cs: Some(pt),
        ..crate::SpanStyle::default()
    };
    let mut d = plain();
    d.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            run: size(20.0),
            ..ParagraphStyle::default()
        },
    );
    /* "Gal big xy": "Gal big" at 28 pt (the mark too — 8 of 11 counted
    characters, so the reset takes it), "big" also bold, " xy" plain. */
    let mut blocks = d.blocks.clone();
    if let Some(crate::Block::Paragraph(p)) = blocks.get_mut(0) {
        p.text = "Gal big xy".into();
        let bold28 = crate::SpanStyle {
            bold: Some(true),
            bold_cs: Some(true),
            ..size(28.0)
        };
        p.spans = vec![
            crate::StyleRun {
                start: 0,
                end: 4,
                style: size(28.0),
            },
            crate::StyleRun {
                start: 4,
                end: 7,
                style: bold28,
            },
        ];
        p.mark_style = Some(Box::new(size(28.0)));
    }
    d.blocks = blocks;
    let t = command(&d, 0, stamp(), |d, s, e| {
        Some(d.set_paragraph_style(s, e, Some("Heading1".into())))
    });
    let p = t.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(0).font_size, None, "the reset took the 28 pt");
    assert_eq!(
        p.style_at(5).bold,
        Some(true),
        "the bold word keeps its bold"
    );
    assert!(p.props_change().is_some(), "the style change is recorded");
    let runs: Vec<(u32, u32, Option<f32>)> = p
        .revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::FormatChange)
        .map(|r| {
            (
                r.start,
                r.end,
                r.prev_attrs.as_ref().and_then(|s| s.font_size),
            )
        })
        .collect();
    assert_eq!(
        runs,
        vec![(0, 4, Some(28.0)), (4, 7, Some(28.0))],
        "the plain \" xy\" records nothing"
    );
    let mark: Vec<Option<f32>> = p
        .mark_revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::FormatChange)
        .map(|r| r.prev_attrs.as_ref().and_then(|s| s.font_size))
        .collect();
    assert_eq!(mark, vec![Some(28.0)], "the mark records its 28 pt");
    /* Reject all: the style AND the 28 pt come back. */
    let rejected = t.resolve_all_revisions(false);
    assert!(!rejected.has_revisions());
    let r = rejected.nth_paragraph(0).unwrap();
    let o = d.nth_paragraph(0).unwrap();
    assert_eq!(r.style_id, None);
    assert_eq!(
        (
            r.style_at(0).font_size,
            r.style_at(5).font_size,
            r.style_at(5).bold
        ),
        (Some(28.0), Some(28.0), Some(true))
    );
    assert_eq!(
        r.mark_style.as_deref().and_then(|m| m.font_size),
        o.mark_style.as_deref().and_then(|m| m.font_size)
    );
    /* Accept all: Heading 1 with the reset, nothing pending. */
    let accepted = t.resolve_all_revisions(true);
    assert!(!accepted.has_revisions());
    let a = accepted.nth_paragraph(0).unwrap();
    assert_eq!(a.style_id.as_deref(), Some("Heading1"));
    assert_eq!(a.style_at(0).font_size, None);
    /* Untracked, the reset records nothing. */
    let plain_apply = command(&d, 0, None, |d, s, e| {
        Some(d.set_paragraph_style(s, e, Some("Heading1".into())))
    });
    assert!(!plain_apply.has_revisions());
}
