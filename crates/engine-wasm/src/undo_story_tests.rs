//! Issue #1037 — Undo and Redo put back the story a step was made in, by its
//! address on the tree they go to, and the body selection waiting behind it:
//! a Replace All moves the anchor of the open text box and the text in front
//! of that selection, a new footnote takes the caret into another story.

use super::story_tab_tests::{apply, engine_with};
use super::text_box_history_tests::point_in_box;
use super::*;
use bridge::{FindQuery, HeaderFooterArea as Area};

pub(super) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

pub(super) fn p(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

pub(super) fn put_caret(block: u32, offset: u32) -> Command {
    let caret = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    Command::SetSelection { range, caret }
}

fn replace_all(from: &str, to: &str) -> Command {
    Command::ReplaceAllMatches {
        query: FindQuery {
            text: from.into(),
            ..Default::default()
        },
        replacement: to.into(),
    }
}

pub(super) fn type_text(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

/// `cat here`, with a text box that says `inside cat` anchored at its end.
fn box_document() -> DocumentTree {
    let doc = DocumentTree::from_blocks(vec![p("cat here"), p("last cat line")]);
    let anchor = engine::LogicalPos::new(EngineBlockPath::top(0), 8);
    let (doc, host, at) = doc.insert_text_box_at(anchor, 1_371_600, 685_800);
    doc.with_updated_text_box(&host, at, vec![p("inside cat")])
}

fn header_document() -> DocumentTree {
    let mut doc = DocumentTree::from_blocks(vec![p("one cat"), p("two cat cat end")]);
    doc.headers.insert("h1".into(), vec![p("Header cat")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc
}

/// Where the caret is: the anchor of the open text box (`None` outside
/// one), whether any story is open, and the caret itself.
pub(super) fn place(e: &Engine) -> (Option<u32>, bool, (u32, u32)) {
    let sel = e.selection.as_ref().expect("a selection");
    let at_box = match &e.active_story {
        StoryTarget::TextBox { at, .. } => Some(*at),
        _ => None,
    };
    let BridgePathStep::Block { idx } = sel.caret.path.steps[0] else {
        panic!("{:?}", sel.caret);
    };
    (at_box, e.story_active(), (idx, sel.caret.offset))
}

pub(super) fn body_text(e: &Engine, block: u32) -> String {
    let p = e.undo.current().nth_paragraph(block).expect("a paragraph");
    p.text.replace(engine::text_input::OBJECT_SENTINEL, "#")
}

fn box_text(e: &Engine) -> String {
    let doc = e.undo.current();
    let (host, at) = doc.text_box_addresses()[0].clone();
    let story = doc.text_box_at(&host, at).expect("the box");
    let first = story.body[0].as_paragraph().expect("a paragraph");
    first.text.clone()
}

/// Run `cmds` on `doc` and collect the journal; what they leave is what a
/// recovery from that journal, over the snapshot taken after `base` of them,
/// leaves too.
pub(super) fn session(doc: DocumentTree, cmds: Vec<Command>) -> Engine {
    let mut live = engine_with(doc);
    let mut snapshots = vec![live.snapshot_bytes().expect("snapshot")];
    let mut journal = Vec::new();
    for cmd in cmds {
        ok(&mut live, cmd.clone());
        journal.push(live.journal_entry_for(&cmd, true));
        snapshots.push(live.snapshot_bytes().expect("snapshot"));
    }
    for (base, snapshot) in snapshots.into_iter().enumerate() {
        let mut back = engine_with(DocumentTree::from_text("stale"));
        ok(
            &mut back,
            Command::Recover {
                snapshot,
                log_tail: journal[base..].to_vec(),
                renderer_downgrade: None,
                package: None,
            },
        );
        let state = |e: &Engine| {
            let ends = |s: &SelectionState| (s.anchor.clone(), s.caret.clone());
            (
                format_docx::save_docx(e.undo.current()).expect("a package"),
                e.active_story.part(),
                e.selection.as_ref().map(ends),
                e.stashed_body_selection.as_ref().map(ends),
            )
        };
        assert!(state(&back) == state(&live), "recovered after {base}");
    }
    live
}

#[test]
fn undo_of_a_replace_all_stays_in_the_text_box() {
    let mut clicked = engine_with(box_document());
    ok(&mut clicked, put_caret(1, 9));
    let (page, at) = point_in_box(&clicked, 0);
    let enter = [
        put_caret(1, 9),
        Command::PlaceCaretAtPoint { page, at },
        put_caret(0, 3),
    ];
    let with = |more: Vec<Command>| {
        let cmds = enter.iter().cloned().chain(more).collect();
        session(box_document(), cmds)
    };
    let replace = || replace_all("cat", "elephant");

    let e = with(vec![replace()]);
    assert_eq!(body_text(&e, 0), "elephant here#");
    assert_eq!(place(&e), (Some(13), true, (0, 3)));

    let mut e = with(vec![replace(), Command::Undo]);
    assert_eq!(body_text(&e, 0), "cat here#");
    assert_eq!(place(&e), (Some(8), true, (0, 3)), "the box, where it was");
    /* What is typed goes into the box, and the body caret waits where the
    user left it. */
    ok(&mut e, type_text("X"));
    assert_eq!(box_text(&e), "insXide cat");
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(place(&e), (None, false, (1, 9)));

    let mut e = with(vec![replace(), Command::Undo, Command::Redo]);
    assert_eq!(body_text(&e, 0), "elephant here#");
    assert_eq!(
        place(&e),
        (Some(13), true, (0, 3)),
        "the box, at its new place"
    );
    ok(&mut e, type_text("X"));
    assert_eq!(box_text(&e), "insXide elephant");
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(place(&e), (None, false, (1, 14)), "behind the longer word");
}

#[test]
fn undo_from_a_header_puts_the_body_caret_back() {
    let enter = || Command::EnterHeaderFooter {
        page: 0,
        area: Area::Header,
        slot: None,
    };
    let start = || {
        vec![
            put_caret(1, 12),
            enter(),
            replace_all("cat", "elephant"),
            Command::Undo,
        ]
    };
    let mut e = session(header_document(), start());
    assert!(e.story_active(), "the header stays open");
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(place(&e), (None, false, (1, 12)));

    let mut cmds = start();
    cmds.push(Command::Redo);
    let mut e = session(header_document(), cmds);
    assert!(e.story_active());
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(place(&e), (None, false, (1, 22)));

    /* A body caret placed since then is the user's: it stays. */
    let mut cmds = start();
    cmds.pop();
    cmds.extend([
        Command::ExitHeaderFooter,
        put_caret(0, 1),
        enter(),
        Command::Undo,
        Command::ExitHeaderFooter,
    ]);
    let e = session(header_document(), cmds);
    assert_eq!(place(&e), (None, false, (0, 1)));
}

/// A step that takes the caret into another story: Undo brings it back to
/// where the command was given, Redo to where the command left it.
#[test]
fn a_new_footnote_is_undone_and_redone_with_its_caret() {
    let doc = || DocumentTree::from_blocks(vec![p("one two"), p("three")]);
    let start = vec![
        put_caret(0, 3),
        Command::InsertFootnote {
            at: Some(bpos_top(0, 3)),
        },
        type_text("note"),
        Command::Undo,
        Command::Undo,
    ];
    let e = session(doc(), start.clone());
    assert_eq!(place(&e), (None, false, (0, 3)));
    assert!(e.stashed_body_selection.is_none());
    assert!(e.undo.current().footnote_stories.is_empty());

    let redone = [Command::Redo, Command::Redo, type_text("!")];
    let e = session(doc(), start.into_iter().chain(redone).collect());
    assert!(matches!(e.active_story, StoryTarget::Note { .. }));
    let notes = &e.undo.current().footnote_stories;
    let body = &notes.values().next().expect("the note").body;
    assert!(body[0].as_paragraph().unwrap().text.ends_with("note!"));
}

/// The page the open box is reported on is the one it stands on, also when
/// the replacement or its Undo took its paragraph to another one.
#[test]
fn the_box_is_reported_on_the_page_it_stands_on() {
    let mut blocks = vec![p(&"cat ".repeat(400))];
    blocks.extend(box_document().blocks.iter().cloned());
    let mut e = engine_with(DocumentTree::from_blocks(blocks));
    let (page, at) = point_in_box(&e, 0);
    assert_eq!(page, 0);
    let story_page = |evt: Event| {
        let Event::SelectionChanged { editing_story, .. } = evt else {
            panic!("{evt:?}");
        };
        editing_story.expect("the box is open").page
    };
    assert_eq!(
        story_page(ok(&mut e, Command::PlaceCaretAtPoint { page, at })),
        0
    );
    assert_eq!(story_page(ok(&mut e, replace_all("cat", "elephants"))), 1);
    assert_eq!(story_page(ok(&mut e, Command::Undo)), 0);
    assert_eq!(story_page(ok(&mut e, Command::Redo)), 1);
}

/// A snapshot is untrusted: an entry that names a story the tree does not
/// have ends in the body.
#[test]
fn a_recorded_story_that_does_not_exist_is_left() {
    let mut e = engine_with(box_document());
    ok(&mut e, put_caret(1, 4));
    ok(&mut e, type_text("X"));
    let step = e.undo.current_step().expect("a step");
    let entry = e.undo_carets.get_mut(&step).expect("its carets");
    entry.story_after = Some(entry.story.clone());
    entry.story = StoryTarget::TextBox {
        host: EngineBlockPath::top(77),
        at: 5,
        page: 9,
        section_block: 77,
        inner: None,
        band: None,
    };
    ok(&mut e, Command::Undo);
    assert_eq!(place(&e), (None, false, (0, 0)));
}
