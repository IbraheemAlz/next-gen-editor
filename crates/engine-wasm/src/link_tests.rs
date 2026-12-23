//! Links and the places they point to (issues #846 / #149 / #850), driven
//! through `Engine::apply`.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

fn heading(text: &str, level: u8) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        style_id: Some(format!("Heading{level}")),
        ..Default::default()
    })
}

fn body(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/* ---- the document's outline ---------------------------------------- */

/// Issue #850 — one query lists the headings in document order (path,
/// level, text) and the bookmarks Word would list; it changes nothing.
#[test]
fn the_outline_query_lists_headings_and_visible_bookmarks() {
    let mut marked = engine::Paragraph {
        text: "Some text".into(),
        ..Default::default()
    };
    let start = |at, name: &str| {
        engine::SourceMarker::verbatim(
            at,
            format!(r#"<w:bookmarkStart w:id="1" w:name="{name}"/>"#).into_bytes(),
        )
    };
    marked.source_markup = Some(Box::new(engine::SourceMarkup {
        text_len: 9,
        markers: vec![start(0, "_GoBack"), start(5, "Budget")],
        ..Default::default()
    }));
    let mut e = tests::test_engine_with_doc(DocumentTree::from_blocks(vec![
        heading("Introduction", 1),
        engine::Block::Paragraph(marked),
        heading("Scope", 2),
        body("Not a heading"),
    ]));
    let (depth, seq) = (e.undo.depth(), e.mutation_seq);
    let Event::DocumentOutline {
        headings,
        bookmarks,
    } = apply(&mut e, Command::GetDocumentOutline)
    else {
        panic!("a DocumentOutline reply");
    };
    let headings: Vec<_> = headings
        .into_iter()
        .map(|h| (h.path, h.level, h.text, h.number))
        .collect();
    assert_eq!(
        headings,
        [
            (BridgeBlockPath::top(0), 1, "Introduction".into(), None),
            (BridgeBlockPath::top(2), 2, "Scope".into(), None),
        ]
    );
    assert_eq!(
        bookmarks,
        [bridge::OutlineBookmark {
            name: "Budget".into(),
            at: bpos_top(1, 5),
        }],
        "Word's hidden bookmarks are left out"
    );
    assert_eq!((e.undo.depth(), e.mutation_seq), (depth, seq));
}
