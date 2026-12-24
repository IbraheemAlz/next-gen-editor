//! Issue #1194 — the chapter in front of the page number (`sprmSiHeadingPgn`,
//! `sprmScnsPgn`).

use engine::{ChapterSeparator, InChapter};

use crate::describe::assert_survives_a_save;
use crate::read_doc;
use crate::test_builder::{DocSpec, Para, build, sprm};

fn chapter(sepx: Vec<u8>) -> Option<InChapter> {
    let mut spec = DocSpec::new(vec![Para::plain("Text")]);
    spec.sections = vec![(5, sepx)];
    let import = read_doc(&build(&spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::new());
    assert_survives_a_save(&import.document);
    import.document.body_section.page_num.chapter
}

#[test]
fn a_section_counts_its_pages_by_chapter() {
    let numbers = || sprm::page_numbers(2, Some(5));
    assert_eq!(chapter(numbers()), None);
    for (sign, separator) in [
        (0, ChapterSeparator::Hyphen),
        (1, ChapterSeparator::Period),
        (2, ChapterSeparator::Colon),
        (3, ChapterSeparator::EmDash),
        (4, ChapterSeparator::EnDash),
        (77, ChapterSeparator::Hyphen),
    ] {
        let sepx = [numbers(), sprm::page_chapters(2, Some(sign))].concat();
        let level = 2;
        assert_eq!(chapter(sepx), Some(InChapter { level, separator }));
    }
    let level = 9;
    let separator = ChapterSeparator::Hyphen;
    let own = InChapter { level, separator };
    assert_eq!(chapter(sprm::page_chapters(9, None)), Some(own));
    /* No heading, and none there is. */
    for none in [0, 10, 255] {
        assert_eq!(chapter(sprm::page_chapters(none, Some(1))), None);
    }
}
