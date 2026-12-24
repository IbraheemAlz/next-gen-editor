//! Issue #299 — see `unshown_pictures`.

use super::*;
use crate::drawing::{Drawing, Shape, ShapeFill};
use crate::media::is_minted_key;

fn at(paragraph: usize, offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(paragraph as u32),
        offset,
    }
}

fn picture(n: u8) -> ImageBlob {
    ImageBlob {
        content_type: "image/png".into(),
        data: vec![n; 64].into(),
    }
}

fn history(cap: usize) -> UndoStack {
    let lines = ["one".to_string(), "two".to_string()];
    UndoStack::new(DocumentTree::from_paragraphs(lines), cap)
}

/// Picture `n` is put in front of the first paragraph.
fn put_in(steps: &mut UndoStack, n: u8) {
    let next = steps
        .current()
        .insert_inline_image_at(at(0, 0), picture(n), 914_400, 914_400);
    steps.push(next);
}

/// ... and deleted again.
fn delete(steps: &mut UndoStack) {
    let next = steps.current().delete_range(at(0, 0), at(0, 3));
    assert_eq!(next.paragraph_text(0), Some("one"));
    steps.push(next);
}

/// Edits elsewhere: the first letter of the second paragraph, over and over.
fn go_on(steps: &mut UndoStack, edits: usize) {
    for n in 0..edits {
        let doc = steps.current().delete_range(at(1, 0), at(1, 1));
        steps.push(doc.insert_text(at(1, 0), if n % 2 == 0 { "a" } else { "b" }));
    }
}

/// How many pictures each step holds, the oldest first.
fn held(steps: &UndoStack) -> Vec<usize> {
    steps.snapshots.iter().map(|doc| doc.media.len()).collect()
}

#[test]
fn a_deleted_picture_goes_with_the_last_step_that_shows_it() {
    let mut steps = history(4);
    put_in(&mut steps, 7);
    delete(&mut steps);
    go_on(&mut steps, 2);
    assert_eq!(held(&steps), [1, 1, 1, 1], "the oldest step shows it");
    while steps.undo() {}
    let shown = steps.current().media.values().next().expect("the picture");
    assert_eq!(shown.data[..], [7; 64]);
    while steps.redo() {}

    go_on(&mut steps, 1);
    assert_eq!(held(&steps), [0; 4]);
    let tables = steps.snapshots.windows(2);
    assert!(
        tables
            .into_iter()
            .all(|two| two[0].media.same(&two[1].media))
    );
}

#[test]
fn putting_in_and_deleting_does_not_add_up() {
    let mut steps = history(10);
    for n in 0..60 {
        put_in(&mut steps, n);
        delete(&mut steps);
        assert!(steps.current().media.len() <= 6, "{:?}", held(&steps));
    }
    go_on(&mut steps, 10);
    assert_eq!(held(&steps), [0; 10]);
}

/// The paragraph with the picture, put in every other place that shows one.
#[test]
fn a_picture_shown_in_another_place_stays_as_long_as_it_is() {
    fn table(blocks: Vec<Block>) -> Block {
        let cell = TableCell {
            blocks,
            ..Default::default()
        };
        let row = TableRow {
            cells: vec![cell],
            ..Default::default()
        };
        Block::Table(Table {
            grid: vec![2400],
            rows: vec![row].into(),
            ..Default::default()
        })
    }
    fn object(kind: InlineKind, drawing: Option<Drawing>) -> Block {
        Block::Paragraph(Paragraph {
            text: "\u{FFFC}".into(),
            inline_objects: vec![InlineObject {
                at: 0,
                kind,
                anchor: None,
                source_xml: None,
                drawing: drawing.map(Into::into),
                look: None,
            }],
            ..Default::default()
        })
    }
    fn text_box(body: Vec<Block>, drawing: Option<Drawing>) -> Block {
        let story = Box::new(TextBoxStory {
            body,
            ..Default::default()
        });
        let kind = InlineKind::TextBox {
            width_emu: 914_400,
            height_emu: 914_400,
            story,
        };
        object(kind, drawing)
    }
    fn fill(key: &str) -> ShapeFill {
        ShapeFill::Picture {
            key: key.into(),
            crop: Default::default(),
        }
    }
    fn note(shows: Block) -> NoteStory {
        NoteStory {
            body: vec![shows],
            ..Default::default()
        }
    }
    type Place = fn(&mut DocumentTree, Block, &str);
    let places: [(&str, Place); 8] = [
        ("the body", |doc, shows, _| doc.blocks.push_back(shows)),
        ("a table in a table", |doc, shows, _| {
            doc.blocks.push_back(table(vec![table(vec![shows])]));
        }),
        ("a text box", |doc, shows, _| {
            doc.blocks.push_back(text_box(vec![shows], None));
        }),
        ("the fill of a shape", |doc, _, key| {
            let shape = Shape {
                fill: fill(key),
                ..Default::default()
            };
            let drawing = Drawing {
                shapes: vec![shape],
                ..Default::default()
            };
            doc.blocks.push_back(text_box(Vec::new(), Some(drawing)));
        }),
        ("a header", |doc, shows, _| {
            doc.headers.insert("rId9".into(), vec![shows]);
        }),
        ("a footer", |doc, shows, _| {
            doc.footers.insert("rId9".into(), vec![shows]);
        }),
        ("a footnote", |doc, shows, _| {
            doc.footnote_stories.insert(2, note(shows));
        }),
        ("the page", |doc, _, key| {
            doc.settings.page_fill = Some(Box::new(PageFill {
                paint: fill(key),
                tiled: false,
            }));
        }),
    ];
    for (place, show) in places {
        let mut steps = history(4);
        let bare = steps.current().clone();
        put_in(&mut steps, 7);
        let key = steps.current().media.keys().next().expect("a key").clone();
        assert!(is_minted_key(&key));
        let shows = steps.current().blocks[0].clone();
        delete(&mut steps);
        let mut next = steps.current().clone();
        show(&mut next, shows, &key);
        steps.push(next);
        go_on(&mut steps, 6);
        assert_eq!(held(&steps), [1; 4], "{place}: shown there");

        /* The place is as it was before, the text as it is now. */
        let mut next = bare;
        next.media = steps.current().media.clone();
        steps.push(next);
        go_on(&mut steps, 2);
        assert_eq!(held(&steps), [1; 4], "{place}: an undo brings it back");
        go_on(&mut steps, 1);
        assert_eq!(held(&steps), [0; 4], "{place}: shown no more");
    }
}

/// What came with an opened file belongs to the file.
#[test]
fn a_picture_of_an_opened_file_stays() {
    let mut steps = history(3);
    let mut doc = steps.current().clone();
    doc.media.insert("word/media/image1.png".into(), picture(1));
    steps.push(doc);
    put_in(&mut steps, 2);
    delete(&mut steps);
    go_on(&mut steps, 5);
    let left: Vec<&String> = steps.current().media.keys().collect();
    assert_eq!(left, ["word/media/image1.png"]);
}

/// A recovered history may hold pictures that no step of it shows: whoever
/// cut them can still paste them, for as many steps as anywhere else.
#[test]
fn a_recovered_history_lets_go_of_what_it_never_showed() {
    let mut steps = history(9);
    put_in(&mut steps, 7);
    delete(&mut steps);
    let mut steps = UndoStack::from_history(vec![steps.current().clone()], 0, 3);
    go_on(&mut steps, 2);
    assert_eq!(held(&steps), [1; 3]);
    go_on(&mut steps, 1);
    assert_eq!(held(&steps), [0; 3]);
}
