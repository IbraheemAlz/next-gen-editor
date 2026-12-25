//! Issue #294 — what the paragraph that Enter at the end of a heading begins
//! takes of the heading, and what it does not.

use super::*;
use crate::numbering::ListSynthesisKind;

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn bag(fragments: &[&[u8]]) -> Option<Box<GrabBag>> {
    let fragments = fragments.iter().map(|f| f.to_vec()).collect();
    Some(Box::new(GrabBag { fragments }))
}

const FRAME: &[u8] = b"<w:framePr w:wrap=\"around\"/>";
const WIDOWS: &[u8] = b"<w:widowControl w:val=\"0\"/>";
/// How the file spells the mark of a heading.
const MARK: &[u8] = b"<w:rPr><w:b/><w:noProof/><w:kern w:val=\"28\"/></w:rPr>";
const NO_PROOF: &[u8] = b"<w:noProof/>";
const KERN: &[u8] = b"<w:kern w:val=\"28\"/>";
const BRITISH: &[u8] = b"<w:lang w:val=\"en-GB\"/>";

fn british() -> Option<Box<Lang>> {
    let val = Some("en-GB".into());
    Some(Box::new(Lang {
        val,
        ..Lang::default()
    }))
}

/// Everything a run can look like.
fn loud() -> SpanStyle {
    SpanStyle {
        font_size: Some(36.0),
        font_size_cs: Some(36.0),
        color: Some([192, 0, 0, 255]),
        bold: Some(true),
        italic: Some(true),
        underline: Some(UnderlineStyle::Single),
        highlight: Some([255, 255, 0, 255]),
        bg_color: Some([0, 255, 0, 255]),
        char_style: Some("Emphasis".into()),
        caps: Some(true),
        lang: british(),
        ..Default::default()
    }
}

/// Everything a paragraph can say for itself, but no direction and no list.
fn direct() -> ParaProperties {
    ParaProperties {
        alignment: Some(Alignment::Center),
        indent: Indent {
            start_twips: 720,
            end_twips: 360,
            ..Default::default()
        },
        spacing: Spacing {
            before_twips: 480,
            after_twips: 240,
        },
        line_height: Some(LineHeight::Exact { twips: 600 }),
        keep_lines: Some(true),
        page_break_before: Some(true),
        shading: Some([255, 230, 153, 255]),
        borders: Some(CellBorders {
            bottom: Some(BorderStroke {
                size_eighth_pt: 12,
                ..Default::default()
            }),
            ..Default::default()
        }),
        tab_stops: vec![TabStop {
            position_pt: 72.0,
            kind: TabKind::Left,
            leader: TabLeader::None,
        }],
        grab_bag: bag(&[FRAME, WIDOWS, MARK]),
        ..Default::default()
    }
}

/// `texts` in "Heading1" (centred by nothing but the direct properties, 20 pt,
/// kept with the next one, numbered with `list`), followed by "Normal" (160
/// twips behind it). Every one formatted as loudly as can be.
fn headings(texts: &[&str]) -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    let normal = ParagraphStyle {
        id: "Normal".into(),
        name: "Normal".into(),
        is_default: true,
        para: ParaProperties {
            spacing: Spacing {
                before_twips: 0,
                after_twips: 160,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let heading = ParagraphStyle {
        id: "Heading1".into(),
        name: "heading 1".into(),
        based_on: Some("Normal".into()),
        next: Some("Normal".into()),
        para: ParaProperties {
            keep_next: Some(true),
            ..Default::default()
        },
        run: SpanStyle {
            font_size: Some(20.0),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Normal".into(), normal);
    d.styles.insert("Heading1".into(), heading);
    let count = texts.len();
    (0..count).fold(d, |d, i| {
        edit(&d, i, |p| {
            p.style_id = Some("Heading1".into());
            p.direct_overrides = direct();
            *p = p.apply_style(0, p.text.len() as u32, loud());
            p.mark_style = Some(Box::new(SpanStyle {
                grab_bag: bag(&[NO_PROOF, KERN]),
                ..loud()
            }));
        })
    })
}

/// `d` with `f` run on block `at`, its cascade settled after.
fn edit(d: &DocumentTree, at: usize, f: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut blocks = d.blocks.clone();
    if let Some(Block::Paragraph(p)) = blocks.get_mut(at) {
        f(p);
        d.style_cascade().recompute(p, &d.style_defaults);
    }
    d.with_blocks(blocks).with_list_markers_refreshed()
}

fn para(d: &DocumentTree, at: u32) -> &Paragraph {
    d.nth_paragraph(at).expect("a paragraph")
}

/// What a paragraph says itself, its unmodeled children apart.
fn says(p: &Paragraph) -> ParaProperties {
    ParaProperties {
        grab_bag: None,
        ..p.direct_overrides.clone()
    }
}

#[test]
fn nothing_of_the_heading_goes_along() {
    for text in ["Title", ""] {
        let d = headings(&[text, "next"]);
        let was = para(&d, 0).clone();
        let end = text.len() as u32;
        assert_eq!(d.next_style_at(&pos(0, end)).as_deref(), Some("Normal"));
        let out = d.split_paragraph(pos(0, end));
        assert_eq!(out.paragraph_count(), 3);

        let new = para(&out, 1);
        assert_eq!(new.text, "");
        assert_eq!(new.style_id.as_deref(), Some("Normal"));
        assert_eq!(says(new), ParaProperties::default(), "{text:?}");
        assert_eq!(new.props.spacing.after_twips, 160, "Normal's own gap");
        assert_eq!(new.props.keep_next, None);
        /* Of its letters the language alone, of its mark also the proofing. */
        let language = SpanStyle {
            lang: british(),
            grab_bag: bag(&[if text.is_empty() { NO_PROOF } else { BRITISH }]),
            ..Default::default()
        };
        assert_eq!(new.mark_style.as_deref(), Some(&language), "{text:?}");
        assert_eq!(out.typing_style_at(&pos(1, 0)), language);
        for kept in [&new.direct_overrides.grab_bag, &new.props.grab_bag] {
            assert_eq!(*kept, bag(&[FRAME, MARK]), "the frame, not the widows");
        }

        /* The heading is what it was, and so is what stood behind it. */
        let heading = para(&out, 0);
        assert_eq!(heading.text, text);
        assert_eq!(heading.style_id, was.style_id);
        assert_eq!(heading.direct_overrides, was.direct_overrides);
        assert_eq!(heading.spans, was.spans);
        assert_eq!(heading.mark_style, was.mark_style);
        assert_eq!(para(&out, 2).text, "next");
    }
}

#[test]
fn the_start_and_the_middle_of_a_heading_keep_it_on_both_sides() {
    let d = headings(&["Title"]);
    let was = para(&d, 0).clone();
    for at in [0, 2] {
        assert_eq!(d.next_style_at(&pos(0, at)), None);
        let out = d.split_paragraph(pos(0, at));
        for half in 0..2 {
            let p = para(&out, half);
            assert_eq!(p.style_id.as_deref(), Some("Heading1"), "{at}/{half}");
            assert_eq!(p.direct_overrides, was.direct_overrides, "{at}/{half}");
            /* The empty one looks like the letter it was made in front of. */
            let mark = match (at, half) {
                (0, 0) => was.style_at(0),
                _ => was.mark_look(),
            };
            assert_eq!(p.mark_style.as_deref(), Some(&mark), "{at}/{half}");
        }
    }
}

#[test]
fn a_style_that_names_no_other_one_goes_on_with_its_formatting() {
    for next in [None, Some("Heading1"), Some("Nowhere")] {
        let mut d = headings(&["Title"]);
        let heading = d.styles.get_mut("Heading1").expect("the style");
        heading.next = next.map(str::to_owned);
        assert_eq!(d.next_style_at(&pos(0, 5)), None, "{next:?}");
        let out = d.split_paragraph(pos(0, 5));
        let new = para(&out, 1);
        assert_eq!(new.style_id.as_deref(), Some("Heading1"));
        assert_eq!(new.direct_overrides, para(&d, 0).direct_overrides);
        assert_eq!(new.mark_look(), para(&d, 0).style_at(0));
    }
}

#[test]
fn a_heading_that_runs_from_right_to_left_is_followed_by_such_a_paragraph() {
    let rtl = Some(TextDirection::Rtl);
    let d = edit(&headings(&["Title"]), 0, |p| {
        p.direct_overrides.direction = rtl;
    });
    let out = d.split_paragraph(pos(0, 5));
    let new = para(&out, 1);
    let only_direction = ParaProperties {
        direction: rtl,
        ..Default::default()
    };
    assert_eq!(says(new), only_direction);
    assert_eq!(new.props.direction, rtl);

    /* The heading style's direction is the style's. */
    let mut d = headings(&["Title"]);
    let heading = d.styles.get_mut("Heading1").expect("the style");
    heading.para.direction = rtl;
    let d = edit(&d, 0, |_| {});
    assert_eq!(para(&d, 0).props.direction, rtl);
    let out = d.split_paragraph(pos(0, 5));
    assert_eq!(para(&out, 1).props.direction, None);
}

#[test]
fn a_list_of_the_headings_own_goes_on_and_nothing_else_of_a_list() {
    let mut d = headings(&["Title"]);
    let num_id = d.numbering_mut().start_new_list(ListSynthesisKind::Number);
    let own = Some(NumPr {
        num_id: Some(num_id),
        ilvl: Some(1),
    });
    let split = |d: &DocumentTree, binding: Option<NumPr>| {
        edit(d, 0, |p| p.direct_overrides.list_item = binding).split_paragraph(pos(0, 5))
    };
    let listed = split(&d, own);
    let new = para(&listed, 1);
    let only_list = ParaProperties {
        list_item: own,
        ..Default::default()
    };
    assert_eq!(says(new), only_list);
    let at = ListItem { num_id, ilvl: 1 };
    assert_eq!(new.list_item, Some(at));
    assert!(new.resolved_marker.is_some(), "the next item");
    assert!(new.resolved_list_indent.is_some(), "the level's indent");

    /* The heading STYLE's list; a level within it; and its removal: words
    about a list the new paragraph is not in. */
    let heading = d.styles.get_mut("Heading1").expect("the style");
    heading.para.list_item = Some(ListItem { num_id, ilvl: 0 }.into());
    let level = NumPr {
        num_id: None,
        ilvl: Some(2),
    };
    for binding in [None, Some(level), Some(NumPr::NO_LIST)] {
        let out = split(&d, binding);
        let new = para(&out, 1);
        assert_eq!(says(new), ParaProperties::default(), "{binding:?}");
        assert_eq!(new.list_item, None, "{binding:?}");
        assert_eq!(new.resolved_marker, None);
        assert_eq!(new.resolved_list_indent, None);
    }
}

#[test]
fn hidden_text_behind_the_caret_is_no_text_of_the_heading() {
    let hide = SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let d = headings(&["Title draft"]).apply_style(pos(0, 5), pos(0, 11), hide);
    let out = d.split_paragraph(pos(0, 5));
    assert_eq!(para(&out, 0).text, "Title draft", "it stays where it is");
    let new = para(&out, 1);
    assert_eq!(new.style_id.as_deref(), Some("Normal"));
    assert_eq!(says(new), ParaProperties::default());
    assert_eq!(new.mark_style.as_deref().and_then(|m| m.vanish), None);
}

/// A recorded Enter: what a rejection puts together again is the heading.
#[test]
fn reject_all_gives_the_heading_back() {
    for text in ["Title", ""] {
        let d = headings(&[text]);
        let was = para(&d, 0).clone();
        let end = text.len() as u32;
        let out = d.tracked_split_paragraph(pos(0, end), "Reviewer", "2026-12-24T10:00:00Z");
        let new = para(&out, 1);
        assert_eq!(new.style_id.as_deref(), Some("Normal"));
        let unrecorded = ParaProperties {
            change: None,
            ..says(new)
        };
        assert_eq!(unrecorded, ParaProperties::default());
        assert!(new.props_change().is_some(), "{text:?}: recorded");
        assert_eq!(out.typing_style_at(&pos(1, 0)).font_size, None);

        let back = out.resolve_all_revisions(false);
        assert_eq!(back.paragraph_count(), 1, "{text:?}");
        let p = para(&back, 0);
        assert_eq!(p.text, text);
        assert_eq!(p.style_id, was.style_id);
        assert_eq!(p.direct_overrides, was.direct_overrides, "{text:?}");
        assert_eq!(p.props, was.props, "{text:?}");
        assert_eq!(p.spans, was.spans);
        assert_eq!(p.mark_style, was.mark_style, "{text:?}");
        assert!(p.mark_revisions.is_empty());
        assert!(back.revision_entries().is_empty());
    }
}

/// Issue #1158 — the same behind a heading that is new itself: a rejection
/// leaves nothing of it but the mark. The size its style has as well, said by
/// the mark, does not go along behind it.
#[test]
fn reject_all_gives_a_new_heading_its_mark_back() {
    const WHEN: &str = "2026-12-24T10:00:00Z";
    let like_the_style = SpanStyle {
        font_size: Some(20.0),
        ..Default::default()
    };
    for mark in [loud(), like_the_style] {
        let (author, date) = ("Reviewer".to_string(), WHEN.to_string());
        let d = headings(&[""]).tracked_insert_text(pos(0, 0), "Title", author, date);
        let d = edit(&d, 0, |p| p.mark_style = Some(Box::new(mark)));
        let was = para(&d, 0).clone();
        let out = d.tracked_split_paragraph(pos(0, 5), "Reviewer", WHEN);
        assert_eq!(para(&out, 1).style_id.as_deref(), Some("Normal"));
        assert_eq!(out.typing_style_at(&pos(1, 0)).font_size, None);

        let back = out.resolve_all_revisions(false);
        assert_eq!(back.paragraph_count(), 1);
        let p = para(&back, 0);
        assert_eq!((p.text.as_str(), &p.style_id), ("", &was.style_id));
        assert_eq!(p.mark_style, was.mark_style);
        assert_eq!(p.direct_overrides, was.direct_overrides);
        assert!(back.revision_entries().is_empty());
    }
}
