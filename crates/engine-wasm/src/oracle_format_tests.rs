//! Oracle epic #733 — paragraph-style and character-formatting rules read
//! off Word for the web, driven end to end through `Engine::apply`:
//!
//! - #777: Enter at the end of a paragraph types with the paragraph
//!   MARK's formatting, never the last run's, and armed (pending)
//!   formatting does not ride the Enter;
//! - #747: `ApplyStyle` resets the paragraph's text to the style (direct
//!   character formatting covering most of it goes) and drops the armed
//!   formatting;
//! - #748: `ApplyStyle { range: None }` binds to the live selection (the
//!   Ctrl+Alt+1 / 2 / 3 shortcuts);
//! - #785: a built-in heading applied in a NEW document is followed by
//!   Normal;
//! - #773: `SelectionChanged.attrs_mixed` reports a mixed font size /
//!   family.

use super::*;
use bridge::FormattingToggle;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn engine_with(doc: DocumentTree) -> Engine {
    let mut e = assemble_engine(None, None);
    let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), bytes).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    e.undo = UndoStack::new(doc, 100);
    e
}

fn select(e: &mut Engine, para: u32, start: u32, end: u32) {
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(para, start),
                end: bpos_top(para, end),
            },
            caret: bpos_top(para, end),
        },
    );
}

fn type_text(e: &mut Engine, text: &str) {
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

fn enter(e: &mut Engine) {
    apply(e, Command::SplitParagraph { at: None });
}

fn end_key(e: &mut Engine) {
    apply(
        e,
        Command::MoveCaret {
            direction: MoveDirection::LineEnd,
            extend: false,
        },
    );
}

fn style_at(e: &Engine, para: u32, offset: u32) -> SpanStyle {
    e.undo
        .current()
        .nth_paragraph(para)
        .unwrap()
        .style_at(offset)
}

fn selection_event(e: &Engine) -> (TextAttrs, bridge::AttrsMixed, Option<String>) {
    let Event::SelectionChanged {
        attrs_at_caret,
        attrs_mixed,
        paragraph_style_id,
        ..
    } = e.selection_changed()
    else {
        panic!("expected SelectionChanged");
    };
    (attrs_at_caret, attrs_mixed, paragraph_style_id)
}

fn size_patch(pt: f32) -> TextAttrsPatch {
    TextAttrsPatch {
        bold: None,
        italic: None,
        underline: None,
        strike: None,
        font_family: None,
        font_size: Some(pt),
        color: None,
        bg_color: None,
        script: None,
        language: None,
        caps: None,
        small_caps: None,
        font_slot: None,
    }
}

fn set_size(e: &mut Engine, pt: f32) {
    apply(
        e,
        Command::ApplyFormatting {
            range: None,
            attrs: size_patch(pt),
        },
    );
}

fn apply_style_at_caret(e: &mut Engine, id: &str) {
    apply(
        e,
        Command::ApplyStyle {
            range: None,
            style_id: Some(id.into()),
        },
    );
}

/// #777 — the oracle's G-x steps: `small mc`, superscript on, `2z`, End,
/// Enter, `q`: `q` is plain, the toolbar's X² is off; the paragraph after
/// THAT one is plain too (the leak stops).
#[test]
fn enter_after_superscript_text_types_plain() {
    let mut e = engine_with(DocumentTree::from_text("small mc"));
    select(&mut e, 0, 8, 8);
    apply(
        &mut e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Superscript,
            underline_style: None,
        },
    );
    type_text(&mut e, "2z");
    assert_eq!(
        style_at(&e, 0, 8).vert_align,
        Some(engine::VertAlign::Superscript)
    );
    end_key(&mut e);
    enter(&mut e);
    let (attrs, _, _) = selection_event(&e);
    assert!(
        matches!(attrs.script, VerticalScript::Normal),
        "X² is off after Enter"
    );
    type_text(&mut e, "q");
    assert_eq!(style_at(&e, 1, 0), SpanStyle::default(), "q is plain");
    enter(&mut e);
    type_text(&mut e, "r");
    assert_eq!(style_at(&e, 2, 0), SpanStyle::default());
}

/// #777 — the same WITHOUT End: the superscript armed for typing is
/// still pending at the Enter; it does not ride it either.
#[test]
fn armed_formatting_does_not_ride_the_enter() {
    let mut e = engine_with(DocumentTree::from_text("small mc"));
    select(&mut e, 0, 8, 8);
    apply(
        &mut e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Superscript,
            underline_style: None,
        },
    );
    type_text(&mut e, "2z");
    enter(&mut e);
    type_text(&mut e, "q");
    assert_eq!(style_at(&e, 1, 0), SpanStyle::default(), "q is plain");
}

/// #777 — bold armed in an EMPTY paragraph is its mark's formatting
/// (Word): Enter there keeps both paragraphs bold.
#[test]
fn armed_formatting_in_an_empty_paragraph_lands_on_its_mark() {
    let mut e = engine_with(DocumentTree::from_paragraphs([
        "first".to_string(),
        String::new(),
    ]));
    select(&mut e, 1, 0, 0);
    apply(
        &mut e,
        Command::ToggleFormatting {
            attr: FormattingToggle::Bold,
            underline_style: None,
        },
    );
    enter(&mut e);
    let (attrs, _, _) = selection_event(&e);
    assert!(attrs.bold, "the new paragraph types bold");
    type_text(&mut e, "b");
    assert_eq!(style_at(&e, 2, 0).bold, Some(true));
    let above = e.undo.current().nth_paragraph(1).unwrap();
    assert_eq!(above.mark_style.as_deref().and_then(|m| m.bold), Some(true));
}

/// #747 — the issue's steps: a new paragraph typed at 28 pt (size set on
/// the collapsed caret first, still armed), Heading 1 with the caret in
/// it: the size box reads the style's 20 pt, typing on continues at 20;
/// End, Enter, `body` → Normal at the Normal size.
#[test]
fn a_heading_resets_the_typed_size_and_the_armed_one() {
    let mut e = engine_with(DocumentTree::from_text("intro"));
    select(&mut e, 0, 5, 5);
    enter(&mut e);
    set_size(&mut e, 28.0);
    type_text(&mut e, "Gal");
    assert_eq!(style_at(&e, 1, 0).font_size, Some(28.0));
    apply_style_at_caret(&mut e, "Heading1");
    let (attrs, _, style) = selection_event(&e);
    assert_eq!(style.as_deref(), Some("Heading1"));
    assert_eq!(attrs.font_size, 20.0, "the style's size shows");
    type_text(&mut e, "a");
    assert_eq!(style_at(&e, 1, 3).font_size, None, "no armed 28 pt");
    end_key(&mut e);
    enter(&mut e);
    type_text(&mut e, "body");
    let (attrs, _, style) = selection_event(&e);
    assert_eq!(style.as_deref(), Some("Normal"));
    assert_eq!(style_at(&e, 2, 0).font_size, None);
    assert_eq!(attrs.font_size, 16.0, "the document default size");
}

/// #748 — `ApplyStyle { range: None }` styles the paragraph holding the
/// LIVE caret (what the Ctrl+Alt+1 / 2 / 3 shortcuts post).
#[test]
fn apply_style_without_a_range_binds_the_live_caret() {
    let mut e = engine_with(DocumentTree::from_paragraphs([
        "one".to_string(),
        "two".to_string(),
    ]));
    select(&mut e, 1, 1, 1);
    apply_style_at_caret(&mut e, "Heading2");
    let doc = e.undo.current();
    assert_eq!(doc.nth_paragraph(0).unwrap().style_id, None);
    assert_eq!(
        doc.nth_paragraph(1).unwrap().style_id.as_deref(),
        Some("Heading2")
    );
    let mut none = engine_with(DocumentTree::from_text("x"));
    let refused = block_on(none.apply(Command::ApplyStyle {
        range: None,
        style_id: Some("Heading1".into()),
    }));
    assert!(
        matches!(refused, Event::Error { .. }),
        "no selection: {refused:?}"
    );
}

/// #785 — a new document: `HH`, Heading 1, End, Enter, type → Normal;
/// Enter in the middle of the heading keeps both halves Heading 1.
#[test]
fn enter_after_a_heading_in_a_new_document_is_normal() {
    let mut e = engine_with(DocumentTree::from_text("HH"));
    select(&mut e, 0, 2, 2);
    apply_style_at_caret(&mut e, "Heading1");
    enter(&mut e);
    type_text(&mut e, "x");
    let (_, _, style) = selection_event(&e);
    assert_eq!(style.as_deref(), Some("Normal"));
    select(&mut e, 0, 1, 1);
    enter(&mut e);
    let doc = e.undo.current();
    for i in 0..2 {
        assert_eq!(
            doc.nth_paragraph(i).unwrap().style_id.as_deref(),
            Some("Heading1"),
            "half {i}"
        );
    }
}

/// #773 — a selection over 28 pt and 12 pt text reports a mixed size
/// (and a uniform one does not); a selection over two families reports
/// a mixed family. Entering the first run's size then applies it to all.
#[test]
fn a_mixed_size_or_family_selection_reports_mixed() {
    let big = SpanStyle {
        font_size: Some(28.0),
        font_size_cs: Some(28.0),
        ..Default::default()
    };
    let at = |o| engine::LogicalPos {
        path: engine::BlockPath::top(0),
        offset: o,
    };
    let d = DocumentTree::from_text("big small").apply_style(at(0), at(3), big);
    let mut e = engine_with(d);
    select(&mut e, 0, 0, 9);
    let (attrs, mixed, _) = selection_event(&e);
    assert!(mixed.font_size, "28 pt + default");
    assert!(!mixed.font_family);
    assert_eq!(attrs.font_size, 28.0, "the first character still reads 28");
    set_size(&mut e, 28.0);
    assert!((0..9).all(|o| style_at(&e, 0, o).font_size == Some(28.0)));
    let (_, mixed, _) = selection_event(&e);
    assert!(!mixed.font_size);

    let serif = SpanStyle {
        font_family: Some(engine::FontFamily::Amiri),
        ..Default::default()
    };
    let d = DocumentTree::from_text("one two").apply_style(at(4), at(7), serif);
    let mut e = engine_with(d);
    select(&mut e, 0, 0, 7);
    let (_, mixed, _) = selection_event(&e);
    assert!(mixed.font_family);
    assert!(!mixed.font_size);
    select(&mut e, 0, 0, 3);
    let (_, mixed, _) = selection_event(&e);
    assert!(!mixed.font_family, "one family");

    /* Each script compares within its own slot: Latin at 11 pt beside
    Arabic at its `w:szCs` 14 pt is uniform per script — not mixed. */
    let text = "abc مرحبا";
    let len = text.len() as u32;
    let twins = SpanStyle {
        font_size: Some(11.0),
        font_size_cs: Some(14.0),
        ..Default::default()
    };
    let d = DocumentTree::from_text(text).apply_style(at(0), at(len), twins);
    let mut e = engine_with(d);
    select(&mut e, 0, 0, len);
    let (_, mixed, _) = selection_event(&e);
    assert!(!mixed.font_size, "11 pt Latin + 14 pt Arabic");
}
