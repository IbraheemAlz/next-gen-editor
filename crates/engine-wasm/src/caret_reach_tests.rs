//! Issue #1451 — an edit that takes the caret behind the pages laid out so far
//! lays out down to it: the answer places it where a layout of the whole
//! document does, its page is among the painted ones, and what lies further down
//! stays as it is.

use super::*;
use crate::picture_command_tests::apply;
use crate::tests::test_engine_with_doc;
use bridge::{BridgeDropCap, DropCapKind, FindQuery, HeaderFooterArea, MarkupView, TocSwitches};

fn paragraph(text: String, style: Option<&str>) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text,
        style_id: style.map(str::to_owned),
        ..Default::default()
    })
}

/// "line 0" to "line n - 1", a paragraph each.
fn lines(n: usize) -> DocumentTree {
    let mut doc = DocumentTree::from_text("line 0");
    for i in 1..n {
        doc.blocks.push_back(paragraph(format!("line {i}"), None));
    }
    doc
}

/// Laid out as a document is that was just opened: a few pages.
fn from_the_top(e: &mut Engine) {
    e.lazy_layout = LazyLayoutState {
        viewport_h: 100.0,
        ..LazyLayoutState::default()
    };
    e.invalidate_layout_snapshot();
    let band = e.band_target();
    e.ensure_layout_snapshot(e.scale(), false, band)
        .expect("the first pages");
}

fn opened(doc: DocumentTree) -> Engine {
    let mut e = test_engine_with_doc(doc);
    from_the_top(&mut e);
    assert!(!laid(&e).1, "a document longer than its first pages");
    e
}

/// How many pages are laid out, and whether these are all.
fn laid(e: &Engine) -> (usize, bool) {
    let snap = e.layout_snapshot.borrow();
    let s = snap.as_ref().expect("a layout");
    (s.pages.len(), s.info.is_full_layout)
}

fn select(e: &mut Engine, anchor: BridgeLogicalPos, caret: BridgeLogicalPos) -> Event {
    let (start, end) = ordered(anchor, caret.clone());
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret })
}

fn caret_at(e: &mut Engine, block: u32, offset: u32) -> Event {
    let at = bpos_top(block, offset);
    select(e, at.clone(), at)
}

fn caret_block(e: &Engine) -> u32 {
    let caret = &e.selection.as_ref().expect("a caret").caret;
    bridge_to_engine_path(caret.path.clone()).top_block_index()
}

fn told(reply: &Event) -> (BridgeRect, bool) {
    match reply {
        Event::SelectionChanged {
            caret,
            reveal_caret,
            ..
        } => (*caret, *reveal_caret),
        other => panic!("{other:?}"),
    }
}

/// `reply` puts the caret where a layout of the whole document does, on one of
/// the painted pages: which one.
#[track_caller]
fn page_of_caret(e: &Engine, reply: &Event) -> usize {
    let (caret, _) = told(reply);
    let mut whole = test_engine_with_doc(e.undo.stored().clone());
    whole.selection = e.selection.clone();
    whole.active_story = e.active_story.clone();
    whole.stashed_body_selection = e.stashed_body_selection.clone();
    whole.review.view = e.review.view;
    whole.lay_out_to_end().expect("all pages");
    assert_eq!(caret, told(&whole.selection_changed()).0);
    let page = e.page_index_at_y(caret.y) as usize;
    let painted = e.last_paint_dims.page_tops.len();
    assert!(page < painted, "page {page} of {painted} painted ones");
    page
}

fn pasted() -> String {
    let lines: Vec<String> = (0..600).map(|i| format!("pasted {i}")).collect();
    lines.join("\n")
}

#[test]
fn a_long_paste_takes_the_pages_with_it() {
    let html: String = (0..600).map(|i| format!("<p>pasted {i}</p>")).collect();
    for paste in [
        Command::PastePlain { text: pasted() },
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ] {
        let mut e = opened(lines(900));
        caret_at(&mut e, 0, 6);
        let reply = apply(&mut e, paste);
        assert_eq!(caret_block(&e), 599);
        assert!(told(&reply).1, "the window follows the caret");
        let page = page_of_caret(&e, &reply);
        let (pages, all) = laid(&e);
        assert!(page > 10 && !all, "page {page}, {pages} laid out");
        assert!(pages <= page + 4, "page {page}, {pages} laid out");

        /* What is typed then is there too, and moves nothing. */
        let band = e.lazy_layout.min_target_y;
        let text = " typed".to_owned();
        let reply = apply(&mut e, Command::InsertText { at: None, text });
        assert_eq!(page_of_caret(&e, &reply), page);
        assert_eq!(e.lazy_layout.min_target_y, band);
    }
}

#[test]
fn page_breaks_in_a_row_take_the_pages_with_them() {
    let mut e = opened(lines(900));
    caret_at(&mut e, 3, 0);
    for nth in 1..10 {
        let reply = apply(&mut e, Command::InsertPageBreak { at: None });
        assert!(told(&reply).1);
        assert_eq!(page_of_caret(&e, &reply), nth);
    }
    assert!(!laid(&e).1);
}

#[test]
fn a_table_of_contents_takes_the_pages_with_it() {
    let mut doc = lines(2);
    for i in 0..500 {
        doc.blocks
            .push_back(paragraph(format!("Heading {i}"), Some("Heading1")));
    }
    let mut e = opened(doc);
    caret_at(&mut e, 0, 6);
    let switches = TocSwitches::default();
    let reply = apply(&mut e, Command::InsertToc { at: None, switches });
    assert!(caret_block(&e) >= 500, "{}", caret_block(&e));
    assert!(told(&reply).1);
    assert!(page_of_caret(&e, &reply) > 5);
}

/// Text let go far down a page ends some pages further on: there it is laid out,
/// and the window stays where the user let go.
#[test]
fn a_drop_takes_the_pages_with_it_and_leaves_the_window() {
    let mut e = opened(lines(900));
    select(&mut e, bpos_top(1, 0), bpos_top(100, 0));
    from_the_top(&mut e);
    let to = bpos_top(120, 0);
    let reply = apply(
        &mut e,
        Command::DropSelection {
            page: 0,
            at: BridgePoint { x: 0.0, y: 0.0 },
            copy: true,
            to: Some(to),
        },
    );
    assert_eq!(caret_block(&e), 219);
    assert!(!told(&reply).1);
    page_of_caret(&e, &reply);
    assert!(!laid(&e).1);
}

/// After a restart the history leads to places no page of which is laid out.
#[test]
fn undo_and_redo_go_where_the_step_was() {
    let mut e = opened(lines(3_000));
    caret_at(&mut e, 700, 0);
    let text = "typed ".to_owned();
    apply(&mut e, Command::InsertText { at: None, text });
    let words = bpos_top(700, "typed ".len() as u32);
    select(&mut e, words, bpos_top(702, 0));
    let delete = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    apply(&mut e, delete);

    let go = |e: &mut Engine, cmd: Command, offset: u32| {
        caret_at(e, 0, 0);
        from_the_top(e);
        let reply = apply(e, cmd.clone());
        let caret = e.selection.as_ref().expect("a selection").caret.clone();
        assert!((700..=702).contains(&caret_block(e)), "{cmd:?}: {caret:?}");
        assert_eq!(caret.offset, offset, "{cmd:?}");
        assert!(told(&reply).1, "{cmd:?}");
        assert!(page_of_caret(e, &reply) > 10, "{cmd:?}");
        assert!(!laid(e).1, "{cmd:?}");
    };
    go(&mut e, Command::Undo, 0);
    go(&mut e, Command::Undo, 0);
    go(&mut e, Command::Redo, 6);
    go(&mut e, Command::Redo, 6);
}

/// Text that is selected again from a laid-out page to one far behind it: the
/// window goes to where it begins, and nothing more is laid out.
#[test]
fn an_undo_of_a_long_deletion_shows_where_it_begins() {
    let mut e = opened(lines(3_000));
    let (begins, _) = told(&caret_at(&mut e, 60, 0));
    select(&mut e, bpos_top(60, 0), bpos_top(2_500, 0));
    let delete = Command::DeleteAtCaret {
        forward: true,
        by_word: false,
    };
    apply(&mut e, delete);
    caret_at(&mut e, 0, 0);
    from_the_top(&mut e);
    let depth = e.lazy_layout.min_target_y;
    let reply = apply(&mut e, Command::Undo);
    assert_eq!(caret_block(&e), 2_500);
    assert_eq!(told(&reply), (begins, true));
    assert!(e.selection_goes_on());
    assert_eq!(e.lazy_layout.min_target_y, depth);
}

/// The words in front of the caret get longer: its line is pages further down.
#[test]
fn replacing_takes_the_pages_with_it() {
    let mut e = opened(lines(900));
    caret_at(&mut e, 100, 6);
    from_the_top(&mut e);
    let before = laid(&e).0;
    let query = FindQuery {
        text: "line".to_owned(),
        ..Default::default()
    };
    let replacement = "many more words than there were ".repeat(12);
    let reply = apply(&mut e, Command::ReplaceAllMatches { query, replacement });
    assert_eq!(caret_block(&e), 100);
    assert!(told(&reply).1);
    let page = page_of_caret(&e, &reply);
    assert!(page > before, "page {page}, {before} pages before");
}

/// Formatting pushes the line one works at off the pages: it is found again, a
/// caret as well as the end of a selection, and the window stays.
#[test]
fn formatting_does_not_lose_the_caret() {
    for selected in [false, true] {
        let mut e = opened(lines(900));
        let from = if selected { 90 } else { 100 };
        select(&mut e, bpos_top(from, 0), bpos_top(100, 0));
        from_the_top(&mut e);
        let (before, _) = laid(&e);
        let range = BridgeLogicalRange {
            start: bpos_top(1, 0),
            end: bpos_top(99, 0),
        };
        let reply = apply(
            &mut e,
            Command::SetParagraphSpacing {
                range: Some(range),
                before_pt: Some(60.0),
                after_pt: None,
            },
        );
        assert!(!told(&reply).1);
        let page = page_of_caret(&e, &reply);
        assert!(page >= before, "page {page}, {before} pages before");
        assert!(!laid(&e).1);
    }
}

/// Ctrl+A goes nowhere, and what is done to all of the text then, or taken back,
/// goes nowhere either: no page more is laid out, and what an answer places is
/// the beginning of the selection.
#[test]
fn all_of_the_text_is_selected_without_its_last_page() {
    let mut e = opened(lines(3_000));
    let top = told(&caret_at(&mut e, 0, 0)).0.y;
    let (depth, pages) = (e.lazy_layout.min_target_y, laid(&e));
    let bold = Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Bold,
        underline_style: None,
    };
    let sort = Command::SortParagraphs {
        keys: vec![bridge::ParagraphSortKey {
            field: None,
            kind: bridge::TableSortKind::Text,
            descending: true,
        }],
        separator: bridge::TextSeparator::Tab,
        header: false,
    };
    let delete = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    for (cmd, all) in [
        (Command::SelectAll, true),
        (bold, true),
        (Command::Undo, true),
        (Command::Redo, true),
        (sort, true),
        (Command::Undo, true),
        (Command::SelectAll, true),
        (delete, false),
        (Command::Undo, true),
    ] {
        let reply = apply(&mut e, cmd.clone());
        assert_eq!(e.selection_goes_on(), all, "{cmd:?}");
        assert_eq!(told(&reply).0.y, top, "{cmd:?}");
        assert_eq!(e.lazy_layout.min_target_y, depth, "{cmd:?}");
        assert!(!all || laid(&e) == pages, "{cmd:?}");
    }

    /* Further pages show more of it, the last one its end. */
    let lines_shown = |e: &mut Engine| match e.selection_changed() {
        Event::SelectionChanged { rects, .. } => rects.len(),
        other => panic!("{other:?}"),
    };
    let few = lines_shown(&mut e);
    let target_y = 2.0 * depth;
    apply(&mut e, Command::ExpandLayout { target_y });
    assert!(e.selection_goes_on());
    assert!(lines_shown(&mut e) > few);
    apply(&mut e, Command::ExpandLayout { target_y: 1.0e6 });
    assert_eq!(lines_shown(&mut e), 3_000);
    assert!(!e.selection_goes_on());
}

/// Also where all of it was on the pages before: larger letters cost no page
/// that nobody goes to. The next key that takes the selection further does.
#[test]
fn all_of_the_text_grows_without_its_last_page() {
    let mut e = test_engine_with_doc(lines(90));
    let top = told(&caret_at(&mut e, 0, 0)).0.y;
    from_the_top(&mut e);
    assert!(laid(&e).1, "a document as long as its first pages");
    let depth = e.lazy_layout.min_target_y;
    apply(&mut e, Command::SelectAll);
    assert!(!e.selection_goes_on());
    let larger = Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            font_size: Some(48.0),
            ..Default::default()
        },
    };
    let reply = apply(&mut e, larger);
    let (caret, follows) = told(&reply);
    assert!(caret.y < 2.0 * top && !follows, "where it begins");
    assert!(e.selection_goes_on() && !laid(&e).1);
    assert_eq!(e.lazy_layout.min_target_y, depth);

    let back = Command::MoveCaret {
        direction: MoveDirection::Left,
        extend: true,
    };
    let reply = apply(&mut e, back);
    assert_eq!(caret_block(&e), 89);
    assert!(page_of_caret(&e, &reply) > 3);
}

/// A key costs no page more while its line is on one: near the top of a long
/// document, in a paragraph that stands on no line of its own, and below.
#[test]
fn a_key_on_the_pages_lays_out_no_further() {
    let mut e = opened(lines(3_000));
    caret_at(&mut e, 0, 0);
    let drop_cap = BridgeDropCap {
        kind: DropCapKind::Dropped,
        lines: 3,
        distance_pt: 0.0,
        font_family: None,
    };
    apply(
        &mut e,
        Command::SetDropCap {
            at: None,
            drop_cap,
            measured: None,
        },
    );
    let before = (e.lazy_layout.min_target_y, laid(&e));
    for (block, offset) in [(0, 0), (0, 1), (1, 2), (60, 3)] {
        caret_at(&mut e, block, offset);
        for text in ["a", "b", "c"] {
            let text = text.to_owned();
            apply(&mut e, Command::InsertText { at: None, text });
            assert_eq!((e.lazy_layout.min_target_y, laid(&e)), before, "{block}");
        }
    }
}

/// An endnote stands behind all of the text, and typing goes on there.
#[test]
fn a_new_endnote_is_gone_to() {
    let mut e = opened(lines(900));
    caret_at(&mut e, 1, 6);
    let reply = apply(&mut e, Command::InsertEndnote { at: None });
    assert!(e.story_active() && told(&reply).1);
    let page = page_of_caret(&e, &reply);
    assert_eq!((page + 1, true), laid(&e));
    let text = "typed".to_owned();
    let reply = apply(&mut e, Command::InsertText { at: None, text });
    assert_eq!(page_of_caret(&e, &reply), page);
}

/// A note that is longer than some pages goes on at the foot of the next ones,
/// below the text that is laid out there.
#[test]
fn a_long_paste_into_a_note_takes_the_pages_with_it() {
    let mut e = opened(lines(3_000));
    caret_at(&mut e, 1, 6);
    apply(&mut e, Command::InsertFootnote { at: None });
    let reply = apply(&mut e, Command::PastePlain { text: pasted() });
    assert_eq!(caret_block(&e), 599);
    assert!(told(&reply).1);
    assert!(page_of_caret(&e, &reply) > 5);
}

/// A restart leaves the caret where it was, on whichever page that is.
#[test]
fn a_header_far_down_is_laid_out_again() {
    let mut e = opened(lines(900));
    apply(&mut e, Command::GoToPage { page: 15 });
    let area = HeaderFooterArea::Header;
    let slot = None;
    let page = 14;
    apply(&mut e, Command::EnterHeaderFooter { page, area, slot });
    let text = "a header".to_owned();
    apply(&mut e, Command::InsertText { at: None, text });
    from_the_top(&mut e);
    let reply = e.selection_changed();
    assert_eq!(page_of_caret(&e, &reply), 14);
}

/// In a view that hides deletions the page has fewer paragraphs than the
/// document, and the caret is counted in those of the page.
#[test]
fn a_view_counts_the_paragraphs_it_shows() {
    let mut doc = lines(900);
    doc = doc.tracked_delete_range(
        to_engine_pos(bpos_top(2, 0)),
        to_engine_pos(bpos_top(300, 0)),
        "A".to_owned(),
        "2026-01-01T00:00:00Z".to_owned(),
    );
    let mut e = opened(doc);
    let view = MarkupView::NoMarkup;
    apply(&mut e, Command::SetMarkupView { view });
    from_the_top(&mut e);

    /* On a page, whatever its number among the stored paragraphs says. */
    let before = laid(&e);
    let shown = caret_at(&mut e, 310, 0);
    assert!(told(&shown).1);
    assert!(page_of_caret(&e, &shown) < before.0);
    let text = "typed".to_owned();
    let reply = apply(&mut e, Command::InsertText { at: None, text });
    assert!(told(&reply).1, "the window follows the caret");

    let reply = apply(&mut e, Command::PastePlain { text: pasted() });
    assert!(told(&reply).1);
    assert!(page_of_caret(&e, &reply) > before.0);
    assert!(!laid(&e).1);
}
