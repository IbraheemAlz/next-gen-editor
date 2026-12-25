//! Issue #1348 — what the dialog that edits a style is told of it, and what
//! its one answer changes.

use super::*;
use crate::review_record_tests::{done, open, p, parts, save};
use crate::story_tab_tests::apply;
use bridge::{
    BorderEdges, BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders, BridgeSpanStylePatch,
    BridgeStyleProperties, BridgeTabKind, BridgeTabLeader, BridgeTabStop, ErrorKind, NamedStyle,
    ParagraphBordersPatch, ParagraphPropertiesPatch, ParagraphValues, StyleReport, StyleSilence,
    TextEffectsPatch,
};

/// `Own` (bold in the Latin set, 14 and 18 pt, 2 pt wider) on `Base` (blue,
/// centred, half an inch in, 10 pt below); `Loud`, a character style that says
/// "italic" and nothing else.
fn styled() -> Vec<u8> {
    let paragraph = |style: &str, text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let body = paragraph("Own", "own") + &p("plain") + &paragraph("Base", "base");
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:pPr><w:spacing w:after=\"200\"/><w:ind w:left=\"720\"/>\
         <w:jc w:val=\"center\"/></w:pPr><w:rPr><w:color w:val=\"0000FF\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/><w:rPr><w:b/>\
         <w:spacing w:val=\"40\"/><w:sz w:val=\"28\"/><w:szCs w:val=\"36\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/><w:rPr><w:i/><w:iCs/></w:rPr></w:style>";
    format_docx::test_fixtures::package_with_styles(&body, "", styles)
}

fn report(e: &mut Engine, style_id: &str) -> StyleReport {
    let style_id = style_id.to_owned();
    match apply(e, Command::GetStyleProperties { style_id }) {
        Event::StyleProperties { style } => style,
        other => panic!("{other:?}"),
    }
}

fn change(e: &mut Engine, style_id: &str, properties: BridgeStyleProperties) {
    let style_id = style_id.to_owned();
    done(apply(
        e,
        Command::ModifyStyle {
            style_id,
            properties,
        },
    ));
}

fn definitions(e: &mut Engine) -> String {
    parts(&save(e))["word/styles.xml"].clone()
}

/// The element of one style in the file.
fn definition(e: &mut Engine, style_id: &str) -> String {
    let xml = definitions(e);
    let from = xml.split(&format!("w:styleId=\"{style_id}\"")).nth(1);
    let element = from.expect("the style").split("</w:style>").next();
    element.expect("its end").to_owned()
}

#[test]
fn a_style_says_what_it_has_from_the_one_it_is_based_on() {
    let mut e = open(&styled());
    let own = report(&mut e, "Own");
    assert_eq!((own.id.as_str(), own.name.as_str()), ("Own", "Own"));
    let Color { r, g, b, .. } = own.attrs.color;
    assert_eq!((r, g, b, own.attrs.color_automatic), (0, 0, 255, false));
    assert_eq!(own.attrs.effects.spacing_pt, 2.0);
    let (latin, complex) = (&own.slot_formats.latin, &own.slot_formats.complex_script);
    assert_eq!((latin.font_size, latin.bold), (14.0, true));
    assert_eq!((complex.font_size, complex.bold), (18.0, false));
    assert_eq!((latin.mixed, own.silent), (None, None));
    let paragraph = own.paragraph.expect("a paragraph style");
    assert_eq!(paragraph.align, Some(BridgeAlignment::Center));
    assert_eq!(
        (paragraph.start_pt, paragraph.after_pt),
        (Some(36.0), Some(10.0))
    );
    let named = |id: &str| {
        Some(NamedStyle {
            id: id.into(),
            name: id.into(),
        })
    };
    assert_eq!((own.based_on, own.next), (named("Base"), named("Own")));
    assert!(own.heirs.is_empty());
    assert_eq!(report(&mut e, "Base").heirs, ["Own"]);

    let unknown = Command::GetStyleProperties {
        style_id: "Nobody".into(),
    };
    let Event::Error { kind, .. } = apply(&mut e, unknown) else {
        panic!("an error");
    };
    assert_eq!(kind, Some(ErrorKind::NoSuchTarget));
}

/// Text in it has the rest from its paragraph: the dialog has nothing to show
/// there, and any value is a change.
#[test]
fn a_character_style_says_what_it_leaves_to_the_paragraph() {
    let mut e = open(&styled());
    let loud = report(&mut e, "Loud");
    assert!(loud.paragraph.is_none());
    let latin = loud.slot_formats.latin;
    assert!(latin.italic);
    let mixed = latin.mixed.expect("what it says nothing of");
    assert_eq!(
        (mixed.italic, mixed.bold, mixed.font_size, mixed.font_family),
        (false, true, true, true)
    );
    let silent = StyleSilence {
        color: true,
        hidden: true,
        spacing: true,
        scale: true,
        position: true,
        underline: true,
        strike: true,
        caps: true,
        small_caps: true,
        script: true,
        behind: true,
        double_strike: true,
        underline_color: true,
        emphasis: true,
        kerning: true,
        ligatures: true,
        language: true,
        language_cs: true,
    };
    assert_eq!(loud.silent, Some(silent));

    let run_props = BridgeSpanStylePatch {
        effects: Some(TextEffectsPatch {
            hidden: Some(false),
            ..Default::default()
        }),
        color: Some(Color {
            r: 1,
            g: 2,
            b: 3,
            a: 255,
        }),
        ..Default::default()
    };
    let properties = BridgeStyleProperties {
        run_props: Some(run_props),
        ..Default::default()
    };
    change(&mut e, "Loud", properties);
    let silent = report(&mut e, "Loud").silent.expect("a character style");
    assert_eq!(
        (silent.color, silent.hidden, silent.spacing),
        (false, false, true)
    );
}

/// All the values it was told, sent back: no undo step, not one byte.
#[test]
fn what_a_style_says_already_changes_nothing() {
    let source = styled();
    let mut e = open(&source);
    for style in ["Own", "Base"] {
        let said = report(&mut e, style);
        let slot = |f: &bridge::BridgeSlotFormat, slot| BridgeSpanStylePatch {
            font_size: Some(f.font_size),
            bold: f.bold.then_some(true),
            font_slot: Some(slot),
            ..Default::default()
        };
        let own = style == "Own";
        let properties = BridgeStyleProperties {
            run_props: own.then(|| slot(&said.slot_formats.latin, bridge::FontSlot::Latin)),
            complex_script: own
                .then(|| slot(&said.slot_formats.complex_script, bridge::FontSlot::Both))
                .map(Box::new),
            paragraph: Some(Box::new(ParagraphPropertiesPatch {
                set: said.paragraph.expect("a paragraph style"),
                from_style: Vec::new(),
            })),
            ..Default::default()
        };
        change(&mut e, style, properties);
        assert!(!e.undo.can_undo(), "{style}");
    }
    assert_eq!(
        definitions(&mut e),
        parts(&source)["word/styles.xml"].clone()
    );
}

#[test]
fn both_sets_and_the_paragraph_change_in_one_step() {
    let mut e = open(&styled());
    let before = definitions(&mut e);
    let properties = BridgeStyleProperties {
        run_props: Some(BridgeSpanStylePatch {
            font_size: Some(20.0),
            font_slot: Some(bridge::FontSlot::Latin),
            ..Default::default()
        }),
        complex_script: Some(Box::new(BridgeSpanStylePatch {
            font_size: Some(24.0),
            bold: Some(true),
            ..Default::default()
        })),
        paragraph: Some(Box::new(ParagraphPropertiesPatch {
            set: ParagraphValues {
                align: Some(BridgeAlignment::Right),
                after_pt: Some(10.0),
                before_pt: Some(6.0),
                keep_next: Some(true),
                ..Default::default()
            },
            from_style: Vec::new(),
        })),
        ..Default::default()
    };
    change(&mut e, "Own", properties);
    let now = report(&mut e, "Own");
    let (latin, complex) = (&now.slot_formats.latin, &now.slot_formats.complex_script);
    assert_eq!((latin.font_size, latin.bold), (20.0, true));
    assert_eq!((complex.font_size, complex.bold), (24.0, true));

    let xml = definitions(&mut e);
    let own = xml.split("w:styleId=\"Own\"").nth(1).expect("the style");
    let own = own.split("</w:style>").next().expect("its end");
    for part in [
        "<w:keepNext/>",
        "<w:jc w:val=\"right\"/>",
        "<w:sz w:val=\"40\"/>",
        "<w:szCs w:val=\"48\"/>",
        "<w:bCs/>",
        "w:before=\"120\"",
    ] {
        assert!(own.contains(part), "{part} in {own}");
    }
    /* The space below is still that of the style it is based on. */
    assert!(!own.contains("w:after"), "{own}");
    assert!(!own.contains("w:ind "), "{own}");

    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo());
    assert_eq!(definitions(&mut e), before);
}

/// Issue #1375 — the line under and through the text, capitals, superscript
/// and what lies behind it: shown with what the style beneath gives, changed in
/// one step, taken back.
#[test]
fn lines_capitals_height_and_the_colour_behind_are_told_and_changed() {
    let paragraph = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>";
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:rPr><w:caps/><w:strike/><w:highlight w:val=\"yellow\"/>\
         <w:u w:val=\"double\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/><w:rPr>\
         <w:vertAlign w:val=\"subscript\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/><w:rPr><w:smallCaps/><w:shd w:val=\"clear\" w:fill=\"D9E2F3\"/>\
         </w:rPr></w:style>";
    let source = format_docx::test_fixtures::package_with_styles(paragraph, "", styles);
    let mut e = open(&source);
    let own = report(&mut e, "Own").attrs;
    assert!(matches!(own.underline, UnderlineStyle::Double), "{own:?}");
    assert!(own.strike && own.caps && !own.small_caps, "{own:?}");
    assert!(matches!(own.script, VerticalScript::Subscript), "{own:?}");
    let yellow = Color {
        r: 255,
        g: 255,
        b: 0,
        a: 255,
    };
    assert_eq!(own.bg_color, Some(yellow));

    let loud = report(&mut e, "Loud");
    let silent = loud.silent.expect("a character style");
    assert!(loud.attrs.small_caps && !silent.small_caps);
    let grey = Color {
        r: 0xD9,
        g: 0xE2,
        b: 0xF3,
        a: 255,
    };
    assert_eq!((loud.attrs.bg_color, silent.behind), (Some(grey), false));
    assert!(silent.underline && silent.strike && silent.caps && silent.script);

    let before = definitions(&mut e);
    let none = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let run_props = BridgeSpanStylePatch {
        underline: Some(UnderlineStyle::None),
        strike: Some(false),
        caps: Some(false),
        small_caps: Some(true),
        script: Some(VerticalScript::Superscript),
        bg_color: Some(none),
        ..Default::default()
    };
    let properties = BridgeStyleProperties {
        run_props: Some(run_props),
        ..Default::default()
    };
    change(&mut e, "Own", properties);
    let own = report(&mut e, "Own").attrs;
    assert!(matches!(own.underline, UnderlineStyle::None), "{own:?}");
    assert!(!own.strike && !own.caps && own.small_caps, "{own:?}");
    assert!(matches!(own.script, VerticalScript::Superscript), "{own:?}");
    assert_eq!(own.bg_color, None);
    let xml = definitions(&mut e);
    let said = xml.split("w:styleId=\"Own\"").nth(1).expect("the style");
    let said = said.split("</w:style>").next().expect("its end");
    for part in ["<w:smallCaps/>", "<w:vertAlign w:val=\"superscript\"/>"] {
        assert!(said.contains(part), "{part} in {said}");
    }
    let mut again = open(&save(&mut e));
    let read = report(&mut again, "Own").attrs;
    assert_eq!(format!("{read:?}"), format!("{own:?}"));

    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo(), "one step");
    assert_eq!(definitions(&mut e), before);
}

/// Issue #1375 — the tab stops a style shows, those of the style beneath
/// included; a change writes what that one does not say, and too many or one
/// off the page are refused.
#[test]
fn tab_stops_are_told_and_changed() {
    let paragraph = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>";
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:pPr><w:tabs><w:tab w:val=\"center\" w:pos=\"4680\"/>\
         <w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9360\"/></w:tabs></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/></w:style>";
    let source = format_docx::test_fixtures::package_with_styles(paragraph, "", styles);
    let mut e = open(&source);
    let stop = |position_pt, kind, leader| BridgeTabStop {
        position_pt,
        kind,
        leader: Some(leader),
    };
    let left = |position_pt| stop(position_pt, BridgeTabKind::Left, BridgeTabLeader::Hyphen);
    let center = stop(234.0, BridgeTabKind::Center, BridgeTabLeader::None);
    let right = stop(468.0, BridgeTabKind::Right, BridgeTabLeader::Dot);
    assert_eq!(report(&mut e, "Own").tab_stops, [center, right]);

    let asked = |stops: Vec<BridgeTabStop>| BridgeStyleProperties {
        tab_stops: Some(stops),
        ..Default::default()
    };
    let before = definitions(&mut e);
    change(&mut e, "Own", asked(vec![center, right]));
    assert!(!e.undo.can_undo(), "it shows them already");
    for (stops, field) in [
        (vec![center; 65], "properties.tab_stops (tab stop count)"),
        (
            vec![center, left(9e9)],
            "properties.tab_stops[1].position_pt",
        ),
    ] {
        let said = apply(
            &mut e,
            Command::ModifyStyle {
                style_id: "Own".into(),
                properties: asked(stops),
            },
        );
        let Event::Error { kind, message, .. } = said else {
            panic!("{said:?}");
        };
        assert_eq!(kind, Some(ErrorKind::OutOfRange));
        assert!(message.contains(field), "{message}");
    }

    change(&mut e, "Own", asked(vec![left(72.0), right]));
    assert_eq!(report(&mut e, "Own").tab_stops, [left(72.0), right]);
    let tabs = "<w:tabs><w:tab w:val=\"left\" w:leader=\"hyphen\" w:pos=\"1440\"/>\
         <w:tab w:val=\"clear\" w:pos=\"4680\"/></w:tabs>";
    let xml = definition(&mut e, "Own");
    assert!(xml.contains(tabs), "{xml}");
    /* Back to what the style beneath gives: nothing of its own is left. */
    change(&mut e, "Own", asked(vec![center, right]));
    let xml = definition(&mut e, "Own");
    assert!(!xml.contains("w:tab"), "{xml}");
    change(&mut e, "Base", asked(Vec::new()));
    let xml = definition(&mut e, "Base");
    assert!(!xml.contains("w:tab"), "{xml}");
    assert!(report(&mut e, "Own").tab_stops.is_empty());

    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    assert!(!e.undo.can_undo(), "one step each");
    assert_eq!(definitions(&mut e), before);
}

/// Issue #1375 — the lines around a style's paragraphs, those of the style
/// beneath included; a change is about the edges it names, and writes "none"
/// where the style beneath has a line.
#[test]
fn borders_are_told_and_changed() {
    let paragraph = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>";
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:pPr><w:pBdr>\
         <w:top w:val=\"double\" w:sz=\"6\" w:space=\"3\" w:color=\"FF0000\"/>\
         <w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"auto\" w:shadow=\"1\"/>\
         </w:pBdr></w:pPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Bare\">\
         <w:name w:val=\"Bare\"/></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/></w:style>";
    let source = format_docx::test_fixtures::package_with_styles(paragraph, "", styles);
    let mut e = open(&source);
    let red = Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let line = |style, size_eighth_pt, color, space_pt, shadow| BridgeBorderStroke {
        style,
        size_eighth_pt,
        color,
        space_pt: Some(space_pt),
        shadow: Some(shadow),
    };
    let top = line(BridgeBorderStyle::Double, 6, Some(red), 3, false);
    let bottom = line(BridgeBorderStyle::Single, 8, None, 1, true);
    let lines = BridgeCellBorders {
        top: Some(top),
        bottom: Some(bottom),
        ..Default::default()
    };
    assert_eq!(report(&mut e, "Own").borders, Some(lines.clone()));
    assert_eq!(report(&mut e, "Bare").borders, None);
    assert_eq!(report(&mut e, "Loud").borders, None);

    let asked = |lines: BridgeCellBorders, edges: BorderEdges| BridgeStyleProperties {
        borders: Some(Box::new(ParagraphBordersPatch { lines, edges })),
        ..Default::default()
    };
    let all = BorderEdges {
        top: true,
        left: true,
        bottom: true,
        right: true,
        between: true,
    };
    let before = definitions(&mut e);
    change(&mut e, "Own", asked(lines, all));
    assert!(!e.undo.can_undo(), "it shows them already");
    let left = |size| BridgeCellBorders {
        left: Some(line(BridgeBorderStyle::Single, size, None, 4, false)),
        ..Default::default()
    };
    let said = apply(
        &mut e,
        Command::ModifyStyle {
            style_id: "Own".into(),
            properties: asked(left(200), all),
        },
    );
    let Event::Error { kind, message, .. } = said else {
        panic!("{said:?}");
    };
    assert_eq!(kind, Some(ErrorKind::OutOfRange));
    let field = "properties.borders.lines.left.size_eighth_pt";
    assert!(message.contains(field), "{message}");

    /* The top goes, a left one comes, nobody speaks of the bottom. */
    let two = BorderEdges {
        top: true,
        left: true,
        ..Default::default()
    };
    change(&mut e, "Own", asked(left(12), two));
    let expected = BridgeCellBorders {
        bottom: Some(bottom),
        ..left(12)
    };
    assert_eq!(report(&mut e, "Own").borders, Some(expected));
    let xml = definition(&mut e, "Own");
    let own = "<w:pBdr><w:top w:val=\"none\" w:sz=\"0\"/>\
         <w:left w:val=\"single\" w:sz=\"12\" w:space=\"4\"/></w:pBdr>";
    assert!(xml.contains(own), "{xml}");

    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo(), "one step");
    assert_eq!(definitions(&mut e), before);
}

/// Issue #1375 — the language of a style's Latin and of its complex-script
/// text, with what the style beneath says; each is changed by itself, and text
/// in the style speaks it.
#[test]
fn languages_are_told_and_changed() {
    let paragraph = "<w:p><w:pPr><w:pStyle w:val=\"Own\"/></w:pPr><w:r><w:t>own</w:t></w:r></w:p>";
    let styles = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Base\">\
         <w:name w:val=\"Base\"/><w:rPr><w:lang w:val=\"de-DE\" w:eastAsia=\"ja-JP\"/></w:rPr>\
         </w:style><w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Own\">\
         <w:name w:val=\"Own\"/><w:basedOn w:val=\"Base\"/><w:rPr>\
         <w:lang w:eastAsia=\"ko-KR\" w:bidi=\"he-IL\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/><w:rPr><w:lang w:val=\"fr-FR\"/></w:rPr></w:style>";
    let source = format_docx::test_fixtures::package_with_styles(paragraph, "", styles);
    let mut e = open(&source);
    let spoken = |e: &mut Engine, id: &str| {
        let style = report(e, id);
        (style.attrs.language, style.language_cs)
    };
    let two = |latin: &str, complex: &str| (latin.to_owned(), complex.to_owned());
    assert_eq!(spoken(&mut e, "Own"), two("de-DE", "he-IL"));
    assert_eq!(spoken(&mut e, "Base"), two("de-DE", "ar-SA"));
    let silent = report(&mut e, "Loud").silent.expect("a character style");
    assert_eq!((silent.language, silent.language_cs), (false, true));

    let before = definitions(&mut e);
    let named = |tag: &str| {
        Some(BridgeSpanStylePatch {
            language: Some(tag.into()),
            ..Default::default()
        })
    };
    let properties = BridgeStyleProperties {
        run_props: named("en-GB"),
        complex_script: named("ar-EG").map(Box::new),
        ..Default::default()
    };
    change(&mut e, "Own", properties);
    assert_eq!(spoken(&mut e, "Own"), two("en-GB", "ar-EG"));
    let xml = definition(&mut e, "Own");
    /* What was said of text in a third script stands. */
    for part in [
        "w:val=\"en-GB\"",
        "w:eastAsia=\"ko-KR\"",
        "w:bidi=\"ar-EG\"",
    ] {
        assert!(xml.contains(part), "{part} in {xml}");
    }
    assert_eq!(xml.matches("<w:lang").count(), 1, "{xml}");
    assert_eq!(e.caret_style(&bpos_top(0, 1), true).language, "en-GB");
    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo(), "one step");
    assert_eq!(definitions(&mut e), before);

    /* What is no language says nothing. */
    let properties = BridgeStyleProperties {
        run_props: named("no tag"),
        ..Default::default()
    };
    change(&mut e, "Own", properties);
    assert!(!e.undo.can_undo());
}

/// A character style has no paragraphs: what the document gives those is not
/// its own.
#[test]
fn a_character_style_has_no_tab_stops() {
    let styles = "<w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Loud\">\
         <w:name w:val=\"Loud\"/></w:style>";
    let source = format_docx::test_fixtures::package_with_styles(&p("plain"), "", styles);
    let mut e = open(&source);
    let mut doc = e.undo.current().clone();
    doc.style_defaults.tab_stops = vec![engine::TabStop {
        position_pt: 90.0,
        ..Default::default()
    }];
    e.undo = UndoStack::new(doc, UNDO_CAP);
    let loud = report(&mut e, "Loud");
    assert!(loud.tab_stops.is_empty(), "{:?}", loud.tab_stops);
}
