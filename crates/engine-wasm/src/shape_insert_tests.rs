//! Issue #1305 - Insert > Shapes: in the body, a cell and a header a shape goes
//! in with one undo step, is selected, listed, painted, saved and replayed;
//! Enter gives it a text.

use super::picture_command_tests::send;
use super::picture_wrap_tests::saved;
use super::story_tab_tests::engine_with;
use super::text_box_object_tests::{content, depth, objects, ok, opened, para};
use super::*;
use bridge::{
    ErrorKind, HeaderFooterArea as Area, ImageRect, ImageWrapMode as Mode, ShapeLookPatch,
    ShapePaint, ShapePreset,
};

const SIZE: (i64, i64) = (1_800_000, 900_000);

const ALL: [ShapePreset; 6] = [
    ShapePreset::Line,
    ShapePreset::Arrow,
    ShapePreset::Rectangle,
    ShapePreset::RoundedRectangle,
    ShapePreset::Ellipse,
    ShapePreset::SpeechBubble,
];

fn insert(shape: ShapePreset) -> Command {
    Command::InsertShape {
        at: None,
        shape,
        width_emu: SIZE.0,
        height_emu: SIZE.1,
    }
}

fn cell() -> EngineBlockPath {
    use engine::PathStep as S;
    EngineBlockPath {
        steps: vec![S::Block(1), S::Cell { row: 0, col: 1 }, S::Block(0)],
    }
}

/// "some text", a table, a header.
fn document() -> DocumentTree {
    let doc = DocumentTree::from_blocks(["some text", "tail"].map(para));
    let mut doc = doc.insert_table(EngineBlockPath::top(1), 1, 2);
    doc.headers.insert("h1".into(), vec![para("Header")]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc
}

const PLACES: [&str; 3] = ["body", "cell", "header"];

/// The caret in `place`; what it took.
fn go(e: &mut Engine, place: &str) -> Vec<Command> {
    let mut way = Vec::new();
    if place == "header" {
        way.push(Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        });
    }
    let at = match place {
        "cell" => BridgeLogicalPos {
            path: engine_to_bridge_path(cell()),
            offset: 0,
        },
        _ => bpos_top(0, 4),
    };
    way.push(Command::SetSelection {
        range: BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        },
        caret: at,
    });
    for cmd in &way {
        ok(e, cmd.clone());
    }
    way
}

/// The one object of the page.
fn the_shape(e: &mut Engine) -> ImageRect {
    let mut all = objects(e);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn refused(e: &mut Engine, cmd: Command) -> ErrorKind {
    match send(e, cmd) {
        Event::Error { kind, .. } => kind.expect("a kind"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_shape_goes_in_with_one_step_and_is_selected() {
    for place in PLACES {
        for shape in ALL {
            let what = format!("{place}, {shape:?}");
            let mut e = engine_with(document());
            go(&mut e, place);
            let (doc, steps) = (content(&e), depth(&e));
            ok(&mut e, insert(shape));
            assert_eq!(depth(&e), steps + 1, "{what}");
            assert!(e.object_is_selected(), "{what}");
            let im = the_shape(&mut e);
            assert_eq!((im.width_emu, im.height_emu), SIZE, "{what}");
            assert!(
                im.floating && im.can_float && !im.text_box,
                "{what}: {im:?}"
            );
            assert_eq!(im.wrap, Some(Mode::InFrontOfText), "{what}");
            assert_eq!(im.at, if place == "cell" { 0 } else { 4 }, "{what}");
            let line = matches!(shape, ShapePreset::Line | ShapePreset::Arrow);
            let look = im.look.expect("it can be painted");
            assert!(look.outlined && look.can_fill != line, "{what}: {look:?}");

            /* The file opens as the page is. */
            let mut back = opened(saved(&mut e));
            go(&mut back, place);
            let there = the_shape(&mut back);
            assert_eq!((there.look, there.rect), (im.look, im.rect), "{what}");
            ok(&mut e, Command::Undo);
            assert!(content(&e) == doc, "{what}: undo is exact");
        }
    }
}

/// Moved, pulled larger and painted since: the file has all of it.
#[test]
fn a_new_shape_is_saved_as_it_was_changed() {
    for place in PLACES {
        let mut e = engine_with(document());
        go(&mut e, place);
        ok(&mut e, insert(ShapePreset::Ellipse));
        let im = the_shape(&mut e);
        let (path, at, story) = (im.path.clone(), im.at, im.story.clone());
        for cmd in [
            Command::MoveImage {
                path: path.clone(),
                at,
                offset_h_emu: 720_000,
                offset_v_emu: 360_000,
                story: story.clone(),
            },
            Command::ResizeImage {
                path: path.clone(),
                at,
                width_emu: 2_400_000,
                height_emu: 600_000,
                story: story.clone(),
            },
            Command::SetShapeLook {
                path,
                at,
                look: ShapeLookPatch {
                    fill: Some(ShapePaint::None),
                    ..Default::default()
                },
                story,
            },
        ] {
            ok(&mut e, cmd);
        }
        let now = the_shape(&mut e);
        let size = (now.width_emu, now.height_emu);
        assert_eq!(size, (2_400_000, 600_000), "{place}");
        assert!(now.rect.x > im.rect.x && now.rect.y > im.rect.y, "{place}");
        let mut back = opened(saved(&mut e));
        go(&mut back, place);
        let there = the_shape(&mut back);
        assert_eq!((there.rect, there.look), (now.rect, now.look), "{place}");
    }
}

/// The second one stands beside the first, in front of it; both are gone with
/// two steps back.
#[test]
fn two_shapes_do_not_hide_each_other() {
    let mut e = engine_with(document());
    go(&mut e, "body");
    ok(&mut e, insert(ShapePreset::Rectangle));
    ok(&mut e, insert(ShapePreset::Ellipse));
    let all = objects(&mut e);
    assert_eq!(all.len(), 2);
    let (first, second) = (all[0].rect, all[1].rect);
    assert!(second.x > first.x && second.y > first.y, "{all:?}");
    /* Behind the one that is selected, which stays. */
    assert_eq!((all[0].at, all[1].at), (4, 7));
    let doc = e.undo.current();
    let p = doc.blocks.get(0).and_then(engine::Block::as_paragraph);
    let said = p.unwrap().inline_objects.iter().map(|io| {
        let xml = io.anchor.as_ref().and_then(|a| a.doc_pr_xml.as_deref());
        xml.expect("it has a name").split('"').nth(1)
    });
    assert_eq!(said.collect::<Vec<_>>(), [Some("1"), Some("2")]);
}

/// Enter on a shape: its words stand in the middle of it. The shape is the
/// same one, and the file opens so.
#[test]
fn enter_gives_a_shape_its_text() {
    for place in PLACES {
        let mut e = engine_with(document());
        go(&mut e, place);
        ok(&mut e, insert(ShapePreset::Ellipse));
        let shape = the_shape(&mut e);
        let steps = depth(&e);
        ok(&mut e, Command::SplitParagraph { at: None });
        assert_eq!(depth(&e), steps + 1, "{place}");
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: "words".into(),
            },
        );
        assert_eq!(text_of(&e), ["words"], "{place}");
        let boxed = the_shape(&mut e);
        assert!(boxed.text_box, "{place}");
        assert_eq!(boxed.rect, shape.rect, "{place}");
        let (was, is) = (shape.look.unwrap(), boxed.look.unwrap());
        assert_eq!((was.fill, was.outline), (is.fill, is.outline), "{place}");
        assert!(is.insets.is_some(), "{place}");
        let centred = e.with_selection_doc(|d| {
            let p = d
                .blocks
                .get(0)
                .and_then(engine::Block::as_paragraph)
                .unwrap();
            (p.props.alignment, p.direct_overrides.alignment)
        });
        assert_eq!(
            centred,
            (
                Some(engine::Alignment::Center),
                Some(engine::Alignment::Center)
            )
        );

        /* Escape selects the shape, Enter goes back in, and splits nothing. */
        ok(&mut e, Command::StepOut);
        assert!(e.object_is_selected(), "{place}");
        ok(&mut e, Command::SplitParagraph { at: None });
        assert_eq!(text_of(&e), ["words"], "{place}");

        let mut back = opened(saved(&mut e));
        go(&mut back, place);
        let there = the_shape(&mut back);
        assert!(there.text_box, "{place}");
        assert_eq!(
            (there.look, there.rect),
            (boxed.look, boxed.rect),
            "{place}"
        );

        ok(&mut e, Command::Undo);
        ok(&mut e, Command::Undo);
        assert!(!the_shape(&mut e).text_box, "{place}: a shape again");
    }
}

/// So does a letter: the shape first, the words in a step of their own.
#[test]
fn what_is_typed_on_a_shape_is_its_text() {
    let mut e = engine_with(document());
    go(&mut e, "body");
    ok(&mut e, insert(ShapePreset::RoundedRectangle));
    let steps = depth(&e);
    for letter in ["o", "k"] {
        ok(
            &mut e,
            Command::InsertText {
                at: None,
                text: letter.into(),
            },
        );
    }
    assert_eq!(text_of(&e), ["ok"]);
    assert_eq!(depth(&e), steps + 2, "the room for words, the words");
    ok(&mut e, Command::Undo);
    assert!(the_shape(&mut e).text_box);
    ok(&mut e, Command::Undo);
    let shape = the_shape(&mut e);
    assert!(!shape.text_box && e.object_is_selected());
    let body = e.undo.current().blocks.get(0).cloned();
    let text = body
        .as_ref()
        .and_then(engine::Block::as_paragraph)
        .unwrap()
        .text
        .to_string();
    assert_eq!(text, "some\u{FFFC} text", "the text around it is untouched");
}

/// A line has no room for words: Enter is the text's.
#[test]
fn enter_behind_a_line_splits_the_paragraph() {
    let mut e = engine_with(document());
    go(&mut e, "body");
    ok(&mut e, insert(ShapePreset::Arrow));
    let blocks = e.undo.current().blocks.len();
    ok(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.current().blocks.len(), blocks + 1);
    assert!(!the_shape(&mut e).text_box);
}

#[test]
fn where_none_can_stand_it_says_why_and_changes_nothing() {
    /* A table in a table: what floats there is not laid out (#1100). */
    let nested = {
        use engine::PathStep as S;
        let mut steps = cell().steps;
        steps.extend([S::Cell { row: 0, col: 0 }, S::Block(0)]);
        EngineBlockPath { steps }
    };
    let doc = document().insert_table(cell(), 1, 1);
    assert!(doc.paragraph_at_path(&nested).is_some());
    let mut e = engine_with(doc);
    let before = content(&e);
    let at = BridgeLogicalPos {
        path: engine_to_bridge_path(nested),
        offset: 0,
    };
    let there = |at| Command::InsertShape {
        at,
        shape: ShapePreset::Line,
        width_emu: SIZE.0,
        height_emu: SIZE.1,
    };
    assert_eq!(refused(&mut e, there(Some(at))), ErrorKind::InTableCell);
    let nowhere = Some(bpos_top(40, 0));
    assert_eq!(refused(&mut e, there(nowhere)), ErrorKind::NotInParagraph);
    for (width_emu, height_emu) in [(0, 1), (1, -1), (i64::MAX, 1), (1, i64::MIN)] {
        let cmd = Command::InsertShape {
            at: Some(bpos_top(0, 0)),
            shape: ShapePreset::Ellipse,
            width_emu,
            height_emu,
        };
        assert_eq!(refused(&mut e, cmd), ErrorKind::OutOfRange);
    }
    assert!(content(&e) == before && depth(&e) == engine_with(document()).undo.depth());

    /* In a note and in a text box everything stands in the line. */
    for story in [
        Command::InsertFootnote { at: None },
        Command::InsertTextBox {
            at: None,
            width_emu: 914_400,
            height_emu: 914_400,
        },
    ] {
        let mut e = engine_with(document());
        go(&mut e, "body");
        ok(&mut e, story);
        let before = content(&e);
        assert_eq!(
            refused(&mut e, insert(ShapePreset::Line)),
            ErrorKind::InStory
        );
        assert!(content(&e) == before);
    }
}

/// Review mode records the shape as inserted; the event log makes the same one.
#[test]
fn it_is_recorded_and_replayed() {
    for place in PLACES {
        let mut live = engine_with(document());
        ok(&mut live, Command::ToggleTrackChanges { enabled: true });
        let snapshot = live.snapshot_bytes().expect("a snapshot");
        let mut log_tail = Vec::new();
        for cmd in go(&mut live, place) {
            log_tail.push(live.journal_entry_for(&cmd, true));
        }
        for cmd in [
            insert(ShapePreset::SpeechBubble),
            Command::InsertText {
                at: None,
                text: "typed".into(),
            },
            Command::StepOut,
            insert(ShapePreset::Ellipse),
            Command::SplitParagraph { at: None },
        ] {
            ok(&mut live, cmd.clone());
            log_tail.push(live.journal_entry_for(&cmd, true));
        }
        let mut back = engine_with(DocumentTree::from_text("stale"));
        ok(
            &mut back,
            Command::Recover {
                snapshot,
                log_tail,
                renderer_downgrade: None,
                package: None,
            },
        );
        assert!(content(&back) == content(&live), "{place}");
        let part = if place == "header" {
            "word/header"
        } else {
            "word/document"
        };
        let xml = super::own_formatting_tests::part(&saved(&mut live), &named(&mut live, part));
        let from = xml.find("<w:ins ").expect("an insertion");
        let to = from + xml[from..].find("</w:ins>").expect("its end");
        assert!(xml[from..to].contains("wedgeRectCallout"), "{place}: {xml}");
    }
}

/// The part of the saved file whose name begins with `start`.
fn named(e: &mut Engine, start: &str) -> String {
    let doc = format_docx::read_docx(&saved(e))
        .expect("it opens")
        .document;
    let package = doc.source_package.as_deref().expect("a package");
    let mut names = package.entries.iter().map(|p| p.name.clone());
    names
        .find(|n| n.starts_with(start) && n.ends_with(".xml"))
        .unwrap_or_else(|| format!("{start}.xml"))
}

fn text_of(e: &Engine) -> Vec<String> {
    e.with_selection_doc(|d| {
        let blocks = d.blocks.iter().filter_map(engine::Block::as_paragraph);
        blocks.map(|p| p.text.to_string()).collect()
    })
}
