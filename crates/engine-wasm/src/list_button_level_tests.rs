//! Issue #1478 — the Numbering or the Bullets button below the first level of a
//! list, pressed as in the editor: steps under a point, in every story, with
//! review mode on, and what the file says. The rule is the model's
//! (`engine/src/list_button_level_tests.rs`).

use super::review_record_tests::{caret, check, done, open, parts, save};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{HeaderFooterArea as Area, ListKind, SelectionFormat};

const FIRST: &str = "\u{0623}\u{0648}\u{0644}\u{0627}";
const SECOND: &str = "\u{062B}\u{0627}\u{0646}\u{064A}\u{0627}";

fn press(e: &mut Engine, op: SelectionFormat) {
    done(apply(e, Command::FormatSelection { op }));
}

/// Typed, `\n` and `\t` as their keys.
fn keys(e: &mut Engine, text: &str) {
    for c in text.chars() {
        let cmd = match c {
            '\n' => Command::SplitParagraph { at: None },
            '\t' => Command::TabKey { shift: false },
            c => Command::InsertText {
                at: None,
                text: c.into(),
            },
        };
        done(apply(e, cmd));
    }
}

fn out(e: &mut Engine) {
    done(apply(e, Command::TabKey { shift: true }));
}

/// The markers of the open story, `|` for none.
fn markers(e: &Engine) -> String {
    let doc = e.format_doc().expect("the story");
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        out.push(p.resolved_marker.clone().unwrap_or_else(|| "|".into()));
    });
    out.join(" ")
}

fn part(e: &mut Engine, name: &str) -> String {
    parts(&save(e)).remove(name).expect("the part")
}

/// `<w:numId>`s the body names.
fn lists(document: &str) -> std::collections::BTreeSet<&str> {
    let named = document.split("<w:numId w:val=\"").skip(1);
    named.filter_map(|rest| rest.split('"').next()).collect()
}

/// `text` as a point, `steps` numbered under it.
fn steps_under_a_point(e: &mut Engine) {
    press(e, SelectionFormat::BulletList);
    keys(e, FIRST);
    keys(e, "\n\t");
    press(e, SelectionFormat::NumberedList);
    keys(e, "a\nb");
}

/// The keys of the issue, measured in Word for the web (2026-12-25).
#[test]
fn numbered_steps_under_a_point_and_the_next_point() {
    let mut e = engine_with(DocumentTree::from_text(""));
    press(&mut e, SelectionFormat::BulletList);
    keys(&mut e, FIRST);
    keys(&mut e, "\n\t");
    assert_eq!(markers(&e), "• ◦");
    let depth = e.undo.depth();
    press(&mut e, SelectionFormat::NumberedList);
    assert_eq!(markers(&e), "• 1.");
    assert_eq!(e.undo.depth(), depth + 1);
    done(apply(&mut e, Command::Undo));
    assert_eq!(markers(&e), "• ◦");
    done(apply(&mut e, Command::Redo));
    keys(&mut e, "a\nb\n");
    assert_eq!(markers(&e), "• 1. 2. 3.");
    out(&mut e);
    keys(&mut e, SECOND);
    assert_eq!(markers(&e), "• 1. 2. •");
    keys(&mut e, "\n\tc");
    assert_eq!(markers(&e), "• 1. 2. • 1.");

    let document = part(&mut e, "word/document.xml");
    assert_eq!(lists(&document).len(), 1, "one list: {document}");
    let numbering = part(&mut e, "word/numbering.xml");
    let mut second = numbering
        .split("<w:lvl ")
        .filter(|l| l.starts_with("w:ilvl=\"1\""));
    let decimal = |l: &str| l.contains("<w:numFmt w:val=\"decimal\"/>");
    let level = second.find(|l| decimal(l)).expect("numbers there");
    assert!(level.contains("<w:lvlText w:val=\"%2.\"/>"), "{level}");
    let again = open(&save(&mut e));
    assert_eq!(markers(&again), "• 1. 2. • 1.");
}

#[test]
fn both_commands_say_what_the_list_shows() {
    let kind = |evt: Event| match evt {
        Event::SelectionChanged { list_kind, .. } => list_kind,
        other => panic!("{other:?}"),
    };
    let mut e = engine_with(DocumentTree::from_text(""));
    steps_under_a_point(&mut e);
    let toggle = |e: &mut Engine, kind| apply(e, Command::ToggleList { range: None, kind });
    let depth = e.undo.depth();
    assert_eq!(
        kind(toggle(&mut e, ListKind::Number)),
        Some(ListKind::Number)
    );
    assert_eq!(e.undo.depth(), depth, "it is one already");
    assert_eq!(
        kind(toggle(&mut e, ListKind::Bullet)),
        Some(ListKind::Bullet)
    );
    assert_eq!(markers(&e), "• • •");
    assert_eq!(
        kind(toggle(&mut e, ListKind::Number)),
        Some(ListKind::Number)
    );
    assert_eq!(markers(&e), "• 1. 2.");
    /* The key of a button that is lit takes the list away. */
    press(&mut e, SelectionFormat::NumberedList);
    assert_eq!(markers(&e), "• 1. |");
}

#[test]
fn in_a_cell_a_header_and_a_note() {
    let mut cell = engine_with(DocumentTree::from_text("x"));
    let (at, rows, cols) = (BridgeBlockPath::top(0), 1, 2);
    done(apply(&mut cell, Command::InsertTable { at, rows, cols }));
    let mut header = engine_with(DocumentTree::from_text("x"));
    let (page, area, slot) = (0, Area::Header, None);
    let enter = Command::EnterHeaderFooter { page, area, slot };
    done(apply(&mut header, enter));
    let mut note = engine_with(DocumentTree::from_text("x"));
    done(apply(&mut note, Command::InsertFootnote { at: None }));
    for (what, mut e) in [("cell", cell), ("header", header), ("note", note)] {
        press(&mut e, SelectionFormat::BulletList);
        keys(&mut e, "one\n");
        press(&mut e, SelectionFormat::IndentMore);
        press(&mut e, SelectionFormat::NumberedList);
        keys(&mut e, "a\nb");
        assert!(
            markers(&e).starts_with("• 1. 2."),
            "{what}: {}",
            markers(&e)
        );
        press(&mut e, SelectionFormat::IndentLess);
        assert!(markers(&e).starts_with("• 1. •"), "{what}: {}", markers(&e));
    }
}

/// Recorded, given back exactly by a rejection, and one step.
#[test]
fn it_is_recorded_in_review_mode() {
    let mut e = engine_with(DocumentTree::from_text(""));
    press(&mut e, SelectionFormat::BulletList);
    keys(&mut e, "one\n\ta\nb\n");
    out(&mut e);
    keys(&mut e, "two\n\tc");
    assert_eq!(markers(&e), "• ◦ ◦ • ◦");
    let source = save(&mut e);
    check(&source, &|e| {
        caret(e, 2, 1);
        press(e, SelectionFormat::NumberedList);
        assert_eq!(markers(e), "• 1. 2. • 1.");
    });
}

#[test]
fn a_recovered_session_has_it() {
    let e = engine_with(DocumentTree::from_text(""));
    let base = e.snapshot_bytes().expect("snapshot");
    let mut s = crate::replay_journal_tests::Session::new(e);
    let press = |op| Command::FormatSelection { op };
    let typed = |text: &str| Command::InsertText {
        at: None,
        text: text.into(),
    };
    let enter = || Command::SplitParagraph { at: None };
    for cmd in [
        press(SelectionFormat::BulletList),
        typed("one"),
        enter(),
        Command::TabKey { shift: false },
        press(SelectionFormat::NumberedList),
        typed("a"),
        enter(),
        Command::TabKey { shift: true },
    ] {
        s.run(cmd);
    }
    assert_eq!(markers(&s.e), "• 1. •");
    let mut again = assemble_engine(None, None);
    let recover = Command::Recover {
        snapshot: base,
        log_tail: s.journal.clone(),
        renderer_downgrade: None,
        package: None,
    };
    done(apply(&mut again, recover));
    assert_eq!(markers(&again), "• 1. •");
}
