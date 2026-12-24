//! Issue #896 - `Command::SetImageAltText`: the alternative text of a picture,
//! a shape and a chart in every place one can stand, and what the screen
//! reader's mirror, a tagged PDF and an HTML page make of it.

use super::picture_command_tests::{apply, every_place, send, text_doc, the_picture, undo_depth};
use super::*;

fn describe(im: &bridge::ImageRect, text: &str, decorative: bool) -> Command {
    Command::SetImageAltText {
        path: im.path.clone(),
        at: im.at,
        text: text.into(),
        decorative,
        story: im.story.clone(),
    }
}

fn details(e: &mut Engine, im: &bridge::ImageRect) -> (Option<String>, Option<bool>) {
    let cmd = Command::GetPictureDetails {
        path: im.path.clone(),
        at: im.at,
        data: false,
        story: im.story.clone(),
    };
    let Event::PictureDetails { details: Some(d) } = apply(e, cmd) else {
        panic!("a picture");
    };
    (d.description, d.decorative)
}

fn says(text: &str, decorative: bool) -> (Option<String>, Option<bool>) {
    (Some(text.into()), Some(decorative))
}

fn open(bytes: Vec<u8>) -> Command {
    Command::OpenDocument {
        bytes,
        format: bridge::DocFormat::Docx,
        name: Some("pictures.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    }
}

fn opened(bytes: Vec<u8>) -> (Engine, Vec<bridge::ImageRect>) {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, open(bytes));
    let Event::ImageRects { images } = apply(&mut e, Command::GetImageRects) else {
        panic!("rects");
    };
    (e, images)
}

/// What the mirror announces of every body picture, in document order.
fn announced(e: &Engine) -> Vec<Option<String>> {
    e.build_a11y_nodes()
        .iter()
        .filter_map(|n| match n {
            bridge::A11yNode::Paragraph(p) => Some(p),
            _ => None,
        })
        .flat_map(|p| &p.runs)
        .filter_map(|r| r.object.as_ref())
        .filter(|o| o.kind == bridge::A11yObjectKind::Image)
        .map(|o| o.alt.clone())
        .collect()
}

/// Where and how large the pictures are.
fn places(images: &[bridge::ImageRect]) -> Vec<String> {
    images.iter().map(|im| format!("{im:?}")).collect()
}

/// In the body, in cells, headers, footers, notes and text boxes: one step,
/// none for what it says already, back and forth exactly, and the text around
/// it stays as it is.
#[test]
fn a_picture_is_described_wherever_it_stands() {
    for (place, mut e) in every_place() {
        let im = the_picture(&mut e);
        assert!(!im.line, "{place}");
        assert_eq!(details(&mut e, &im), says("", false), "{place}");
        let depth = undo_depth(&e);
        let text = e.undo.current().to_plain_text();
        apply(&mut e, describe(&im, "", false));
        assert_eq!(undo_depth(&e), depth, "{place}: it said nothing before");

        apply(&mut e, describe(&im, "A cat\nand \"its\" box", false));
        assert_eq!(details(&mut e, &im), says("A cat\nand \"its\" box", false));
        assert_eq!(undo_depth(&e), depth + 1, "{place}: one step");
        assert_eq!(
            places(&[the_picture(&mut e)]),
            places(core::slice::from_ref(&im)),
            "{place}: nothing moves"
        );
        apply(&mut e, describe(&im, "A cat\r\nand \"its\" box", false));
        assert_eq!(undo_depth(&e), depth + 1, "{place}: no step for a no-op");
        apply(&mut e, describe(&im, "A cat\nand \"its\" box", true));
        assert_eq!(undo_depth(&e), depth + 2, "{place}");

        apply(&mut e, Command::Undo);
        assert_eq!(details(&mut e, &im), says("A cat\nand \"its\" box", false));
        apply(&mut e, Command::Undo);
        assert_eq!(details(&mut e, &im), says("", false), "{place}: undo");
        apply(&mut e, Command::Redo);
        assert_eq!(details(&mut e, &im), says("A cat\nand \"its\" box", false));
        assert_eq!(e.undo.current().to_plain_text(), text, "{place}");
    }
}

/// A picture, a shape and a chart are described; a line, an empty place and
/// plain text are not, and nothing changes there.
#[test]
fn what_cannot_be_described_is_refused() {
    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, Command::InsertHorizontalLine);
    let line = the_picture(&mut e);
    assert!(line.line);
    assert_eq!(details(&mut e, &line), (None, None));
    let depth = undo_depth(&e);
    let mut beside = line.clone();
    beside.at += 1;
    for at in [line, beside] {
        let evt = send(&mut e, describe(&at, "x", false));
        assert!(
            matches!(
                evt,
                Event::Error {
                    kind: Some(bridge::ErrorKind::NoSuchTarget),
                    ..
                }
            ),
            "{evt:?}"
        );
        assert_eq!(undo_depth(&e), depth);
    }
}

/// Every shape and chart Word drew takes a description and keeps it through
/// a save, without moving.
#[test]
fn shapes_and_charts_are_described_too() {
    for bytes in [
        format_docx::test_fixtures::shapes_docx(),
        format_docx::test_fixtures::charts_docx(),
    ] {
        let (mut e, images) = opened(bytes);
        assert!(images.len() > 1);
        let mut told = Vec::new();
        for (i, im) in images.iter().enumerate() {
            let (Some(_), mark) = details(&mut e, im) else {
                continue;
            };
            let text = format!("Object {i}");
            apply(&mut e, describe(im, &text, false));
            told.push((im.clone(), (Some(text), mark)));
        }
        assert!(told.len() > 1);
        for (im, want) in &told {
            assert_eq!(details(&mut e, im), *want);
        }
        let Event::ImageRects { images: after } = apply(&mut e, Command::GetImageRects) else {
            panic!("rects");
        };
        assert_eq!(places(&after), places(&images), "nothing moves");
        let Event::DocumentSaved { bytes, notes, .. } = apply(&mut e, Command::SaveDocx) else {
            panic!("saved");
        };
        assert!(notes.is_empty(), "{notes:?}");
        let (mut again, _) = opened(bytes);
        for (im, want) in &told {
            assert_eq!(details(&mut again, im), *want);
        }
    }
}

/// The mirror reads the description, and passes a decorative picture over.
#[test]
fn a_screen_reader_hears_the_description() {
    let (mut e, images) = opened(format_docx::test_fixtures::framed_pictures_docx());
    assert_eq!(announced(&e).len(), images.len());
    apply(&mut e, describe(&images[0], "A flag", false));
    apply(&mut e, describe(&images[1], "A border", true));
    let heard = announced(&e);
    assert_eq!(heard.len(), images.len() - 1);
    assert_eq!(heard[0].as_deref(), Some("A flag"));
    assert!(!heard.contains(&Some("A border".into())));
}

/// The event log replays the command as it was sent.
#[test]
fn a_recovery_replays_the_description() {
    let bytes = format_docx::test_fixtures::framed_pictures_docx();
    let (mut live, images) = opened(bytes.clone());
    let edit = describe(&images[4], "Leaning tower", false);
    apply(&mut live, edit.clone());
    let mut cold = tests::test_engine_with_doc(text_doc());
    let evt = apply(
        &mut cold,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: vec![open(bytes), live.journal_entry_for(&edit, true)],
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(
        matches!(
            evt,
            Event::Recovered {
                applied_commands: 2,
                refused_commands: 0,
                layout_dependent_commands: 0,
                ..
            }
        ),
        "{evt:?}"
    );
    assert_eq!(
        details(&mut cold, &images[4]),
        details(&mut live, &images[4])
    );
}
