//! Issue #1073 — stops add up over the styles, and a command stores only what
//! the paragraph says itself.

use super::*;
use crate::{Block, BlockPath, LineHeight, ParaProperties, ParagraphStyle, StyleChange};

fn stop(position_pt: f32, kind: TabKind) -> TabStop {
    TabStop {
        position_pt,
        kind,
        ..Default::default()
    }
}

fn dotted(position_pt: f32) -> TabStop {
    TabStop {
        leader: TabLeader::Dot,
        ..stop(position_pt, TabKind::Right)
    }
}

fn clear(position_pt: f32) -> TabStop {
    stop(position_pt, TabKind::Clear)
}

const CENTER: TabKind = TabKind::Center;
const RIGHT: TabKind = TabKind::Right;
const LEFT: TabKind = TabKind::Left;

fn style(id: &str, based_on: Option<&str>, tab_stops: Vec<TabStop>) -> (String, ParagraphStyle) {
    let style = ParagraphStyle {
        id: id.into(),
        based_on: based_on.map(str::to_owned),
        para: ParaProperties {
            tab_stops,
            ..Default::default()
        },
        ..Default::default()
    };
    (id.to_owned(), style)
}

/// One paragraph in "Header", whose style has Word's two stops, and "Narrow"
/// based on it, which takes the right one away.
fn header_document() -> DocumentTree {
    let mut doc = DocumentTree::from_text("left\tmiddle\tright");
    doc.styles.extend([
        style(
            "Header",
            None,
            vec![stop(234.0, CENTER), stop(468.0, RIGHT)],
        ),
        style("Narrow", Some("Header"), vec![clear(468.0), dotted(400.0)]),
    ]);
    doc.set_paragraph_style(at(0), at(0), Some("Header".into()))
}

fn at(block: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), 0)
}

fn para(doc: &DocumentTree) -> &Paragraph {
    doc.blocks[0].as_paragraph().expect("a paragraph")
}

fn seen(doc: &DocumentTree) -> Vec<TabStop> {
    shown(&para(doc).props.tab_stops).copied().collect()
}

fn own(doc: &DocumentTree) -> &[TabStop] {
    &para(doc).direct_overrides.tab_stops
}

/// The whole list, as the ruler sends it: positions and kinds.
fn patches(stops: &[TabStop]) -> Vec<TabStopPatch> {
    stops
        .iter()
        .map(|s| TabStopPatch {
            position_pt: s.position_pt,
            kind: s.kind,
            leader: None,
        })
        .collect()
}

fn set(doc: &DocumentTree, stops: &[TabStop]) -> DocumentTree {
    doc.try_set_tab_stops(at(0), at(0), patches(stops))
        .expect("a change")
}

#[test]
fn a_level_adds_its_stops_and_clears_those_it_names() {
    let below = vec![stop(234.0, CENTER), stop(468.0, RIGHT)];
    let own = vec![clear(468.0), stop(100.0, LEFT), stop(234.0, LEFT)];
    assert_eq!(
        over(below.clone(), own.clone()),
        [stop(100.0, LEFT), stop(234.0, LEFT), clear(468.0)]
    );
    assert_eq!(over(below.clone(), Vec::new()), below);
    assert_eq!(over(Vec::new(), own.clone()), own, "as it was written");
}

#[test]
fn past_the_most_a_paragraph_can_have_its_own_stops_stay() {
    let row = |from: usize| -> Vec<TabStop> {
        let positions = (0..MAX_TAB_STOPS).map(|i| (from + i) as f32);
        positions.map(|p| stop(p, LEFT)).collect()
    };
    let (below, own) = (row(0), row(200));
    assert_eq!(over(below.clone(), own.clone()), own);
    let named = own_for(&own, &below, &[]);
    assert_eq!(named, own, "no room to clear the others");
}

#[test]
fn a_paragraph_has_the_stops_of_every_style_of_its_chain() {
    let doc = header_document();
    assert_eq!(seen(&doc), [stop(234.0, CENTER), stop(468.0, RIGHT)]);
    assert!(own(&doc).is_empty(), "they are the style's");
    let narrow = doc.set_paragraph_style(at(0), at(0), Some("Narrow".into()));
    assert_eq!(seen(&narrow), [stop(234.0, CENTER), dotted(400.0)]);
    let plain = narrow.set_paragraph_style(at(0), at(0), None);
    assert!(seen(&plain).is_empty());
}

#[test]
fn a_stop_put_in_is_the_paragraphs_and_the_others_stay_the_styles() {
    let doc = header_document();
    let new = [stop(100.0, LEFT), stop(234.0, CENTER), stop(468.0, RIGHT)];
    let edited = set(&doc, &new);
    assert_eq!(seen(&edited), new);
    assert_eq!(own(&edited), [stop(100.0, LEFT)]);
    /* Asking for what is shown is no change, whoever gives the stops. */
    assert!(
        edited
            .try_set_tab_stops(at(0), at(0), patches(&new))
            .is_none()
    );
    /* It goes along to another style, which gives the rest. */
    let narrow = edited.set_paragraph_style(at(0), at(0), Some("Narrow".into()));
    assert_eq!(
        seen(&narrow),
        [stop(100.0, LEFT), stop(234.0, CENTER), dotted(400.0)]
    );
}

#[test]
fn a_stop_taken_away_is_cleared_and_comes_back_to_the_styles() {
    let doc = header_document();
    let one = set(&doc, &[stop(234.0, CENTER)]);
    assert_eq!(seen(&one), [stop(234.0, CENTER)]);
    assert_eq!(own(&one), [clear(468.0)]);
    let moved = set(&one, &[stop(250.0, CENTER)]);
    assert_eq!(
        own(&moved),
        [clear(234.0), stop(250.0, CENTER), clear(468.0)]
    );
    let none = set(&moved, &[]);
    assert!(seen(&none).is_empty());
    assert_eq!(own(&none), [clear(234.0), clear(468.0)]);
    let back = set(&none, &[stop(234.0, CENTER), stop(468.0, RIGHT)]);
    assert_eq!(para(&back).props, para(&doc).props);
    assert!(own(&back).is_empty(), "nothing of its own is left");
}

#[test]
fn another_kind_at_the_styles_position_is_the_paragraphs() {
    let doc = header_document();
    let left = [stop(234.0, LEFT), stop(468.0, RIGHT)];
    let edited = set(&doc, &left);
    assert_eq!(
        (seen(&edited), own(&edited)),
        (left.to_vec(), &left[..1]),
        "it replaces the style's stop: no clear entry beside it"
    );
}

/// What a paragraph says stands though it changes nothing: a stop it repeats
/// after its style, a cleared position no style names (it can be its list
/// level's).
#[test]
fn an_edit_keeps_what_the_paragraph_said_before() {
    let mut doc = header_document();
    let had = vec![stop(468.0, RIGHT), clear(36.0)];
    let mut p = para(&doc).clone();
    p.direct_overrides.tab_stops = had.clone();
    doc.style_cascade().recompute(&mut p, &doc.style_defaults);
    doc.blocks.set(0, Block::Paragraph(p));
    let same = [stop(234.0, CENTER), stop(468.0, RIGHT)];
    assert_eq!(seen(&doc), same);
    assert!(
        doc.try_set_tab_stops(at(0), at(0), patches(&same))
            .is_none()
    );
    let more = set(&doc, &[same[0], stop(300.0, LEFT), same[1]]);
    assert_eq!(
        own(&more),
        [clear(36.0), stop(300.0, LEFT), stop(468.0, RIGHT)]
    );
    /* A stop where it had cleared one ends that. */
    let there = set(&doc, &[stop(36.0, LEFT), same[0], same[1]]);
    assert_eq!(own(&there), [stop(36.0, LEFT), stop(468.0, RIGHT)]);
}

/// Issue #145 — the ruler does not name leaders. A stop put in front of a
/// dotted one used to take its dots, and the dotted one lost them.
#[test]
fn every_stop_keeps_its_own_leader() {
    let doc = set(&header_document(), &[]);
    let dots = |d: &DocumentTree| -> Vec<(f32, bool)> {
        let stops = seen(d).into_iter();
        stops
            .map(|s| (s.position_pt, s.leader == TabLeader::Dot))
            .collect()
    };
    let named = TabStopPatch {
        leader: Some(TabLeader::Dot),
        ..patches(&[stop(420.0, RIGHT)])[0]
    };
    let one = doc.set_tab_stops(at(0), at(0), vec![named]);
    let two = set(&one, &[stop(100.0, LEFT), stop(420.0, RIGHT)]);
    assert_eq!(dots(&two), [(100.0, false), (420.0, true)]);
    /* Dragged past each other. */
    let past = set(&two, &[stop(420.0, RIGHT), stop(440.0, LEFT)]);
    assert_eq!(dots(&past), [(420.0, true), (440.0, false)]);
    let moved = set(&two, &[stop(50.0, RIGHT), stop(100.0, LEFT)]);
    assert_eq!(dots(&moved), [(50.0, true), (100.0, false)]);
}

#[test]
fn a_style_edited_or_entered_after_keeps_the_stops() {
    let doc = set(&header_document(), &[stop(234.0, CENTER)]);
    let spaced = ParaProperties {
        line_height: Some(LineHeight::Auto { twips: 480 }),
        ..Default::default()
    };
    let edited = doc
        .try_modify_style("Header", Some(spaced), None, None, None)
        .expect("the style is there");
    assert_eq!(seen(&edited), [stop(234.0, CENTER)]);
    assert_eq!(own(&edited), own(&doc));
    let split = edited.split_paragraph(LogicalPos::new(BlockPath::top(0), 4));
    for block in split.blocks.iter() {
        let p = block.as_paragraph().expect("a paragraph");
        assert_eq!(p.direct_overrides.tab_stops, [clear(468.0)]);
        assert_eq!(p.props.tab_stops, [stop(234.0, CENTER), clear(468.0)]);
    }
}

/// A session of a build that did not read a style's stops gets them from the
/// file, the paragraphs in the style with it.
#[test]
fn an_older_sessions_styles_are_completed() {
    let whole = set(&header_document(), &[stop(100.0, LEFT), stop(468.0, RIGHT)]);
    let mut old = whole.clone();
    for style in old.styles.values_mut() {
        style.para.tab_stops.clear();
    }
    let mut p = para(&old).clone();
    p.props.tab_stops = p.direct_overrides.tab_stops.clone();
    old.blocks.set(0, Block::Paragraph(p));
    let file = |id: Option<&str>| -> Vec<TabStop> {
        let style = id.and_then(|id| whole.styles.get(id));
        style.map_or_else(Vec::new, |s| s.para.tab_stops.clone())
    };
    old.complete_style_tab_stops(file);
    assert_eq!(old.styles, whole.styles);
    assert_eq!(para(&old).props, para(&whole).props);
}

/// Every story shows a changed style: the header, a cell in a cell, a note, a
/// text box beside the text (issue #1073: the last two kept the old look).
#[test]
fn an_edited_style_reaches_every_story() {
    let mut doc = header_document();
    let line = || {
        let mut p = para(&header_document()).clone();
        p.text = "a\tb".into();
        p
    };
    let table = |inside: Block| {
        let cell = crate::TableCell {
            blocks: vec![inside, Block::Paragraph(line())],
            ..Default::default()
        };
        let row = crate::TableRow {
            cells: vec![cell],
            ..Default::default()
        };
        Block::Table(crate::Table {
            rows: vec![row].into(),
            ..Default::default()
        })
    };
    let mut host = line();
    host.text = "\u{FFFC}".into();
    host.inline_objects.push(crate::InlineObject {
        at: 0,
        kind: crate::InlineKind::TextBox {
            story: Box::new(crate::TextBoxStory {
                body: vec![Block::Paragraph(line())],
                ..Default::default()
            }),
            width_emu: 900_000,
            height_emu: 300_000,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    doc.blocks.push_back(Block::Paragraph(host));
    doc.blocks.push_back(table(table(Block::Paragraph(line()))));
    doc.headers
        .insert("rId1".into(), vec![Block::Paragraph(line())]);
    let note = crate::NoteStory {
        id: 2,
        body: vec![Block::Paragraph(line())],
        ..Default::default()
    };
    doc.footnote_stories.insert(2, note);
    let wide = ParaProperties {
        tab_stops: vec![dotted(500.0)],
        ..Default::default()
    };
    let edited = doc
        .try_modify_style("Header", Some(wide), None, None, None)
        .expect("the style is there");
    let mut found = 0;
    for (story, blocks) in edited.stories() {
        crate::nesting::for_each_paragraph_nested(blocks, &mut |_, p| {
            if p.style_id.is_some() {
                found += 1;
                let last = p.props.tab_stops.last();
                assert_eq!(last, Some(&dotted(500.0)), "{story:?}");
            }
        });
    }
    assert_eq!(found, 7);
}

/// A contents table takes the page numbers' stop from its style, and gives the
/// entry one of its own only where the style has none.
#[test]
fn contents_entries_use_the_stops_of_their_style() {
    let mut doc = DocumentTree::from_text("Introduction");
    let p = Paragraph {
        style_id: Some("Heading1".into()),
        ..para(&doc).clone()
    };
    doc.blocks.set(0, Block::Paragraph(p));
    let entry = |doc: &DocumentTree| {
        let (doc, _) = doc
            .insert_toc_at(&at(0), &crate::TocSwitches::default())
            .expect("a table");
        let (doc, changed) = doc.regenerate_tocs(&|_| Some("1".into()));
        assert!(changed);
        para(&doc).clone()
    };
    let without = entry(&doc);
    let right = without.direct_overrides.tab_stops[0];
    assert_eq!((right.kind, right.leader), (RIGHT, TabLeader::Dot));
    doc.styles
        .extend([style("TOC1", None, vec![dotted(400.0)])]);
    let with = entry(&doc);
    assert_eq!(with.text, "Introduction\t1");
    assert!(with.direct_overrides.tab_stops.is_empty());
    assert_eq!(with.props.tab_stops, [dotted(400.0)]);
}

/// Issue #1375 — "Edit style" says all the stops a style is to show. The style
/// keeps what it does not have from the one it is based on, and takes away what
/// that one gives and nobody wants.
#[test]
fn a_style_is_given_exactly_the_stops_asked_for() {
    let doc = header_document();
    let ask = |doc: &DocumentTree, id: &str, stops: &[TabStop]| {
        let change = StyleChange {
            tab_stops: Some(patches(stops)),
            ..Default::default()
        };
        doc.try_change_style(id, change).expect("no refusal")
    };
    let of = |doc: &DocumentTree, id: &str| {
        let look = doc.style_paragraph_look(id).expect("a paragraph style");
        shown(&look.tab_stops).copied().collect::<Vec<_>>()
    };
    let narrow = [stop(234.0, CENTER), dotted(400.0)];
    assert_eq!(of(&doc, "Narrow"), narrow);
    let shown_already = ask(&doc, "Narrow", &narrow);
    assert!(shown_already.is_none(), "nothing to write");

    let wanted = [stop(72.0, LEFT), dotted(400.0), stop(468.0, RIGHT)];
    let next = ask(&doc, "Narrow", &wanted).expect("a change");
    assert_eq!(of(&next, "Narrow"), wanted);
    assert_eq!(
        next.styles["Narrow"].para.tab_stops,
        [stop(72.0, LEFT), clear(234.0), dotted(400.0)],
        "the right one is the Header style's again"
    );
    assert_eq!(next.styles["Header"], doc.styles["Header"]);

    let bare = ask(&doc, "Header", &[]).expect("a change");
    assert!(bare.styles["Header"].para.tab_stops.is_empty());
    assert!(seen(&bare).is_empty(), "nor has a paragraph in it one");
    assert_eq!(of(&bare, "Narrow"), [dotted(400.0)]);

    /* Another base and other stops in one step: what was asked for is over what
    the new base gives. */
    let change = StyleChange {
        based_on: Some(None),
        tab_stops: Some(patches(&wanted)),
        ..Default::default()
    };
    let alone = doc.try_change_style("Narrow", change).expect("no refusal");
    let alone = alone.expect("a change");
    assert_eq!(of(&alone, "Narrow"), wanted);
    let own = &alone.styles["Narrow"].para.tab_stops;
    assert!(own.contains(&stop(468.0, RIGHT)), "{own:?}");
}
