//! Issue #902 — Ctrl+Space at a bare caret, through the dispatcher: the text
//! typed next holds no formatting at all, in the file too, and a recovery
//! between the key and the first letter changes nothing.

use super::composition_style_tests as composing;
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ClearFormattingScope, FormattingToggle, HeaderFooterArea};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn select(e: &mut Engine, from: u32, to: u32) -> Event {
    let range = BridgeLogicalRange {
        start: bpos_top(0, from),
        end: bpos_top(0, to),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret })
}

fn type_text(e: &mut Engine, text: &str) -> Event {
    ok(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

fn toggle(attr: FormattingToggle) -> Command {
    Command::ToggleFormatting {
        attr,
        underline_style: None,
    }
}

fn ctrl_space(e: &mut Engine) -> Event {
    let scope = ClearFormattingScope::Character;
    ok(e, Command::ClearFormatting { scope })
}

/// Select what is typed so far, bold in the character style "Strong", and
/// put the caret behind it.
fn embolden(e: &mut Engine, len: u32) {
    select(e, 0, len);
    ok(e, toggle(FormattingToggle::Bold));
    ok(
        e,
        Command::ApplyCharacterStyle {
            range: None,
            style_id: Some("Strong".into()),
        },
    );
    select(e, len, len);
}

fn bold_word() -> Engine {
    let mut e = engine_with(DocumentTree::from_text("one"));
    embolden(&mut e, 3);
    e
}

/// The saved run that holds `text`, up to its text.
fn saved_run(e: &Engine, text: &str) -> String {
    use std::io::Read;
    let bytes = format_docx::save_docx(e.undo.current()).expect("saves");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("main part");
    part.read_to_string(&mut xml).expect("utf-8");
    let at = xml.find(&format!(">{text}</w:t>")).expect("the text");
    let from = xml[..at].rfind("<w:r>").expect("its run");
    let to = xml[..at].rfind("<w:t").expect("its text");
    xml[from..to].to_string()
}

#[test]
fn text_typed_after_ctrl_space_has_no_formatting() {
    let mut e = bold_word();
    let steps = e.undo.depth();
    let Event::SelectionChanged {
        attrs_at_caret,
        character_style_id,
        ..
    } = ctrl_space(&mut e)
    else {
        panic!("a selection");
    };
    assert_eq!(e.undo.depth(), steps, "arming is no edit");
    assert!(!attrs_at_caret.bold, "the toolbar shows what comes");
    assert_eq!(character_style_id, None);
    type_text(&mut e, "X");
    type_text(&mut e, "Y");
    assert_eq!(saved_run(&e, "XY"), "<w:r>");
    assert!(saved_run(&e, "one").contains("Strong"));

    /* Formatting switched on afterwards goes over nothing. */
    let mut e = bold_word();
    ctrl_space(&mut e);
    ok(&mut e, toggle(FormattingToggle::Italic));
    type_text(&mut e, "X");
    let italic = "<w:r><w:rPr><w:i/><w:iCs/></w:rPr>";
    assert_eq!(saved_run(&e, "X"), italic);

    /* Formatting armed before it goes. */
    let mut e = bold_word();
    ok(&mut e, toggle(FormattingToggle::Italic));
    ctrl_space(&mut e);
    type_text(&mut e, "X");
    assert_eq!(saved_run(&e, "X"), "<w:r>");
}

/// Where typing is plain already, the key arms nothing; the next caret move
/// drops what it armed.
#[test]
fn the_plain_start_ends_with_the_caret() {
    let mut e = engine_with(DocumentTree::from_text("one"));
    ctrl_space(&mut e);
    assert_eq!(e.pending_format, None);
    embolden(&mut e, 3);
    ctrl_space(&mut e);
    assert!(e.pending_format.is_some());
    select(&mut e, 3, 3);
    type_text(&mut e, "X");
    assert!(saved_run(&e, "oneX").contains("<w:b/>"));
}

/// Enter takes it along, as it takes everything else that is armed.
#[test]
fn enter_keeps_the_plain_start() {
    let mut e = bold_word();
    ctrl_space(&mut e);
    ok(&mut e, Command::SplitParagraph { at: None });
    type_text(&mut e, "X");
    assert_eq!(saved_run(&e, "X"), "<w:r>");
}

/// A recovery between the key and the letter: from a snapshot, and from the
/// journal of everything that was done.
#[test]
fn a_recovery_keeps_the_plain_start() {
    let recover = |snapshot: Vec<u8>, log_tail: Vec<Command>| {
        let mut e = engine_with(DocumentTree::from_text("stale"));
        ok(
            &mut e,
            Command::Recover {
                snapshot,
                log_tail,
                renderer_downgrade: None,
                package: None,
            },
        );
        e
    };
    let mut live = engine_with(DocumentTree::from_text("one"));
    let mut journal = vec![Command::OpenDocument {
        bytes: b"one".to_vec(),
        format: DocFormat::PlainText,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    }];
    let range = |from, to| BridgeLogicalRange {
        start: bpos_top(0, from),
        end: bpos_top(0, to),
    };
    for cmd in [
        Command::SetSelection {
            range: range(0, 3),
            caret: bpos_top(0, 3),
        },
        toggle(FormattingToggle::Bold),
        Command::SetSelection {
            range: range(3, 3),
            caret: bpos_top(0, 3),
        },
        Command::ClearFormatting {
            scope: ClearFormattingScope::Character,
        },
    ] {
        ok(&mut live, cmd.clone());
        journal.push(live.journal_entry_for(&cmd, true));
    }
    let x = Command::InsertText {
        at: None,
        text: "X".into(),
    };
    let snapshot = live.snapshot_bytes().expect("snapshot");
    ok(&mut live, x.clone());
    assert_eq!(saved_run(&live, "X"), "<w:r>");
    let from_snapshot = recover(snapshot, vec![x.clone()]);
    assert_eq!(saved_run(&from_snapshot, "X"), "<w:r>");
    journal.push(x);
    let from_journal = recover(Vec::new(), journal);
    assert_eq!(saved_run(&from_journal, "X"), "<w:r>");
    assert!(saved_run(&from_journal, "one").contains("<w:b/>"));
}

/// An IME shows the plain text it is about to commit, in a cell too.
#[test]
fn a_composition_after_ctrl_space_is_plain() {
    let red = SpanStyle {
        bold: Some(true),
        color: Some([192, 0, 0, 255]),
        ..Default::default()
    };
    let text = composing::paragraph("Some text", Some("Heading1"), Some(red));
    let mut e = composing::document(vec![text]);
    composing::park(&mut e, 0, 9);
    ctrl_space(&mut e);
    composing::commits_unchanged(&mut e, " more", "in a heading");
    let p = e.undo.current().nth_paragraph(0).unwrap().clone();
    assert_eq!(p.style_at(10), SpanStyle::default());

    ok(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
    ok(&mut e, toggle(FormattingToggle::Bold));
    type_text(&mut e, "in");
    ctrl_space(&mut e);
    composing::commits_unchanged(&mut e, " cell", "in a cell");
}

/// In a header it is the same.
#[test]
fn a_header_types_plain_text_too() {
    let mut e = engine_with(DocumentTree::from_text("body"));
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    type_text(&mut e, "one");
    embolden(&mut e, 3);
    ctrl_space(&mut e);
    type_text(&mut e, "X");
    let doc = e.story_doc().expect("the header");
    let p = doc.nth_paragraph(0).unwrap();
    assert_eq!(p.style_at(0).bold, Some(true));
    assert_eq!(p.style_at(3), SpanStyle::default());
}
