//! Issue #1238 — text typed behind a note's number, a picture or a text box
//! goes on like the text in front of it: on the page, in the ribbon and in the
//! saved file. The rule itself: `engine/src/typing_beside_objects_tests.rs`.

use super::review_record_tests::{done, parts, save};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{ImageBlob, ImageFit, TextAttrs, TextAttrsPatch, VerticalScript};

const TEXT: &str = "The budget";
const LEN: u32 = TEXT.len() as u32;

fn select(e: &mut Engine, from: u32, to: u32) -> TextAttrs {
    let caret = bpos_top(0, to);
    let range = BridgeLogicalRange {
        start: bpos_top(0, from),
        end: caret.clone(),
    };
    match apply(e, Command::SetSelection { range, caret }) {
        Event::SelectionChanged { attrs_at_caret, .. } => attrs_at_caret,
        other => panic!("{other:?}"),
    }
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    done(apply(e, Command::InsertText { at: None, text }));
}

fn picture() -> Command {
    Command::InsertImage {
        at: None,
        image: ImageBlob {
            bytes: format_pdf::test_images::png_rgba(2, 2, &[200; 16]),
            mime: "image/png".into(),
            width: 8,
            height: 8,
        },
        fit: ImageFit::Original,
        more: Vec::new(),
        pasted: false,
    }
}

/// What puts an object at the caret.
fn objects() -> [(&'static str, Command); 4] {
    let text_box = Command::InsertTextBox {
        at: None,
        width_emu: 914_400,
        height_emu: 914_400,
    };
    [
        ("a footnote", Command::InsertFootnote { at: None }),
        ("an endnote", Command::InsertEndnote { at: None }),
        ("a picture", picture()),
        ("a text box", text_box),
    ]
}

fn put_in(e: &mut Engine, insert: Command) {
    done(apply(e, insert));
    if e.story_active() {
        done(apply(e, Command::ExitHeaderFooter));
    }
}

/// "The budget" in 14 pt bold and `insert` behind it.
fn budget(insert: Command) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(TEXT));
    select(&mut e, 0, LEN);
    let attrs = TextAttrsPatch {
        bold: Some(true),
        font_size: Some(14.0),
        ..Default::default()
    };
    let range = None;
    done(apply(&mut e, Command::ApplyFormatting { range, attrs }));
    select(&mut e, LEN, LEN);
    put_in(&mut e, insert);
    e
}

fn behind_all(e: &Engine) -> u32 {
    let first = e.undo.current().blocks[0].as_paragraph().expect("text");
    first.text.len() as u32
}

/// The run of the saved file that says `text`.
fn saved_run(e: &mut Engine, text: &str) -> String {
    let parts = parts(&save(e));
    let mut runs = parts["word/document.xml"].split("<w:r>");
    let run = runs.find(|run| run.contains(text)).expect("the run");
    run.split("</w:r>").next().unwrap_or_default().to_string()
}

#[test]
fn text_behind_an_object_looks_like_the_text_in_front_of_it() {
    for (what, insert) in objects() {
        let mut e = budget(insert);
        let end = behind_all(&e);
        assert!(end > LEN, "{what}");
        let ribbon = select(&mut e, end, end);
        assert_eq!((ribbon.bold, ribbon.font_size), (true, 14.0), "{what}");
        assert!(matches!(ribbon.script, VerticalScript::Normal), "{what}");
        type_text(&mut e, " grows");
        let run = saved_run(&mut e, "grows");
        assert!(run.contains("<w:b/>"), "{what}: {run}");
        assert!(run.contains("<w:sz w:val=\"28\"/>"), "{what}: {run}");
        for of_the_object in ["vertAlign", "rStyle", "noProof"] {
            assert!(!run.contains(of_the_object), "{what}: {run}");
        }
    }
}

/// Text typed over the object and the letter behind it. (A picture alone would
/// be selected as one, and the text go behind it, issue #1388; a text box
/// floats, text around it is typed over without it, issue #987.)
#[test]
fn text_typed_over_an_object_does_not_take_its_look() {
    let in_the_line = |(what, _): &(&str, Command)| *what != "a text box";
    for (what, insert) in objects().into_iter().filter(in_the_line) {
        let mut e = budget(insert);
        let end = behind_all(&e);
        select(&mut e, end, end);
        type_text(&mut e, "!");
        select(&mut e, LEN, end + 1);
        type_text(&mut e, "X");
        assert_eq!(behind_all(&e), LEN + 1, "{what} is replaced");
        let first = e.undo.current().blocks[0].as_paragraph().expect("text");
        let look = first.style_at(LEN);
        assert_eq!((look.bold, look.font_size), (Some(true), Some(14.0)));
        assert_eq!((look.vert_align, look.char_style), (None, None), "{what}");
    }
}

/// A line that holds nothing but a picture: the paragraph mark says it.
#[test]
fn beside_a_picture_alone_the_mark_says_how_text_looks() {
    let mark = SpanStyle {
        font_size: Some(18.0),
        italic: Some(true),
        ..Default::default()
    };
    let empty = engine::Paragraph {
        mark_style: Some(Box::new(mark)),
        ..Default::default()
    };
    let doc = DocumentTree::from_blocks(vec![engine::Block::Paragraph(empty)]);
    for in_front in [false, true] {
        let mut e = engine_with(doc.clone());
        select(&mut e, 0, 0);
        put_in(&mut e, picture());
        let at = if in_front { 0 } else { behind_all(&e) };
        let ribbon = select(&mut e, at, at);
        assert_eq!((ribbon.italic, ribbon.font_size), (true, 18.0));
        type_text(&mut e, "caption");
        let run = saved_run(&mut e, "caption");
        assert!(run.contains("<w:i/>"), "{run}");
        assert!(run.contains("<w:sz w:val=\"36\"/>"), "{run}");
    }
}
