//! Issue #865 — page borders and line numbers from the command to the page:
//! which pages show them, what the menus read back, one undo step per
//! change, a save that keeps them, and the answer of review mode.

use super::*;
use bridge::{
    BorderColor, BridgeBorderStyle, LineNumberRestart, LineNumberingPatch, PageBorderPages,
    PageBorderSides, PageBordersPatch,
};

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
    let evt = block_on(e.apply(cmd.clone()));
    assert!(!matches!(evt, Event::Error { .. }), "{cmd:?}: {evt:?}");
    evt
}

const TEXT: &str = "The quick brown fox jumps over the lazy dog.";

/// Two sections of two pages; block `i` opens page `i`, sections break
/// before block 2.
fn engine() -> Engine {
    let mut e = page_decor_tests::decor_engine(&format_docx::test_fixtures::line_numbers_docx());
    let mut doc = DocumentTree::from_text(TEXT);
    let first = doc.blocks[0].clone();
    for i in 1..4 {
        let mut next = first.clone();
        let p = next.as_paragraph_mut().expect("a paragraph");
        for props in [&mut p.direct_overrides, &mut p.props] {
            props.page_break_before = Some(i != 2);
        }
        doc.blocks.push_back(next);
    }
    doc.blocks[1]
        .as_paragraph_mut()
        .expect("a paragraph")
        .section_end = Some(Box::default());
    e.undo = UndoStack::new(doc, 100);
    caret(&mut e, 0);
    e
}

fn caret(e: &mut Engine, block: u32) {
    e.selection = Some(SelectionState {
        anchor: bpos_top(block, 0),
        caret: bpos_top(block, 0),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

fn pages_of(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

const BOX: PageBorderSides = PageBorderSides {
    top: true,
    left: true,
    bottom: true,
    right: true,
};

fn borders(at: u32, borders: PageBordersPatch, pages: PageBorderPages) -> Command {
    Command::SetPageBorders {
        at: Some(bpos_top(at, 0)),
        borders,
        pages,
    }
}

fn a_box() -> PageBordersPatch {
    PageBordersPatch {
        sides: Some(BOX),
        ..Default::default()
    }
}

/// The caret's section as the menus read it, and whether its paragraph is
/// left out of the numbering.
fn shown(e: &mut Engine) -> (BridgeSectionGeometry, bool) {
    match e.selection_changed() {
        Event::SelectionChanged {
            section_geometry: Some(g),
            line_numbers_suppressed,
            ..
        } => (g, line_numbers_suppressed),
        other => panic!("no section geometry in {other:?}"),
    }
}

#[test]
fn each_choice_of_pages_frames_those_pages_and_reads_back() {
    use PageBorderPages as Pages;
    for (pages, framed) in [
        (Pages::WholeDocument, [true; 4]),
        (Pages::FirstPage, [true, false, false, false]),
        (Pages::AllExceptFirstPage, [false, true, true, true]),
        (Pages::ThisSection, [false, false, true, true]),
    ] {
        let mut e = engine();
        caret(&mut e, 2);
        let depth = e.undo.depth();
        apply(&mut e, borders(2, a_box(), pages));
        assert_eq!(e.undo.depth(), depth + 1, "{pages:?}: one step");
        let laid = pages_of(&e);
        let got: Vec<bool> = laid.iter().map(|p| p.decor.borders.is_some()).collect();
        assert_eq!(got, framed, "{pages:?}");
        for page in &laid {
            if let Some(b) = &page.decor.borders {
                /* Word's distance: 24 pt from the page's edge to the outer
                side of the line. The box is the line's centre. */
                let stroke = b.edges.top.as_ref().expect("a line");
                let at = 24.0 + f32::from(stroke.size_eighth_pt) / 16.0;
                assert_eq!((b.origin.x, b.origin.y), (at, at));
                assert!((b.size.width - (page.size.width - 2.0 * at)).abs() < 0.01);
            }
        }
        /* The menu says so from either section (it shows what a change
        starts from), except where the sections disagree. */
        for block in [0, 2] {
            caret(&mut e, block);
            let (g, _) = shown(&mut e);
            assert_eq!(g.page_border_pages, pages);
            let here = pages != Pages::ThisSection || block == 2;
            assert_eq!(g.page_borders.is_some(), here, "{pages:?} in {block}");
        }
        apply(&mut e, Command::Undo);
        assert!(pages_of(&e).iter().all(|p| p.decor.borders.is_none()));
    }
}

#[test]
fn a_line_is_chosen_piece_by_piece_and_removed() {
    let mut e = engine();
    let whole = PageBorderPages::WholeDocument;
    apply(
        &mut e,
        borders(
            0,
            PageBordersPatch {
                size_eighth_pt: Some(24),
                ..Default::default()
            },
            whole,
        ),
    );
    apply(
        &mut e,
        borders(
            0,
            PageBordersPatch {
                style: Some(BridgeBorderStyle::Double),
                color: Some(BorderColor::Rgb(Color {
                    r: 192,
                    g: 0,
                    b: 0,
                    a: 255,
                })),
                ..Default::default()
            },
            whole,
        ),
    );
    apply(
        &mut e,
        borders(
            0,
            PageBordersPatch {
                sides: Some(PageBorderSides { left: false, ..BOX }),
                ..Default::default()
            },
            whole,
        ),
    );
    let b = shown(&mut e).0.page_borders.expect("borders");
    assert!(b.left.is_none(), "the left line is off");
    let top = b.top.expect("a top line");
    assert!(matches!(top.style, BridgeBorderStyle::Double));
    assert_eq!(top.size_eighth_pt, 24);
    assert_eq!(top.color.map(|c| (c.r, c.g, c.b)), Some((192, 0, 0)));
    let framed = pages_of(&e)[3].decor.borders.clone().expect("page 4");
    assert!(framed.edges.left.is_none() && framed.edges.right.is_some());
    apply(
        &mut e,
        borders(
            0,
            PageBordersPatch {
                color: Some(BorderColor::Automatic),
                ..Default::default()
            },
            whole,
        ),
    );
    let top = shown(&mut e).0.page_borders.and_then(|b| b.top);
    assert!(top.expect("a top line").color.is_none());

    /* Off: every side, or a line style that draws nothing. */
    for off in [
        PageBordersPatch {
            sides: Some(PageBorderSides::default()),
            ..Default::default()
        },
        PageBordersPatch {
            style: Some(BridgeBorderStyle::None),
            ..Default::default()
        },
    ] {
        apply(&mut e, borders(0, off, whole));
        assert!(shown(&mut e).0.page_borders.is_none());
        apply(&mut e, Command::Undo);
        assert!(shown(&mut e).0.page_borders.is_some());
    }
}

fn number(at: u32, numbering: Option<LineNumberingPatch>) -> Command {
    Command::SetLineNumbering {
        at: Some(bpos_top(at, 0)),
        numbering,
    }
}

fn restart(restart: LineNumberRestart) -> Option<LineNumberingPatch> {
    Some(LineNumberingPatch {
        restart: Some(restart),
        ..Default::default()
    })
}

/// The numbers of every page.
fn numbers(e: &Engine) -> Vec<Vec<String>> {
    pages_of(e)
        .iter()
        .map(|p| {
            p.decor
                .line_numbers
                .iter()
                .map(|n| n.text.clone())
                .collect()
        })
        .collect()
}

#[test]
fn the_lines_of_the_carets_section_are_numbered_the_way_that_was_chosen() {
    use LineNumberRestart as Restart;
    let mut e = engine();
    /* One line to the page; the first section alone. */
    apply(&mut e, number(0, restart(Restart::Continuous)));
    assert_eq!(numbers(&e), [vec!["1"], vec!["2"], vec![], vec![]]);
    assert!(shown(&mut e).0.line_numbering.is_some());
    caret(&mut e, 2);
    assert!(
        shown(&mut e).0.line_numbering.is_none(),
        "section 2 has none"
    );
    apply(&mut e, number(2, restart(Restart::Continuous)));
    assert_eq!(numbers(&e), [["1"], ["2"], ["3"], ["4"]]);
    apply(&mut e, number(2, restart(Restart::EachSection)));
    assert_eq!(numbers(&e), [["1"], ["2"], ["1"], ["2"]]);
    apply(&mut e, number(2, restart(Restart::EachPage)));
    assert_eq!(numbers(&e), [["1"], ["2"], ["1"], ["1"]]);

    /* The dialog: start at 5, half an inch from the text. */
    let options = LineNumberingPatch {
        restart: Some(Restart::EachSection),
        count_by: Some(1),
        start_at: Some(5),
        distance_pt: Some(36.0),
    };
    apply(&mut e, number(2, Some(options)));
    assert_eq!(numbers(&e), [["1"], ["2"], ["5"], ["6"]]);
    let page = &pages_of(&e)[2];
    let n = &page.decor.line_numbers[0];
    assert!((n.line.origin.x + n.line.width - (page.margins.left - 36.0)).abs() < 0.01);
    let read = shown(&mut e).0.line_numbering.expect("numbered");
    assert_eq!(
        (read.restart, read.count_by, read.start_at, read.distance_pt),
        (Restart::EachSection, 1, 5, Some(36.0))
    );

    /* Each was one step. */
    for want in [
        [["1"], ["2"], ["1"], ["1"]],
        [["1"], ["2"], ["1"], ["2"]],
        [["1"], ["2"], ["3"], ["4"]],
    ] {
        apply(&mut e, Command::Undo);
        assert_eq!(numbers(&e), want);
    }
    apply(&mut e, number(0, None));
    assert_eq!(numbers(&e), [vec![], vec![], vec!["1"], vec!["2"]]);
}

/// A right-to-left section carries the numbers in the right margin, whoever
/// set them (#487's rule for a file).
#[test]
fn the_numbers_of_a_right_to_left_section_stand_on_the_right() {
    let mut e = engine();
    apply(
        &mut e,
        Command::SetSectionDirection {
            at: Some(bpos_top(0, 0)),
            direction: Direction::Rtl,
        },
    );
    apply(&mut e, number(0, restart(LineNumberRestart::EachPage)));
    let page = &pages_of(&e)[0];
    let n = &page.decor.line_numbers[0];
    let text_right = page.size.width - page.margins.right;
    assert!(
        n.line.origin.x > text_right,
        "{} <= {text_right}",
        n.line.origin.x
    );
}

fn suppress(from: u32, to: u32, suppress: bool) -> Command {
    Command::SuppressLineNumbers {
        range: Some(BridgeLogicalRange {
            start: bpos_top(from, 0),
            end: bpos_top(to, 1),
        }),
        suppress,
    }
}

#[test]
fn a_suppressed_paragraph_is_not_counted_and_the_menu_shows_it() {
    let mut e = engine();
    apply(&mut e, number(0, restart(LineNumberRestart::Continuous)));
    apply(&mut e, number(2, restart(LineNumberRestart::Continuous)));
    let depth = e.undo.depth();
    apply(&mut e, suppress(1, 2, true));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(numbers(&e), [vec!["1"], vec![], vec![], vec!["2"]]);
    assert!(!shown(&mut e).1, "the caret is in paragraph 1");
    caret(&mut e, 1);
    assert!(shown(&mut e).1);
    apply(&mut e, suppress(1, 1, false));
    assert_eq!(numbers(&e), [vec!["1"], vec!["2"], vec![], vec!["3"]]);
    assert!(!shown(&mut e).1);
}

/// A new document has a stock section, which is written in its shortest form
/// — and used to lose what these commands put on it.
#[test]
fn a_saved_document_keeps_what_the_commands_put_on_its_section() {
    let mut e = engine();
    e.undo = UndoStack::new(DocumentTree::from_text(TEXT), 100);
    caret(&mut e, 0);
    apply(&mut e, borders(0, a_box(), PageBorderPages::FirstPage));
    apply(&mut e, number(0, restart(LineNumberRestart::Continuous)));
    apply(&mut e, suppress(0, 0, true));
    let want = e.undo.current().body_section.clone();
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("not saved");
    };
    let back = format_docx::read_docx(&bytes).expect("reopen").document;
    assert_eq!(back.body_section.page_borders, want.page_borders);
    assert_eq!(back.body_section.line_numbering, want.line_numbering);
    let p = back.blocks[0].as_paragraph().expect("a paragraph");
    assert!(engine::page_decor::paragraph_suppresses_line_numbers(
        &p.props
    ));
}

/// Review mode records the section (`<w:sectPrChange>`, issue #967) and the
/// paragraph alike.
#[test]
fn review_mode_records_the_section_and_the_paragraph() {
    let mut e = engine();
    apply(&mut e, borders(0, a_box(), PageBorderPages::WholeDocument));
    e.tracking_changes = true;
    let before = (e.undo.depth(), e.mutation_seq);
    /* What changes nothing has nothing to record. */
    apply(&mut e, borders(0, a_box(), PageBorderPages::WholeDocument));
    apply(&mut e, number(0, None));
    assert_eq!((e.undo.depth(), e.mutation_seq), before);

    apply(&mut e, suppress(0, 0, true));
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("a paragraph");
    assert!(
        p.direct_overrides.change.is_some(),
        "recorded as <w:pPrChange>"
    );
    let as_it_was = |e: &Engine| {
        let sections = e.undo.current().effective_sections();
        sections
            .into_iter()
            .map(|s| (s.page_borders, s.line_numbering))
            .collect::<Vec<_>>()
    };
    let was = as_it_was(&e);
    let thick = PageBordersPatch {
        size_eighth_pt: Some(48),
        ..Default::default()
    };
    apply(&mut e, borders(0, thick, PageBorderPages::WholeDocument));
    apply(&mut e, number(2, restart(LineNumberRestart::Continuous)));
    let changed = e.undo.current().revision_entries().len();
    assert_eq!(changed, 3, "the paragraph and both sections");
    assert_ne!(as_it_was(&e), was);
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(as_it_was(&e), was);
    let p = e.undo.current().blocks[0]
        .as_paragraph()
        .expect("a paragraph");
    assert!(!engine::page_decor::paragraph_suppresses_line_numbers(
        &p.props
    ));
}
