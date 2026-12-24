//! Issue #1084 — text with its look, a list, a table and a picture pasted into
//! a header, a footer, a note and a text box: the same content the body gets,
//! in the saved file too, one undo step, recorded in review mode.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, Paragraph};
use format_docx::test_fixtures as fx;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

const STORIES: [&str; 5] = ["header", "footer", "footnote", "endnote", "text box"];

/// A document whose story `name` is open and says `Here`, the caret behind it.
fn opened(name: &str) -> Engine {
    let lines = ["first line", "last line"];
    let mut e = engine_with(DocumentTree::from_paragraphs(lines.map(str::to_owned)));
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let at = Some(bpos_top(0, 5));
    let enter = match name {
        "header" => band(bridge::HeaderFooterArea::Header),
        "footer" => band(bridge::HeaderFooterArea::Footer),
        "footnote" => Command::InsertFootnote { at },
        "endnote" => Command::InsertEndnote { at },
        "text box" => Command::InsertTextBox {
            at,
            width_emu: 2_743_200,
            height_emu: 1_371_600,
        },
        _ => return e,
    };
    ok(&mut e, enter);
    assert!(e.story_active(), "{name}");
    let text = "Here".into();
    ok(&mut e, Command::InsertText { at: None, text });
    e
}

fn png() -> Vec<u8> {
    format_pdf::test_images::png_rgba(2, 2, &[200; 16])
}

/// Bold in a line, two list items, a table and a picture, as another program
/// copies them.
fn everything() -> String {
    format!(
        "<p>one <b>bold</b> two</p><ol><li>first</li><li>second</li></ol>\
         <table><tr><td>left</td><td>right</td></tr></table>\
         <p>see <img src=\"data:image/png;base64,{}\" width=\"20\" height=\"10\"> it</p>",
        engine::base64::encode(&png())
    )
}

fn paste(e: &mut Engine, html: &str) -> Vec<bridge::PictureNotPasted> {
    let html = html.to_string();
    let evt = ok(e, Command::PasteHtml { html });
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    pictures_not_pasted
}

/// What a reader sees of `p`: its number, its text, which of it is bold, and
/// the bytes of its pictures.
fn shown(p: &Paragraph, doc: &DocumentTree) -> String {
    let marker = p.resolved_marker.as_ref().map(|m| format!("[{m}] "));
    let bold = p.spans.iter().filter(|s| s.style.bold == Some(true));
    let bold = bold.map(|s| &p.text[s.start as usize..s.end as usize]);
    let picture = |io: &engine::InlineObject| {
        let blob = doc.media.get(io.kind.image_media_key()?)?;
        Some(blob.data == png())
    };
    let pictures: Vec<bool> = p.inline_objects.iter().filter_map(picture).collect();
    format!(
        "{}{} {:?} {pictures:?}",
        marker.unwrap_or_default(),
        p.text,
        bold.collect::<Vec<_>>()
    )
}

/// The lines of `blocks`, cells in brackets.
fn lines(blocks: &[Block], doc: &DocumentTree) -> Vec<String> {
    let line = |b: &Block| match b {
        Block::Paragraph(p) => shown(p, doc),
        Block::Table(t) => {
            let cells = t.rows.iter().flat_map(|r| &r.cells);
            format!(
                "{:?}",
                cells.map(|c| lines(&c.blocks, doc)).collect::<Vec<_>>()
            )
        }
    };
    blocks.iter().map(line).collect()
}

/// The lines of the story being edited, or of the body.
fn open_lines(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    match e.active_story.part() {
        Some(at) => lines(&doc.story_blocks(&at).expect("the story"), doc),
        None => lines(&doc.blocks.iter().cloned().collect::<Vec<_>>(), doc),
    }
}

/// The lines of the stories of `doc` other than its body, the text boxes' too.
fn story_lines(doc: &DocumentTree) -> Vec<Vec<String>> {
    let refs = doc.story_refs().into_iter();
    refs.filter(|at| *at != engine::StoryRef::of(engine::StoryRoot::Body))
        .map(|at| lines(&doc.story_blocks(&at).expect("a story"), doc))
        .collect()
}

#[test]
fn a_story_gets_what_the_body_gets_and_saves_it() {
    let mut body = opened("body");
    ok(
        &mut body,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(1, 9),
                end: bpos_top(1, 9),
            },
            caret: bpos_top(1, 9),
        },
    );
    assert_eq!(paste(&mut body, &everything()), []);
    let want = open_lines(&body).split_off(2);
    assert_eq!(want.len(), 4, "{want:?}");
    assert!(
        want[0].starts_with("[1.] first") && want[3].ends_with("[true]"),
        "{want:?}"
    );

    for name in STORIES {
        let mut e = opened(name);
        let before = open_lines(&e);
        let depth = e.undo.depth();
        assert_eq!(paste(&mut e, &everything()), [], "{name}");
        let after = open_lines(&e);
        assert!(
            after[0].contains("Hereone bold two [\"bold\"]"),
            "{name}: {after:?}"
        );
        assert_eq!(after[1..], want, "{name}");
        assert_eq!(e.undo.depth(), depth + 1, "{name}");

        let saved = format_docx::save_docx(e.undo.current()).expect("a package");
        let again = format_docx::read_docx(&saved).expect("a document").document;
        assert!(
            story_lines(&again).contains(&after),
            "{name}: {:?}",
            story_lines(&again)
        );

        ok(&mut e, Command::Undo);
        assert_eq!(open_lines(&e), before, "{name}");
        ok(&mut e, Command::Redo);
        assert_eq!(open_lines(&e), after, "{name}");
    }
}

#[test]
fn a_paste_over_a_selection_replaces_it() {
    for name in STORIES {
        let mut e = opened(name);
        let end = e.selection.clone().expect("a caret").caret;
        let start = BridgeLogicalPos {
            offset: end.offset - 4,
            ..end.clone()
        };
        let range = BridgeLogicalRange {
            start,
            end: end.clone(),
        };
        ok(&mut e, Command::SetSelection { range, caret: end });
        paste(&mut e, "<p><i>There</i></p><p>and here</p>");
        let text = open_lines(&e).join("|");
        assert!(!text.contains("Here "), "{name}: {text}");
        assert!(
            text.contains("There ") && text.contains("|and here "),
            "{name}: {text}"
        );
        /* The caret is behind what was pasted: typing goes on there. */
        let more = ", on".into();
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: more,
            },
        );
        assert!(
            open_lines(&e).join("|").contains("|and here, on "),
            "{name}"
        );
    }
}

/// The stories as they are saved, to compare documents with.
fn saved_text(doc: &DocumentTree) -> Vec<Vec<String>> {
    let saved = format_docx::save_docx(doc).expect("a package");
    story_lines(&format_docx::read_docx(&saved).expect("a document").document)
}

#[test]
fn a_reviewed_paste_is_recorded_and_rejected_whole() {
    for name in STORIES {
        let mut e = opened(name);
        let before = (open_lines(&e), saved_text(e.undo.current()));
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        paste(&mut e, &everything());
        assert!(e.undo.current().has_revisions(), "{name}");
        ok(&mut e, Command::RejectAllRevisions);
        assert_eq!(
            (open_lines(&e), saved_text(e.undo.current())),
            before,
            "{name}"
        );
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::AcceptAllRevisions);
        let kept = open_lines(&e);
        assert!(
            kept[0].contains("Hereone bold two") && kept.len() == 5,
            "{name}: {kept:?}"
        );
        assert!(!e.undo.current().has_revisions(), "{name}");
    }
}

/// The HTML of everything in `docx`.
fn copy_of(docx: &[u8]) -> String {
    let doc = format_docx::read_docx(docx).expect("a document").document;
    let mut e = engine_with(doc);
    ok(&mut e, Command::SelectAll);
    let include_docx = Some(false);
    let Event::ClipboardPayload { html, .. } =
        ok(&mut e, Command::GetSelectionAsClipboard { include_docx })
    else {
        panic!("no payload");
    };
    html
}

/// How many objects like `wanted` stand in the story `at`.
fn count(
    doc: &DocumentTree,
    at: &engine::StoryRef,
    wanted: impl Fn(&engine::InlineObject) -> bool,
) -> usize {
    let mut n = 0;
    let story = doc.story_tree(at).expect("a story");
    engine::fields::for_each_paragraph_deep(&story.blocks, &mut |_, p| {
        n += p.inline_objects.iter().filter(|o| wanted(o)).count();
    });
    n
}

fn boxes(e: &Engine) -> usize {
    let at = e.active_story.part().expect("a story");
    count(e.undo.current(), &at, |o| {
        matches!(o.kind, engine::InlineKind::TextBox { .. })
    })
}

/// Word has text boxes in the text, in headers and in footers only.
#[test]
fn a_text_box_where_none_can_stand_is_its_text_and_the_paste_says_so() {
    let mut a = opened("body");
    ok(
        &mut a,
        Command::InsertTextBox {
            at: Some(bpos_top(0, 5)),
            width_emu: 2_743_200,
            height_emu: 1_371_600,
        },
    );
    let text = "in the box".into();
    ok(&mut a, Command::InsertText { at: None, text });
    ok(&mut a, Command::ExitHeaderFooter);
    let html = copy_of(&format_docx::save_docx(a.undo.current()).expect("a package"));

    for name in STORIES {
        let mut e = opened(name);
        let depth = e.undo.depth();
        let skipped = paste(&mut e, &html);
        assert_eq!(e.undo.depth(), depth + 1, "{name}");
        if matches!(name, "header" | "footer") {
            assert_eq!((skipped.len(), boxes(&e)), (0, 1), "{name}");
            continue;
        }
        let one = bridge::PictureNotPasted {
            reason: bridge::PictureSkipReason::TextBox,
            count: 1,
        };
        assert_eq!((skipped, boxes(&e)), (vec![one], 0), "{name}");
        assert!(open_lines(&e).join("|").contains("in the box"), "{name}");
    }
}

/// A shape and a chart come with the parts they need: each story has its own
/// relationships in the file. In a note and in a text box everything stands in
/// the line, and a text box holds no shape.
#[test]
fn drawings_of_a_story_have_their_parts_in_the_saved_file() {
    for (docx, shapes) in [(fx::shapes_docx(), true), (fx::charts_docx(), false)] {
        let html = copy_of(&docx);
        for name in STORIES {
            let mut e = opened(name);
            let skipped = paste(&mut e, &html);
            let all = |doc: &DocumentTree, which: &dyn Fn(&engine::InlineObject) -> bool| {
                let n = |at| {
                    count(doc, at, |o| {
                        engine::html_object::travels_whole(&o.kind) && which(o)
                    })
                };
                doc.story_refs().iter().map(n).sum::<usize>()
            };
            let saved = format_docx::save_docx(e.undo.current()).expect("a package");
            let again = format_docx::read_docx(&saved).expect("a document").document;
            for which in [
                &|_: &engine::InlineObject| true,
                &|o: &engine::InlineObject| o.is_floating(),
            ] as [&dyn Fn(&engine::InlineObject) -> bool; 2]
            {
                assert_eq!(all(&again, which), all(e.undo.current(), which), "{name}");
            }
            let holds = !(shapes && name == "text box");
            assert_eq!(all(&again, &|_| true) > 1, holds, "{name}");
            let band = matches!(name, "header" | "footer");
            let at = e.active_story.part().expect("a story");
            let floats = count(e.undo.current(), &at, |o| o.is_floating());
            assert!(band || floats == 0, "{name}");
            assert_eq!(skipped.is_empty(), band || !shapes, "{name}: {skipped:?}");
        }
    }
}

/// Insert > Picture, and a screenshot from the clipboard.
#[test]
fn a_picture_is_put_into_the_open_story() {
    let picture = |fit| Command::InsertImage {
        at: None,
        image: bridge::ImageBlob {
            bytes: png(),
            mime: "image/png".into(),
            width: 4_000,
            height: 1_000,
        },
        fit,
    };
    for name in STORIES {
        for review in [false, true] {
            let mut e = opened(name);
            let before = open_lines(&e);
            ok(&mut e, Command::ToggleTrackChanges { enabled: review });
            ok(&mut e, picture(bridge::ImageFit::FitWidth));
            let after = open_lines(&e);
            assert!(
                after[0].contains("Here\u{FFFC} [] [true]"),
                "{name}: {after:?}"
            );
            assert!(
                matches!(
                    e.selection.as_ref().expect("a selection").kind,
                    SelectionKind::Object { inserted: true }
                ),
                "{name}"
            );
            /* No wider than the text there. */
            let at = e.active_story.part().expect("a story");
            let room = e.with_selection_page(|d| d.text_area_at(&EngineBlockPath::top(0)));
            let room = room.width_emu.expect("a width");
            let fits = |o: &engine::InlineObject| {
                matches!(o.kind, engine::InlineKind::Image { width_emu, height_emu, .. }
                    if width_emu <= room && (width_emu / 4 - height_emu).abs() < 9)
            };
            assert_eq!(count(e.undo.current(), &at, fits), 1, "{name}: {room}");
            assert_eq!(
                saved_text(e.undo.current()).contains(&after),
                true,
                "{name}"
            );

            let text = "behind".into();
            ok(&mut e, Command::InsertText { at: None, text });
            assert!(open_lines(&e)[0].contains("Here\u{FFFC}behind"), "{name}");
            ok(&mut e, Command::Undo);
            assert_eq!(open_lines(&e), after, "{name}");
            if review {
                ok(&mut e, Command::RejectAllRevisions);
            } else {
                ok(&mut e, Command::Undo);
            }
            assert_eq!(open_lines(&e), before, "{name}");
        }
    }
}
