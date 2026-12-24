//! Issue #850 — `Command::GoToPage` through the dispatcher: the caret lands
//! at the start of the page asked for, laid out or not, and a page the
//! document does not have is refused with nothing changed.

use super::*;
use crate::tests::test_engine_with_doc;
use bridge::HeaderFooterArea;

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

fn go(e: &mut Engine, page: u32) -> Event {
    apply(e, Command::GoToPage { page })
}

fn paragraph(text: String) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text,
        ..Default::default()
    })
}

/// `n` one-line paragraphs, "Line 1" to "Line n".
fn lines_doc(n: usize) -> DocumentTree {
    let mut d = DocumentTree::from_text("Line 1");
    for i in 2..=n {
        d.blocks.push_back(paragraph(format!("Line {i}")));
    }
    d
}

/// The cold band the shell starts with: a short viewport, the initial
/// budget. The document must be culled for the test to mean anything.
fn culled(e: &mut Engine) {
    e.lazy_layout = LazyLayoutState {
        viewport_y: 0.0,
        viewport_h: 100.0,
        min_target_y: INITIAL_COLD_OPEN_BUDGET_PT,
        page_run: None,
    };
    e.invalidate_layout_snapshot();
    e.ensure_layout_snapshot(
        e.scale(),
        false,
        Some(INITIAL_COLD_OPEN_BUDGET_PT * e.scale()),
    )
    .expect("cold band");
    assert!(!laid(e).1, "the band must stop short of the document's end");
}

/// `(pages laid, the whole document is laid)`.
fn laid(e: &Engine) -> (usize, bool) {
    let snap = e.layout_snapshot.borrow();
    let s = snap.as_ref().expect("a layout");
    (s.pages.len(), s.info.is_full_layout)
}

fn page_count(e: &Engine) -> u32 {
    e.ensure_layout_snapshot(e.scale(), false, None)
        .expect("full layout");
    laid(e).0 as u32
}

fn caret(e: &Engine) -> BridgeLogicalPos {
    let sel = e.selection.as_ref().expect("a selection");
    assert_eq!(sel.anchor, sel.caret, "the caret is collapsed");
    sel.caret.clone()
}

/// The 1-based page the reply's caret rectangle is drawn on, and how far
/// below that page's top edge it is (device px).
fn drawn_on(e: &Engine, reply: &Event) -> (u32, f32) {
    let Event::SelectionChanged { caret, .. } = reply else {
        panic!("GoToPage answers SelectionChanged, got {reply:?}");
    };
    let gap = render::scene::PAGE_GAP_PT * e.scale();
    let snap = e.layout_snapshot.borrow();
    let mut top = 0.0;
    for (i, p) in snap.as_ref().expect("a layout").pages.iter().enumerate() {
        if caret.y < top + p.size.height + gap {
            return (i as u32 + 1, caret.y - top);
        }
        top += p.size.height + gap;
    }
    panic!("the caret ({}) is below the last laid page", caret.y);
}

fn text_at(e: &Engine, pos: &BridgeLogicalPos) -> String {
    e.undo
        .current()
        .paragraph_at_path(&bridge_to_engine_path(pos.path.clone()))
        .expect("the caret's paragraph")
        .text
        .clone()
}

/// Page 40 of a document whose cold band holds a few pages: the page is laid
/// by the command itself (one round trip), the caret is the first line on
/// it, and the reply's caret rectangle is already the exact one.
#[test]
fn a_page_far_past_the_band_is_laid_and_reached() {
    let mut e = test_engine_with_doc(lines_doc(3000));
    culled(&mut e);
    assert!(laid(&e).0 < 40, "page 40 is not laid yet: {:?}", laid(&e));

    let reply = go(&mut e, 40);
    let (page, below_top) = drawn_on(&e, &reply);
    assert_eq!(page, 40);
    let margin = 72.0 * e.scale();
    assert!(
        below_top < margin + 40.0 * e.scale(),
        "the first line under the top margin, not {below_top}"
    );
    assert!(laid(&e).0 >= 40);
    let at = caret(&e);
    assert_eq!(at.offset, 0);
    /* One line up is the previous page's last line. */
    let up = apply(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::Up,
            extend: false,
        },
    );
    assert_eq!(drawn_on(&e, &up).0, 39);

    /* And back to the first page. */
    let reply = go(&mut e, 1);
    assert_eq!(drawn_on(&e, &reply).0, 1);
    assert_eq!(caret(&e), bpos_top(0, 0));
    assert!(!e.undo.can_undo(), "moving about is no edit");
}

/// A page that opens in the middle of a paragraph starts at the line that
/// opens it: the position is the wrap point, and the caret is drawn at the
/// top of the page asked for, not at the end of the one before.
#[test]
fn a_page_that_opens_mid_paragraph_starts_at_its_first_line() {
    let words = "sphinx of black quartz judge my vow ".repeat(400);
    let mut e = test_engine_with_doc(DocumentTree::from_text(words.trim_end()));
    assert!(page_count(&e) >= 3);
    let reply = go(&mut e, 2);
    let at = caret(&e);
    assert_eq!(at.path, BridgeBlockPath::top(0));
    assert!(at.offset > 0);
    assert_eq!(drawn_on(&e, &reply).0, 2);
    /* It is a line start: Home stays put. */
    let home = apply(
        &mut e,
        Command::MoveCaret {
            direction: MoveDirection::LineHome,
            extend: false,
        },
    );
    assert_eq!(caret(&e), at);
    assert_eq!(drawn_on(&e, &home).0, 2);
}

/// The header rows a table repeats at the top of a page are the rows of its
/// FIRST page: the caret goes to the first row that is new on this page.
#[test]
fn repeated_table_header_rows_are_passed_over() {
    let doc = DocumentTree::from_text("before").insert_table(
        engine::BlockPath {
            steps: vec![engine::PathStep::Block(1)],
        },
        120,
        2,
    );
    let mut doc = doc;
    let table_at = doc
        .blocks
        .iter()
        .position(|b| matches!(b, engine::Block::Table(_)))
        .expect("the table");
    let engine::Block::Table(t) = &mut doc.blocks[table_at] else {
        unreachable!("found above");
    };
    t.rows[0].props.header = true;
    for (r, row) in t.rows.iter_mut().enumerate() {
        for (c, cell) in row.cells.iter_mut().enumerate() {
            let engine::Block::Paragraph(p) = &mut cell.blocks[0] else {
                panic!("a cell holds a paragraph");
            };
            p.text = format!("r{r}c{c}");
        }
    }
    let mut e = test_engine_with_doc(doc);
    assert!(page_count(&e) >= 3);
    let reply = go(&mut e, 2);
    assert_eq!(drawn_on(&e, &reply).0, 2, "on the page asked for");
    let text = text_at(&e, &caret(&e));
    assert_ne!(text, "r0c0", "not the repeated header row");
    assert!(text.ends_with("c0"), "the row's first cell: {text}");
}

/// The blank page an odd-page section break leaves holds no text: the caret
/// goes to the first line after it.
#[test]
fn a_blank_page_gives_the_next_line() {
    let mut e = test_engine_with_doc(DocumentTree::from_text("hello world"));
    e.do_insert_section_break(Some(bpos_top(0, 5)), bridge::SectionBreakKind::OddPage);
    assert_eq!(page_count(&e), 3, "content, blank filler, section start");
    let reply = go(&mut e, 2);
    assert_eq!(drawn_on(&e, &reply).0, 3);
    assert_eq!(text_at(&e, &caret(&e)), " world");
}

/// Page 0 and a page past the end are refused, typed, with the real page
/// count; nothing moves, an open header stays open.
#[test]
fn a_page_the_document_does_not_have_is_refused_and_changes_nothing() {
    let mut e = test_engine_with_doc(lines_doc(400));
    let pages = page_count(&e);
    culled(&mut e);
    apply(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(2, 1),
                end: bpos_top(3, 4),
            },
            caret: bpos_top(3, 4),
        },
    );
    let before = e.selection.clone();
    let seq = e.mutation_seq;
    for page in [0, pages + 1, 40_000, u32::MAX] {
        let Event::Error { kind, message, .. } = go(&mut e, page) else {
            panic!("page {page} must be refused");
        };
        assert_eq!(kind, Some(bridge::ErrorKind::OutOfRange), "{message}");
        if page > 0 {
            assert!(
                message.contains(&format!("the document has {pages} pages")),
                "{message}"
            );
        }
        assert!(e.selection == before, "page {page} moved the selection");
    }
    assert_eq!(e.mutation_seq, seq);
    assert!(
        laid(&e).1,
        "the count is a fact: the whole document is laid"
    );

    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert!(e.story_active());
    let story = e.active_story.clone();
    assert!(matches!(go(&mut e, pages + 1), Event::Error { .. }));
    assert!(
        e.active_story == story,
        "a refused jump leaves the header open"
    );
}

/// From inside a header the jump goes to the body, as a click there does.
#[test]
fn from_inside_a_header_it_goes_to_the_body() {
    let mut e = test_engine_with_doc(lines_doc(400));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    let reply = go(&mut e, 3);
    let Event::SelectionChanged {
        editing_story,
        reveal_caret,
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    assert!(editing_story.is_none());
    assert!(reveal_caret, "the shell scrolls to it");
    assert!(!e.story_active());
    assert_eq!(drawn_on(&e, &reply).0, 3);
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "X".into(),
        },
    );
    assert!(text_at(&e, &caret(&e)).starts_with("XLine "));
}

/// Issue #728 — a composition still open in a header (the click into the
/// page box ends it, but its `compositionend` arrives later) is committed
/// there before the caret leaves, and the trailing end changes nothing.
#[test]
fn an_open_composition_commits_in_its_own_story_first() {
    let mut e = test_engine_with_doc(lines_doc(400));
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    let at = caret(&e);
    apply(&mut e, Command::BeginComposition { at: Some(at) });
    apply(
        &mut e,
        Command::UpdateComposition {
            text: "ab".into(),
            target_range: None,
        },
    );
    let reply = go(&mut e, 2);
    assert_eq!(drawn_on(&e, &reply).0, 2);
    let body = caret(&e);
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(caret(&e), body, "the trailing end is already done");
    let headers: Vec<String> = e
        .undo
        .current()
        .headers
        .values()
        .flat_map(|blocks| blocks.iter().filter_map(|b| b.as_paragraph()))
        .map(|p| p.text.clone())
        .collect();
    assert_eq!(headers, ["ab"]);
    assert!(!e.undo.current().to_plain_text().contains("ab"));
}
