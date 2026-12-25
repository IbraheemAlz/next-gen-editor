//! Issue #932 — the look of a document that says none, and of a new one; the
//! list style that keeps the items of a new document's list close.

use super::*;
use crate::numbering::ListSynthesisKind;
use crate::theme::RunFontBindings;
use crate::{BlockPath, LogicalPos};

fn pos(i: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(i), offset)
}

fn named(family: &str) -> SpanStyle {
    SpanStyle {
        font_family: FontFamily::from_display_name(family),
        ..Default::default()
    }
}

/// What a styles part leaves open is Word's 10 pt Times New Roman, each
/// script on its own; what it says stays, a theme font included.
#[test]
fn what_a_styles_part_leaves_open_is_words_own() {
    let mut silent = SpanStyle::default();
    complete_run_defaults(&mut silent);
    let times = FontFamily::from_display_name("Times New Roman");
    assert_eq!(silent.font_family, times);
    assert_eq!(silent.font_family_cs, times);
    assert_eq!(
        (silent.font_size, silent.font_size_cs),
        (Some(10.0), Some(10.0))
    );
    assert!(!silent.typography.kerns(72.0) && !silent.typography.joins());

    let mut font_only = named("Arial");
    complete_run_defaults(&mut font_only);
    assert_eq!(
        font_only.font_family,
        FontFamily::from_display_name("Arial")
    );
    assert_eq!(font_only.font_family_cs, times);
    assert_eq!(font_only.font_size, Some(10.0));

    let mut themed = SpanStyle {
        font_size: Some(11.0),
        font_bindings: Some(Box::new(RunFontBindings {
            ascii: Some(FontBinding::Theme("minorHAnsi".into())),
            ..Default::default()
        })),
        ..Default::default()
    };
    complete_run_defaults(&mut themed);
    assert_eq!(themed.font_family, None, "the theme names the Latin font");
    assert_eq!(themed.font_family_cs, times);
    assert_eq!(
        (themed.font_size, themed.font_size_cs),
        (Some(11.0), Some(10.0))
    );
}

/// A new document says the look of Word's: 12 pt, 278/240 lines, 8 pt after,
/// in a font Word has and we draw at its widths, its Arabic in Cairo; its one
/// paragraph has it.
#[test]
fn a_new_document_says_words_new_look() {
    let d = DocumentTree::new_document();
    assert_eq!(d.paragraph_count(), 1);
    let p = d.nth_paragraph(0).unwrap();
    assert_eq!(p.text, "");
    assert_eq!(p.props.line_height, Some(LineHeight::Auto { twips: 278 }));
    assert_eq!(p.props.spacing.after_twips, 160);
    let run = d.resolve_text_style(p.style_id.as_deref(), None);
    let family = FontFamily::from_display_name;
    assert_eq!((run.font_size, run.font_size_cs), (Some(12.0), Some(12.0)));
    assert_eq!(
        (run.font_family, run.font_family_cs),
        (family("Arial"), family("Cairo"))
    );
    let lang = run.lang.expect("a language");
    assert_eq!(lang.val.as_deref(), Some("en-US"));
    assert_eq!(lang.bidi.as_deref(), Some("ar-SA"));
    assert!(d.styles["Normal"].is_default);
    assert!(d.styles_dirty, "a save writes it");
}

/// Items of a new document's list are in "List Paragraph": no gap between
/// them, the document's 8 pt around them. The button takes them out again.
#[test]
fn a_list_in_a_new_document_uses_words_list_style() {
    let d = DocumentTree::from_text("onetwothree")
        .split_paragraph(pos(0, 3))
        .split_paragraph(pos(1, 3))
        .with_new_document_look(true);
    assert_eq!(d.paragraph_count(), 3);
    let listed = d.toggle_list_on_range(pos(0, 0), pos(1, 1), ListSynthesisKind::Bullet);
    for i in 0..2 {
        let p = listed.nth_paragraph(i).unwrap();
        assert_eq!(p.style_id.as_deref(), Some("ListParagraph"));
        assert_eq!(p.props.contextual_spacing, Some(true));
        assert!(p.direct_overrides.list_item.is_some());
        assert_eq!(p.direct_overrides.contextual_spacing, None);
    }
    assert_eq!(listed.nth_paragraph(2).unwrap().style_id, None);
    assert!(listed.styles.contains_key("ListParagraph"));

    let off = listed
        .try_clear_list_item_on_range(pos(0, 0), pos(1, 1))
        .expect("cleared");
    for i in 0..2 {
        let p = off.nth_paragraph(i).unwrap();
        assert_eq!(p.style_id, None, "back in Normal");
        assert_eq!(p.props, d.nth_paragraph(i).unwrap().props);
        assert_eq!(
            p.direct_overrides,
            d.nth_paragraph(i).unwrap().direct_overrides
        );
    }
}

/// A paragraph that has a style of its own keeps it when it becomes an item.
#[test]
fn a_heading_that_becomes_an_item_stays_a_heading() {
    let d = DocumentTree::from_text("one")
        .with_new_document_look(true)
        .set_paragraph_style(pos(0, 0), pos(0, 0), Some("Heading1".into()))
        .toggle_list_on_range(pos(0, 0), pos(0, 0), ListSynthesisKind::Number);
    assert_eq!(
        d.nth_paragraph(0).unwrap().style_id.as_deref(),
        Some("Heading1")
    );
    assert!(!d.styles.contains_key("ListParagraph"));
}

/// Backspace at the start of an item (measured in Word for the web): first
/// the marker goes and the text keeps its place, then the indent goes and
/// the paragraph with it back into Normal. Only the next one joins.
#[test]
fn backspace_leaves_the_list_and_then_its_style() {
    let d = DocumentTree::from_text("one")
        .with_new_document_look(true)
        .toggle_list_on_range(pos(0, 0), pos(0, 0), ListSynthesisKind::Bullet);
    let path = BlockPath::top(0);
    let out = d.backspace_outdent_at(&path).expect("out of the list");
    let p = out.nth_paragraph(0).unwrap();
    assert!(p.list_item.is_none());
    assert_eq!(p.style_id.as_deref(), Some("ListParagraph"));
    assert_eq!(p.shown_indent().start_twips, 720);

    let normal = out.backspace_outdent_at(&path).expect("back into Normal");
    let p = normal.nth_paragraph(0).unwrap();
    assert_eq!(p.style_id, None);
    assert_eq!(p.shown_indent().start_twips, 0);
    assert_eq!(p.direct_overrides.indent, crate::Indent::default());
    assert!(!normal.backspace_outdents_at(&path), "the next one joins");
}
