//! Issues #1208 / #912: what is drawn at letters and what they ask of their
//! font, from the commands of the dialogs to the file and back: the double
//! line through them, the box around them, the colour of the line under them,
//! the marks on them, the four effects, kerning and ligatures.

use super::review_record_tests::{done, open, p, parts, save, track};
use super::set_by_hand_tests::{Of, Row, attrs, check_all};
use super::*;
use crate::clipboard_object_tests::{copied, paste, recovered};
use crate::story_tab_tests::apply;
use bridge::{
    BridgeBorderStroke, BridgeBorderStyle, BridgeSpanStylePatch, EmphasisMark, Ligatures,
    StyleReport, TextEffects, TextEffectsPatch, UnderlineStyle,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const AUTOMATIC: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};

fn line(style: BridgeBorderStyle) -> Option<BridgeBorderStroke> {
    Some(BridgeBorderStroke {
        size_eighth_pt: if style == BridgeBorderStyle::None {
            0
        } else {
            4
        },
        style,
        color: None,
        space_pt: None,
        shadow: None,
    })
}

fn kinds(standard: bool, contextual: bool, historical: bool, discretional: bool) -> Ligatures {
    Ligatures {
        standard,
        contextual,
        historical,
        discretional,
    }
}

fn effects(effects: TextEffectsPatch) -> Command {
    attrs(TextAttrsPatch {
        effects: Some(effects),
        ..Default::default()
    })
}

type E = TextEffectsPatch;

fn none() -> E {
    E::default()
}

/// Everything at once.
fn everything() -> E {
    E {
        double_strike: Some(true),
        underline_color: Some(RED),
        outline: Some(true),
        shadow: Some(true),
        border: line(BridgeBorderStyle::Double),
        emphasis: Some(EmphasisMark::Comma),
        kerning_from_pt: Some(14.0),
        ligatures: Some(kinds(true, false, true, false)),
        ..none()
    }
}

const FILE: [&str; 8] = [
    "<w:dstrike/>",
    "<w:outline/>",
    "<w:shadow/>",
    "<w:kern w:val=\"28\"/>",
    "<w:u w:val=\"wave\" w:color=\"FF0000\"/>",
    "<w:bdr w:val=\"double\" w:sz=\"4\"/>",
    "<w:em w:val=\"comma\"/>",
    "<w14:ligatures w14:val=\"standardHistorical\"/>",
];

/// Every property set and taken back, with the file as the witness, with and
/// without review mode (`set_by_hand_tests`).
#[test]
fn every_look_of_letters_is_set_and_taken_back() {
    let row = |on, off, set, take_back| Row {
        on,
        off,
        set: effects(set),
        take_back: effects(take_back),
    };
    macro_rules! switch {
        ($element:literal, $field:ident) => {
            row(
                concat!("<w:", $element, "/>"),
                concat!("<w:", $element, " w:val=\"0\"/>"),
                E {
                    $field: Some(true),
                    ..none()
                },
                E {
                    $field: Some(false),
                    ..none()
                },
            )
        };
    }
    let mark = |emphasis| E {
        emphasis: Some(emphasis),
        ..none()
    };
    let kern = |pt| E {
        kerning_from_pt: Some(pt),
        ..none()
    };
    let border = |style| E {
        border: line(style),
        ..none()
    };
    let mut rows = vec![
        switch!("dstrike", double_strike),
        switch!("outline", outline),
        switch!("shadow", shadow),
        switch!("emboss", emboss),
        switch!("imprint", imprint),
        row(
            "<w:bdr w:val=\"single\" w:sz=\"4\"/>",
            "<w:bdr w:val=\"none\" w:sz=\"0\"/>",
            border(BridgeBorderStyle::Single),
            border(BridgeBorderStyle::None),
        ),
        row(
            "<w:kern w:val=\"28\"/>",
            "<w:kern w:val=\"0\"/>",
            kern(14.0),
            kern(0.0),
        ),
    ];
    for (on, kind) in [
        ("<w:em w:val=\"dot\"/>", EmphasisMark::Dot),
        ("<w:em w:val=\"comma\"/>", EmphasisMark::Comma),
        ("<w:em w:val=\"circle\"/>", EmphasisMark::Circle),
        ("<w:em w:val=\"underDot\"/>", EmphasisMark::UnderDot),
    ] {
        let off = "<w:em w:val=\"none\"/>";
        rows.push(row(on, off, mark(kind), mark(EmphasisMark::None)));
    }
    check_all(Of::Text, &rows);
}

/// Every kind of line, and one in a colour of its own: the colour goes with
/// the line.
#[test]
fn every_line_under_letters_is_set_and_taken_back() {
    use UnderlineStyle as U;
    let lined = |underline, color: Option<Color>| {
        attrs(TextAttrsPatch {
            underline: Some(underline),
            effects: color.map(|c| E {
                underline_color: Some(c),
                ..none()
            }),
            ..Default::default()
        })
    };
    let kinds = [
        ("<w:u w:val=\"words\"/>", U::Words),
        ("<w:u w:val=\"thick\"/>", U::Thick),
        ("<w:u w:val=\"dottedHeavy\"/>", U::DottedHeavy),
        ("<w:u w:val=\"dashedHeavy\"/>", U::DashedHeavy),
        ("<w:u w:val=\"dashLong\"/>", U::DashLong),
        ("<w:u w:val=\"dashLongHeavy\"/>", U::DashLongHeavy),
        ("<w:u w:val=\"dotDash\"/>", U::DotDash),
        ("<w:u w:val=\"dashDotHeavy\"/>", U::DotDashHeavy),
        ("<w:u w:val=\"dotDotDash\"/>", U::DotDotDash),
        ("<w:u w:val=\"dashDotDotHeavy\"/>", U::DotDotDashHeavy),
        ("<w:u w:val=\"wave\"/>", U::Wavy),
        ("<w:u w:val=\"wavyHeavy\"/>", U::WavyHeavy),
        ("<w:u w:val=\"wavyDouble\"/>", U::WavyDouble),
    ];
    let row = |on, set| Row {
        on,
        off: "<w:u w:val=\"none\"/>",
        set,
        take_back: lined(U::None, None),
    };
    let mut rows: Vec<Row> = kinds
        .into_iter()
        .map(|(on, kind)| row(on, lined(kind, None)))
        .collect();
    let red = "<w:u w:val=\"wave\" w:color=\"FF0000\"/>";
    rows.push(row(red, lined(U::Wavy, Some(RED))));
    check_all(Of::Text, &rows);
}

fn select(e: &mut Engine, paragraph: u32, from: u32, to: u32) -> Event {
    let (start, caret) = (bpos_top(paragraph, from), bpos_top(paragraph, to));
    let range = BridgeLogicalRange {
        start,
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret })
}

fn shown(e: &mut Engine) -> (TextEffects, bridge::AttrsMixed) {
    match e.selection_changed() {
        Event::SelectionChanged {
            attrs_at_caret,
            attrs_mixed,
            ..
        } => (attrs_at_caret.effects, attrs_mixed),
        other => panic!("{other:?}"),
    }
}

fn body(e: &mut Engine) -> String {
    parts(&save(e))["word/document.xml"].clone()
}

/// Two lines, the second one Arabic, "word" and "كلمة" with everything.
fn dressed() -> Engine {
    let source = format_docx::test_fixtures::package_with_styles(
        &(p("one word here") + &p("هذه كلمة هنا")),
        "",
        "",
    );
    let mut e = open(&source);
    for (paragraph, from, to) in [(0, 4, 8), (1, 7, 15)] {
        select(&mut e, paragraph, from, to);
        done(apply(
            &mut e,
            attrs(TextAttrsPatch {
                underline: Some(UnderlineStyle::Wavy),
                effects: Some(everything()),
                ..Default::default()
            }),
        ));
    }
    e
}

/// The file says all of it, a file opened again shows all of it, and what the
/// dialog reads is what it sent.
#[test]
fn a_file_keeps_every_look_of_its_letters() {
    let mut e = dressed();
    let bytes = save(&mut e);
    let xml = parts(&bytes)["word/document.xml"].clone();
    for said in FILE {
        assert_eq!(xml.matches(said).count(), 2, "{said} in {xml}");
    }
    let root = &xml[..xml.find("<w:body>").expect("a body")];
    assert!(root.contains("xmlns:w14="), "{root}");
    let ignorable = root.split("Ignorable=\"").nth(1).expect("mc:Ignorable");
    assert!(
        ignorable
            .split('"')
            .next()
            .is_some_and(|l| l.contains("w14"))
    );

    let mut again = open(&bytes);
    for (paragraph, at) in [(0, 4), (1, 7)] {
        for e in [&mut e, &mut again] {
            select(e, paragraph, at, at + 4);
            let (seen, mixed) = shown(e);
            assert!(seen.double_strike && seen.outline && seen.shadow);
            assert!(!seen.emboss && !seen.imprint);
            assert_eq!(seen.underline_color, Some(RED));
            assert_eq!(seen.emphasis, EmphasisMark::Comma);
            assert_eq!(seen.kerning_from_pt, 14.0);
            assert_eq!(seen.ligatures, kinds(true, false, true, false));
            let border = seen.border.expect("a box");
            assert_eq!(border.style, BridgeBorderStyle::Double);
            assert_eq!((mixed.double_strike, mixed.kerning), (None, None));
        }
    }
    /* Over text that has only a part of it each is open. */
    select(&mut again, 0, 0, 13);
    let (_, mixed) = shown(&mut again);
    let open = [
        mixed.double_strike,
        mixed.underline_color,
        mixed.emphasis,
        mixed.kerning,
        mixed.ligatures,
    ];
    assert_eq!(open, [Some(true); 5]);
    assert_eq!(body(&mut again), xml, "opened and saved again");
}

/// One undo step, and a session that crashed comes back with all of it.
#[test]
fn a_look_is_one_step_and_survives_a_crash() {
    let mut e = dressed();
    let xml = body(&mut e);
    let Event::Snapshot { bytes, .. } = apply(
        &mut e,
        Command::Snapshot {
            seq: Some(1),
            detach_package: None,
            known_package_hash: None,
            detach_parts: None,
        },
    ) else {
        panic!("no snapshot");
    };
    assert_eq!(body(&mut recovered(bytes, Vec::new())), xml);
    done(apply(&mut e, Command::Undo));
    assert_eq!(body(&mut e).matches("w:dstrike").count(), 1);
    done(apply(&mut e, Command::Undo));
    assert!(!body(&mut e).contains("<w:rPr>"));
    done(apply(&mut e, Command::Redo));
    done(apply(&mut e, Command::Redo));
    assert_eq!(body(&mut e), xml);
}

/// Text typed behind the word looks like the word.
#[test]
fn typing_goes_on_with_the_look() {
    let mut e = dressed();
    select(&mut e, 0, 8, 8);
    let text = "s".to_string();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let xml = body(&mut e);
    assert!(xml.contains(">words</w:t>"), "{xml}");
}

/// Copied and pasted: our own HTML keeps it, and what Word reads says it too.
#[test]
fn a_copy_takes_the_look_along() {
    let mut e = dressed();
    for (paragraph, from, to) in [(0, 4, 8), (1, 7, 15)] {
        select(&mut e, paragraph, from, to);
        let (_, html, own) = copied(&mut e);
        for html in [html, own] {
            let mut other = open(&format_docx::test_fixtures::package_with_styles(
                &p("x"),
                "",
                "",
            ));
            select(&mut other, 0, 0, 0);
            paste(&mut other, &html);
            select(&mut other, 0, 0, 2);
            let (seen, _) = shown(&mut other);
            assert!(seen.double_strike && seen.outline && seen.shadow, "{html}");
            assert_eq!(seen.underline_color, Some(RED), "{html}");
            assert_eq!(seen.emphasis, EmphasisMark::Comma, "{html}");
            let border = seen.border.map(|b| b.style);
            assert_eq!(border, Some(BridgeBorderStyle::Double), "{html}");
            let xml = body(&mut other);
            assert!(xml.contains("<w:u w:val=\"wave\""), "{html}: {xml}");
        }
    }
}

/// The format painter puts all of it on other text; "clear all formatting"
/// takes it away.
#[test]
fn the_painter_and_the_eraser_know_the_look() {
    let mut e = dressed();
    select(&mut e, 0, 5, 5);
    done(apply(&mut e, Command::CopyFormatting));
    select(&mut e, 0, 9, 13);
    done(apply(&mut e, Command::PasteFormatting));
    let xml = body(&mut e);
    for said in FILE {
        assert_eq!(xml.matches(said).count(), 3, "{said} in {xml}");
    }
    apply(&mut e, Command::SelectAll);
    let scope = bridge::ClearFormattingScope::All;
    done(apply(&mut e, Command::ClearFormatting { scope }));
    let xml = body(&mut e);
    assert!(!xml.contains("<w:rPr>"), "{xml}");
}

/// The words of a review card, and Reject All gives the very file back.
#[test]
fn a_reviewer_is_told_what_changed() {
    let source = format_docx::test_fixtures::package_with_styles(&p("one word here"), "", "");
    let mut e = open(&source);
    let before = body(&mut e);
    track(&mut e, true);
    select(&mut e, 0, 4, 8);
    done(apply(
        &mut e,
        attrs(TextAttrsPatch {
            underline: Some(UnderlineStyle::Wavy),
            effects: Some(everything()),
            ..Default::default()
        }),
    ));
    let doc = e.undo.current();
    let entries = doc.revision_entries();
    assert_eq!(entries.len(), 1);
    let words = doc.change_words(&entries, &|| doc.note_markers());
    let looks = format!("{:?}", words[0].look);
    for token in [
        "underline",
        "double-strikethrough",
        "underline-color",
        "emphasis-mark",
        "text-border",
        "text-effects",
        "character-spacing",
    ] {
        assert!(
            looks.contains(&format!("\"{token}\"")),
            "{token} in {looks}"
        );
    }
    done(apply(&mut e, Command::RejectAllRevisions));
    track(&mut e, false);
    assert_eq!(body(&mut e), before);
}

fn report(e: &mut Engine, id: &str) -> StyleReport {
    let style_id = id.to_owned();
    match apply(e, Command::GetStyleProperties { style_id }) {
        Event::StyleProperties { style } => style,
        other => panic!("{other:?}"),
    }
}

/// "Edit style" says all of it in the definition, for a style of paragraphs
/// and one of characters, and shows it again.
#[test]
fn a_style_says_every_look() {
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/></w:style>";
    let text = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>\
         <w:p><w:r><w:rPr><w:rStyle w:val=\"Loud\"/></w:rPr><w:t>loud</w:t></w:r></w:p>";
    let source = format_docx::test_fixtures::package_with_styles(text, "", styles);
    for (id, paragraph) in [("Own", 0), ("Loud", 1)] {
        let mut e = open(&source);
        let silent = report(&mut e, id).silent;
        let asked = |s: bridge::StyleSilence| {
            [
                s.double_strike,
                s.underline_color,
                s.emphasis,
                s.kerning,
                s.ligatures,
            ]
        };
        assert_eq!(silent.map(asked), (id == "Loud").then_some([true; 5]));
        done(apply(
            &mut e,
            Command::ModifyStyle {
                style_id: id.to_owned(),
                properties: bridge::BridgeStyleProperties {
                    run_props: Some(BridgeSpanStylePatch {
                        underline: Some(UnderlineStyle::Wavy),
                        effects: Some(everything()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            },
        ));
        let bytes = save(&mut e);
        let xml = parts(&bytes)["word/styles.xml"].clone();
        for said in FILE {
            assert_eq!(xml.matches(said).count(), 1, "{id}: {said} in {xml}");
        }
        let root = &xml[..xml.find("<w:style ").expect("a style")];
        assert!(root.contains("xmlns:w14="), "{root}");
        let mut again = open(&bytes);
        let said = report(&mut again, id);
        assert_eq!(said.attrs.effects.kerning_from_pt, 14.0);
        assert_eq!(said.attrs.effects.underline_color, Some(RED));
        select(&mut again, paragraph, 0, 3);
        let (seen, _) = shown(&mut again);
        assert_eq!(seen, said.attrs.effects, "{id}: the text has it");
    }
}

/// A style that gives only a colour to the line of the style beneath it says
/// the line too: `<w:u>` holds both.
#[test]
fn a_style_names_the_line_it_colours() {
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:rPr><w:u w:val=\"dotted\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/></w:style>";
    let text = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>";
    let source = format_docx::test_fixtures::package_with_styles(text, "", styles);
    let red = |e: &mut Engine, color| {
        done(apply(
            e,
            Command::ModifyStyle {
                style_id: "Own".to_owned(),
                properties: bridge::BridgeStyleProperties {
                    run_props: Some(BridgeSpanStylePatch {
                        effects: Some(E {
                            underline_color: Some(color),
                            ..none()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            },
        ))
    };
    let mut e = open(&source);
    red(&mut e, RED);
    let bytes = save(&mut e);
    let xml = parts(&bytes)["word/styles.xml"].clone();
    let said = "<w:u w:val=\"dotted\" w:color=\"FF0000\"/>";
    assert!(xml.contains(said), "{xml}");
    let mut e = open(&bytes);
    red(&mut e, AUTOMATIC);
    assert_eq!(report(&mut e, "Own").attrs.effects.underline_color, None);
}

/// A box of a width Word has no line for is refused, whichever command asks.
#[test]
fn a_box_outside_words_range_changes_nothing() {
    let mut e = dressed();
    let before = body(&mut e);
    let mut wide = none();
    wide.border = line(BridgeBorderStyle::Single).map(|b| BridgeBorderStroke {
        size_eighth_pt: 5000,
        ..b
    });
    let patch = TextAttrsPatch {
        effects: Some(wide),
        ..Default::default()
    };
    let style = bridge::BridgeStyleProperties {
        run_props: Some(BridgeSpanStylePatch {
            effects: Some(wide),
            ..Default::default()
        }),
        ..Default::default()
    };
    for command in [
        attrs(patch.clone()),
        Command::ApplyFormattingPatches {
            patches: vec![TextAttrsPatch::default(), patch],
        },
        Command::ModifyStyle {
            style_id: "Normal".into(),
            properties: style,
        },
    ] {
        let evt = apply(&mut e, command);
        let Event::Error { kind, .. } = evt else {
            panic!("{evt:?}");
        };
        assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange));
    }
    assert_eq!(body(&mut e), before);
}

/// Numbers from nowhere are held inside what a file can say.
#[test]
fn kerning_from_nowhere_stays_in_bounds() {
    for (asked, said) in [(-5.0, "0"), (1.0e9, "3276"), (f32::MAX, "3276")] {
        let mut e = open(&format_docx::test_fixtures::package_with_styles(
            &p("one"),
            "",
            "",
        ));
        select(&mut e, 0, 0, 3);
        let set = effects(E {
            kerning_from_pt: Some(asked),
            ..none()
        });
        done(apply(&mut e, set));
        let (seen, _) = shown(&mut e);
        let want: f32 = said.parse().expect("a number");
        assert_eq!(seen.kerning_from_pt, want / 2.0, "{asked}");
    }
}

/// A look changes what is on the page at once: no line is kept from before.
#[test]
fn a_page_shows_the_look_at_once() {
    let inks = |e: &Engine| {
        let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
        format!("{:?}", pages[0].blocks)
    };
    let mut e = open(&format_docx::test_fixtures::package_with_styles(
        &p("To the office"),
        "",
        "",
    ));
    let mut seen = vec![inks(&e)];
    select(&mut e, 0, 0, 13);
    for set in [
        E {
            double_strike: Some(true),
            ..none()
        },
        E {
            border: line(BridgeBorderStyle::Single),
            ..none()
        },
        E {
            emphasis: Some(EmphasisMark::Dot),
            ..none()
        },
        E {
            emboss: Some(true),
            ..none()
        },
        E {
            kerning_from_pt: Some(1.0),
            ..none()
        },
        E {
            ligatures: Some(kinds(true, true, true, true)),
            ..none()
        },
    ] {
        done(apply(&mut e, effects(set)));
        let now = inks(&e);
        assert!(!seen.contains(&now), "{set:?} changes the page");
        seen.push(now);
    }
}
