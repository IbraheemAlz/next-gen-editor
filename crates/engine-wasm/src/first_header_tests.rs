//! Issue #1220 — the first header of a document, made on a page of a later
//! section: sections are linked before there is any header, so the pages in
//! front show it too. Which section it is made in: `engine`'s `band_home`.

use super::page_number_commands_tests::{shown_with, two_page_sections};
use super::settings_toggle_tests::entries;
use super::shared_page_tests::apply;
use super::*;
use bridge::HeaderFooterArea::{self, Footer, Header};

/// Types `text` into the header (or footer) of `page`; how the band says it
/// is linked.
fn write(e: &mut Engine, page: u32, area: HeaderFooterArea, text: &str) -> Option<bool> {
    let slot = None;
    apply(e, Command::EnterHeaderFooter { page, area, slot });
    let text = text.into();
    let evt = apply(e, Command::InsertText { at: None, text });
    let linked = match evt {
        Event::SelectionChanged { editing_story, .. } => editing_story.map(|s| s.linked),
        _ => None,
    };
    apply(e, Command::ExitHeaderFooter);
    linked
}

#[test]
fn a_first_header_made_on_a_later_page_is_on_all_of_them() {
    for area in [Header, Footer] {
        let mut e = tests::test_engine_with_doc(two_page_sections(3));
        let depth = e.undo.depth();
        assert_eq!(write(&mut e, 3, area, "Head"), Some(true), "{area:?}");
        assert_eq!(shown_with(&e, area, false), ["Head"; 6], "{area:?}");
        assert_eq!(e.undo.depth(), depth + 2, "the header and the text");

        let saved = entries(&format_docx::save_docx(e.undo.current()).expect("save"));
        let doc = String::from_utf8_lossy(&saved["word/document.xml"]).into_owned();
        let sections: Vec<&str> = doc.split("<w:sectPr").skip(1).collect();
        let refers = |s: &&str| s.contains("Reference ");
        let referring: Vec<bool> = sections.iter().map(refers).collect();
        assert_eq!(referring, [true, false, false], "{area:?}: {doc}");
    }
}

/// A section that was cut loose keeps what it has, and is where the pages
/// behind it look.
#[test]
fn a_section_with_a_header_of_its_own_keeps_it() {
    let mut e = tests::test_engine_with_doc(two_page_sections(3));
    write(&mut e, 0, Header, "Head");
    let slot = None;
    let (page, area) = (2, Header);
    apply(&mut e, Command::EnterHeaderFooter { page, area, slot });
    apply(&mut e, Command::SetHeaderFooterLink { linked: false });
    apply(&mut e, Command::ExitHeaderFooter);
    write(&mut e, 5, Header, "3 ");
    let shown = ["Head", "Head", "3 Head", "3 Head", "3 Head", "3 Head"];
    assert_eq!(shown_with(&e, Header, false), shown);
    assert_eq!(write(&mut e, 5, Footer, "Foot"), Some(true));
    assert_eq!(shown_with(&e, Footer, false), ["Foot"; 6]);
}

/// First and even pages have a header of their own, for the sections that
/// have such pages.
#[test]
fn first_and_even_pages_share_theirs_too() {
    let mut doc = two_page_sections(3);
    let mut p = doc.nth_paragraph(1).expect("a paragraph").clone();
    p.section_end.as_mut().expect("a section").title_pg = true;
    doc.blocks.set(1, engine::Block::Paragraph(p));
    doc.body_section.title_pg = true;
    doc.settings.even_and_odd_headers = true;
    let mut e = tests::test_engine_with_doc(doc);
    write(&mut e, 4, Header, "First");
    let shown = ["", "", "First", "", "First", ""];
    assert_eq!(shown_with(&e, Header, false), shown);
    write(&mut e, 5, Header, "Even");
    let shown = ["", "Even", "First", "Even", "First", "Even"];
    assert_eq!(shown_with(&e, Header, false), shown);
}
