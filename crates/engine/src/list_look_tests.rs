//! Issues #885 / #886 / #916 — the look, the stops and the hiding of a list
//! item's number.

use super::*;
use crate::numbering::AbstractNum;
use crate::numbering::NumInstance;
use crate::{Block, CharacterStyle, DocumentTree, FontFamily, ListItem, TabKind, UnderlineStyle};

const RED: [u8; 4] = [0xC0, 0, 0, 255];
const GREEN: [u8; 4] = [0, 0xB0, 0x50, 255];

/// A document of list items of one list whose level 0 is `level`; one
/// paragraph per mark style.
fn list(level: LvlDef, marks: &[Option<SpanStyle>]) -> DocumentTree {
    let items = marks.iter().map(|mark| {
        Block::Paragraph(Paragraph {
            text: "text".into(),
            list_item: Some(ListItem { num_id: 1, ilvl: 0 }),
            mark_style: mark.clone().map(Box::new),
            ..Default::default()
        })
    });
    let mut doc = DocumentTree::from_blocks(items);
    let defs = doc.numbering_mut();
    defs.abstract_nums.insert(
        1,
        AbstractNum {
            id: 1,
            levels: vec![level],
        },
    );
    defs.num_instances.insert(
        1,
        NumInstance {
            num_id: 1,
            abstract_num_id: 1,
            overrides: Vec::new(),
        },
    );
    doc.with_list_markers_refreshed()
}

fn paragraph(doc: &DocumentTree, i: usize) -> &Paragraph {
    doc.blocks[i].as_paragraph().expect("a paragraph")
}

fn look(doc: &DocumentTree, i: usize) -> SpanStyle {
    let p = paragraph(doc, i);
    let cascade = doc.style_cascade();
    let base = cascade.run(&doc.style_run_defaults, p.style_id.as_deref());
    cascade.marker_style(&base, p, doc.numbering.level_of(p))
}

fn decimal() -> LvlDef {
    LvlDef {
        lvl_text: "%1.".into(),
        ..Default::default()
    }
}

/// Word's page of 2026-12-24: a green italic mark makes the number green and
/// italic, a level of bold red 14 pt wins over it, property by property.
#[test]
fn the_number_looks_like_the_mark_and_the_level_wins() {
    let mark = SpanStyle {
        italic: Some(true),
        color: Some(GREEN),
        font_size: Some(20.0),
        ..Default::default()
    };
    let plain = list(decimal(), &[None, Some(mark.clone())]);
    assert_eq!(look(&plain, 0), SpanStyle::default());
    let number = look(&plain, 1);
    assert_eq!(number.italic, Some(true));
    assert_eq!(number.color, Some(GREEN));
    assert_eq!(number.font_size, Some(20.0));

    let level = LvlDef {
        marker_style: Some(Box::new(SpanStyle {
            bold: Some(true),
            color: Some(RED),
            font_size: Some(14.0),
            ..Default::default()
        })),
        ..decimal()
    };
    let number = look(&list(level, &[Some(mark)]), 0);
    assert_eq!(number.bold, Some(true));
    assert_eq!(number.color, Some(RED));
    assert_eq!(number.font_size, Some(14.0));
    assert_eq!(number.italic, Some(true), "what the level leaves open");
}

/// The mark's underline stays under the mark; a level can ask for one.
#[test]
fn only_the_level_underlines_a_number() {
    let line = SpanStyle {
        underline: Some(UnderlineStyle::Single),
        ..Default::default()
    };
    let by_mark = list(decimal(), &[Some(line.clone())]);
    assert_eq!(look(&by_mark, 0).underline, None);
    let level = LvlDef {
        marker_style: Some(Box::new(line)),
        ..decimal()
    };
    assert_eq!(
        look(&list(level, &[None]), 0).underline,
        Some(UnderlineStyle::Single)
    );
}

/// Both may name a character style; the level's is the one that counts.
#[test]
fn a_character_style_formats_the_number() {
    let named = |id: &str| SpanStyle {
        char_style: Some(id.into()),
        ..Default::default()
    };
    let level = LvlDef {
        marker_style: Some(Box::new(named("Red"))),
        ..decimal()
    };
    let mut doc = list(level, &[Some(named("Green"))]);
    for (id, color) in [("Red", RED), ("Green", GREEN)] {
        let style = CharacterStyle {
            id: id.into(),
            run: SpanStyle {
                color: Some(color),
                ..Default::default()
            },
            ..Default::default()
        };
        doc.char_styles.insert(id.into(), style);
    }
    assert_eq!(look(&doc, 0).color, Some(RED));
}

/// Issue #916 — a hidden mark or a hidden level hides the number, whatever
/// the text does; the items count on.
#[test]
fn a_hidden_mark_or_level_hides_the_number() {
    let hidden = SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let marks = [None, Some(hidden.clone()), None];
    let doc = list(decimal(), &marks);
    let shown = |doc: &DocumentTree| -> Vec<Option<String>> {
        let rule = doc.hidden_text();
        (0..doc.blocks.len())
            .map(|i| rule.marker(paragraph(doc, i)).map(str::to_owned))
            .collect()
    };
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(shown(&doc), [some("1."), None, some("3.")]);

    let level = LvlDef {
        marker_style: Some(Box::new(hidden)),
        ..decimal()
    };
    let doc = list(level.clone(), &marks);
    assert_eq!(shown(&doc), [None, None, None]);
    /* A mark that says it shows does not bring it back: the level wins. */
    let shows = SpanStyle {
        vanish: Some(false),
        ..Default::default()
    };
    assert_eq!(shown(&list(level, &[Some(shows)])), [None]);
}

/// What leaves the document without its hidden text leaves without the hidden
/// numbers.
#[test]
fn a_hidden_number_stays_behind_with_the_hidden_text() {
    let hidden = SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let doc = list(decimal(), &[None, Some(hidden)]);
    let seen = doc.without_hidden_text();
    let marker = |i: usize| paragraph(&seen, i).resolved_marker.as_deref();
    assert_eq!((marker(0), marker(1)), (Some("1."), None));
    assert_eq!(paragraph(&seen, 1).text, "text");
}

/// The text of an item has the level's tab stops beside its own; where the
/// paragraph says something about a position, that stands.
#[test]
fn an_item_has_the_level_s_tab_stops_too() {
    let stop = |position_pt: f32, kind: TabKind| TabStop {
        position_pt,
        kind,
        ..Default::default()
    };
    let level = LvlDef {
        tab_stops: vec![
            stop(72.0, TabKind::Left),
            stop(100.0, TabKind::Left),
            stop(144.0, TabKind::Right),
        ],
        ..decimal()
    };
    let mut p = Paragraph::default();
    assert_eq!(p.tab_stops_with(None).len(), 0);
    assert_eq!(&*p.tab_stops_with(Some(&level)), &level.tab_stops[..]);
    p.props.tab_stops = vec![stop(72.0, TabKind::Clear), stop(100.0, TabKind::Center)];
    assert_eq!(
        &*p.tab_stops_with(Some(&level)),
        [
            stop(72.0, TabKind::Clear),
            stop(100.0, TabKind::Center),
            stop(144.0, TabKind::Right),
        ]
    );
}

#[test]
fn the_tokens_read_back() {
    for suffix in [LvlSuffix::Tab, LvlSuffix::Space, LvlSuffix::Nothing] {
        assert_eq!(LvlSuffix::from_token(suffix.token()), suffix);
    }
    for align in [LvlAlign::Start, LvlAlign::Center, LvlAlign::End] {
        assert_eq!(LvlAlign::from_token(align.token()), align);
    }
    /* The Strict spelling, and what no schema knows. */
    assert_eq!(LvlAlign::from_token("end"), LvlAlign::End);
    assert_eq!(LvlAlign::from_token("start"), LvlAlign::Start);
    assert_eq!(LvlAlign::from_token("sideways"), LvlAlign::Start);
    assert_eq!(LvlSuffix::from_token(""), LvlSuffix::Tab);
}

/// A symbol face is how the level's CODE is read; the character it stands for
/// is drawn in the faces the text has.
#[test]
fn a_symbol_face_is_no_look() {
    let level = LvlDef {
        lvl_text: "\u{F0B7}".into(),
        marker_font: Some("Symbol".into()),
        marker_style: Some(Box::new(SpanStyle {
            font_family: FontFamily::from_display_name("Symbol"),
            bold: Some(true),
            ..Default::default()
        })),
        ..Default::default()
    };
    let number = look(&list(level, &[None]), 0);
    assert_eq!(number.font_family, None);
    assert_eq!(number.bold, Some(true));
}
