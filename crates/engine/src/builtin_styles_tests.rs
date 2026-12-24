//! Issue #785 — applying one of Word's built-in paragraph styles that the
//! style table lacks (every style of a NEW document) materializes Word's
//! definition: the paragraph shows it, Enter at its end continues with
//! Normal (`<w:next>`), Enter inside it keeps both halves in the style.

use super::*;
use crate::builtin_styles::{BUILTIN_PARAGRAPH_STYLES, builtin_paragraph_style};
use crate::{DocumentTheme, FontClass, SchemeColor};

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn heading1(d: &DocumentTree) -> DocumentTree {
    d.set_paragraph_style(pos(0, 0), pos(0, 0), Some("Heading1".into()))
}

/// The issue's steps in a new document: `HH`, Heading 1 from the style
/// menu, End, Enter → the new paragraph is Normal; Enter in the MIDDLE of
/// the heading keeps both halves Heading 1 (Word).
#[test]
fn enter_after_a_heading_in_a_new_document_continues_with_normal() {
    let d = heading1(&DocumentTree::from_text("HH"));
    assert_eq!(
        d.nth_paragraph(0).unwrap().style_id.as_deref(),
        Some("Heading1")
    );
    let end = d.split_paragraph(pos(0, 2));
    assert_eq!(
        end.nth_paragraph(1).unwrap().style_id.as_deref(),
        Some("Normal"),
        "Heading 1's <w:next> is Normal"
    );
    let middle = d.split_paragraph(pos(0, 1));
    for i in 0..2 {
        assert_eq!(
            middle.nth_paragraph(i).unwrap().style_id.as_deref(),
            Some("Heading1"),
            "half {i} of a mid-heading split"
        );
    }
}

/// The materialized definitions: the heading shows Word's built-in look
/// (20 pt, outline level 0, kept with the next paragraph); `Normal` is
/// added as the default (formatting nothing, so unstyled paragraphs do
/// not move); the table is marked for the writer.
#[test]
fn the_built_in_definition_is_materialized_once() {
    let fresh = DocumentTree::from_text("HH");
    assert!(fresh.styles.is_empty());
    let d = heading1(&fresh);
    let h = &d.styles["Heading1"];
    assert_eq!(h.name, "heading 1");
    assert_eq!(h.based_on.as_deref(), Some("Normal"));
    assert_eq!(h.next.as_deref(), Some("Normal"));
    let normal = &d.styles["Normal"];
    assert!(normal.is_default);
    assert_eq!(normal.run, SpanStyle::default());
    assert_eq!(normal.para, ParaProperties::default());
    assert!(d.styles_dirty);
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.props.outline_level, Some(0));
    assert_eq!(p.props.keep_next, Some(true));
    assert_eq!(
        d.resolve_text_style(p.style_id.as_deref(), None).font_size,
        Some(20.0)
    );
    /* Applying it again changes no definition. */
    let again = d.set_paragraph_style(pos(0, 0), pos(0, 0), Some("Heading1".into()));
    assert_eq!(again.styles.len(), 2);
}

/// Every built-in Word continues with Normal does so here: headings 1–9,
/// the title, the subtitle and the quotes; the headings' outline levels are
/// 0–8. Issue #1016 — No Spacing and List Paragraph continue with
/// themselves, and No Spacing is based on nothing.
#[test]
fn every_built_in_is_followed_by_what_word_follows_it_with() {
    for id in BUILTIN_PARAGRAPH_STYLES
        .into_iter()
        .filter(|id| *id != "Normal")
    {
        let def = builtin_paragraph_style(id, "Normal").expect(id);
        let stays = matches!(id, "NoSpacing" | "ListParagraph");
        assert_eq!(def.next.as_deref(), (!stays).then_some("Normal"), "{id}");
        let alone = id == "NoSpacing";
        assert_eq!(
            def.based_on.as_deref(),
            (!alone).then_some("Normal"),
            "{id}"
        );
        let d =
            DocumentTree::from_text("x").set_paragraph_style(pos(0, 0), pos(0, 0), Some(id.into()));
        let split = d.split_paragraph(pos(0, 1));
        assert_eq!(
            split.nth_paragraph(1).unwrap().style_id.as_deref(),
            Some(if stays { id } else { "Normal" }),
            "Enter after {id}"
        );
    }
    for level in 1..=9u8 {
        let def = builtin_paragraph_style(&format!("Heading{level}"), "Normal").unwrap();
        assert_eq!(def.para.outline_level, Some(level - 1));
    }
    assert!(builtin_paragraph_style("Heading10", "Normal").is_none());
    assert!(builtin_paragraph_style("Fancy", "Normal").is_none());
}

/// A document whose default paragraph style has another id (`a`): the
/// heading is based on and followed by it, no second Normal appears.
/// A style the table defines is never replaced; an unknown id mints
/// nothing.
#[test]
fn an_existing_table_is_respected() {
    let mut d = DocumentTree::from_text("x");
    d.styles.insert(
        "a".into(),
        ParagraphStyle {
            id: "a".into(),
            name: "Normal".into(),
            is_default: true,
            ..Default::default()
        },
    );
    let h = heading1(&d);
    assert!(!h.styles.contains_key("Normal"));
    assert_eq!(h.styles["Heading1"].next.as_deref(), Some("a"));
    assert_eq!(
        h.split_paragraph(pos(0, 1))
            .nth_paragraph(1)
            .unwrap()
            .style_id
            .as_deref(),
        Some("a")
    );
    let normal = d.set_paragraph_style(pos(0, 0), pos(0, 0), Some("Normal".into()));
    assert!(
        !normal.styles.contains_key("Normal"),
        "`a` is this document's Normal"
    );
    /* The default style is what a paragraph has that names none. */
    assert_eq!(normal.nth_paragraph(0).unwrap().style_id, None);

    /* A localized Word stores the built-in NAME under its own id: the
    menu's `Heading1` applies that style, no duplicate is minted. */
    let mut localized = d.clone();
    localized.styles.insert(
        "berschrift1".into(),
        ParagraphStyle {
            id: "berschrift1".into(),
            name: "heading 1".into(),
            based_on: Some("a".into()),
            next: Some("a".into()),
            ..Default::default()
        },
    );
    let h = heading1(&localized);
    assert_eq!(
        h.nth_paragraph(0).unwrap().style_id.as_deref(),
        Some("berschrift1")
    );
    assert!(!h.styles.contains_key("Heading1"));
    assert!(!h.styles_dirty);

    let mut own = DocumentTree::from_text("x");
    own.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "My heading".into(),
            ..Default::default()
        },
    );
    let kept = heading1(&own);
    assert_eq!(kept.styles["Heading1"].name, "My heading");
    assert!(kept.styles["Heading1"].next.is_none());
    assert!(!kept.styles_dirty);

    let fancy = DocumentTree::from_text("x").set_paragraph_style(
        pos(0, 0),
        pos(0, 0),
        Some("Fancy".into()),
    );
    assert!(fancy.styles.is_empty());
}

/// Oracle M7 — Ctrl+A, 10 pt on a heading (the mark included), Enter at
/// its end: the new paragraph is Normal at Normal's size; the style
/// switch resets the mark's direct size.
#[test]
fn the_next_style_resets_the_new_paragraphs_mark() {
    let ten = SpanStyle {
        font_size: Some(10.0),
        font_size_cs: Some(10.0),
        ..Default::default()
    };
    let d = heading1(&DocumentTree::from_text("Head"));
    let targets = d.range_targets_with_end_mark(&pos(0, 0), &pos(0, 4), true);
    let d = d.apply_style_targets(&targets, ten);
    assert_eq!(
        d.nth_paragraph(0)
            .unwrap()
            .mark_style
            .as_deref()
            .and_then(|m| m.font_size),
        Some(10.0)
    );
    let split = d.split_paragraph(pos(0, 4));
    let body = split.nth_paragraph(1).unwrap();
    assert_eq!(body.style_id.as_deref(), Some("Normal"));
    assert_eq!(body.typing_style_at(0).font_size, None);
    assert_eq!(
        split.nth_paragraph(0).unwrap().style_at(0).font_size,
        Some(10.0),
        "the heading keeps its own 10 pt"
    );
}

/// Issues #783 x #785 / #747 — the first apply of a built-in style in a new
/// document is a change (definition + paragraph); the second is none, and
/// an apply that only resets the text's direct size is one again.
#[test]
fn applying_a_builtin_style_again_changes_nothing() {
    let doc =
        DocumentTree::new().with_blocks(crate::Vector::from(vec![Block::Paragraph(Paragraph {
            text: "Title line".into(),
            ..Paragraph::default()
        })]));
    let (a, b) = (
        LogicalPos::new(BlockPath::top(0), 0),
        LogicalPos::new(BlockPath::top(0), 10),
    );
    let h1 = || Some("Heading1".to_owned());
    let styled = doc
        .try_set_paragraph_style(a.clone(), b.clone(), h1())
        .expect("the first apply changes the document");
    assert!(
        styled
            .try_set_paragraph_style(a.clone(), b.clone(), h1())
            .is_none()
    );
    let big = SpanStyle {
        font_size: Some(40.0),
        ..SpanStyle::default()
    };
    let resized = styled.apply_style(a.clone(), b.clone(), big);
    assert!(resized.try_set_paragraph_style(a, b, h1()).is_some());
}

/// A document whose theme is not Office's.
fn themed() -> DocumentTree {
    let mut theme = DocumentTheme::default();
    theme.colors.set(SchemeColor::Dark1, [0x10, 0x20, 0x30]);
    theme.colors.set(SchemeColor::Dark2, [0x55, 0x00, 0x00]);
    theme.colors.set(SchemeColor::Accent1, [0x2A, 0x9D, 0x8F]);
    theme.fonts.major.latin = "Amiri".into();
    let mut d = DocumentTree::from_text("HH");
    d.theme = Some(std::sync::Arc::new(theme));
    d
}

/// Issue #795 - in a document with a theme an added style is in the theme's
/// colours and heading fonts, by reference; so is its character half.
#[test]
fn an_added_style_is_in_the_documents_theme() {
    let d = themed();
    let theme = d.theme.clone().unwrap();
    let look = |id: &str| {
        let (d, id) = d.with_style_for(id);
        let run = d.styles[&id].run.clone();
        if let Some(half) = d.styles[&id].link.as_deref() {
            assert_eq!(d.char_styles[half].run, run, "{id}");
        }
        let color = run.color_theme.as_deref().map(|r| {
            assert_eq!(run.color, theme.resolve_color(r), "{id}");
            let by = r.shade.as_deref().or(r.tint.as_deref()).unwrap_or("-");
            format!("{} {by}", r.color)
        });
        let fonts = run.font_bindings.as_deref();
        let fonts: Vec<&str> = fonts
            .iter()
            .flat_map(|b| b.theme_attrs())
            .map(|a| a.1)
            .collect();
        (color.unwrap_or_default(), fonts.join(" "))
    };
    const LATIN: &str = "majorHAnsi majorEastAsia majorHAnsi majorBidi";
    const REST: &str = "majorEastAsia majorBidi";
    for (id, color, fonts) in [
        ("Heading1", "accent1 BF", LATIN),
        ("Heading2", "accent1 BF", LATIN),
        ("Heading3", "accent1 BF", REST),
        ("Heading5", "accent1 BF", REST),
        ("Heading7", "text1 A6", REST),
        ("Heading9", "text1 D8", REST),
        ("Title", "", LATIN),
        ("Subtitle", "text1 A6", REST),
        ("Quote", "text1 BF", ""),
        ("IntenseQuote", "accent1 BF", ""),
        ("Caption", "text2 -", ""),
        ("ListParagraph", "", ""),
    ] {
        assert_eq!(look(id), (color.to_owned(), fonts.to_owned()), "{id}");
    }
    let shown = heading1(&d).resolve_text_style(Some("Heading1"), None);
    let font = shown.resolve_font(Some(&theme), FontClass::Latin, None);
    assert_eq!(font.unwrap().family, crate::FontFamily::Amiri);

    let (d, id) = d.with_char_style_for("SubtleReference");
    let run = &d.char_styles[&id].run;
    assert_eq!(
        run.color,
        theme.resolve_color(run.color_theme.as_deref().unwrap())
    );
    /* What the style menu shows is what it adds. */
    for row in themed().style_gallery().iter().filter(|r| r.latent) {
        let (d, id) = themed().with_style_for(&row.id);
        let added = d.resolve_text_style(Some(&id), None);
        assert_eq!(row.preview, Some(added), "{id}");
    }
}

/// Without a theme there is nothing to refer to: Office's colours, and the
/// body font.
#[test]
fn an_added_style_without_a_theme_says_what_it_is() {
    let d = DocumentTree::from_text("HH");
    for id in BUILTIN_PARAGRAPH_STYLES {
        let run = d.with_style_for(id).0.styles[id].run.clone();
        assert_eq!((run.color_theme, run.font_theme), (None, None), "{id}");
        assert_eq!(run.font_bindings, None, "{id}");
    }
    let run = heading1(&d).styles["Heading1"].run.clone();
    assert_eq!(run.color, Some([0x0F, 0x47, 0x61, 0xFF]));
    let run = d.with_char_style_for("IntenseEmphasis").0.char_styles["IntenseEmphasis"]
        .run
        .clone();
    assert_eq!(
        (run.color, run.color_theme),
        (Some([0x0F, 0x47, 0x61, 0xFF]), None)
    );
}
