//! Issue #1180 — a written comment or reply can be corrected. Issue #1166 —
//! what names a comment by its id works while a story is open.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ErrorKind, HeaderFooterArea as Area, ProtectionMode};

/// "alpha beta" with a comment on "alpha" and a reply to it.
fn thread() -> (Engine, u32, u32) {
    let at = |o| engine::LogicalPos::new(engine::BlockPath::top(0), o);
    let doc = DocumentTree::from_paragraphs(["alpha beta".to_string(), "more".to_string()]);
    let (doc, id) = doc.insert_comment(at(0), at(5), "one".into(), "A".into(), String::new());
    let (doc, reply) = doc
        .reply_to_comment(id, "two".into(), "B".into(), String::new())
        .expect("the comment is there");
    (engine_with(doc), id, reply)
}

fn texts(e: &Engine) -> Vec<(u32, String)> {
    let rows = comment_rows(e.undo.current());
    rows.into_iter().map(|r| (r.id, r.text)).collect()
}

fn edit(id: u32, text: &str) -> Command {
    Command::EditComment {
        id,
        text: text.into(),
    }
}

fn kind(evt: &Event) -> Option<ErrorKind> {
    match evt {
        Event::Error { kind, .. } => *kind,
        _ => None,
    }
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

#[test]
fn an_edit_is_one_undo_step_and_says_so() {
    let (mut e, id, reply) = thread();
    let evt = ok(&mut e, edit(id, "first\nsecond"));
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(texts(&e)[0], (id, "first\nsecond".into()));
    assert_eq!(e.undo.current().comment_defs[&id].author, "A");
    ok(&mut e, edit(reply, "شكرا"));
    let said: Vec<_> = e
        .pending_announcements
        .iter()
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(said, ["Comment edited", "Reply edited"]);
    assert_eq!(texts(&e)[1], (reply, "شكرا".into()));

    ok(&mut e, Command::Undo);
    assert_eq!(texts(&e)[1], (reply, "two".into()));
    ok(&mut e, Command::Undo);
    assert_eq!(texts(&e)[0], (id, "one".into()));
    ok(&mut e, Command::Redo);
    ok(&mut e, Command::Redo);
    assert_eq!(
        texts(&e),
        [(id, "first\nsecond".into()), (reply, "شكرا".into())]
    );
}

#[test]
fn an_unknown_comment_is_refused_and_the_same_text_is_no_step() {
    let (mut e, id, _) = thread();
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "x".into(),
        },
    );
    ok(&mut e, Command::Undo);
    let step = e.undo.current_step();
    let evt = apply(&mut e, edit(id + 50, "x"));
    assert_eq!(kind(&evt), Some(ErrorKind::NoSuchTarget), "{evt:?}");
    ok(&mut e, edit(id, "one"));
    assert_eq!(e.undo.current_step(), step);
    assert!(e.undo.can_redo(), "nothing happened to the redo");
}

/// A comment is no text of the document: review mode records nothing of it.
#[test]
fn review_mode_records_no_edit_of_a_comment() {
    let (mut e, id, _) = thread();
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    ok(&mut e, edit(id, "other"));
    assert!(e.undo.current().revision_entries().is_empty());
    assert_eq!(texts(&e)[0].1, "other");
}

fn into_story(e: &mut Engine, area: Area) {
    let at = Some(bpos_top(1, 4));
    ok(
        e,
        match area {
            Area::Header | Area::Footer => Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            },
            Area::Footnote => Command::InsertFootnote { at },
            Area::Endnote => Command::InsertEndnote { at },
            Area::TextBox => Command::InsertTextBox {
                at,
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        },
    );
}

const AREAS: [Area; 5] = [
    Area::Header,
    Area::Footer,
    Area::Footnote,
    Area::Endnote,
    Area::TextBox,
];

/// Issue #1166: they name their comment, so the open story stays open and
/// its caret where it is. A new comment needs a place in the body.
#[test]
fn comments_are_answered_from_every_story() {
    for area in AREAS {
        let (mut e, id, reply) = thread();
        into_story(&mut e, area);
        let story = e.active_story.part().expect("a story");
        let caret = e.selection.clone().map(|s| (s.anchor, s.caret));
        ok(&mut e, edit(id, "from the story"));
        ok(
            &mut e,
            Command::ReplyToComment {
                parent_id: id,
                text: "three".into(),
                author: "C".into(),
            },
        );
        ok(&mut e, Command::ResolveComment { id, resolved: true });
        ok(&mut e, Command::DeleteComment { id: reply });
        let said: Vec<_> = texts(&e).into_iter().map(|(_, t)| t).collect();
        assert_eq!(said, ["from the story", "three"], "{area:?}");
        assert!(e.undo.current().comment_defs[&id].resolved, "{area:?}");
        assert_eq!(e.active_story.part(), Some(story.clone()), "{area:?}");
        let evt = apply(
            &mut e,
            Command::InsertComment {
                range: None,
                text: "new".into(),
                author: "C".into(),
            },
        );
        assert_eq!(kind(&evt), Some(ErrorKind::InStory), "{area:?}: {evt:?}");
        for _ in 0..4 {
            ok(&mut e, Command::Undo);
        }
        assert_eq!(e.active_story.part(), Some(story), "{area:?}: undone");
        assert_eq!(texts(&e)[0].1, "one", "{area:?}: undone");
        assert_eq!(
            e.selection.clone().map(|s| (s.anchor, s.caret)),
            caret,
            "{area:?}"
        );
    }
}

/// "Comments only" lets comments be written, in a story too; the other modes
/// that lock the text lock them as well.
#[test]
fn a_protected_document_admits_them_where_it_admits_comments() {
    for (mode, admitted) in [
        (ProtectionMode::Comments, true),
        (ProtectionMode::TrackedChanges, true),
        (ProtectionMode::ReadOnly, false),
        (ProtectionMode::Forms, false),
    ] {
        for area in [None, Some(Area::Header), Some(Area::TextBox)] {
            let (mut e, id, _) = thread();
            if let Some(area) = area {
                into_story(&mut e, area);
            }
            protect(&mut e, mode);
            let evt = apply(&mut e, edit(id, "corrected"));
            let refused = kind(&evt) == Some(ErrorKind::Protected);
            assert_eq!(!refused, admitted, "{mode:?} in {area:?}: {evt:?}");
            let said = &texts(&e)[0].1;
            assert_eq!(said == "corrected", admitted, "{mode:?} in {area:?}");
        }
    }
}

/// The current document enforces `mode` from now on.
fn protect(e: &mut Engine, mode: ProtectionMode) {
    use engine::ProtectionEdit as Edit;
    let mut doc = e.undo.current().clone();
    doc.settings.protection = Some(engine::DocumentProtection {
        edit: Some(match mode {
            ProtectionMode::Comments => Edit::Comments,
            ProtectionMode::TrackedChanges => Edit::TrackedChanges,
            ProtectionMode::ReadOnly => Edit::ReadOnly,
            ProtectionMode::Forms => Edit::Forms,
        }),
        enforcement: true,
        ..Default::default()
    });
    e.undo.push(doc);
}

/// Issue #1229: with nothing selected, a new comment is on the word at the
/// caret, in the body and in a cell; one step.
#[test]
fn a_comment_at_a_bare_caret_is_on_the_word_it_touches() {
    let texts = ["alpha beta,  gamma", "هذا نص عربي", "", "don't  123"];
    let doc = DocumentTree::from_paragraphs(texts.map(str::to_owned));
    let doc = doc.insert_table(engine::BlockPath::top(3), 1, 1);
    let cell = engine::BlockPath::top(3)
        .push(EnginePathStep::Cell { row: 0, col: 0 })
        .push(EnginePathStep::Block(0));
    let doc = doc.insert_text(EnginePos::new(cell.clone(), 0), "in a cell");
    let top = engine::BlockPath::top;
    for (path, offset, words) in [
        (top(0), 0, "alpha"),
        (top(0), 3, "alpha"),
        (top(0), 5, "alpha"),
        (top(0), 6, "beta"),
        (top(0), 10, "beta"),
        (top(0), 12, ""),
        (top(0), 18, "gamma"),
        (top(1), 0, "هذا"),
        (top(1), 6, "هذا"),
        (top(1), 9, "نص"),
        (top(2), 0, ""),
        (top(4), 2, "don't"),
        (top(4), 6, ""),
        (top(4), 7, "123"),
        (cell, 6, "cell"),
    ] {
        let mut e = engine_with(doc.clone());
        let pos = to_bridge_pos(EnginePos::new(path.clone(), offset));
        let bare = BridgeLogicalRange {
            start: pos.clone(),
            end: pos.clone(),
        };
        let comment = |range| Command::InsertComment {
            range,
            text: "why".into(),
            author: "A".into(),
        };
        let about = |e: &Engine| {
            let doc = e.undo.current();
            let r = doc.comment_ranges[0].clone();
            doc.text_range(r.start, r.end)
        };
        ok(
            &mut e,
            Command::SetSelection {
                range: bare.clone(),
                caret: pos,
            },
        );
        ok(&mut e, comment(None));
        assert_eq!(about(&e), words, "{path:?} {offset}");
        ok(&mut e, Command::Undo);
        assert!(!e.undo.can_undo(), "one step");
        /* A place somebody names stays a place. */
        ok(&mut e, comment(Some(bare)));
        assert_eq!(about(&e), "", "{path:?} {offset}");
    }
}
