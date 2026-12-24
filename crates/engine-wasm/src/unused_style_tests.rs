//! Issue #1262 — a style of Word's can be looked at and changed before anything
//! is in it: the change brings its definition, in the same undo step.

use super::*;
use crate::review_record_tests::{done, open, parts, save, track};
use crate::story_tab_tests::apply;
use bridge::{BridgeSpanStylePatch, BridgeStyleProperties, ErrorKind, StyleReport};

/// The document of File > New: of Word's styles it defines Normal alone.
fn new_document() -> Engine {
    let mut e = without_styles();
    done(apply(&mut e, Command::CloseDocument { defaults: None }));
    assert_eq!(defined(&e), ["Normal"]);
    e
}

/// A document whose file says nothing of styles.
fn without_styles() -> Engine {
    let e = crate::story_tab_tests::engine_with(DocumentTree::from_text(""));
    assert!(defined(&e).is_empty());
    e
}

/// The styles the document defines.
fn defined(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let ids = doc.styles.keys().chain(doc.char_styles.keys());
    let mut ids: Vec<String> = ids.cloned().collect();
    ids.sort();
    ids
}

fn report(e: &mut Engine, style_id: &str) -> StyleReport {
    let style_id = style_id.to_owned();
    match apply(e, Command::GetStyleProperties { style_id }) {
        Event::StyleProperties { style } => style,
        other => panic!("{other:?}"),
    }
}

fn change(style_id: &str, run: BridgeSpanStylePatch) -> Command {
    Command::ModifyStyle {
        style_id: style_id.to_owned(),
        properties: BridgeStyleProperties {
            run_props: Some(run),
            ..Default::default()
        },
    }
}

fn sized(size: f32) -> BridgeSpanStylePatch {
    BridgeSpanStylePatch {
        font_size: Some(size),
        ..Default::default()
    }
}

/// The size of the text at the caret, as the toolbar has it.
fn size_at_caret(e: &mut Engine) -> f32 {
    match e.selection_changed() {
        Event::SelectionChanged { attrs_at_caret, .. } => attrs_at_caret.font_size,
        other => panic!("{other:?}"),
    }
}

fn definitions(e: &mut Engine) -> String {
    parts(&save(e))["word/styles.xml"].clone()
}

#[test]
fn normal_can_be_set_up_before_anything_is_written() {
    for e in [new_document(), without_styles()] {
        set_up_normal(e);
    }
}

fn set_up_normal(mut e: Engine) {
    let (before, had) = (definitions(&mut e), defined(&e));
    let was = size_at_caret(&mut e);
    let normal = report(&mut e, "Normal");
    assert_eq!(
        (normal.id.as_str(), normal.name.as_str()),
        ("Normal", "Normal")
    );
    assert_eq!(normal.slot_formats.latin.font_size, was);
    assert!(normal.paragraph.is_some());
    done(apply(&mut e, change("Normal", sized(14.0))));
    let text = "typed".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    assert_eq!(size_at_caret(&mut e), 14.0);
    let mut again = open(&save(&mut e));
    assert_eq!(size_at_caret(&mut again), 14.0);
    assert_eq!(
        report(&mut again, "Normal").slot_formats.latin.font_size,
        14.0
    );

    for _ in 0..2 {
        done(apply(&mut e, Command::Undo));
    }
    assert!(!e.undo.can_undo() && defined(&e) == had);
    assert_eq!((size_at_caret(&mut e), definitions(&mut e)), (was, before));
}

#[test]
fn a_heading_has_its_new_look_from_its_first_use_on() {
    let mut e = new_document();
    let word = report(&mut e, "Heading2");
    assert_eq!(word.name, "Heading 2");
    let (size, base) = (word.slot_formats.latin.font_size, word.based_on);
    assert_eq!(
        (size, base.map(|b| b.id)),
        (16.0, Some("Normal".to_owned()))
    );
    /* To look at it, and to say what it says already, writes nothing. */
    done(apply(&mut e, change("Heading2", sized(16.0))));
    assert!(!e.undo.can_undo());
    assert_eq!(defined(&e), ["Normal"]);

    let before = e.undo_depth();
    done(apply(&mut e, change("Heading2", sized(30.0))));
    assert_eq!(e.undo_depth(), before + 1);
    let style_id = Some("Heading2".to_owned());
    let range = None;
    done(apply(&mut e, Command::ApplyStyle { range, style_id }));
    assert_eq!((size_at_caret(&mut e), e.undo_depth()), (30.0, before + 2));
    /* The rest of it is Word's, its other half has the change too. */
    let now = report(&mut e, "Heading2");
    assert_eq!(now.attrs.color, word.attrs.color);
    assert_eq!(
        report(&mut e, "Heading2Char").slot_formats.latin.font_size,
        30.0
    );
}

#[test]
fn so_can_a_style_of_characters() {
    let mut e = new_document();
    let emphasis = report(&mut e, "Emphasis");
    assert!(emphasis.paragraph.is_none() && emphasis.slot_formats.latin.italic);
    let bold = BridgeSpanStylePatch {
        bold: Some(true),
        ..Default::default()
    };
    done(apply(&mut e, change("Emphasis", bold)));
    let latin = report(&mut e, "Emphasis").slot_formats.latin;
    assert!(latin.bold && latin.italic);
    done(apply(&mut e, Command::Undo));
    assert_eq!(defined(&e), ["Normal"]);

    for cmd in [
        change("Nobody", sized(9.0)),
        Command::GetStyleProperties {
            style_id: "Nobody".to_owned(),
        },
    ] {
        let Event::Error { kind, .. } = apply(&mut e, cmd) else {
            panic!("an error");
        };
        assert_eq!(kind, Some(ErrorKind::NoSuchTarget));
    }
}

/// What a style says is no change of the text.
#[test]
fn review_mode_records_nothing_of_it() {
    let mut e = new_document();
    let text = "typed".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    track(&mut e, true);
    for style in ["Normal", "Heading2", "Emphasis"] {
        done(apply(&mut e, change(style, sized(14.0))));
    }
    let xml = parts(&save(&mut e))["word/document.xml"].clone();
    assert!(!xml.contains("Change") && !xml.contains("w:ins"), "{xml}");
    assert_eq!(size_at_caret(&mut e), 14.0);
}

/// After a crash the log is replayed without layout and without fonts, where
/// a reply that shows something is an error; a snapshot has the styles too.
#[test]
fn a_crash_loses_nothing_of_it() {
    let run = |e: &mut Engine| {
        for cmd in [
            change("Normal", sized(14.0)),
            change("Heading2", sized(30.0)),
            change("Emphasis", sized(20.0)),
            Command::Undo,
            Command::Redo,
        ] {
            apply(e, cmd);
        }
    };
    let mut e = new_document();
    run(&mut e);
    let mut replayed = new_document();
    replayed.layout_cfg = None;
    replayed.fonts.clear();
    run(&mut replayed);
    let (a, b) = (e.undo.current(), replayed.undo.current());
    assert!(*a.styles == *b.styles && *a.char_styles == *b.char_styles);
    let sizes = |e: &mut Engine| {
        ["Normal", "Heading2", "Emphasis"].map(|id| report(e, id).slot_formats.latin.font_size)
    };
    assert_eq!(sizes(&mut replayed), [14.0, 30.0, 20.0]);

    let mut restored = new_document();
    let snapshot = e.snapshot().expect("a snapshot");
    restored.restore(&snapshot).expect("it restores");
    assert_eq!(sizes(&mut restored), [14.0, 30.0, 20.0]);
    assert_eq!(definitions(&mut restored), definitions(&mut e));
}

/// A document that may only be read keeps its styles, those it does not define
/// among them.
#[test]
fn a_protected_document_refuses_it() {
    let source = format_docx::test_fixtures::protected_docx(
        "<w:p><w:r><w:t>fixed</w:t></w:r></w:p>",
        "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>",
    );
    let mut e = open(&source);
    let evt = apply(&mut e, change("Heading2", sized(30.0)));
    let Event::Error { kind, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(kind, Some(ErrorKind::Protected));
    assert!(!e.undo.can_undo() && !e.undo.current().styles.contains_key("Heading2"));
}
