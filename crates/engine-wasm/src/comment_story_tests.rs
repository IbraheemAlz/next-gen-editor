//! Issue #264 — the comments a file brings into its headers, footers, notes and
//! text boxes: listed behind those of the body, gone to, and corrected,
//! answered and deleted where they stand.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ErrorKind, HeaderFooterArea as Area};
use engine::StoryRef;
use format_docx::test_fixtures::{STORY_COMMENTS, story_comments_docx};

fn opened() -> Engine {
    let archive = format_docx::read_docx(&story_comments_docx()).expect("it opens");
    engine_with(archive.document)
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn go_to(id: u32, select: bool) -> Command {
    let place = bridge::DocumentPlace::Comment { id };
    Command::GoToPlace { place, select }
}

/// The story that is open and the text that is selected in it.
fn selected(e: &Engine) -> (StoryRef, String) {
    let sel = e.selection.as_ref().expect("a selection");
    let (start, end) = ordered(sel.anchor.clone(), sel.caret.clone());
    let text = e.with_selection_doc(|d| d.text_range(to_engine_pos(start), to_engine_pos(end)));
    (e.live_story(), text)
}

/// A story as a row names it: its kind, and the number of a note.
type Story = (Area, Option<String>);

/// The rows as the shell gets them.
fn rows(e: &Engine) -> Vec<(u32, Option<Story>)> {
    let rows = comment_rows(e.undo.current());
    let story = |r: CommentOut| (r.id, r.story.map(|s| (s.area, s.marker)));
    rows.into_iter().map(story).collect()
}

#[test]
fn the_list_says_where_each_comment_is() {
    let e = opened();
    let one = || Some("1".to_owned());
    let roman = || Some("i".to_owned());
    assert_eq!(
        rows(&e),
        [
            (0, None),
            (6, Some((Area::TextBox, None))),
            (1, Some((Area::Header, None))),
            (2, Some((Area::Header, None))),
            (8, Some((Area::Header, None))),
            (7, Some((Area::TextBox, None))),
            (3, Some((Area::Footer, None))),
            (4, Some((Area::Footnote, one()))),
            (5, Some((Area::Endnote, roman()))),
        ]
    );
    let row = serde_json::to_value(&comment_rows(e.undo.current())[0]).unwrap();
    assert_eq!(row.get("story"), None, "nothing new for the body");
}

#[test]
fn one_can_go_to_each_of_them_and_back() {
    let mut e = opened();
    for (id, words) in STORY_COMMENTS {
        let story = e.undo.current().comment_place(id).expect("a place").0;
        let before = selected(&e);
        let evt = apply(&mut e, go_to(id, true));
        /* No caret stands in a text box of a header yet. */
        if id == 7 {
            assert!(
                matches!(&evt, Event::Error { kind, .. } if *kind == Some(ErrorKind::UnsupportedHere)),
                "{evt:?}"
            );
            assert_eq!(selected(&e), before);
            continue;
        }
        assert!(!matches!(evt, Event::Error { .. }), "{id}: {evt:?}");
        assert_eq!(selected(&e), (story.clone(), words.to_owned()), "{id}");
        ok(&mut e, go_to(id, false));
        assert_eq!(selected(&e), (story, String::new()), "{id}");
    }
    let before = selected(&e);
    let evt = apply(&mut e, go_to(77, true));
    assert!(matches!(&evt, Event::Error { kind, .. } if *kind == Some(ErrorKind::NoSuchTarget)));
    assert_eq!(selected(&e), before);
    ok(&mut e, go_to(0, true));
    assert_eq!(selected(&e), (StoryRef::body(), "body".into()));
    assert!(!e.undo.can_undo(), "going there changes nothing");
}

/// No link can point at a comment.
#[test]
fn a_comment_is_no_target_of_a_link() {
    let mut e = opened();
    let evt = apply(
        &mut e,
        Command::SetLink {
            text: Some("there".into()),
            target: Some(bridge::LinkAddress::Place {
                place: bridge::DocumentPlace::Comment { id: 0 },
            }),
        },
    );
    assert!(
        matches!(&evt, Event::Error { kind, .. } if *kind == Some(ErrorKind::NoSuchTarget)),
        "{evt:?}"
    );
    assert!(!e.undo.can_undo());
}

/// Typed in, answered, corrected, resolved and deleted in the story it is in,
/// each one step.
#[test]
fn a_comment_of_a_header_or_a_note_is_worked_on_like_any_other() {
    for id in [1, 4, 5, 6, 8] {
        let mut e = opened();
        let words = STORY_COMMENTS[id as usize].1;
        ok(&mut e, go_to(id, false));
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: "é".into(),
            },
        );
        ok(&mut e, go_to(id, true));
        assert_eq!(selected(&e).1, words, "typed in front of it");
        ok(
            &mut e,
            Command::EditComment {
                id,
                text: "corrected".into(),
            },
        );
        ok(
            &mut e,
            Command::ReplyToComment {
                parent_id: id,
                text: "answer".into(),
                author: "B".into(),
            },
        );
        ok(&mut e, Command::ResolveComment { id, resolved: true });
        let doc = e.undo.current();
        let answer = doc.comment_defs.keys().copied().max().unwrap();
        assert_eq!(doc.comment_defs[&answer].parent_id, Some(id));
        assert_eq!(doc.comment_place(answer), doc.comment_place(id));
        assert_eq!(doc.comment_defs[&id].text(), "corrected");
        assert!(doc.comment_defs[&id].resolved);
        let story = e.live_story();
        assert!(!story.is_body());

        ok(&mut e, Command::DeleteComment { id });
        let left = rows(&e);
        assert!(!left.iter().any(|(i, _)| [id, answer].contains(i)));
        assert_eq!(e.live_story(), story, "the story stays open");
        for _ in 0..5 {
            ok(&mut e, Command::Undo);
        }
        assert!(!e.undo.can_undo());
        assert_eq!(rows(&e), rows(&opened()));
    }
}
