//! Issue #1475 — the number of pages the document has does not change with the
//! zoom, though a zoom lays out anew only what is in view.

use super::story_tab_tests::apply;
use super::*;

/// One line to a paragraph, in a window of 100 pt.
fn lines(n: usize) -> Engine {
    let mut doc = seeded_document("line 1 of the text");
    for i in 2..=n {
        let next = seeded_document(&format!("line {i} of the text"));
        doc.blocks.push_back(next.blocks[0].clone());
    }
    let mut e = crate::tests::test_engine_with_doc(doc);
    e.lazy_layout.viewport_h = 100.0;
    e
}

/// `(pages laid out, pages of the document)`, as the shell is told.
fn painted(e: &mut Engine) -> (u32, Option<u32>) {
    let viewport = BridgeRect {
        x: 0.0,
        y: 0.0,
        w: 600.0,
        h: 1.0,
    };
    let paint = Command::RequestPaint {
        viewport,
        dirty: None,
    };
    let told = |evt: Event| match evt {
        Event::Painted {
            page_count,
            total_pages,
            is_full_layout,
            ..
        } => {
            assert!(!is_full_layout || total_pages == Some(page_count));
            (page_count, total_pages)
        }
        other => panic!("{other:?}"),
    };
    let real = told(apply(e, paint));
    /* The answer that paints nothing says the same. */
    let again = apply(e, Command::SetViewport { rect: viewport });
    assert_eq!(told(again), real);
    real
}

fn go(e: &mut Engine, direction: MoveDirection) {
    let evt = apply(
        e,
        Command::MoveCaret {
            direction,
            extend: false,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// The next layout is of what is in view only.
fn in_view_only(e: &mut Engine) {
    e.lazy_layout.min_target_y = INITIAL_COLD_OPEN_BUDGET_PT;
}

#[test]
fn a_zoom_leaves_the_number_of_pages() {
    let mut e = lines(900);
    let (first, total) = painted(&mut e);
    assert_eq!(total, None, "nobody has been at the end");
    go(&mut e, MoveDirection::DocEnd);
    let (all, total) = painted(&mut e);
    assert!(all > first + 5, "{first} of {all}");
    assert_eq!(total, Some(all));
    /* The caret goes along: an answer lays out down to it (#1451). */
    go(&mut e, MoveDirection::DocHome);
    for scale in [1.5, 0.5, 2.0, 1.0] {
        in_view_only(&mut e);
        apply(&mut e, Command::SetZoom { scale });
        let (laid, total) = painted(&mut e);
        assert!(laid < all, "a zoom lays out what is in view: {laid}");
        assert_eq!(total, Some(all), "at {scale}");
    }
}

#[test]
fn another_text_has_to_be_laid_out_to_its_end_again() {
    let mut e = lines(900);
    go(&mut e, MoveDirection::DocEnd);
    let (all, _) = painted(&mut e);
    go(&mut e, MoveDirection::DocHome);
    in_view_only(&mut e);
    apply(&mut e, Command::InsertPageBreak { at: None });
    assert_eq!(painted(&mut e).1, None);
    go(&mut e, MoveDirection::DocEnd);
    assert_eq!(painted(&mut e), (all + 1, Some(all + 1)));
    in_view_only(&mut e);
    apply(&mut e, Command::SetZoom { scale: 1.5 });
    assert_eq!(painted(&mut e).1, Some(all + 1));

    /* Other fonts put the lines elsewhere. */
    in_view_only(&mut e);
    e.invalidate_layout_snapshot();
    assert_eq!(painted(&mut e).1, None);
}
