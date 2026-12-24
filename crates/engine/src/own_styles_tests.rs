//! Issues #1298 / #1299 — styles made from formatted text, and brought to
//! match it.

use crate::own_styles::{NewStyle, StyleKind, StyleRefusal};
use crate::*;

/// What layout falls back to.
fn defaults() -> SpanStyle {
    SpanStyle {
        font_size: Some(11.0),
        font_size_cs: Some(11.0),
        font_family: Some(FontFamily::LiberationSans),
        ..Default::default()
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// `Normal` (default) and `Heading1` (20 pt, bold, blue, centred, level 1)
/// over `texts`.
fn doc(texts: &[&str]) -> DocumentTree {
    let mut d = DocumentTree::from_paragraphs(texts.iter().map(|t| t.to_string()));
    let normal = ParagraphStyle {
        id: "Normal".into(),
        name: "Normal".into(),
        is_default: true,
        ..Default::default()
    };
    let heading = ParagraphStyle {
        id: "Heading1".into(),
        name: "heading 1".into(),
        based_on: Some("Normal".into()),
        next: Some("Normal".into()),
        para: ParaProperties {
            alignment: Some(Alignment::Center),
            keep_next: Some(true),
            outline_level: Some(0),
            ..Default::default()
        },
        run: SpanStyle {
            font_size: Some(20.0),
            font_size_cs: Some(20.0),
            bold: Some(true),
            bold_cs: Some(true),
            color: Some(BLUE),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Normal".into(), normal);
    d.styles.insert("Heading1".into(), heading);
    d.with_styles_applied()
}

fn at(block: u32) -> BlockPath {
    BlockPath::top(block)
}

fn part(block: u32, lo: u32, hi: u32) -> RangeTarget {
    RangeTarget {
        path: at(block),
        lo,
        hi,
        mark: false,
    }
}

fn whole(d: &DocumentTree, block: u32) -> RangeTarget {
    let hi = d.nth_paragraph(block).unwrap().text.len() as u32;
    RangeTarget {
        mark: true,
        ..part(block, 0, hi)
    }
}

fn format(d: &DocumentTree, target: RangeTarget, patch: SpanStyle) -> DocumentTree {
    d.try_apply_style_targets(&[target], patch).unwrap()
}

/// 16 pt, red, bold in both sets.
fn loud() -> SpanStyle {
    SpanStyle {
        font_size: Some(16.0),
        font_size_cs: Some(16.0),
        color: Some(RED),
        bold: Some(true),
        bold_cs: Some(true),
        ..Default::default()
    }
}

fn paragraph(d: &DocumentTree, block: u32) -> &Paragraph {
    d.nth_paragraph(block).unwrap()
}

fn with_props(d: &DocumentTree, block: u32, f: impl Fn(&mut ParaProperties)) -> DocumentTree {
    let mut p = paragraph(d, block).clone();
    f(&mut p.direct_overrides);
    d.style_cascade().recompute(&mut p, &d.style_defaults);
    let mut out = d.clone();
    out.blocks.set(block as usize, Block::Paragraph(p));
    out.with_list_markers_refreshed()
}

/// What the text and the mark of each paragraph look like, and its paragraph.
fn looks(d: &DocumentTree) -> Vec<(Vec<SpanStyle>, ParaProperties, Indent)> {
    let of = |block: u32| {
        let (p, path) = (d.nth_paragraph(block).unwrap(), at(block));
        let look = |own: Option<&SpanStyle>| {
            let look = d.resolve_text_style_at(&path, p.style_id.as_deref(), own);
            crate::format_painter::spelled(&defaults(), look)
        };
        let text = (0..p.text.len() as u32)
            .filter(|&at| p.text.is_char_boundary(at as usize))
            .map(|at| look(Some(&p.style_at(at))));
        let runs = text.chain([look(p.mark_style.as_deref())]).collect();
        let props = ParaProperties {
            grab_bag: None,
            change: None,
            ..p.props.clone()
        };
        (runs, props, p.shown_indent())
    };
    (0..d.blocks.len() as u32).map(of).collect()
}

fn new_style<'a>(id: &'a str, name: &'a str, kind: StyleKind) -> NewStyle<'a> {
    NewStyle {
        id,
        name,
        kind,
        based_on: None,
        next: None,
    }
}

fn make(d: &DocumentTree, targets: &[RangeTarget], name: &str) -> DocumentTree {
    let id = d.own_style_id(name);
    let new = new_style(&id, name, StyleKind::Paragraph);
    let made = d.try_new_style(targets, &new, None, &defaults(), None);
    made.unwrap()
}

#[test]
fn a_paragraph_style_takes_what_the_text_has_and_leaves_it_plain() {
    let d = doc(&["Callout text", "Other"]);
    let d = format(&d, whole(&d, 0), loud());
    let d = with_props(&d, 0, |p| {
        p.alignment = Some(Alignment::End);
        p.set_space_before(240);
        p.indent.set_start(720);
        p.shading = Some([255, 255, 0, 255]);
        p.keep_next = Some(true);
    });
    let made = make(&d, &[whole(&d, 0)], "  Callout Box ");

    let style = &made.styles["CalloutBox"];
    assert_eq!(
        (style.name.as_str(), style.based_on.as_deref()),
        ("Callout Box", Some("Normal"))
    );
    assert_eq!(style.run, loud());
    assert_eq!(style.para.alignment, Some(Alignment::End));
    assert_eq!(style.para.spacing.before_twips, 240);
    assert_eq!(style.para.indent.start_twips, 720);
    assert_eq!(style.para.keep_next, Some(true));
    assert!(style.gallery.q_format && !style.is_default && style.next.is_none());
    let half = made.character_half("CalloutBox").unwrap();
    assert_eq!((half.id.as_str(), &half.run), ("CalloutBoxChar", &loud()));

    let p = paragraph(&made, 0);
    assert_eq!(p.style_id.as_deref(), Some("CalloutBox"));
    assert!(p.spans.is_empty(), "{:?}", p.spans);
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
    assert_eq!(p.direct_overrides, ParaProperties::default());
    assert_eq!(looks(&made), looks(&d), "the text looks as it did");
    let other = |d: &DocumentTree| format!("{:?}", paragraph(d, 1));
    assert_eq!(other(&made), other(&d));
    assert!(made.styles_dirty);
    let row = made.style_gallery();
    let row = row.iter().find(|r| r.id == "CalloutBox").unwrap();
    assert!(row.quick, "it stands in the gallery");
}

#[test]
fn what_only_some_words_have_stays_on_them() {
    let d = doc(&["one two three"]);
    let red = SpanStyle {
        color: Some(RED),
        ..Default::default()
    };
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    let d = format(&d, whole(&d, 0), red.clone());
    let d = format(&d, part(0, 4, 7), italic.clone());
    let made = make(&d, &[part(0, 5, 5)], "Mixed");
    assert_eq!(made.styles["Mixed"].run, red, "not the italics of one word");
    let p = paragraph(&made, 0);
    assert_eq!(p.spans.len(), 1);
    assert_eq!(
        (p.spans[0].start, p.spans[0].end, &p.spans[0].style),
        (4, 7, &italic)
    );
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn a_style_made_of_a_heading_says_what_differs_from_it() {
    let d = doc(&["Title"]);
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Heading1".into());
    let mut d = d;
    d.blocks.set(0, Block::Paragraph(p));
    let d = d.with_styles_applied();
    let off = SpanStyle {
        bold: Some(false),
        bold_cs: Some(false),
        color: Some(BLUE),
        ..Default::default()
    };
    let d = format(&d, whole(&d, 0), off);
    let made = make(&d, &[whole(&d, 0)], "Light");
    let style = &made.styles["Light"];
    assert_eq!(style.based_on.as_deref(), Some("Heading1"));
    let bold = (style.run.bold, style.run.bold_cs, style.run.color);
    assert_eq!(
        bold,
        (Some(false), Some(false), None),
        "the heading is blue"
    );
    assert_eq!(style.para, ParaProperties::default());
    assert!(paragraph(&made, 0).spans.is_empty());
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn based_on_another_style_the_text_keeps_its_look() {
    let mut d = doc(&["Title words"]);
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Heading1".into());
    d.blocks.set(0, Block::Paragraph(p));
    let d = d.with_styles_applied();
    let small = SpanStyle {
        font_size: Some(9.0),
        ..Default::default()
    };
    let d = format(&d, part(0, 0, 5), small);
    let new = NewStyle {
        based_on: Some("Normal"),
        next: Some("Heading1"),
        ..new_style("Own", "Own", StyleKind::Paragraph)
    };
    let made = d.try_new_style(&[whole(&d, 0)], &new, None, &defaults(), None);
    let made = made.unwrap();
    let style = &made.styles["Own"];
    assert_eq!(style.based_on.as_deref(), Some("Normal"));
    assert_eq!(style.next.as_deref(), Some("Heading1"));
    assert_eq!((style.run.bold, style.run.color), (Some(true), Some(BLUE)));
    assert_eq!(
        style.run.font_size, None,
        "two sizes: neither is the style's"
    );
    assert_eq!(style.para.alignment, Some(Alignment::Center));
    assert_eq!(style.para.outline_level, None, "a level is no look");
    /* The mark says nothing itself: it follows the style. */
    let text = |d: &DocumentTree| looks(d)[0].0[..11].to_vec();
    assert_eq!(text(&made), text(&d));
}

#[test]
fn off_is_said_where_the_new_parent_has_it_on() {
    let d = doc(&["Plain words"]);
    let new = NewStyle {
        based_on: Some("Heading1"),
        ..new_style("Own", "Own", StyleKind::Paragraph)
    };
    let made = d.try_new_style(&[whole(&d, 0)], &new, None, &defaults(), None);
    let made = made.unwrap();
    let texts = |d: &DocumentTree| looks(d).into_iter().map(|l| l.0).collect::<Vec<_>>();
    assert_eq!(texts(&made), texts(&d));
    assert!(paragraph(&made, 0).spans.is_empty());
    assert_eq!(paragraph(&made, 0).props.alignment, Some(Alignment::Start));
}

#[test]
fn latin_and_arabic_text_say_their_own_sizes() {
    let text = "Word \u{645}\u{631}\u{62D}\u{628}\u{627}";
    let d = doc(&[text]);
    let latin = SpanStyle {
        font_size: Some(14.0),
        ..Default::default()
    };
    let arabic = SpanStyle {
        font_size_cs: Some(18.0),
        rtl: Some(true),
        ..Default::default()
    };
    let end = text.len() as u32;
    let d = format(&d, part(0, 0, 5), latin);
    let d = format(&d, part(0, 5, end), arabic);
    let made = make(
        &d,
        &[whole(&d, 0)],
        "\u{623}\u{633}\u{644}\u{648}\u{628}\u{64A}",
    );
    let style = &made.styles["Style1"];
    assert_eq!(style.name, "\u{623}\u{633}\u{644}\u{648}\u{628}\u{64A}");
    assert_eq!(
        (style.run.font_size, style.run.font_size_cs),
        (Some(14.0), Some(18.0))
    );
    assert_eq!(style.run.rtl, None, "the direction is the text's");
    let p = paragraph(&made, 0);
    assert_eq!(p.style_at(0), SpanStyle::default());
    let marked = SpanStyle {
        rtl: Some(true),
        ..Default::default()
    };
    assert_eq!(p.style_at(5), marked);
}

#[test]
fn an_empty_paragraph_gives_what_typing_there_would_look_like() {
    let d = doc(&[""]);
    let typing = loud();
    let new = new_style("Own", "Own", StyleKind::Paragraph);
    let made = d.try_new_style(&[part(0, 0, 0)], &new, Some(&typing), &defaults(), None);
    assert_eq!(made.unwrap().styles["Own"].run, loud());
}

#[test]
fn hidden_text_and_objects_do_not_speak() {
    let d = doc(&["seen hidden"]);
    let d = format(&d, part(0, 0, 5), loud());
    let hidden = SpanStyle {
        vanish: Some(true),
        ..Default::default()
    };
    let d = format(&d, part(0, 5, 11), hidden.clone());
    let made = make(&d, &[whole(&d, 0)], "Own");
    assert_eq!(made.styles["Own"].run, loud());
    assert_eq!(paragraph(&made, 0).style_at(6).vanish, Some(true));
}

#[test]
fn several_paragraphs_come_along_as_apply_style_puts_them() {
    let d = doc(&["first", "second", "third"]);
    let mut d = d;
    for k in 0..3 {
        d = format(&d, whole(&d, k), loud());
        d = with_props(&d, k, |p| p.alignment = Some(Alignment::Center));
    }
    let d = with_props(&d, 1, |p| p.indent.set_start(360));
    let targets = [whole(&d, 0), whole(&d, 1), whole(&d, 2)];
    let made = make(&d, &targets, "Own");
    for k in 0..3 {
        let p = paragraph(&made, k);
        assert_eq!(p.style_id.as_deref(), Some("Own"));
        assert!(p.spans.is_empty());
        assert_eq!(p.direct_overrides.alignment, None);
    }
    assert_eq!(paragraph(&made, 1).direct_overrides.indent.start_twips, 360);
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn ids_are_free_whatever_the_case_and_never_words_own() {
    let mut d = doc(&["a"]);
    let own = |d: &DocumentTree, name: &str| d.own_style_id(name);
    assert_eq!(own(&d, "My Style 2"), "MyStyle2");
    assert_eq!(own(&d, "Heading 1"), "Heading11");
    assert_eq!(own(&d, "title"), "title", "Word's is `Title`");
    assert_eq!(own(&d, "\u{645}\u{631}\u{62D}\u{628}\u{627}"), "Style1");
    d.styles
        .insert("mystyle2".into(), ParagraphStyle::default());
    d.char_styles
        .insert("STYLE1".into(), CharacterStyle::default());
    assert_eq!(own(&d, "My Style 2"), "MyStyle21");
    assert_eq!(own(&d, "\u{645}"), "Style2");
    /* Text that names a style nobody defines must not fall into this one. */
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Lost".into());
    d.blocks.set(0, Block::Paragraph(p));
    assert_eq!(own(&d, "Lost"), "Lost1");
    let package = SourcePackage {
        entries: vec![PackageEntry {
            name: "word/styles.xml".into(),
            data: br#"<w:style w:type="numbering" w:styleId="Outline">"#
                .to_vec()
                .into(),
            media_ref: None,
        }],
        ..SourcePackage::default()
    };
    d.source_package = Some(std::sync::Arc::new(package));
    assert_eq!(own(&d, "Outline"), "Outline1");
}

#[test]
fn names_word_has_or_cannot_have_are_refused() {
    let d = make(&doc(&["a"]), &[part(0, 0, 0)], "Body Note");
    let refused = |name: &str| {
        let new = new_style("X", name, StyleKind::Paragraph);
        let made = d.try_new_style(&[part(0, 0, 0)], &new, None, &defaults(), None);
        made.map(|_| ()).unwrap_err()
    };
    let long = "x".repeat(254);
    for name in ["", "  ", "a,b", "a;b", "a\\b", "{a}", "a\u{7}", &long] {
        assert_eq!(refused(name), StyleRefusal::BadName, "{name:?}");
    }
    let taken = [
        "body note",
        "BODY NOTE ",
        "Normal",
        "Heading 1",
        "heading 7",
        "Emphasis",
        "Table Grid",
        "Comment Text",
        "No List",
        "Hyperlink",
        "List Bullet",
        "list number 5",
        "Body Text 2",
        "HTML Code",
    ];
    for name in taken {
        assert_eq!(refused(name), StyleRefusal::NameTaken, "{name:?}");
    }
    for name in ["List 6", "Date 2", "Heading 10", "My list 2"] {
        assert!(d.styles.len() < make(&d, &[part(0, 0, 0)], name).styles.len());
    }
    let new = NewStyle {
        based_on: Some("Nowhere"),
        ..new_style("X", "X", StyleKind::Paragraph)
    };
    let made = d.try_new_style(&[part(0, 0, 0)], &new, None, &defaults(), None);
    let lost = StyleRefusal::NoSuchStyle("Nowhere".into());
    assert_eq!(made.map(|_| ()).unwrap_err(), lost);
}

#[test]
fn a_document_without_styles_gets_its_default_one_too() {
    let d = DocumentTree::from_paragraphs(["bare".to_string()]);
    let d = format(&d, whole(&d, 0), loud());
    let made = make(&d, &[whole(&d, 0)], "Own");
    let normal = &made.styles["Normal"];
    assert!(normal.is_default);
    assert_eq!(made.styles["Own"].based_on.as_deref(), Some("Normal"));
    assert_eq!(paragraph(&made, 0).style_id.as_deref(), Some("Own"));
}

#[test]
fn a_character_style_takes_the_words_and_nothing_of_their_paragraph() {
    let d = doc(&["one two three"]);
    let d = format(&d, part(0, 4, 7), loud());
    let id = d.own_style_id("Key word");
    let new = new_style(&id, "Key word", StyleKind::Character);
    let made = d.try_new_style(&[part(0, 4, 7)], &new, None, &defaults(), None);
    let made = made.unwrap();
    let style = &made.char_styles["Keyword"];
    assert_eq!(style.run, loud());
    let parent = style.based_on.as_deref().unwrap();
    assert!(made.char_styles[parent].is_default);
    let p = paragraph(&made, 0);
    assert_eq!(p.style_id, None);
    assert_eq!(p.style_at(4), SpanStyle::char_style_patch(Some("Keyword")));
    assert_eq!(looks(&made), looks(&d));
    let row = made.character_gallery();
    assert!(row.iter().any(|r| r.id == "Keyword" && r.quick));
}

#[test]
fn bold_words_of_a_bold_paragraph_stay_bold() {
    let mut d = doc(&["Title words"]);
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Heading1".into());
    /* A file says it like this; by hand, bold on a bold heading says nothing. */
    let p = p.restyle_with(0, 5, |_| loud());
    d.blocks.set(0, Block::Paragraph(p));
    let d = d.with_styles_applied();
    let new = new_style("Own", "Own", StyleKind::Character);
    let made = d.try_new_style(&[part(0, 0, 5)], &new, None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(made.char_styles["Own"].run.bold, Some(true));
    let own = paragraph(&made, 0).style_at(0);
    assert_eq!(
        own.bold,
        Some(true),
        "in bold text the style alone switches it off"
    );
    assert_eq!(own.color, None);
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn a_character_style_on_words_of_two_styles_keeps_both_looks() {
    let d = doc(&["one two"]);
    let (d, strong) = d.with_char_style_for("Strong");
    let d = format(
        &d,
        part(0, 0, 3),
        SpanStyle::char_style_patch(Some(&strong)),
    );
    let red = SpanStyle {
        color: Some(RED),
        ..Default::default()
    };
    let d = format(&d, part(0, 0, 7), red.clone());
    let new = new_style("Own", "Own", StyleKind::Character);
    let made = d.try_new_style(&[part(0, 0, 7)], &new, None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(made.char_styles["Own"].run, red);
    assert_eq!(paragraph(&made, 0).style_at(0).bold, Some(true));
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn an_updated_style_reaches_all_its_paragraphs() {
    let mut d = doc(&["One", "Body", "Two"]);
    for k in [0, 2] {
        let mut p = paragraph(&d, k).clone();
        p.style_id = Some("Heading1".into());
        d.blocks.set(k as usize, Block::Paragraph(p));
    }
    let mut d = d.with_styles_applied();
    d.add_character_half("Heading1");
    let red = SpanStyle {
        color: Some(RED),
        bold: Some(false),
        bold_cs: Some(false),
        ..Default::default()
    };
    let d = format(&d, whole(&d, 0), red);
    let d = with_props(&d, 0, |p| p.set_space_after(200));
    let made = d.try_update_style(&[whole(&d, 0)], "Heading1", None, &defaults(), None);
    let made = made.unwrap();
    let style = &made.styles["Heading1"];
    assert_eq!((style.run.color, style.run.bold), (Some(RED), Some(false)));
    assert_eq!(style.run.font_size, Some(20.0), "the rest stays");
    assert_eq!(
        (style.para.keep_next, style.para.spacing.after_twips),
        (Some(true), 200)
    );
    let half = made.character_half("Heading1").unwrap();
    assert_eq!(half.run, style.run, "one style, two halves");
    assert!(paragraph(&made, 0).spans.is_empty());
    assert_eq!(
        paragraph(&made, 0).direct_overrides,
        ParaProperties::default()
    );
    let look = looks(&made);
    assert_eq!(look[0], looks(&d)[0]);
    assert_eq!(look[2].0[0], look[0].0[0], "the other heading follows");
    assert_eq!(look[2].1.spacing.after_twips, 200);
    assert_eq!(look[1], looks(&d)[1]);
    let again = made.try_update_style(&[whole(&made, 0)], "Heading1", None, &defaults(), None);
    assert!(again.is_none(), "nothing left to update");
}

#[test]
fn of_several_headings_the_first_says_the_look_and_each_keeps_its_direction() {
    let mut d = doc(&["One", "Two"]);
    for k in [0, 1] {
        let mut p = paragraph(&d, k).clone();
        p.style_id = Some("Heading1".into());
        d.blocks.set(k as usize, Block::Paragraph(p));
    }
    let d = d.with_styles_applied();
    let d = with_props(&d, 0, |p| p.direction = Some(TextDirection::Rtl));
    let red = SpanStyle {
        color: Some(RED),
        ..Default::default()
    };
    let large = SpanStyle {
        font_size: Some(30.0),
        ..Default::default()
    };
    let d = format(&d, whole(&d, 0), red);
    let d = format(&d, whole(&d, 1), large.clone());
    let both = [whole(&d, 0), whole(&d, 1)];
    let made = d.try_update_style(&both, "Heading1", None, &defaults(), None);
    let made = made.unwrap();
    let style = &made.styles["Heading1"];
    assert_eq!(
        (style.run.color, style.run.font_size),
        (Some(RED), Some(20.0))
    );
    assert_eq!(style.para.direction, None);
    let directions = [0, 1].map(|k| paragraph(&made, k).direct_overrides.direction);
    assert_eq!(directions, [Some(TextDirection::Rtl), None]);
    assert!(paragraph(&made, 0).spans.is_empty());
    assert_eq!(
        paragraph(&made, 1).style_at(0),
        large,
        "what it says itself"
    );
}

#[test]
fn some_words_of_a_heading_change_all_of_it() {
    let mut d = doc(&["Title words"]);
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Heading1".into());
    d.blocks.set(0, Block::Paragraph(p));
    let d = d.with_styles_applied();
    let red = SpanStyle {
        color: Some(RED),
        ..Default::default()
    };
    let d = format(&d, part(0, 0, 5), red);
    let made = d.try_update_style(&[part(0, 0, 5)], "Heading1", None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(made.styles["Heading1"].run.color, Some(RED));
    assert!(
        paragraph(&made, 0).spans.is_empty(),
        "the other words follow"
    );
    /* A caret says what typing there looks like. */
    let typing = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    let caret = [part(0, 7, 7)];
    let made = made.try_update_style(&caret, "Heading1", Some(&typing), &defaults(), None);
    assert_eq!(made.unwrap().styles["Heading1"].run.italic, Some(true));
}

#[test]
fn a_paragraph_out_of_the_style_goes_into_it() {
    let d = doc(&["Looks like a heading", "Body"]);
    let d = format(&d, whole(&d, 0), loud());
    let d = with_props(&d, 0, |p| p.set_space_before(120));
    let made = d.try_update_style(&[whole(&d, 0)], "Heading1", None, &defaults(), None);
    let made = made.unwrap();
    let style = &made.styles["Heading1"];
    assert_eq!(style.run, loud());
    assert_eq!(
        style.para.alignment,
        Some(Alignment::Start),
        "it is not centred"
    );
    assert_eq!(style.para.spacing.before_twips, 120);
    let flow = (style.para.keep_next, style.para.outline_level);
    assert_eq!(flow, (Some(true), Some(0)), "a heading stays one");
    let p = paragraph(&made, 0);
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert!(p.spans.is_empty());
    assert_eq!(looks(&made)[0].0, looks(&d)[0].0);
}

#[test]
fn some_words_take_the_character_half() {
    let mut d = doc(&["one two three"]);
    d.add_character_half("Heading1");
    let d = format(&d, part(0, 4, 7), loud());
    let made = d.try_update_style(&[part(0, 4, 7)], "Heading1", None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(made.styles["Heading1"].run, loud());
    assert_eq!(made.styles["Heading1"].para, d.styles["Heading1"].para);
    let p = paragraph(&made, 0);
    assert_eq!(p.style_id, None);
    let named = SpanStyle::char_style_patch(Some("Heading1Char"));
    assert_eq!(p.style_at(4), named);
    assert_eq!(looks(&made), looks(&d));
}

#[test]
fn a_latent_style_is_defined_by_its_update() {
    let d = doc(&["Quoted"]);
    let red = SpanStyle {
        color: Some(RED),
        ..Default::default()
    };
    let d = format(&d, whole(&d, 0), red);
    let made = d.try_update_style(&[whole(&d, 0)], "Quote", None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(made.styles["Quote"].run.color, Some(RED));
    assert_eq!(
        made.styles["Quote"].run.italic,
        Some(false),
        "the text is upright"
    );
    assert_eq!(paragraph(&made, 0).style_id.as_deref(), Some("Quote"));
    assert!(
        d.try_update_style(&[whole(&d, 0)], "Nowhere", None, &defaults(), None)
            .is_none()
    );
}

#[test]
fn an_updated_character_style_drops_what_its_words_switched_off() {
    let d = doc(&["one two"]);
    let (d, strong) = d.with_char_style_for("Strong");
    let named = SpanStyle::char_style_patch(Some(&strong));
    let d = format(&d, part(0, 0, 3), named.clone());
    let d = format(&d, part(0, 4, 7), named.clone());
    let change = SpanStyle {
        bold: Some(false),
        bold_cs: Some(false),
        color: Some(RED),
        ..Default::default()
    };
    let d = format(&d, part(0, 0, 3), change);
    let made = d.try_update_style(&[part(0, 0, 3)], &strong, None, &defaults(), None);
    let made = made.unwrap();
    let run = &made.char_styles[&strong].run;
    assert_eq!((run.bold, run.color), (Some(false), Some(RED)));
    let p = paragraph(&made, 0);
    assert_eq!((p.style_at(0), p.style_at(4)), (named.clone(), named));
    let look = looks(&made)[0].0.clone();
    assert_eq!(look[0], look[4], "the other word follows");
}

#[test]
fn a_list_in_a_style_keeps_its_indent() {
    let mut d = doc(&["item", "next"]);
    let num_id = std::sync::Arc::make_mut(&mut d.numbering)
        .start_new_list(numbering::ListSynthesisKind::Number);
    let d = with_props(&d, 0, |p| {
        p.list_item = Some(NumPr {
            num_id: Some(num_id),
            ilvl: Some(1),
        });
        p.indent.set_end(300);
    });
    assert!(paragraph(&d, 0).resolved_marker.is_some());
    let made = make(&d, &[whole(&d, 0)], "Own list");
    let p = paragraph(&made, 0);
    assert_eq!(p.direct_overrides, ParaProperties::default());
    assert_eq!(p.list_item, paragraph(&d, 0).list_item);
    assert_eq!(p.resolved_marker, paragraph(&d, 0).resolved_marker);
    let measures = |i: Indent| {
        (
            i.start_twips,
            i.end_twips,
            i.first_line_twips,
            i.hanging_twips,
        )
    };
    assert_eq!(
        measures(p.shown_indent()),
        measures(paragraph(&d, 0).shown_indent())
    );
}

/// Issue #1398 — Word reads on which level a style stands off the list, never
/// off the style.
#[test]
fn the_level_of_a_list_names_the_style_that_stands_on_it() {
    let mut d = doc(&["item", "next"]);
    let store = std::sync::Arc::make_mut(&mut d.numbering);
    let num_id = store.start_new_list(numbering::ListSynthesisKind::Number);
    store.dirty = false;
    let on = |d: &DocumentTree, block, ilvl| {
        with_props(d, block, |p| {
            p.list_item = Some(NumPr {
                num_id: Some(num_id),
                ilvl: Some(ilvl),
            })
        })
    };
    let names = |d: &DocumentTree| {
        let of = |ilvl| d.numbering.level_for(num_id, ilvl).unwrap().style.clone();
        [0, 1, 2].map(|ilvl| of(ilvl).unwrap_or_default())
    };
    let d = on(&on(&d, 0, 1), 1, 1);
    let made = make(&d, &[whole(&d, 0)], "Own list");
    assert_eq!(names(&made), ["", "Ownlist", ""]);
    assert!(made.numbering.dirty, "the file says it");
    assert_eq!(names(&d), ["", "", ""], "the step before does not");
    assert_eq!(
        paragraph(&made, 0).resolved_marker,
        paragraph(&d, 0).resolved_marker
    );
    assert_eq!(paragraph(&made, 1), paragraph(&d, 1));

    /* A level belongs to one style: another one gets a list of its own, and
    the text it was made from stays in its list. */
    let other = make(&made, &[whole(&made, 1)], "Other list");
    assert_eq!(names(&other), ["", "Ownlist", ""]);
    let own = other.styles["Otherlist"].para.list_item.unwrap();
    assert!(own.num_id != Some(num_id) && own.ilvl == Some(1));
    let level = other.numbering.level_for(own.num_id.unwrap(), 1).unwrap();
    assert_eq!(level.style.as_deref(), Some("Otherlist"));
    assert_eq!(paragraph(&other, 1).style_id.as_deref(), Some("Otherlist"));
    assert_eq!(
        paragraph(&other, 1).list_item,
        paragraph(&made, 1).list_item
    );
    assert_eq!(looks(&other), looks(&made));

    /* The style goes to another level, and its name with it. */
    let deeper = on(&made, 0, 2);
    let moved = deeper.try_update_style(&[whole(&deeper, 0)], "Ownlist", None, &defaults(), None);
    assert_eq!(names(&moved.unwrap()), ["", "", "Ownlist"]);

    /* No list, no word about one. */
    let plain = make(&doc(&["text"]), &[part(0, 0, 4)], "Plain");
    assert!(!plain.numbering.dirty);
}

/// Issue #1398 — Word writes an item it has moved within the list of its style
/// as a level alone (`<w:numPr><w:ilvl/></w:numPr>`), and so does a style made
/// from it.
#[test]
fn a_style_that_says_only_its_level_stands_on_it() {
    let mut d = doc(&["item", "deeper"]);
    let store = std::sync::Arc::make_mut(&mut d.numbering);
    let num_id = store.start_new_list(numbering::ListSynthesisKind::Number);
    store.dirty = false;
    let listed = ParagraphStyle {
        id: "Listed".into(),
        name: "Listed".into(),
        based_on: Some("Normal".into()),
        para: ParaProperties {
            list_item: Some(ListItem { num_id, ilvl: 0 }.into()),
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Listed".into(), listed);
    for block in 0..2 {
        let mut p = paragraph(&d, block).clone();
        p.style_id = Some("Listed".into());
        d.blocks.set(block as usize, Block::Paragraph(p));
    }
    let level = NumPr {
        num_id: None,
        ilvl: Some(1),
    };
    let d = with_props(&d.with_styles_applied(), 1, |p| p.list_item = Some(level));
    let item = Some(ListItem { num_id, ilvl: 1 });
    assert_eq!(paragraph(&d, 1).list_item, item);

    let made = make(&d, &[whole(&d, 1)], "Deeper");
    assert_eq!(made.styles["Deeper"].para.list_item, Some(level));
    assert_eq!(paragraph(&made, 1).list_item, item);
    let of = |ilvl| made.numbering.level_for(num_id, ilvl).unwrap();
    assert_eq!(of(1).style.as_deref(), Some("Deeper"));
    assert!(made.numbering.dirty, "the file says it");
}

/// Issue #1398 — a heading has its number from its style. One made from it over
/// another base counts for itself; the heading goes on where it counted.
#[test]
fn a_numbered_heading_keeps_its_number_in_a_style_made_from_it() {
    let mut d = doc(&["One", "Two", "Three"]);
    for block in 0..3 {
        let mut p = paragraph(&d, block).clone();
        p.style_id = Some("Heading1".into());
        d.blocks.set(block as usize, Block::Paragraph(p));
    }
    let numbers = HeadingNumbers {
        word: String::new(),
        arabic_digits: false,
    };
    let d = d.with_styles_applied();
    let d = d.try_set_heading_numbers(Some(&numbers)).unwrap();
    let markers = |d: &DocumentTree| {
        let marker = |block| paragraph(d, block).resolved_marker.clone();
        [0, 1, 2].map(|block| marker(block).unwrap_or_default())
    };
    assert_eq!(markers(&d), ["1", "2", "3"]);

    let new = NewStyle {
        based_on: Some("Normal"),
        ..new_style("Own", "Own", StyleKind::Paragraph)
    };
    let both = [whole(&d, 1), whole(&d, 2)];
    let made = d.try_new_style(&both, &new, None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(markers(&made), ["1", "2", "3"]);
    for block in [1, 2] {
        let (p, was) = (paragraph(&made, block), paragraph(&d, block));
        assert_eq!(p.style_id.as_deref(), Some("Own"));
        assert_eq!(p.direct_list_binding(), was.list_item.map(NumPr::from));
        assert_eq!(p.shown_indent(), was.shown_indent());
    }
    /* Brought to match a heading, it takes the look and not the count. */
    let matched = made.try_update_style(&[whole(&made, 0)], "Own", None, &defaults(), None);
    assert_eq!(markers(&matched.unwrap()), ["1", "2", "3"]);
}

/// Issue #1398 — the level of a list a paragraph names sets it in over its
/// style: text that stays in its list says itself where it stands.
#[test]
fn an_item_that_stays_in_its_list_stays_where_it_stands() {
    let mut d = doc(&["item", "next"]);
    let store = std::sync::Arc::make_mut(&mut d.numbering);
    let num_id = store.start_new_list(numbering::ListSynthesisKind::Number);
    let item = |d: &DocumentTree, block, start| {
        with_props(d, block, |p| {
            p.list_item = Some(ListItem { num_id, ilvl: 0 }.into());
            p.indent.set_start(start);
        })
    };
    let d = item(&item(&d, 0, 2000), 1, 3000);
    let d = make(&d, &[whole(&d, 0)], "First");
    let made = make(&d, &[whole(&d, 1)], "Second");
    let shown = |d: &DocumentTree, block| {
        let i = paragraph(d, block).shown_indent();
        (i.start_twips, i.first_line_twips, i.hanging_twips)
    };
    assert_eq!(shown(&d, 1).0, 3000);
    assert_eq!(shown(&made, 1), shown(&d, 1));
    assert_eq!(shown(&made, 0), shown(&d, 0));
    assert_eq!(
        paragraph(&made, 1).resolved_marker,
        paragraph(&d, 1).resolved_marker
    );
    /* The next one in the style stands there by the style alone. */
    let ruled = made.styles["Second"].para.indent;
    assert_eq!(ruled.start_twips, 3000);
}

/// Issue #1399 — some words in a style based on a heading look like it.
#[test]
fn the_character_half_stands_on_the_half_of_the_parent() {
    let mut d = doc(&["Title", "some words"]);
    d.add_character_half("Heading1");
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Heading1".into());
    d.blocks.set(0, Block::Paragraph(p));
    let d = with_props(&d.with_styles_applied(), 0, |p| {
        p.alignment = Some(Alignment::End)
    });
    let made = make(&d, &[whole(&d, 0)], "Own");
    assert_eq!(made.styles["Own"].run, SpanStyle::default());
    let half = made.character_half("Own").expect("a heading formats text");
    assert_eq!(half.based_on.as_deref(), Some("Heading1Char"));

    let look = |d: &DocumentTree| {
        let words = format(
            d,
            part(1, 0, 4),
            SpanStyle::char_style_patch(Some("OwnChar")),
        );
        let look = looks(&words)[1].0[0].clone();
        (look.font_size, look.color, look.bold)
    };
    assert_eq!(look(&made), (Some(20.0), Some(BLUE), Some(true)));

    /* Based on another style, it leaves the first one. */
    let base = |d: &DocumentTree, id: &str| {
        let change = StyleChange {
            based_on: Some(Some(id.into())),
            ..Default::default()
        };
        d.try_change_style("Own", change).unwrap().unwrap()
    };
    let plain = base(&made, "Normal");
    let half = plain.character_half("Own").unwrap();
    assert_eq!(half.based_on, plain.default_char_style_id());
    let (size, color, bold) = look(&plain);
    assert_eq!((size, bold), (Some(11.0), Some(false)));
    assert_ne!(color, Some(BLUE));
    assert_eq!(look(&base(&plain, "Heading1")), look(&made));

    /* A parent that formats text and has no half hands on what it says. */
    let mut bare = doc(&["Title", "some words"]);
    let mut p = paragraph(&bare, 0).clone();
    p.style_id = Some("Heading1".into());
    bare.blocks.set(0, Block::Paragraph(p));
    let bare = bare.with_styles_applied();
    let own = make(&bare, &[whole(&bare, 0)], "Own");
    assert_eq!(look(&own), look(&made));

    /* Nothing to say of text: no half. */
    let centred = doc(&["text"]);
    let centred = with_props(&centred, 0, |p| p.alignment = Some(Alignment::Center));
    let made = make(&centred, &[whole(&centred, 0)], "Middle");
    assert!(made.character_half("Middle").is_none());
}

/// Issue #1399 — the heading of a file from another program has no character
/// half: a style based on it holds a copy of its look for some words. The copy
/// goes with the heading, whatever changes that.
#[test]
fn the_character_half_goes_with_a_parent_that_has_none() {
    let mut d = doc(&["Title", "Title", "some words"]);
    for block in [0, 1] {
        let mut p = paragraph(&d, block).clone();
        p.style_id = Some("Heading1".into());
        d.blocks.set(block as usize, Block::Paragraph(p));
    }
    let d = d.with_styles_applied();
    let d = make(&d, &[whole(&d, 0)], "Own");
    let in_own = SpanStyle::char_style_patch(Some("OwnChar"));
    let d = format(&d, part(2, 0, 4), in_own);
    /* A whole paragraph in the style, and some words in it. */
    let look = |d: &DocumentTree| {
        let shown = looks(d);
        let [title, words] = [0, 2].map(|block: usize| {
            let first = &shown[block].0[0];
            (first.font_size, first.color, first.italic)
        });
        assert_eq!(title, words);
        words
    };
    assert_eq!(look(&d), (Some(20.0), Some(BLUE), Some(false)));

    let edit = |d: &DocumentTree, id: &str, change: StyleChange| {
        d.try_change_style(id, change).unwrap().unwrap()
    };
    let slanted = SpanStyle {
        italic: Some(true),
        italic_cs: Some(true),
        ..Default::default()
    };
    let change = StyleChange {
        run: Some(slanted),
        ..Default::default()
    };
    let edited = edit(&d, "Heading1", change);
    assert_eq!(look(&edited), (Some(20.0), Some(BLUE), Some(true)));

    let louder = format(&d, whole(&d, 1), loud());
    let one = [whole(&louder, 1)];
    let updated = louder.try_update_style(&one, "Heading1", None, &defaults(), None);
    let updated = updated.unwrap();
    assert_eq!(look(&updated), (Some(16.0), Some(RED), Some(false)));

    /* One between them comes and goes. */
    let mut between = d.clone();
    let red = ParagraphStyle {
        id: "Between".into(),
        name: "Between".into(),
        based_on: Some("Heading1".into()),
        run: SpanStyle {
            color: Some(RED),
            ..Default::default()
        },
        ..Default::default()
    };
    between.styles.insert("Between".into(), red);
    let change = StyleChange {
        based_on: Some(Some("Between".into())),
        ..Default::default()
    };
    let over = edit(&between, "Own", change);
    assert_eq!(look(&over), (Some(20.0), Some(RED), Some(false)));
    let gone = over.try_delete_style("Between").unwrap();
    assert_eq!(look(&gone), look(&d));

    /* What a half says by itself stays. */
    let mut odd = d.clone();
    let half = odd.char_styles.get_mut("OwnChar").unwrap();
    half.run.font_size = Some(30.0);
    let change = StyleChange {
        run: Some(loud()),
        ..Default::default()
    };
    let edited = edit(&odd, "Heading1", change);
    assert_eq!(edited.char_styles["OwnChar"], odd.char_styles["OwnChar"]);
}

#[test]
fn tabs_borders_and_unmodeled_children() {
    let stop = |pt: f32, kind| TabStop {
        position_pt: pt,
        kind,
        leader: TabLeader::None,
    };
    let mut d = doc(&["tabbed"]);
    let tabbed = ParagraphStyle {
        id: "Tabbed".into(),
        name: "Tabbed".into(),
        based_on: Some("Normal".into()),
        para: ParaProperties {
            tab_stops: vec![stop(72.0, TabKind::Left)],
            ..Default::default()
        },
        ..Default::default()
    };
    d.styles.insert("Tabbed".into(), tabbed);
    let mut p = paragraph(&d, 0).clone();
    p.style_id = Some("Tabbed".into());
    d.blocks.set(0, Block::Paragraph(p));
    let d = with_props(&d, 0, |p| {
        p.tab_stops = vec![stop(72.0, TabKind::Clear), stop(144.0, TabKind::Right)];
        p.borders = Some(CellBorders {
            top: Some(BorderStroke::default()),
            ..Default::default()
        });
        p.widow_control = Some(false);
        p.grab_bag = Some(Box::new(GrabBag {
            fragments: vec![
                b"<w:widowControl w:val=\"0\"/>".to_vec(),
                b"<w:kinsoku w:val=\"0\"/>".to_vec(),
            ],
        }));
    });
    let made = make(&d, &[whole(&d, 0)], "Own");
    let (style, p) = (&made.styles["Own"], paragraph(&made, 0));
    assert_eq!(style.para.tab_stops.len(), 2);
    assert_eq!(style.para.widow_control, Some(false));
    assert!(style.para.grab_bag.is_none());
    let kept = GrabBag::fragments_of(&p.direct_overrides.grab_bag);
    assert_eq!(kept, [b"<w:kinsoku w:val=\"0\"/>".to_vec()]);
    let shown = |d: &DocumentTree| {
        let props = &paragraph(d, 0).props;
        let stops: Vec<TabStop> = tab_stops::shown(&props.tab_stops).copied().collect();
        (stops, props.borders.clone(), props.widow_control)
    };
    assert_eq!(shown(&made), shown(&d));
    /* Over another style: the stop that is not wanted is cleared there. */
    let new = NewStyle {
        based_on: Some("Tabbed"),
        ..new_style("Other", "Other", StyleKind::Paragraph)
    };
    let plain = doc(&["plain"]);
    let mut plain = plain;
    plain
        .styles
        .insert("Tabbed".into(), d.styles["Tabbed"].clone());
    let made = plain.try_new_style(&[whole(&plain, 0)], &new, None, &defaults(), None);
    let made = made.unwrap();
    assert_eq!(
        tab_stops::shown(&paragraph(&made, 0).props.tab_stops).count(),
        0
    );
}

#[test]
fn in_a_table_the_style_leaves_out_what_the_table_gives() {
    let d = doc(&["before"]);
    let mut cell = d.new_table_cell();
    cell.blocks = vec![Block::Paragraph({
        let mut p = d.new_paragraph();
        p.text = "cell".into();
        p
    })];
    let mut d = d;
    let run = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    let part = TableStylePart {
        run,
        ..Default::default()
    };
    let style = TableStyle {
        id: "Slanted".into(),
        name: "Slanted".into(),
        parts: [(TableRegion::WholeTable, part)].into(),
        ..Default::default()
    };
    d.table_styles.insert("Slanted".into(), style);
    let table = Table {
        rows: vec![TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        props: TableProperties {
            table_style_id: Some("Slanted".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    d.blocks.push_back(Block::Table(table));
    let path = BlockPath {
        steps: vec![
            PathStep::Block(1),
            PathStep::Cell { row: 0, col: 0 },
            PathStep::Block(0),
        ],
    };
    let target = RangeTarget {
        path: path.clone(),
        lo: 0,
        hi: 4,
        mark: true,
    };
    let d = format(&d, target.clone(), loud());
    let look = |d: &DocumentTree| {
        let p = d.paragraph_at_path(&path).unwrap();
        let look = d.resolve_text_style_at(&path, p.style_id.as_deref(), Some(&p.style_at(0)));
        crate::format_painter::spelled(&defaults(), look)
    };
    assert_eq!(look(&d).italic, Some(true));
    let made = make(&d, &[target], "Own");
    assert_eq!(
        made.styles["Own"].run,
        loud(),
        "the italics are the table's"
    );
    assert_eq!(look(&made), look(&d));
}

/// [`own_styles`]'s list of properties is all of [`SpanStyle`]: what it does
/// not hold (a character style's name, unmodeled children) says why.
#[test]
fn every_field_is_a_unit() {
    let SpanStyle {
        font_size: _,
        font_size_cs: _,
        color: _,
        bold: _,
        bold_cs: _,
        italic: _,
        italic_cs: _,
        underline: _,
        strike: _,
        bg_color: _,
        bg_pattern: _,
        highlight: _,
        font_family: _,
        font_family_cs: _,
        caps: _,
        small_caps: _,
        vert_align: _,
        vanish: _,
        advanced:
            CharAdvanced {
                spacing_twips: _,
                scale_pct: _,
                position_half_pt: _,
            },
        letters:
            crate::LetterLook {
                line_color: _,
                line_color_theme: _,
                double_strike: _,
                border: _,
                emphasis: _,
                outline: _,
                shadow: _,
                emboss: _,
                imprint: _,
            },
        rtl: _,
        raw_font_family: _,
        font_theme: _,
        font_bindings: _,
        color_theme: _,
        lang: _,
        /* Which style it is in, not how it looks. */
        char_style: _,
        /* Stay with the text: markup nobody here writes, and what is read of it. */
        grab_bag: _,
        typography: _,
    } = SpanStyle::default();
}
