//! Bookmarks through `Engine::apply` (issue #866): marking what is
//! selected, the list, going to one wherever it is, deleting, and what
//! refuses. The real-UI twin is `ts/e2e/bookmarks.spec.ts`.

use super::super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea as Area;
use engine::StoryRef;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

fn paras(texts: &[&str]) -> Engine {
    engine_with(DocumentTree::from_paragraphs(
        texts.iter().map(|t| (*t).to_owned()),
    ))
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

fn add(e: &mut Engine, name: &str) -> Event {
    apply(e, Command::AddBookmark { name: name.into() })
}

fn place(name: &str, select: bool) -> Command {
    Command::GoToPlace {
        place: bridge::DocumentPlace::Bookmark { name: name.into() },
        select,
    }
}

fn go_to(e: &mut Engine, name: &str) -> Event {
    apply(e, place(name, true))
}

/// `name`, with its area when it is not in the body, `(name)` when hidden.
fn list(e: &mut Engine) -> Vec<String> {
    let Event::DocumentOutline { bookmarks, .. } = ok(e, Command::GetDocumentOutline) else {
        panic!("a list")
    };
    bookmarks
        .into_iter()
        .map(|b| {
            let name = if b.hidden {
                format!("({})", b.name)
            } else {
                b.name
            };
            b.area.map_or(name.clone(), |a| format!("{name} {a:?}"))
        })
        .collect()
}

/// The selection as `(from, to)`, each `(block, offset)`; the caret is the
/// second one unless the range runs backwards.
fn selected(e: &Engine) -> ((u32, u32), (u32, u32)) {
    let sel = e.selection.clone().expect("a selection");
    let of = |p: BridgeLogicalPos| (p.path.last_block_index().expect("a block"), p.offset);
    (of(sel.anchor), of(sel.caret))
}

fn refusal(evt: Event) -> (Option<ErrorKind>, String) {
    match evt {
        Event::Error { kind, message, .. } => (kind, message),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_bookmark_is_added_listed_gone_to_and_deleted_each_in_one_step() {
    let mut e = paras(&["first line", "second line", "third"]);
    select(&mut e, (1, 0), (1, 6));
    let depth = e.undo.depth();
    assert!(matches!(
        add(&mut e, "Second"),
        Event::SelectionChanged { .. }
    ));
    assert_eq!(selected(&e), ((1, 0), (1, 6)), "the selection stays");
    select(&mut e, (0, 3), (0, 3));
    ok(
        &mut e,
        Command::AddBookmark {
            name: "Place".into(),
        },
    );
    assert_eq!(e.undo.depth(), depth + 2);
    assert_eq!(list(&mut e), ["Place", "Second"], "in document order");

    ok(
        &mut e,
        Command::AddBookmark {
            name: "Place".into(),
        },
    );
    assert_eq!(e.undo.depth(), depth + 2, "it is there already");

    go_to(&mut e, "second");
    assert_eq!(
        selected(&e),
        ((1, 6), (1, 0)),
        "all of it, seen from its start"
    );
    ok(&mut e, place("Second", false));
    assert_eq!(selected(&e), ((1, 0), (1, 0)), "a followed link: its start");
    go_to(&mut e, "Place");
    assert_eq!(selected(&e), ((0, 3), (0, 3)));
    assert_eq!(e.undo.depth(), depth + 2, "going there changes nothing");

    ok(
        &mut e,
        Command::DeleteBookmark {
            name: "Place".into(),
        },
    );
    ok(
        &mut e,
        Command::DeleteBookmark {
            name: "Place".into(),
        },
    );
    assert_eq!(e.undo.depth(), depth + 3);
    assert_eq!(list(&mut e), ["Second"]);
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    assert_eq!(list(&mut e), ["Second"]);
    assert_eq!(e.undo.current().paragraph_text(1), Some("second line"));
}

#[test]
fn what_word_does_not_take_is_refused_with_the_reason() {
    let mut e = paras(&["text"]);
    let depth = e.undo.depth();
    let (kind, why) = refusal(add(&mut e, "two words"));
    assert_eq!(kind, Some(ErrorKind::InvalidArgument));
    assert!(why.contains("no spaces"), "{why}");
    let (_, why) = refusal(add(&mut e, "1st"));
    assert!(why.contains("starts with a letter"), "{why}");
    let (kind, _) = refusal(go_to(&mut e, "Nowhere"));
    assert_eq!(kind, Some(ErrorKind::NoSuchTarget));
    e.selection = None;
    assert_eq!(refusal(add(&mut e, "Fine")).0, Some(ErrorKind::NoSelection));
    assert_eq!(e.undo.depth(), depth);
}

#[test]
fn typing_at_the_ends_follows_words_rule() {
    let mut e = paras(&["a word here"]);
    select(&mut e, (0, 2), (0, 6));
    add(&mut e, "Word");
    let type_at = |e: &mut Engine, offset: u32, text: &str| {
        select(e, (0, offset), (0, offset));
        ok(
            e,
            Command::InsertText {
                at: None,
                text: text.into(),
            },
        );
    };
    type_at(&mut e, 6, "s");
    go_to(&mut e, "Word");
    assert_eq!(selected(&e), ((0, 6), (0, 2)), "behind it: outside");
    type_at(&mut e, 2, "key");
    go_to(&mut e, "Word");
    assert_eq!(selected(&e), ((0, 9), (0, 2)), "in front of it: inside");

    /* All of it deleted, by the key. */
    ok(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(list(&mut e), Vec::<String>::new());
    ok(&mut e, Command::Undo);
    assert_eq!(list(&mut e), ["Word"]);
}

/// Review mode records what the text says; a bookmark says nothing.
#[test]
fn review_mode_adds_one_without_a_tracked_change() {
    let mut e = paras(&["text"]);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, (0, 0), (0, 4));
    add(&mut e, "Marked");
    assert_eq!(list(&mut e), ["Marked"]);
    assert!(e.undo.current().revision_entries().is_empty());
}

fn into_story(e: &mut Engine, area: Area) {
    match area {
        Area::Header | Area::Footer => ok(
            e,
            Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            },
        ),
        Area::Footnote => ok(
            e,
            Command::InsertFootnote {
                at: Some(bpos_top(0, 4)),
            },
        ),
        Area::Endnote => ok(
            e,
            Command::InsertEndnote {
                at: Some(bpos_top(0, 4)),
            },
        ),
        Area::TextBox => ok(
            e,
            Command::InsertTextBox {
                at: Some(bpos_top(0, 4)),
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        ),
    };
}

#[test]
fn go_to_enters_the_story_a_bookmark_is_in_and_leaves_it_again() {
    for area in [
        Area::Header,
        Area::Footer,
        Area::Footnote,
        Area::Endnote,
        Area::TextBox,
    ] {
        let mut e = paras(&["body text", "more"]);
        select(&mut e, (1, 0), (1, 4));
        add(&mut e, "InBody");
        into_story(&mut e, area);
        let home = selected(&e).1.1;
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: "story".into(),
            },
        );
        select(&mut e, (0, home), (0, home + 5));
        add(&mut e, "InStory");
        assert_eq!(list(&mut e), ["InBody".into(), format!("InStory {area:?}")]);
        let story = e.active_story.part().expect("a story");

        go_to(&mut e, "InBody");
        assert!(
            e.active_story.part().is_none(),
            "{area:?}: back in the body"
        );
        assert_eq!(selected(&e), ((1, 4), (1, 0)));
        go_to(&mut e, "InStory");
        assert_eq!(e.active_story.part(), Some(story), "{area:?}");
        assert_eq!(selected(&e), ((0, home + 5), (0, home)), "{area:?}");
        go_to(&mut e, "InStory");
        assert_eq!(selected(&e), ((0, home + 5), (0, home)), "{area:?}: again");
    }
}

/// Straight from one story into another, the body never between them.
#[test]
fn go_to_goes_from_a_header_into_a_note() {
    let mut e = paras(&["body text"]);
    into_story(&mut e, Area::Footnote);
    ok(
        &mut e,
        Command::AddBookmark {
            name: "Note".into(),
        },
    );
    into_story(&mut e, Area::Header);
    ok(
        &mut e,
        Command::AddBookmark {
            name: "Head".into(),
        },
    );
    ok(&mut e, place("Note", true));
    assert!(matches!(e.active_story, StoryTarget::Note { .. }));
    ok(&mut e, place("Head", true));
    assert!(matches!(e.active_story, StoryTarget::Header { .. }));
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(selected(&e), ((0, 7), (0, 7)), "behind the note's mark");
}

/// A bookmark on a page nothing has laid out yet.
#[test]
fn go_to_lays_the_document_out_as_far_as_the_bookmark() {
    let lines: Vec<String> = (0..600).map(|i| format!("line {i}")).collect();
    let mut e = engine_with(DocumentTree::from_paragraphs(lines));
    let story = StoryRef::body();
    let far = |o| engine::LogicalPos {
        path: EngineBlockPath::top(560),
        offset: o,
    };
    let marked = e
        .undo
        .current()
        .with_bookmark(&story, "Far", &far(0), &far(4));
    e.undo.push(marked.expect("a bookmark"));
    let target = e.lazy_layout.min_target_y;
    e.ensure_layout_snapshot(1.0, false, Some(target))
        .expect("a first band");
    let laid = |e: &Engine| {
        let snap = e.layout_snapshot.borrow();
        let s = snap.as_ref().expect("a layout");
        (s.pages.len(), s.info.is_full_layout)
    };
    let before = laid(&e);
    assert!(!before.1, "the first band is not the whole document");
    let reply = ok(&mut e, place("Far", true));
    assert!(laid(&e).0 > before.0);
    assert!(matches!(reply, Event::SelectionChanged { .. }));
    assert_eq!(selected(&e), ((560, 4), (560, 0)));
}

/// The header of a section no page shows (its first-page header with
/// "Different first page" off): there is no way in, so nothing moves.
#[test]
fn go_to_a_header_no_page_shows_is_refused_and_moves_nothing() {
    let mut e = paras(&["body text"]);
    into_story(&mut e, Area::Header);
    ok(
        &mut e,
        Command::AddBookmark {
            name: "Head".into(),
        },
    );
    let hidden = {
        let doc = e.undo.current();
        let mut doc = doc.clone();
        doc.body_section.header_refs = Default::default();
        doc
    };
    e.undo.push(hidden);
    ok(&mut e, Command::ExitHeaderFooter);
    select(&mut e, (0, 2), (0, 5));
    let (kind, why) = refusal(go_to(&mut e, "Head"));
    assert_eq!(kind, Some(ErrorKind::UnsupportedHere));
    assert!(why.contains("no page shows"), "{why}");
    assert_eq!(selected(&e), ((0, 2), (0, 5)));
}
