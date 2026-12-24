//! Issue #1163 — what lies over the pages (the rectangles of commented text,
//! the pictures) is asked for after every key and costs the pages it is on.

use super::*;
use crate::shared_page_tests::apply;
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};

/// `pages` paragraphs, each on a page of its own, laid out to the end.
fn pages(pages: u32, change: impl Fn(u32, &mut engine::Paragraph)) -> Engine {
    let page = |i: u32| {
        let mut p = engine::Paragraph {
            text: format!("Page {i} of a long document"),
            props: engine::ParaProperties {
                page_break_before: (i > 0).then_some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        change(i, &mut p);
        engine::Block::Paragraph(p)
    };
    let mut e = test_engine_with_doc(DocumentTree {
        blocks: (0..pages).map(page).collect(),
        ..Default::default()
    });
    e.lazy_layout.min_target_y = 1.0e9;
    e
}

fn comment(e: &mut Engine, paragraph: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(paragraph, 0),
        end: bpos_top(paragraph, 6),
    };
    let comment = Command::InsertComment {
        range: Some(range),
        text: "note".into(),
        author: "Ada".into(),
    };
    apply(e, comment);
}

fn click(e: &mut Engine, at: BridgeLogicalPos) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
}

fn letter(e: &mut Engine, paragraph: u32, offset: u32) {
    click(e, bpos_top(paragraph, offset));
    let text = "x".into();
    apply(e, Command::InsertText { at: None, text });
}

fn posted(e: &mut Engine) -> Option<Vec<bridge::CommentHighlight>> {
    match e.comment_highlights_to_post()? {
        Some(Event::CommentHighlights { highlights }) => Some(highlights),
        None => Some(Vec::new()),
        other => panic!("{other:?}"),
    }
}

/// How many pages `ask` reads for lines.
fn read<T>(e: &mut Engine, ask: impl FnOnce(&mut Engine) -> T) -> (usize, T) {
    geometry_window::PAGES_READ.set(0);
    let answer = ask(e);
    (geometry_window::PAGES_READ.get(), answer)
}

#[test]
fn a_letter_reads_the_comments_of_its_page() {
    let cost = |n: u32| {
        let mut e = pages(n, |_, _| {});
        for i in 0..n {
            comment(&mut e, i);
        }
        let (all, first) = read(&mut e, posted);
        assert_eq!(first.map(|h| h.len()), Some(n as usize));
        assert!(all >= n as usize, "read once: {all}");

        /* Behind the commented words: nothing moves, nothing is posted. */
        letter(&mut e, n * 4 / 5, 12);
        let (behind, none) = read(&mut e, posted);
        assert_eq!(none, None);
        /* In front of them: they move, and only they are read. */
        letter(&mut e, n * 4 / 5, 0);
        let (before, moved) = read(&mut e, posted);
        assert!(moved.is_some());
        /* A paragraph more on the first page moves the numbers of all. */
        click(&mut e, bpos_top(0, 4));
        apply(&mut e, Command::SplitParagraph { at: None });
        let (split, _) = read(&mut e, posted);
        [behind, before, split]
    };
    let long = cost(60);
    assert_eq!(long, cost(15));
    assert!(long.iter().all(|&n| n <= 3), "{long:?}");
}

/// The shell takes the marks down when a document is opened: the same ones
/// have to come again. When the last comment goes, it is told once.
#[test]
fn marks_are_posted_again_for_a_new_document() {
    let mut e = pages(2, |_, _| {});
    comment(&mut e, 1);
    let first = posted(&mut e).expect("posted");
    assert_eq!(posted(&mut e), None);
    let doc = e.undo.current().clone();
    e.install_new_document(doc).expect("a new document");
    e.lazy_layout.min_target_y = 1.0e9;
    assert_eq!(posted(&mut e), Some(first.clone()));

    let id = first[0].id;
    apply(&mut e, Command::DeleteComment { id });
    assert_eq!(posted(&mut e), Some(Vec::new()));
    apply(&mut e, Command::Undo);
    assert_eq!(posted(&mut e), Some(first));
}

fn picture(at: u32) -> engine::InlineObject {
    engine::InlineObject {
        at,
        kind: engine::InlineKind::Image {
            rel_id: "nge_img_1".into(),
            width_emu: 914_400,
            height_emu: 457_200,
            media_key: None,
            framing: Default::default(),
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }
}

#[test]
fn a_letter_reads_the_page_with_the_picture() {
    let mut e = pages(60, |i, p| {
        if i == 1 {
            p.text.insert(0, '\u{FFFC}');
            p.inline_objects.push(picture(0));
        }
    });
    for paragraph in [50, 1] {
        letter(&mut e, paragraph, 4);
        picture_rects::PAGES_READ.set(0);
        assert_eq!(e.image_geometry().expect("pictures").len(), 1);
        assert_eq!(picture_rects::PAGES_READ.get(), 1);
    }
}

#[test]
fn no_picture_stands_on_a_page_that_is_not_read() {
    let mut found = 0;
    for seed in 0..12 {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 30, With::EVERYTHING);
        let mut e = test_engine_with_doc(doc);
        e.lazy_layout.min_target_y = 1.0e9;
        let near = e.image_geometry().expect("pictures");
        let mut snap = e.layout_snapshot.borrow_mut();
        for facts in &mut snap.as_mut().expect("laid out").facts {
            facts.pictures = true;
        }
        drop(snap);
        let all = e.image_geometry().expect("pictures");
        assert_eq!(format!("{near:?}"), format!("{all:?}"), "seed {seed}");
        found += all.len();
    }
    assert!(found > 10, "{found}");
}
