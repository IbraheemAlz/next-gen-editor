//! Issues #857 / #855 — the Font dialog's "Hidden" box, character spacing,
//! scale and position through `ApplyFormatting`: what they set, what the
//! toolbar reads back, and the way out of hidden text.

use super::*;
use bridge::{TextEffects, TextEffectsPatch};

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

fn engine_of(texts: &[&str]) -> Engine {
    let paragraph = |t: &&str| {
        engine::Block::Paragraph(engine::Paragraph {
            text: (*t).into(),
            ..Default::default()
        })
    };
    let blocks: Vec<_> = texts.iter().map(paragraph).collect();
    tests::test_engine_with_doc(DocumentTree::from_blocks(blocks))
}

fn select(e: &mut Engine, from: u32, to: u32) -> Event {
    let caret = bpos_top(0, to);
    let range = BridgeLogicalRange {
        start: bpos_top(0, from),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret })
}

fn set(e: &mut Engine, effects: TextEffectsPatch) -> Event {
    let attrs = TextAttrsPatch {
        effects: Some(effects),
        ..Default::default()
    };
    apply(e, Command::ApplyFormatting { range: None, attrs })
}

fn hide(e: &mut Engine, hidden: bool) -> Event {
    set(
        e,
        TextEffectsPatch {
            hidden: Some(hidden),
            ..Default::default()
        },
    )
}

/// What text shows that nobody has set anything of: kerned from 1 pt on, with
/// the usual ligatures (issue #912).
fn plain() -> TextEffects {
    crate::text_effects::of(&engine::SpanStyle::default(), None)
}

/// The effects at the caret, and whether the selection is partly hidden.
fn read(e: &mut Engine) -> (TextEffects, bool) {
    match e.selection_changed() {
        Event::SelectionChanged {
            attrs_at_caret,
            attrs_mixed,
            ..
        } => (attrs_at_caret.effects, attrs_mixed.hidden.unwrap_or(false)),
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

fn seen(e: &Engine) -> String {
    e.undo.current().to_plain_text().trim_end().to_string()
}

/// Width of the first line.
fn width(e: &Engine) -> f32 {
    let (pages, _, _, _) = e.build_pages(1.0, false, None).expect("layout");
    match &pages[0].blocks[0] {
        layout::LayoutBlock::Paragraph(p) => p.lines[0].width,
        layout::LayoutBlock::Table(_) => panic!("a paragraph"),
    }
}

#[test]
fn a_hidden_selection_comes_back_by_clearing_the_box_over_it() {
    let mut e = engine_of(&["one two three"]);
    select(&mut e, 4, 8);
    hide(&mut e, true);
    assert_eq!(seen(&e), "one three");
    // Still selected, so the box shows it on; one undo step.
    assert_eq!(
        read(&mut e),
        (
            TextEffects {
                hidden: true,
                ..plain()
            },
            false
        )
    );
    apply(&mut e, Command::Undo);
    assert_eq!(seen(&e), "one two three");
    apply(&mut e, Command::Redo);

    // Selected across: neither on nor off, and clearing the box shows it.
    select(&mut e, 0, 13);
    assert!(read(&mut e).1);
    hide(&mut e, false);
    assert_eq!(seen(&e), "one two three");
    assert_eq!(read(&mut e), (plain(), false));
}

#[test]
fn hidden_armed_at_a_caret_hides_what_is_typed_next() {
    let mut e = engine_of(&["ab"]);
    select(&mut e, 1, 1);
    hide(&mut e, true);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "x".into(),
        },
    );
    assert_eq!(seen(&e), "ab");
    let text = &e.undo.current().nth_paragraph(0).unwrap().text;
    assert_eq!(text, "axb");
}

#[test]
fn spacing_scale_and_position_are_set_and_read_back() {
    let mut e = engine_of(&["wide"]);
    let bare = width(&e);
    select(&mut e, 0, 4);
    set(
        &mut e,
        TextEffectsPatch {
            spacing_pt: Some(3.0),
            ..Default::default()
        },
    );
    assert!((width(&e) - (bare + 4.0 * 3.0)).abs() < 0.05);
    set(
        &mut e,
        TextEffectsPatch {
            scale_pct: Some(150.0),
            position_pt: Some(-2.5),
            ..Default::default()
        },
    );
    assert!((width(&e) - (bare * 1.5 + 4.0 * 3.0)).abs() < 0.05);
    let want = TextEffects {
        hidden: false,
        spacing_pt: 3.0,
        scale_pct: 150.0,
        position_pt: -2.5,
        ..plain()
    };
    assert_eq!(read(&mut e).0, want);
    // Setting what is there is no edit.
    let steps = e.undo.current_step();
    set(
        &mut e,
        TextEffectsPatch {
            spacing_pt: Some(3.0),
            ..Default::default()
        },
    );
    assert_eq!(e.undo.current_step(), steps);
}

/// Scale, spacing and position: which of them the selected text does not
/// agree on.
fn differ(e: &mut Engine) -> [bool; 3] {
    match e.selection_changed() {
        Event::SelectionChanged { attrs_mixed: m, .. } => {
            [m.scale, m.spacing, m.position].map(|flag| flag == Some(true))
        }
        other => panic!("expected SelectionChanged, got {other:?}"),
    }
}

/// Issue #1344 — each of the three by itself, and "Normal" for all of it takes
/// the difference away.
#[test]
fn what_the_selected_text_does_not_agree_on_is_said_for_each() {
    let one = |scale: Option<f32>, spacing: Option<f32>, position: Option<f32>| TextEffectsPatch {
        scale_pct: scale,
        spacing_pt: spacing,
        position_pt: position,
        ..Default::default()
    };
    let rows = [
        (one(Some(150.0), None, None), one(Some(100.0), None, None)),
        (one(None, Some(3.0), None), one(None, Some(0.0), None)),
        (one(None, None, Some(-3.0)), one(None, None, Some(0.0))),
    ];
    for (at, (other, normal)) in rows.into_iter().enumerate() {
        let mut e = engine_of(&["plain spaced"]);
        let steps = e.undo.depth();
        let only_this = core::array::from_fn(|k| k == at);
        select(&mut e, 6, 12);
        set(&mut e, other);
        assert_eq!(differ(&mut e), [false; 3], "the word alone");
        select(&mut e, 0, 12);
        assert_eq!(differ(&mut e), only_this, "with the word in front");
        assert_eq!(read(&mut e).0, plain(), "it begins plain");
        select(&mut e, 0, 0);
        assert_eq!(differ(&mut e), [false; 3], "a caret is in one place");
        select(&mut e, 0, 12);
        set(&mut e, normal);
        assert_eq!(differ(&mut e), [false; 3], "normal, all of it");
        select(&mut e, 6, 12);
        assert_eq!(read(&mut e).0, plain());
        assert_eq!(e.undo.depth(), steps + 2, "one step each");
    }
}

#[test]
fn values_beyond_words_range_are_held_inside_it() {
    let mut e = engine_of(&["wide"]);
    select(&mut e, 0, 4);
    set(
        &mut e,
        TextEffectsPatch {
            spacing_pt: Some(1.0e9),
            scale_pct: Some(-5.0),
            position_pt: Some(-1.0e9),
            ..Default::default()
        },
    );
    let got = read(&mut e).0;
    assert_eq!(got.spacing_pt, engine::MAX_CHAR_OFFSET_PT);
    assert_eq!(got.scale_pct, 1.0);
    assert_eq!(got.position_pt, -engine::MAX_CHAR_OFFSET_PT);
}

/// Review mode records the change like any other formatting.
#[test]
fn review_mode_records_a_spacing_change() {
    let mut e = engine_of(&["wide"]);
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 0, 4);
    set(
        &mut e,
        TextEffectsPatch {
            spacing_pt: Some(3.0),
            ..Default::default()
        },
    );
    let doc = e.undo.current();
    assert_eq!(doc.nth_paragraph(0).unwrap().revisions.len(), 1);
    let id = doc.nth_paragraph(0).unwrap().revisions[0].kind;
    assert_eq!(id, engine::RevisionKind::FormatChange);
}

#[test]
fn the_pdf_stretches_and_raises_the_glyphs() {
    let mut e = engine_of(&["ab"]);
    select(&mut e, 1, 2);
    let effects = TextEffectsPatch {
        scale_pct: Some(150.0),
        position_pt: Some(6.0),
        ..Default::default()
    };
    set(&mut e, effects);
    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain) else {
        panic!("the export");
    };
    let content = format_pdf::test_support::content_streams(&bytes).concat();
    let content = String::from_utf8_lossy(&content).into_owned();
    let words: Vec<&str> = content.split_ascii_whitespace().collect();
    let at = (0..words.len()).filter(|i| words[*i] == "Tm");
    let glyphs: Vec<[f32; 6]> = at
        .map(|i| core::array::from_fn(|k| words[i - 6 + k].parse().expect("a number")))
        .collect();
    let [a, b] = glyphs[..] else {
        panic!("{glyphs:?}");
    };
    assert_eq!((a[0], b[0]), (1.0, 1.5));
    assert!((b[5] - a[5] - 6.0).abs() < 0.01, "{glyphs:?}");
}
