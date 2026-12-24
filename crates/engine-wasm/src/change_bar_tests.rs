//! Issues #47 / #488 — the bars beside changed lines and the tint of tracked
//! rows, on the pages the engine lays out.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::{ErrorKind, HeaderFooterArea, MarkupView as V};

const DATE: &str = "2026-12-24T07:00:00Z";
const WHO: &str = "Reviewer";

fn pos(block: u32, offset: u32) -> EnginePos {
    EnginePos::new(EngineBlockPath::top(block), offset)
}

fn paragraphs(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

/// Four lines: a deletion in the second, a word more in the last.
fn reviewed() -> DocumentTree {
    paragraphs(&["first", "second one", "third", "fourth"])
        .tracked_delete_range(pos(1, 6), pos(1, 10), WHO.into(), DATE.into())
        .tracked_insert_text(pos(3, 6), " more", WHO.into(), DATE.into())
}

fn bars(e: &mut Engine) -> Vec<bridge::ChangeBar> {
    match e.change_bars_event() {
        Some(Event::ChangeBars { bars }) => bars,
        None => Vec::new(),
        other => panic!("{other:?}"),
    }
}

fn view(e: &mut Engine, view: V) {
    let Event::SelectionChanged { .. } = apply(e, Command::SetMarkupView { view }) else {
        panic!("the view");
    };
}

/// Colour of the bars on the first page, and the tops of its body lines.
fn page(e: &Engine) -> ([u8; 4], Vec<f32>) {
    let snapshot = e.layout_snapshot.borrow();
    let page = &snapshot.as_ref().expect("laid out").pages[0];
    let tops = page.blocks.iter().map(|b| page.margins.top + b.origin().y);
    (page.change_bars().color, tops.collect())
}

#[test]
fn a_bar_stands_beside_each_changed_line_in_the_two_views_that_have_bars() {
    let mut e = engine_with(reviewed());
    let all = bars(&mut e);
    let (grey, lines) = page(&e);
    let at: Vec<f32> = all.iter().map(|b| b.rect.y).collect();
    assert_eq!(at, [lines[1], lines[3]]);
    assert!(all.iter().all(|b| b.page == 0 && b.rect.h > 5.0));
    let text_left = e.layout_snapshot.borrow().as_ref().expect("pages").pages[0]
        .margins
        .left;
    assert!(all.iter().all(|b| b.rect.x + b.rect.w < text_left - 15.0));

    view(&mut e, V::SimpleMarkup);
    let simple = bars(&mut e);
    let (red, lines) = page(&e);
    let at: Vec<f32> = simple.iter().map(|b| b.rect.y).collect();
    assert_eq!(at, [lines[1], lines[3]], "a deletion leaves its bar too");
    assert_ne!(grey, red);

    for v in [V::NoMarkup, V::Original] {
        view(&mut e, v);
        assert!(e.change_bars_event().is_none(), "{v:?}");
        assert!(page(&e).1.len() == 4);
    }
    view(&mut e, V::AllMarkup);
    assert_eq!(bars(&mut e), all);
    apply(&mut e, Command::RejectAllRevisions);
    assert!(e.change_bars_event().is_none(), "nothing changed any more");
}

/// Issue #1126 — Simple Markup and No Markup show the same document; its pages
/// have the bars of the view all the same, whichever of the two came first.
#[test]
fn the_bars_go_and_come_with_the_view() {
    let painted = |e: &Engine| {
        let snapshot = e.layout_snapshot.borrow();
        let page = &snapshot.as_ref().expect("laid out").pages[0];
        page.change_bars().bars.len()
    };
    let pdf = |e: &mut Engine| {
        let conformance = bridge::PdfConformance::Plain;
        match apply(
            e,
            Command::ExportPdf {
                conformance,
                page_background: None,
            },
        ) {
            Event::PdfExported { bytes, .. } => bytes,
            other => panic!("{other:?}"),
        }
    };
    let views = [(V::SimpleMarkup, 2), (V::NoMarkup, 0)];
    let alone = views.map(|(v, _)| {
        let mut e = engine_with(reviewed());
        view(&mut e, v);
        pdf(&mut e)
    });
    assert_ne!(alone[0], alone[1]);
    for order in [[0, 1, 0], [1, 0, 1]] {
        let mut e = engine_with(reviewed());
        for i in order {
            let (v, has) = views[i];
            view(&mut e, v);
            assert_eq!(painted(&e), has, "{v:?} on the page");
            assert_eq!(bars(&mut e).len(), has, "{v:?} for the shell");
            assert!(pdf(&mut e) == alone[i], "{v:?} in the PDF");
        }
    }
}

/// Issue #1389 — the first change of a document tells every page how its bars
/// look, and all but the changed one stay the pages they are: they are neither
/// laid out nor painted for it. The changed one is painted again also where
/// nothing on it looks different but its bar.
#[test]
fn a_bar_makes_its_own_page_another_one_and_no_other() {
    let text = "many words that fill a line of the page ".repeat(12);
    let mut e = engine_with(DocumentTree::from_paragraphs((0..60).map(|_| text.clone())));
    e.lazy_layout.min_target_y = 1.0e9;
    let shown = |e: &mut Engine| -> Vec<(u64, PageBox)> {
        e.in_view(|e| {
            let target = e.band_target();
            e.ensure_layout_snapshot(e.scale(), true, target)
                .expect("a layout");
            let snapshot = e.layout_snapshot.borrow();
            let snapshot = snapshot.as_ref().expect("laid out");
            let names = snapshot.facts.iter().map(|facts| facts.stamp);
            names.zip(snapshot.pages.iter().cloned()).collect()
        })
    };
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let mut before = shown(&mut e);
    assert!(before.len() > 8, "{} pages", before.len());
    let centred = Command::SetParagraphAlign {
        range: Some(BridgeLogicalRange {
            start: bpos_top(30, 0),
            end: bpos_top(30, 4),
        }),
        align: BridgeAlignment::Center,
    };
    let to = |view| Command::SetMarkupView { view };
    for (cmd, only_the_bar) in [
        (centred, false),
        (to(V::SimpleMarkup), true),
        (to(V::AllMarkup), true),
    ] {
        let what = format!("{cmd:?}");
        apply(&mut e, cmd);
        let now = shown(&mut e);
        assert_eq!(before.len(), now.len(), "{what}");
        let pairs = || before.iter().zip(&now);
        let other: Vec<u32> = (0..)
            .zip(pairs())
            .filter(|(_, (then, now))| then.0 != now.0)
            .map(|(page, _)| page)
            .collect();
        let with_a_bar: Vec<u32> = bars(&mut e).iter().map(|b| b.page).collect();
        assert!(matches!(with_a_bar.len(), 1..=2), "{what}: {with_a_bar:?}");
        assert_eq!(other, with_a_bar, "{what}: pages with another name");
        for ((_, then), (_, now)) in pairs().filter(|(then, now)| then.0 != now.0) {
            assert_eq!(then == now, only_the_bar, "{what}");
            assert!(!then.same_change_bars(now), "{what}");
        }
        before = now;
    }
}

#[test]
fn a_note_and_a_row_have_their_bars() {
    let doc = paragraphs(&["one", "two", "three"]);
    let (doc, note) = doc.insert_note_at(pos(0, 3), engine::NoteKind::Footnote);
    let story = engine::StoryRef::of(engine::StoryRoot::Note(
        engine::NoteKind::Footnote,
        note as i32,
    ));
    let tree = doc.story_tree(&story).expect("the note");
    let end = tree.blocks[0].as_paragraph().expect("text").text.len() as u32;
    let edited = tree.tracked_insert_text(pos(0, end), "said", WHO.into(), DATE.into());
    let doc = doc.with_story_edit(&story, &edited).expect("in place");
    let doc = doc.insert_table(EngineBlockPath::top(1), 2, 2);
    let doc = doc.tracked_delete_row(EngineBlockPath::top(1), 0, WHO, DATE);
    let doc = doc.tracked_insert_row(EngineBlockPath::top(1), 2, WHO, DATE);
    let mut e = engine_with(doc);
    let bars = bars(&mut e);
    let snapshot = e.layout_snapshot.borrow();
    let page = &snapshot.as_ref().expect("laid out").pages[0];
    let Some(LayoutBlock::Table(table)) = page.blocks.get(1) else {
        panic!("the table");
    };
    let row = |r: usize| page.margins.top + table.origin.y + table.rows[r].origin.y;
    assert_eq!(bars.len(), 3, "row 1, row 3, the note: {bars:?}");
    assert!((row(0)..row(1)).contains(&bars[0].rect.y));
    assert!((row(2)..row(2) + table.rows[2].size.height).contains(&bars[1].rect.y));
    assert!(bars[2].rect.y >= page.footnotes.y);
    /* Issue #488 — and the rows say themselves which way they changed. */
    let tint = |r: usize| table.rows[r].cells.iter().map(|c| c.shading);
    let [gone, kept, new] = [0, 1, 2].map(|r| tint(r).collect::<Vec<_>>());
    assert_eq!(kept, [None, None]);
    assert!(gone[0].is_some() && gone[0] == gone[1]);
    assert!(new[0].is_some() && new[0] == new[1] && new[0] != gone[0]);
}

#[test]
fn a_rows_tint_goes_with_its_change() {
    let doc = paragraphs(&["one", "two"]).insert_table(EngineBlockPath::top(1), 1, 1);
    let doc = doc.tracked_insert_row(EngineBlockPath::top(1), 1, WHO, DATE);
    let mut e = engine_with(doc);
    let shades = |e: &Engine| {
        let snapshot = e.layout_snapshot.borrow();
        let page = &snapshot.as_ref().expect("laid out").pages[0];
        let Some(LayoutBlock::Table(table)) = page.blocks.get(1) else {
            panic!("the table");
        };
        let rows = table.rows.iter();
        rows.map(|r| r.cells[0].shading.is_some())
            .collect::<Vec<_>>()
    };
    let _ = bars(&mut e);
    assert_eq!(shades(&e), [false, true]);
    view(&mut e, V::SimpleMarkup);
    assert_eq!(shades(&e), [false, false], "simple markup: the bar alone");
    assert_eq!(bars(&mut e).len(), 1);
    view(&mut e, V::AllMarkup);
    apply(&mut e, Command::AcceptAllRevisions);
    assert_eq!(shades(&e), [false, false]);
    assert!(bars(&mut e).is_empty());
}

#[test]
fn the_bars_stand_where_a_line_starts() {
    let mut doc = reviewed();
    doc.body_section.bidi = true;
    let mut e = engine_with(doc);
    let bars = bars(&mut e);
    let snapshot = e.layout_snapshot.borrow();
    let page = &snapshot.as_ref().expect("laid out").pages[0];
    let right = page.size.width - page.margins.right;
    assert!(bars.iter().all(|b| b.rect.x > right));
}

#[test]
fn the_pdf_has_the_bars_of_the_view() {
    let mut e = engine_with(reviewed());
    let mut export = |v: V| {
        view(&mut e, v);
        let Event::PdfExported { bytes, .. } = apply(
            &mut e,
            Command::ExportPdf {
                conformance: PdfConformance::Plain,
                page_background: None,
            },
        ) else {
            panic!("exported");
        };
        bytes.len()
    };
    let [all, simple, none] = [V::AllMarkup, V::SimpleMarkup, V::NoMarkup].map(&mut export);
    assert!(simple > none, "{simple} {none}: bars are painted");
    assert!(all > none);
}

#[test]
fn the_original_makes_no_header_of_its_own() {
    let mut e = engine_with(reviewed());
    view(&mut e, V::Original);
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    let depth = e.undo.stored_revision();
    let Event::Error { kind, .. } = apply(&mut e, enter.clone()) else {
        panic!("a page without a header");
    };
    assert_eq!(kind, Some(ErrorKind::OriginalView));
    assert!(e.undo.stored_revision() == depth && e.active_story == StoryTarget::Body);
    view(&mut e, V::NoMarkup);
    assert!(matches!(
        apply(&mut e, enter),
        Event::SelectionChanged { .. }
    ));
    assert!(e.active_story != StoryTarget::Body);
}
