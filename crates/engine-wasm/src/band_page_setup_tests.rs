//! Issue #1113 — page setup while a header or footer is edited: it is for the
//! section whose page the band is on, and the band stays open, as in Word.

use super::page_number_commands_tests::two_page_sections;
use super::replay_journal_tests::state_parts;
use super::shared_page_tests::{apply, block_on};
use super::*;
use bridge::HeaderFooterArea::{self, Footer, Header};
use engine::Section;

type Has = fn(&Section) -> bool;

/// Every page setup command, and how a section shows that it got it.
fn setups() -> Vec<(Command, Has)> {
    let margins = bridge::BridgePageMargins {
        left_pt: Some(36.0),
        ..Default::default()
    };
    let borders = bridge::PageBordersPatch {
        size_eighth_pt: Some(8),
        ..Default::default()
    };
    vec![
        (margin(36.0), |s| s.geometry.margin_left == 36.0),
        (
            Command::SetPageOrientation {
                at: None,
                orientation: BridgePageOrientation::Landscape,
            },
            |s| s.geometry.width > s.geometry.height,
        ),
        (
            Command::SetSectionDirection {
                at: None,
                direction: Direction::Rtl,
            },
            |s| s.bidi,
        ),
        (
            Command::SetPageSetup {
                at: None,
                apply_to: Default::default(),
                paper: None,
                orientation: None,
                direction: None,
                margins: Some(margins),
                mirror_margins: None,
                vertical_alignment: None,
            },
            |s| s.geometry.margin_left == 36.0,
        ),
        (
            Command::SetColumns {
                at: None,
                count: 2,
                gutter_pt: 36.0,
                cols: Vec::new(),
                separator: None,
            },
            |s| s.columns.column_count() == 2,
        ),
        (
            Command::SetPageBorders {
                at: None,
                borders,
                pages: bridge::PageBorderPages::ThisSection,
            },
            |s| s.page_borders.is_some(),
        ),
        (
            Command::SetLineNumbering {
                at: None,
                numbering: Some(bridge::LineNumberingPatch::default()),
            },
            |s| s.line_numbering.is_some(),
        ),
    ]
}

fn margin(pt: f32) -> Command {
    Command::SetPageMargins {
        at: None,
        top_pt: pt,
        right_pt: pt,
        bottom_pt: pt,
        left_pt: pt,
    }
}

fn enter(e: &mut Engine, page: u32, area: HeaderFooterArea) -> Event {
    let slot = None;
    apply(e, Command::EnterHeaderFooter { page, area, slot })
}

fn write(e: &mut Engine, text: &str) {
    let text = text.into();
    apply(e, Command::InsertText { at: None, text });
}

fn having(e: &Engine, has: Has) -> Vec<bool> {
    let sections = e.undo.current().effective_sections();
    sections.iter().map(has).collect()
}

/// `(page, section)` of the band that is open.
#[track_caller]
fn band(evt: &Event) -> (u32, u32) {
    match evt {
        Event::SelectionChanged {
            editing_story: Some(s),
            ..
        } => (s.page, s.section_index),
        other => panic!("no band is open: {other:?}"),
    }
}

/// What the parts say.
fn bands(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let parts = doc.headers.values().chain(doc.footers.values());
    let texts = parts.flatten().filter_map(engine::Block::as_paragraph);
    texts.map(|p| p.text.clone()).collect()
}

#[test]
fn it_is_for_the_section_of_the_page_and_the_band_stays_open() {
    for area in [Header, Footer] {
        for (cmd, has) in setups() {
            let mut e = tests::test_engine_with_doc(two_page_sections(3));
            enter(&mut e, 3, area);
            write(&mut e, "Head");
            let depth = e.undo.depth();
            let what = format!("{area:?}: {cmd:?}");

            let evt = apply(&mut e, cmd.clone());
            assert_eq!(having(&e, has), [false, true, false], "{what}");
            assert_eq!(band(&evt), (3, 1), "{what}");
            assert_eq!(e.undo.depth(), depth + 1, "{what}: one step");
            apply(&mut e, cmd);
            assert_eq!(e.undo.depth(), depth + 1, "{what}: nothing new");

            let evt = apply(&mut e, Command::Undo);
            assert_eq!(having(&e, has), [false; 3], "{what}: undone");
            assert_eq!(band(&evt), (3, 1), "{what}: undone");
            let evt = apply(&mut e, Command::Redo);
            assert_eq!(having(&e, has), [false, true, false], "{what}: redone");
            assert_eq!(band(&evt), (3, 1), "{what}: redone");
            write(&mut e, "!");
            assert_eq!(bands(&e), ["Head!"], "{what}");
        }
    }
}

/// A place somebody names is one in the header, not one in the body.
#[test]
fn a_named_place_in_a_header_says_nothing_about_the_body() {
    let mut e = tests::test_engine_with_doc(two_page_sections(3));
    enter(&mut e, 2, Header);
    let named = Command::SetPageOrientation {
        at: Some(bpos_top(0, 0)),
        orientation: BridgePageOrientation::Landscape,
    };
    apply(&mut e, named);
    let turned = having(&e, |s| s.geometry.width > s.geometry.height);
    assert_eq!(turned, [false, true, false]);
}

#[test]
fn a_note_and_a_text_box_take_none_of_it() {
    let at = Some(bpos_top(0, 1));
    let insert = [
        Command::InsertFootnote { at: at.clone() },
        Command::InsertTextBox {
            at,
            width_emu: 914_400,
            height_emu: 457_200,
        },
    ];
    for open in insert {
        let mut e = tests::test_engine_with_doc(two_page_sections(2));
        apply(&mut e, open);
        let before = state_parts(&e);
        for (cmd, _) in setups() {
            let evt = block_on(e.apply(cmd.clone()));
            let refused = matches!(
                &evt,
                Event::Error { kind: Some(kind), .. } if *kind == bridge::ErrorKind::InStory
            );
            assert!(refused, "{cmd:?}: {evt:?}");
            assert!(state_parts(&e) == before, "{cmd:?}");
        }
    }
}

#[test]
fn it_is_recorded_and_rejected_like_page_setup_in_the_body() {
    let file = format_docx::test_fixtures::part_scoped_media_docx(b"", b"");
    for (cmd, _) in setups() {
        super::review_record_tests::check(&file, &|e| {
            enter(e, 0, Header);
            apply(e, cmd.clone());
        });
    }
}

/// A section of a page, one of two and one of one: pages of wide margins.
fn uneven_book(even_and_odd: bool) -> Engine {
    let long = (0..24).map(|n| format!("line {n}"));
    let texts = std::iter::once("one".into()).chain(long);
    let mut doc = DocumentTree::from_paragraphs(texts.chain(["three".into()]));
    for (i, top) in [(0, 72.0), (24, 480.0)] {
        let mut p = doc.nth_paragraph(i).expect("a paragraph").clone();
        let mut props = engine::SectionProps::default();
        props.geometry.margin_top = top;
        p.section_end = Some(Box::new(props));
        doc.blocks.set(i as usize, engine::Block::Paragraph(p));
    }
    doc.settings.even_and_odd_headers = even_and_odd;
    tests::test_engine_with_doc(doc)
}

/// Which section every page is of.
fn owners(e: &Engine) -> Vec<usize> {
    let (pages, _, paths, _) = e.build_pages(1.0, false, None).expect("layout");
    let owner = |p| e.section_index_of_block(band_owner_block(&paths, p).expect("a block"));
    (0..pages.len()).map(owner).collect()
}

/// The page the header was open on is gone: it is open on the one its
/// section has left, not on the page that has the number now.
#[test]
fn the_band_goes_to_a_page_its_section_has_left() {
    let mut e = uneven_book(false);
    assert_eq!(owners(&e), [0, 1, 1, 2]);
    enter(&mut e, 2, Header);
    write(&mut e, "Head");
    let evt = apply(&mut e, margin(36.0));
    assert_eq!(owners(&e), [0, 1, 2]);
    assert_eq!(band(&evt), (1, 1));
    let evt = apply(&mut e, Command::Undo);
    assert_eq!(owners(&e), [0, 1, 1, 2]);
    assert_eq!(band(&evt).1, 1);
    write(&mut e, "!");
    assert_eq!(bands(&e), ["Head!"]);
}

/// Its only odd page is gone, and the header of the odd pages with it: what
/// is typed next goes into the header one sees.
#[test]
fn the_band_that_no_page_shows_any_more_gives_way_to_the_one_that_is_shown() {
    let mut e = uneven_book(true);
    enter(&mut e, 1, Header);
    write(&mut e, "Even");
    enter(&mut e, 2, Header);
    write(&mut e, "Odd");
    let evt = apply(&mut e, margin(36.0));
    assert_eq!(band(&evt), (1, 1));
    write(&mut e, "!");
    let said = bands(&e);
    let typed = said.iter().find(|text| text.contains('!'));
    assert_eq!(typed.map(String::len), Some("Even!".len()), "{said:?}");
    assert!(said.contains(&"Odd".into()), "{said:?}");
}
