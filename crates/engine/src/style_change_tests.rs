//! Issue #1348 — what a style shows, and a change of it that leaves to the
//! style it is based on what that one says already.

use crate::numbering::{AbstractNum, LvlDef, NumInstance};
use crate::*;

const BLUE: [u8; 4] = [0, 0, 255, 255];

/// `Base` (blue, centred, 10 pt below, half an inch in) under `Own` (bold, 20
/// pt below), a paragraph of `Own`, and the character style `Loud` (italic)
/// based on `Colour` (blue).
fn doc() -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(["text".to_string()]);
    let mut base = ParagraphStyle {
        id: "Base".into(),
        name: "Base".into(),
        run: SpanStyle {
            color: Some(BLUE),
            font_size: Some(14.0),
            ..Default::default()
        },
        ..Default::default()
    };
    base.para.alignment = Some(Alignment::Center);
    base.para.set_space_after(200);
    base.para.indent.set_start(720);
    let mut own = ParagraphStyle {
        id: "Own".into(),
        name: "Own".into(),
        based_on: Some("Base".into()),
        run: SpanStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    own.para.set_space_after(400);
    d.styles.insert("Base".into(), base);
    d.styles.insert("Own".into(), own);
    for (id, based_on, run) in [
        (
            "Colour",
            None,
            SpanStyle {
                color: Some(BLUE),
                ..Default::default()
            },
        ),
        (
            "Loud",
            Some("Colour"),
            SpanStyle {
                italic: Some(true),
                ..Default::default()
            },
        ),
    ] {
        let style = CharacterStyle {
            id: id.into(),
            name: id.into(),
            based_on: based_on.map(str::to_owned),
            run,
            ..Default::default()
        };
        d.char_styles.insert(id.into(), style);
    }
    let Some(Block::Paragraph(p)) = d.blocks.get_mut(0) else {
        panic!("a paragraph");
    };
    p.style_id = Some("Own".into());
    d.with_styles_applied()
}

fn settings(d: &DocumentTree, settings: ParagraphPatch) -> Option<DocumentTree> {
    let change = StyleChange {
        settings,
        ..Default::default()
    };
    d.try_change_style("Own", change).expect("nothing refused")
}

#[test]
fn a_style_shows_what_it_has_from_the_one_it_is_based_on() {
    let d = doc();
    let shown = d.style_settings("Own").expect("a paragraph style");
    assert_eq!(shown.alignment, Alignment::Center);
    assert_eq!(
        (shown.gaps.after_twips, shown.indent.start_twips),
        (400, 720)
    );
    let look = d.style_text_look("Own").expect("a style");
    assert_eq!((look.bold, look.color), (Some(true), Some(BLUE)));
    assert_eq!(look.font_size, Some(14.0));

    /* A character style over the body text; what it says itself apart. */
    let look = d.style_text_look("Loud").expect("a style");
    assert_eq!((look.italic, look.color), (Some(true), Some(BLUE)));
    let says = d.character_style_says("Loud").expect("a character style");
    assert_eq!(
        (says.italic, says.color, says.bold),
        (Some(true), Some(BLUE), None)
    );
    assert_eq!(d.style_settings("Loud"), None);
    assert_eq!(d.style_text_look("Nobody"), None);
}

#[test]
fn a_value_the_style_shows_already_is_not_written() {
    let d = doc();
    let same = ParagraphPatch {
        align: Ask::Is(AlignTo::Center),
        start: Ask::Is(720),
        after: Ask::Is(400),
        ..Default::default()
    };
    assert!(settings(&d, same).is_none());
    assert!(settings(&d, ParagraphPatch::default()).is_none());
    let nobody = d.try_change_style("Nobody", StyleChange::default());
    let lost = StyleRefusal::NoSuchStyle("Nobody".into());
    assert_eq!(nobody.map(|_| ()).unwrap_err(), lost);
}

#[test]
fn a_value_of_the_style_beneath_is_left_to_it() {
    let d = doc();
    let after = |twips| ParagraphPatch {
        after: Ask::Is(twips),
        ..Default::default()
    };
    let changed = settings(&d, after(200)).expect("a change");
    assert_eq!(changed.styles["Own"].para, ParaProperties::default());
    assert_eq!(
        changed.nth_paragraph(0).unwrap().props.spacing.after_twips,
        200
    );
    /* It goes on following that one. */
    let mut lower = StyleChange::default();
    lower.settings.after = Ask::Is(60);
    let followed = changed.try_change_style("Base", lower);
    let followed = followed.unwrap().expect("a change");
    let p = followed.nth_paragraph(0).unwrap();
    assert_eq!(p.props.spacing.after_twips, 60);

    let changed = settings(&d, after(0)).expect("a change");
    assert_eq!(changed.style_settings("Own").unwrap().gaps.after_twips, 0);
}

#[test]
fn text_and_paragraphs_change_together_on_the_page() {
    let d = doc();
    let change = StyleChange {
        settings: ParagraphPatch {
            align: Ask::Is(AlignTo::Left),
            ..Default::default()
        },
        run: Some(SpanStyle {
            italic: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    let changed = d.try_change_style("Own", change);
    let d = changed.unwrap().expect("a change");
    assert!(d.styles_dirty);
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(Alignment::Start));
    let look = d.resolve_text_style(p.style_id.as_deref(), None);
    assert_eq!((look.bold, look.italic), (Some(true), Some(true)));
}

/// The indent of a numbered style is its list level's: shown as on the page,
/// and no value of the style's when it is asked for again.
#[test]
fn the_indent_of_the_list_a_style_is_in_is_shown() {
    let mut d = doc();
    let mut level = LvlDef::default();
    level.indent.set_start(1440);
    let list = AbstractNum::new(1, vec![level]);
    let numbering = d.numbering_mut();
    numbering.abstract_nums.insert(1, list);
    let num = NumInstance {
        num_id: 1,
        abstract_num_id: 1,
        overrides: Vec::new(),
    };
    numbering.num_instances.insert(1, num);
    let base = d.styles.get_mut("Base").unwrap();
    base.para.indent = Indent::default();
    let own = d.styles.get_mut("Own").unwrap();
    own.para.list_item = Some(ListItem { num_id: 1, ilvl: 0 }.into());
    let d = d.with_styles_applied().with_list_markers_refreshed();

    let shown = d.style_settings("Own").unwrap();
    assert_eq!(shown.indent.start_twips, 1440);
    let page = [BlockPath::top(0)];
    assert_eq!(d.paragraph_settings(&page).next(), Some(shown));
    let start = |twips| ParagraphPatch {
        start: Ask::Is(twips),
        ..Default::default()
    };
    assert!(settings(&d, start(1440)).is_none());
    let moved = settings(&d, start(720)).expect("a change");
    assert_eq!(moved.style_settings("Own").unwrap().indent.start_twips, 720);
}

fn speaking(slot: LangSlot, tag: &str) -> StyleChange {
    StyleChange {
        run: Some(SpanStyle {
            lang: Some(Box::new(Lang::named(slot, tag))),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Issue #1375 — a language goes to the text of its script; the other half of a
/// linked style has it too, and what the style said of its other text stays.
#[test]
fn a_language_is_said_for_the_text_of_its_script_in_both_halves() {
    let three = Lang {
        val: Some("fr-FR".into()),
        bidi: Some("he-IL".into()),
        east_asia: Some("ja-JP".into()),
    };
    let egypt = Lang {
        bidi: Some("ar-EG".into()),
        ..three.clone()
    };
    let mut d = doc();
    let own = d.styles.get_mut("Own").expect("the style");
    own.link = Some("Loud".into());
    own.run.lang = Some(Box::new(three.clone()));
    let loud = d.char_styles.get_mut("Loud").expect("the style");
    loud.link = Some("Own".into());
    loud.run.lang = Some(Box::new(three));
    for id in ["Own", "Loud"] {
        let change = || speaking(LangSlot::ComplexScript, "ar-EG");
        let next = d.try_change_style(id, change()).expect("no refusal");
        let next = next.expect("a change");
        for run in [&next.styles["Own"].run, &next.char_styles["Loud"].run] {
            assert_eq!(run.lang.as_deref(), Some(&egypt), "{id}");
            assert!(run.grab_bag.is_none(), "{id}: a definition keeps no bytes");
        }
        let again = next.try_change_style(id, change()).expect("no refusal");
        assert!(again.is_none(), "{id}: nothing to write");
    }
}

/// Issues #1375 / #1399 — a character half over a style that has none holds
/// what both say, the languages too, and goes on following either of them.
#[test]
fn a_half_that_was_given_a_language_still_follows_the_style_beneath() {
    let change = |d: &DocumentTree, id: &str, change: StyleChange| {
        d.try_change_style(id, change).unwrap().expect("a change")
    };
    let half = |d: &DocumentTree| d.character_half("Own").expect("a half").run.clone();
    let both = |latin: &str| Lang {
        val: Some(latin.into()),
        bidi: Some("ar-EG".into()),
        ..Default::default()
    };
    let mut d = change(&doc(), "Base", speaking(LangSlot::Latin, "de-DE"));
    d.add_character_half("Own");
    let d = change(&d, "Own", speaking(LangSlot::ComplexScript, "ar-EG"));
    assert_eq!(half(&d).lang.as_deref(), Some(&both("de-DE")));

    let larger = StyleChange {
        run: Some(SpanStyle {
            font_size: Some(30.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    let d = change(&d, "Base", larger);
    assert_eq!(half(&d).font_size, Some(30.0));
    let d = change(&d, "Base", speaking(LangSlot::Latin, "fr-FR"));
    assert_eq!(half(&d).lang.as_deref(), Some(&both("fr-FR")));
}
