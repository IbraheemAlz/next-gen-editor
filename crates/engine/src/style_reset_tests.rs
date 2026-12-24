//! Issue #747 — applying a paragraph style resets the paragraph's text to
//! the style (`DocumentTree::set_paragraph_style` →
//! `Paragraph::reset_direct_formatting_for_style`): a direct property
//! carried by more than half of the paragraph's characters (the mark
//! counted as one) goes from every run and the mark; partial emphasis
//! stays.

use super::*;

fn pos(offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset)
}

fn size(pt: f32) -> SpanStyle {
    SpanStyle {
        font_size: Some(pt),
        font_size_cs: Some(pt),
        ..Default::default()
    }
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        bold_cs: Some(true),
        ..Default::default()
    }
}

/// A document with a `Heading1` style (20 pt, bold off) and `Normal` as
/// its `w:next`.
fn styled(text: &str) -> DocumentTree {
    let mut d = DocumentTree::from_text(text);
    d.styles.insert(
        "Heading1".into(),
        ParagraphStyle {
            id: "Heading1".into(),
            name: "heading 1".into(),
            next: Some("Normal".into()),
            run: size(20.0),
            ..Default::default()
        },
    );
    d.styles.insert(
        "Normal".into(),
        ParagraphStyle {
            id: "Normal".into(),
            name: "Normal".into(),
            is_default: true,
            ..Default::default()
        },
    );
    d
}

fn with_mark(d: DocumentTree, mark: SpanStyle) -> DocumentTree {
    let mut d = d;
    let mut blocks = d.blocks.clone();
    if let Block::Paragraph(p) = &mut blocks[0] {
        p.mark_style = Some(Box::new(mark));
    }
    d.blocks = blocks;
    d
}

fn heading(d: &DocumentTree) -> DocumentTree {
    d.set_paragraph_style(pos(0), pos(0), Some("Heading1".into()))
}

/// The issue's steps: `Gal` typed at 28 pt into a new paragraph (its
/// text and its mark are 28 pt), Heading 1 applied with the caret in it:
/// the text takes the style's size, and Enter at its end types Normal at
/// the Normal size (the mark lost its 28 pt too).
#[test]
fn a_heading_resets_a_size_typed_over_the_whole_paragraph() {
    let d = with_mark(
        styled("Gal").apply_style(pos(0), pos(3), size(28.0)),
        size(28.0),
    );
    let h = heading(&d);
    let p = h.nth_paragraph(0).unwrap();
    assert_eq!(p.style_id.as_deref(), Some("Heading1"));
    assert!(
        p.spans.is_empty(),
        "the direct 28 pt is gone: {:?}",
        p.spans
    );
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
    assert_eq!(
        h.resolve_text_style(p.style_id.as_deref(), Some(&p.style_at(0)))
            .font_size,
        Some(20.0),
        "the style's size shows"
    );
    let next = h.split_paragraph(pos(3));
    let body = next.nth_paragraph(1).unwrap();
    assert_eq!(body.style_id.as_deref(), Some("Normal"));
    assert_eq!(body.typing_style_at(0).font_size, None, "Normal size");
}

/// Partial emphasis survives: one bold word of three.
#[test]
fn a_bold_word_inside_the_paragraph_stays() {
    let d = styled("alpha beta gamma").apply_style(pos(6), pos(10), bold());
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(7).bold, Some(true));
    assert_eq!(p.style_at(0).bold, None);
}

/// A property on more than half of the characters goes from ALL of
/// them; one on exactly half (mark counted) stays.
#[test]
fn the_majority_decides_per_property() {
    /* 10 characters + the mark = 11; 8 bold → cleared everywhere, the
    two bold-less characters' 9 pt (2 of 11) stays. */
    let d = styled("abcdefghij")
        .apply_style(pos(0), pos(8), bold())
        .apply_style(pos(8), pos(10), size(9.0));
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert!(p.spans.iter().all(|r| r.style.bold.is_none()));
    assert_eq!(p.style_at(9).font_size, Some(9.0));
    /* 3 characters + mark = 4; 2 bold is half — kept. */
    let d = styled("abc").apply_style(pos(0), pos(2), bold());
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(0).bold, Some(true));
}

/// An empty paragraph: its mark decides alone.
#[test]
fn an_empty_paragraphs_mark_is_reset() {
    let d = with_mark(styled(""), size(28.0));
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert_eq!(p.mark_style.as_deref(), Some(&SpanStyle::default()));
    assert_eq!(p.typing_style_at(0), SpanStyle::default());
}

/// Never touched: the highlight, the grab bag (`<w:rtl/>`), the language
/// and a run naming a character style; the complex-script twin of a reset
/// property goes with it.
#[test]
fn highlight_rtl_language_and_character_styles_stay() {
    let rtl = GrabBag {
        fragments: vec![b"<w:rtl/>".to_vec()],
    };
    let run = SpanStyle {
        font_size_cs: Some(28.0),
        bg_color: Some([255, 255, 0, 255]),
        grab_bag: Some(Box::new(rtl.clone())),
        lang: Some(Box::new(Lang {
            bidi: Some("ar-SA".into()),
            ..Default::default()
        })),
        ..Default::default()
    };
    let text = "مرحبا بالعالم";
    let d = styled(text).apply_style(pos(0), pos(text.len() as u32), run);
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    let s = p.style_at(0);
    assert_eq!(s.font_size_cs, None, "the complex-script size is reset");
    assert_eq!(s.bg_color, Some([255, 255, 0, 255]));
    assert_eq!(s.grab_bag.as_deref(), Some(&rtl));
    assert!(s.lang.is_some());

    /* Issue #801 — a character style is not direct formatting and stays;
    the direct formatting of its run goes like any other. */
    let strong = SpanStyle::char_style_patch(Some("Strong"));
    let d = styled("all strong").apply_style(pos(0), pos(10), strong.clone());
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(0), strong);
    let d = d.apply_style(pos(0), pos(10), size(30.0));
    let p = heading(&d).nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(0), strong);
}

/// No direct formatting: the paragraph is untouched (not even dirtied by
/// the reset itself).
#[test]
fn a_plain_paragraph_is_unchanged() {
    let d = styled("plain");
    let p = d.nth_paragraph(0).unwrap();
    let reset = p.reset_direct_formatting_for_style();
    assert_eq!(reset.spans, p.spans);
    assert_eq!(reset.mark_style, p.mark_style);
    assert_eq!(reset.dirty, p.dirty);
}
