//! Issue #850 — every reply names the page of the caret: the status bar's
//! "Page 3 of 12" is that one, wherever the view is (measured in Word for the
//! web on 2026-12-25). The browser's half: `ts/e2e/caret-page.spec.ts`.

use super::*;
use crate::tests::test_engine_with_doc;
use bridge::HeaderFooterArea;

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(e.apply(cmd));
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(evt) => evt,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// The page the reply names, counted from 1.
fn page(e: &mut Engine, cmd: Command) -> u32 {
    let evt = apply(e, cmd);
    let Event::SelectionChanged { caret_page, .. } = evt else {
        panic!("a SelectionChanged: {evt:?}");
    };
    caret_page + 1
}

fn moved(direction: MoveDirection, extend: bool) -> Command {
    Command::MoveCaret { direction, extend }
}

fn typed(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.into(),
    }
}

/// `n` lines, all on pages of the same size.
fn lines(n: usize) -> DocumentTree {
    let mut doc = DocumentTree::from_text("Line");
    for _ in 1..n {
        doc.blocks
            .push_back(engine::Block::Paragraph(engine::Paragraph {
                text: "Line".into(),
                ..Default::default()
            }));
    }
    doc
}

#[test]
fn the_caret_takes_its_page_along() {
    let mut e = test_engine_with_doc(lines(400));
    assert_eq!(page(&mut e, Command::GoToPage { page: 7 }), 7);
    assert_eq!(page(&mut e, moved(MoveDirection::Up, false)), 6);
    assert_eq!(page(&mut e, moved(MoveDirection::Down, false)), 7);
    /* The end that moves is the caret's. */
    assert_eq!(page(&mut e, moved(MoveDirection::Up, true)), 6);
    assert_eq!(page(&mut e, moved(MoveDirection::DocHome, false)), 1);
    let last = page(&mut e, moved(MoveDirection::DocEnd, false));
    assert!(last > 7, "{last}");

    /* Another size of the pages on the screen is no other page. */
    for scale in [0.5, 2.0, 1.0] {
        assert_eq!(page(&mut e, Command::SetZoom { scale }), last, "at {scale}");
    }
}

#[test]
fn typing_onto_the_next_page_and_undoing_it_go_there_and_back() {
    let mut e = test_engine_with_doc(DocumentTree::from_text("Line"));
    assert_eq!(page(&mut e, moved(MoveDirection::DocEnd, false)), 1);
    let mut enters = 0;
    while page(&mut e, Command::SplitParagraph { at: None }) == 1 {
        enters += 1;
        assert!(enters < 200, "one page holds no 200 lines");
    }
    assert_eq!(page(&mut e, typed("x")), 2);
    assert_eq!(page(&mut e, Command::Undo), 2, "the letter");
    assert_eq!(page(&mut e, Command::Undo), 1, "the line that went over");
    assert_eq!(page(&mut e, Command::Redo), 2);
}

/// In a header the page whose header is open, and the body's when it closes.
#[test]
fn an_open_header_counts_as_its_page() {
    let mut e = test_engine_with_doc(lines(400));
    assert_eq!(page(&mut e, Command::GoToPage { page: 2 }), 2);
    for (area, on) in [
        (HeaderFooterArea::Header, 5),
        (HeaderFooterArea::Footer, 3),
    ] {
        let open = Command::EnterHeaderFooter {
            page: on - 1,
            area,
            slot: None,
        };
        assert_eq!(page(&mut e, open), on, "{area:?}");
        assert_eq!(page(&mut e, typed("Title")), on, "{area:?}, typing");
    }
    assert_eq!(page(&mut e, Command::ExitHeaderFooter), 2);
}
