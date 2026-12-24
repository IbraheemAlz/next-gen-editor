//! Issue #1106 — page numbers in the header or footer that is being edited.
//! Every page shows its own there as in one that is closed: on the page, while
//! an IME composes, and in a PDF made meanwhile. (The page the band was opened
//! on used to show the number the document stores.)

use super::box_field_tests::with_fields;
use super::composition_style_tests::{commits_unchanged, ink};
use super::field_cell_tests::table_of;
use super::page_number_commands_tests::shown_with;
use super::shared_page_tests::{apply, at_scale_1};
use super::*;
use bridge::{HeaderFooterArea, MoveDirection};

const HEADER: HeaderFooterArea = HeaderFooterArea::Header;
const FOOTER: HeaderFooterArea = HeaderFooterArea::Footer;

/// Twelve pages. The footer holds `footer`, the header a table with `cell`
/// and the line "Head" below it.
fn book(cell: &str, footer: &[&str]) -> Engine {
    let lines = |marked: &[&str]| -> Vec<engine::Block> {
        let lines = marked.iter().map(|line| with_fields(line));
        lines.map(engine::Block::Paragraph).collect()
    };
    let table = engine::Block::Table(table_of(vec![vec![lines(&[cell])]]));
    let header = vec![table, lines(&["Head"]).remove(0)];
    let at = || engine::LogicalPos::new(engine::BlockPath::top(0), 0);
    let role = engine::HeaderFooterRole::Default;
    let doc = DocumentTree::from_text(&format!("{}x", "\u{000C}".repeat(11)))
        .with_updated_header_part("h", header)
        .with_updated_footer_part("f", lines(footer))
        .set_section_hf_ref_at(at(), true, role, Some("h"))
        .set_section_hf_ref_at(at(), false, role, Some("f"));
    at_scale_1(doc)
}

fn enter(e: &mut Engine, page: u32, area: HeaderFooterArea) {
    let slot = None;
    apply(e, Command::EnterHeaderFooter { page, area, slot });
}

/// `text` on every page, `#` for its number.
fn numbered(text: &str) -> Vec<String> {
    let page = |n: u32| text.replace('#', &n.to_string());
    (1..=12).map(page).collect()
}

fn select(e: &mut Engine, block: u32, from: u32, to: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(block, from),
        end: bpos_top(block, to),
    };
    let caret = range.end.clone();
    apply(e, Command::SetSelection { range, caret });
}

fn selected(evt: Event) -> (u32, u32) {
    match evt {
        Event::SelectionChanged { range, .. } => (range.start.offset, range.end.offset),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_open_band_shows_every_page_its_own_number() {
    let mut e = book(
        "c{PAGE|123}!",
        &["Page {PAGE|1} of {NUMPAGES|1} end", "{PAGE|77}"],
    );
    let (header, footer) = (numbered("c#!|Head"), numbered("Page # of 12 end|#"));
    for page in [0, 1, 11] {
        for area in [HEADER, FOOTER] {
            enter(&mut e, page, area);
            assert_eq!(shown_with(&e, HEADER, false), header, "{area:?} of {page}");
            assert_eq!(shown_with(&e, FOOTER, false), footer, "{area:?} of {page}");
            let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::Plain)
            else {
                panic!("exported");
            };
            let pdf = format_pdf::test_support::extracted_text(&bytes);
            for (n, text) in (1..).zip(&pdf) {
                let text = text.replace('\n', "");
                for said in [format!("c{n}!"), format!("Page {n} of 12 end")] {
                    assert!(
                        text.contains(&said),
                        "{area:?} of {page}, sheet {n}: {text}"
                    );
                }
            }
        }
    }
}

/// The number of page 12 is stored as `1`. What stands behind it is found
/// where the page shows it: by a click, the arrows, Backspace and typing.
#[test]
fn the_places_of_an_open_band_are_those_of_its_page() {
    let mut e = book("c", &["Page {PAGE|1} of {NUMPAGES|1} end"]);
    let stored = "Page 1 of 1 end".len() as u32;
    enter(&mut e, 11, FOOTER);
    let geom = e.document_geometry().expect("geometry");
    let line = geom.first().expect("a line");
    assert_eq!((line.start_byte, line.end_byte), (0, stored));
    let x = |byte| {
        line.slots
            .iter()
            .find(|s| s.byte == byte)
            .expect("a stop")
            .x
    };
    let (one, two) = (x(6) - x(5), x(5) - x(4));
    assert!(one > 2.5 * two, "two digits, {one}, are wider than a space");

    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let heights = pages[..11].iter().map(|p| p.size.height);
    let above: f32 = heights.map(|h| h + render::scene::PAGE_GAP_PT).sum();
    let mut click = |x: f32| {
        let at = BridgePoint {
            x,
            y: line.baseline - above - 2.0,
        };
        selected(apply(&mut e, Command::PlaceCaretAtPoint { page: 11, at }))
    };
    assert_eq!(click(x(5) + 0.2 * one), (5, 5), "in front of the number");
    assert_eq!(click(x(5) + 0.8 * one), (6, 6), "behind it");
    assert_eq!(click(x(stored) + 40.0), (stored, stored), "past the end");

    let mut step = |direction| {
        let extend = false;
        selected(apply(&mut e, Command::MoveCaret { direction, extend }))
    };
    let front = [step(MoveDirection::LineHome), step(MoveDirection::LineEnd)];
    assert_eq!(front, [(0, 0), (stored, stored)]);
    select(&mut e, 0, 5, 5);
    let mut step = |direction| {
        let extend = false;
        selected(apply(&mut e, Command::MoveCaret { direction, extend })).0
    };
    assert_eq!(step(MoveDirection::Right), 6);
    assert_eq!(step(MoveDirection::Right), 7);
    assert_eq!(step(MoveDirection::Left), 6);

    let text = ".".to_string();
    apply(&mut e, Command::InsertText { text, at: None });
    assert_eq!(shown_with(&e, FOOTER, false), numbered("Page #. of 12 end"));
    let back = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    assert_eq!(selected(apply(&mut e, back.clone())), (6, 6), "the dot");
    assert_eq!(selected(apply(&mut e, back)), (5, 5), "the number");
    assert_eq!(shown_with(&e, FOOTER, false), numbered("Page  of 12 end"));
}

/// What an IME composes stands among the numbers of the page, and its commit
/// moves nothing: beside a number, in another line, over one, in a cell.
#[test]
fn a_composition_in_an_open_band_keeps_the_numbers() {
    let open = |page, area| {
        let mut e = book(
            "c{PAGE|123}!",
            &["Page {PAGE|1} of {NUMPAGES|1} end", "tail"],
        );
        enter(&mut e, page, area);
        e
    };
    let mut e = open(11, FOOTER);
    select(&mut e, 0, 6, 6);
    apply(&mut e, Command::BeginComposition { at: None });
    let compose = Command::UpdateComposition {
        text: "xy".into(),
        target_range: None,
    };
    apply(&mut e, compose);
    let composed = numbered("Page #xy of 12 end|tail");
    assert_eq!(shown_with(&e, FOOTER, true), composed);
    apply(&mut e, Command::EndComposition { commit: false });
    assert_eq!(
        shown_with(&e, FOOTER, true),
        numbered("Page # of 12 end|tail")
    );

    for (block, from, to, what) in [
        (0, 5, 5, "in front of the number"),
        (0, 6, 6, "behind it"),
        (0, 11, 11, "behind the count"),
        (0, 15, 15, "at the end"),
        (0, 2, 8, "over the number"),
        (0, 5, 15, "over both"),
        (1, 4, 4, "in another line"),
    ] {
        for page in [0, 11] {
            let mut e = open(page, FOOTER);
            select(&mut e, block, from, to);
            commits_unchanged(&mut e, "xy", what);
        }
    }
    let mut e = open(11, HEADER);
    let step = |row, col| BridgePathStep::Cell { row, col };
    let at = BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 0 },
                step(0, 0),
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset: 5,
    };
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret: at });
    commits_unchanged(&mut e, "xy", "in a cell");
    assert_eq!(shown_with(&e, HEADER, false), numbered("c#!xy|Head"));
}

/// From right to left: an open footer stands as a closed one does, on every
/// page, and what is composed among its numbers as what is committed.
#[test]
fn an_open_right_to_left_band_is_laid_out_like_a_closed_one() {
    let closed = || {
        let mut e = book(
            "c",
            &["\u{635}\u{641}\u{62D}\u{629} {PAGE|1} \u{645}\u{646} {NUMPAGES|1}."],
        );
        enter(&mut e, 0, FOOTER);
        select(&mut e, 0, 0, 0);
        let direction = Direction::Rtl;
        let turned = apply(
            &mut e,
            Command::SetParagraphDirection {
                range: None,
                direction,
            },
        );
        assert!(!matches!(turned, Event::Error { .. }), "{turned:?}");
        apply(&mut e, Command::ExitHeaderFooter);
        e
    };
    let mut e = closed();
    let page = ink(&e, false);
    for n in [0, 11] {
        enter(&mut e, n, FOOTER);
        assert!(ink(&e, false) == page, "open on page {n}");
        apply(&mut e, Command::ExitHeaderFooter);
    }
    for (from, to, what) in [
        (0, 0, "at the start"),
        (9, 9, "in front of the number"),
        (10, 10, "behind it"),
        (2, 12, "over the number"),
        (17, 17, "behind the count"),
        (18, 18, "at the end"),
    ] {
        for text in ["xy", "\u{645}\u{631}", "7"] {
            let mut e = closed();
            enter(&mut e, 11, FOOTER);
            select(&mut e, 0, from, to);
            commits_unchanged(&mut e, text, &format!("{text} {what}"));
        }
    }
}
