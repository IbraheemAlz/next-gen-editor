//! Issue #87 — how deep the text is laid out behind a zoom. A layout goes a
//! little further than the window shows. A zoom in shows less of the text, so the
//! next layout may stop sooner than the last, on the very page that one ended on.

use super::*;
use crate::tests::test_engine_with_doc;

fn apply(e: &mut Engine, cmd: Command) {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(e.apply(cmd));
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(Event::Error { kind, message, .. }) => panic!("{kind:?}: {message}"),
        Poll::Ready(_) => {}
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// How many pages are laid out, and how many blocks are behind them.
fn band(e: &Engine) -> (usize, u32) {
    let s = e.layout_snapshot.borrow();
    let s = s.as_ref().expect("a layout");
    assert_eq!(s.info.degradations, Vec::new());
    assert!(!s.info.is_full_layout, "{} pages", s.pages.len());
    (s.pages.len(), s.info.remaining_blocks)
}

#[test]
fn a_layout_that_stops_sooner_is_the_same_text() {
    /* The codes of the fields are laid out another way. */
    for codes in [false, true] {
        let mut sooner = 0;
        for height in (700..2300).step_by(200) {
            let mut doc = DocumentTree::from_text("Line");
            let line = doc.blocks[0].clone();
            (1..1500).for_each(|_| doc.blocks.push_back(line.clone()));
            let mut e = test_engine_with_doc(doc);
            apply(&mut e, Command::SetFieldCodeView { enabled: codes });
            apply(&mut e, Command::GoToPage { page: 5 });
            for scale in [0.9, 0.8, 0.7, 0.8, 0.9] {
                apply(&mut e, Command::SetZoom { scale });
                let (pages, behind) = band(&e);
                /* The window is as high as before. */
                let rect = || BridgeRect {
                    x: 0.0,
                    y: 0.0,
                    w: 800.0,
                    h: height as f32,
                };
                apply(&mut e, Command::SetViewport { rect: rect() });
                let (viewport, dirty) = (rect(), None);
                apply(&mut e, Command::RequestPaint { viewport, dirty });
                let now = band(&e);
                sooner += usize::from(now.0 == pages && now.1 > behind);
            }
        }
        assert!(sooner > 2, "{sooner}");
    }
}
