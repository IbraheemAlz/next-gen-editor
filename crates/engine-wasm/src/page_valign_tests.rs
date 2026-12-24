//! Issue #1080 — the vertical alignment of a section from Page Setup to the
//! page: where the text stands, that a click finds it there, that typing
//! keeps it there, and that a document laid out as far as one has scrolled
//! has it where the whole layout has.

use super::*;
use PageVerticalAlignment::{Bottom, Center, Justified, Top};
use bridge::{PageSetupScope, PageVerticalAlignment, SectionBreakKind, SectionPart};

fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn align(apply_to: PageSetupScope, v: PageVerticalAlignment) -> Command {
    Command::SetPageSetup {
        at: None,
        apply_to,
        paper: None,
        orientation: None,
        direction: None,
        margins: None,
        mirror_margins: None,
        vertical_alignment: Some(v),
    }
}

/// `count` paragraphs of one line.
fn lines(count: usize) -> Engine {
    let line = |i: usize| {
        let doc = DocumentTree::from_text(&format!("line {i}"));
        doc.blocks[0].clone()
    };
    let doc = DocumentTree::from_blocks((0..count).map(line));
    let mut e = tests::test_engine_with_doc(doc);
    caret(&mut e, 0, 0);
    e
}

fn caret(e: &mut Engine, block: u32, offset: u32) -> BridgeRect {
    let at = bpos_top(block, offset);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let evt = run(e, Command::SetSelection { range, caret: at });
    let Event::SelectionChanged { caret, .. } = evt else {
        panic!("{evt:?}");
    };
    caret
}

/// The whole layout, in the pixels of a caret's rectangle.
fn pages(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(e.scale(), false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

/// Above, below and between the lines of a page: the room from the top
/// margin to the first line and from the last one to the bottom margin.
fn room(page: &PageBox) -> (f32, f32) {
    let foot = |b: &LayoutBlock| b.origin().y + b.size().height;
    let first = page.blocks.first().map_or(0.0, |b| b.origin().y);
    let last = page.blocks.iter().map(foot).fold(0.0, f32::max);
    let height = page.size.height - page.margins.top - page.margins.bottom;
    (first, height - last)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

fn read_back(e: &mut Engine) -> (PageVerticalAlignment, Vec<SectionPart>) {
    let Event::SelectionChanged {
        section_geometry: Some(g),
        ..
    } = e.selection_changed()
    else {
        panic!("no section geometry");
    };
    (g.vertical_alignment, g.mixed)
}

/// A cover page: the text stands in the middle, a click there finds it, and
/// each line typed moves it up by half its height.
#[test]
fn a_centred_page_is_edited_where_it_stands() {
    let mut e = lines(1);
    let top = caret(&mut e, 0, 0);
    let depth = e.undo.depth();
    run(&mut e, align(PageSetupScope::Selection, Center));
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(read_back(&mut e).0, Center);
    let (above, below) = room(&pages(&e)[0]);
    assert!(above > 200.0 && near(above, below), "{above} {below}");
    let middle = caret(&mut e, 0, 0);
    assert!(near(middle.y - top.y, above), "the caret goes along");

    let at = bridge::Point {
        x: middle.x + 1.0,
        y: middle.y + middle.h / 2.0,
    };
    let evt = run(&mut e, Command::HitTest { at });
    let Event::HitResult { pos, .. } = evt else {
        panic!("{evt:?}");
    };
    assert_eq!(pos, bpos_top(0, 0));

    let end = caret(&mut e, 0, 6);
    run(&mut e, Command::SplitParagraph { at: None });
    let page = &pages(&e)[0];
    let (above, below) = room(page);
    assert!(near(above, below), "still in the middle");
    let second = page.blocks[1].origin().y - page.blocks[0].origin().y;
    let first = caret(&mut e, 0, 6);
    assert!(near(end.y - first.y, second / 2.0), "half a line up");
    run(&mut e, Command::Undo);
    assert_eq!(caret(&mut e, 0, 6), end);
    run(&mut e, Command::Undo);
    assert_eq!(caret(&mut e, 0, 0), top);
}

/// The same value again is no change, and the sections a selection touches
/// are read back as one or as different.
#[test]
fn page_setup_reads_it_back() {
    let mut e = lines(2);
    let kind = SectionBreakKind::NextPage;
    let at = Some(bpos_top(1, 0));
    run(&mut e, Command::InsertSectionBreak { at, kind });
    caret(&mut e, 0, 0);
    run(&mut e, align(PageSetupScope::Selection, Bottom));
    let depth = e.undo.depth();
    run(&mut e, align(PageSetupScope::Selection, Bottom));
    assert_eq!(e.undo.depth(), depth, "no change, no undo step");
    assert_eq!(read_back(&mut e), (Bottom, vec![]));
    run(&mut e, Command::SelectAll);
    let (_, mixed) = read_back(&mut e);
    assert_eq!(mixed, [SectionPart::VerticalAlignment]);
    run(&mut e, align(PageSetupScope::WholeDocument, Justified));
    assert_eq!(read_back(&mut e), (Justified, vec![]));
    run(&mut e, align(PageSetupScope::WholeDocument, Top));
    assert_eq!(read_back(&mut e), (Top, vec![]));
}

/// Justified: the full page reaches from margin to margin, the last one
/// starts at the top.
#[test]
fn a_justified_page_reaches_both_margins() {
    let mut e = lines(200);
    let top = pages(&e);
    assert!(top.len() > 2 && room(&top[0]).1 > 0.5, "room to spread");
    run(&mut e, align(PageSetupScope::Selection, Justified));
    let spread = pages(&e);
    assert_eq!(spread.len(), top.len());
    let (last, full) = spread.split_last().expect("pages");
    for page in full {
        let (above, below) = room(page);
        assert!(near(above, 0.0) && near(below, 0.0), "{above} {below}");
    }
    assert_eq!(room(last), room(&top[top.len() - 1]));
}

/// A document laid out as far as one has scrolled ends on a page that is not
/// full yet: its text is provisional, and nothing is laid out in full for it.
#[test]
fn a_band_that_ends_on_an_aligned_page_grows_without_a_mismatch() {
    for v in [Center, Justified, Bottom] {
        let mut e = lines(400);
        run(&mut e, align(PageSetupScope::Selection, v));
        let full = pages(&e);
        for step in 1..6 {
            e.ensure_layout_snapshot(e.scale(), false, Some(step as f32 * 666.0))
                .expect("band");
            let snap = e.layout_snapshot.borrow();
            let s = snap.as_ref().expect("snapshot");
            assert!(s.info.degradations.is_empty(), "{:?}", s.info.degradations);
            assert!(!s.info.is_full_layout, "every band is a band");
            assert_eq!(s.info.open_from_page, Some(s.pages.len() - 1));
            assert_eq!(
                layout::verify_prefix_open(&s.pages, &full, s.info.open_from_page),
                Ok(())
            );
        }
    }
}
