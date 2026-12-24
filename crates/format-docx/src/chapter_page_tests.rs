//! Issue #1194 — `w:chapStyle` / `w:chapSep`: the number of the chapter in
//! front of a page's own.

use crate::test_fixtures::docx_with_body;
use crate::{DocxArchive, read_docx, write_docx};
use engine::{BlockPath, ChapterSeparator, DocumentTree, InChapter, LogicalPos, PageNumType};

/// Two sections, the first one's numbering says `attrs`.
fn read(attrs: &str) -> DocxArchive {
    let body = format!(
        r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgNumType{attrs}/></w:sectPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p><w:p/>"#
    );
    read_docx(&docx_with_body(&body)).expect("reads")
}

/// How the first section counts once `doc` is saved, and how that is said.
fn saved(source: &DocxArchive, doc: &DocumentTree) -> (PageNumType, String) {
    use std::io::Read;
    let bytes = write_docx(source, doc).expect("writes");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("the part");
    part.read_to_string(&mut xml).expect("utf-8");
    let from = xml.find("<w:pgNumType").map_or(xml.len(), |at| at + 12);
    let said = &xml[from..];
    let said = &said[..said.find("/>").unwrap_or(0)];
    let again = read_docx(&bytes).expect("reads again").document;
    (again.section_for_block(0).page_num, said.to_owned())
}

fn set(source: &DocxArchive, numbering: PageNumType) -> DocumentTree {
    let at = LogicalPos::new(BlockPath::top(0), 0);
    source
        .document
        .try_set_page_numbering_at(at, numbering)
        .expect("another numbering")
}

#[test]
fn what_a_file_says_of_the_chapter_is_read() {
    let of = |attrs: &str| {
        let numbering = read(attrs).document.section_for_block(0).page_num;
        numbering.chapter.map(|c| (c.level, c.separator))
    };
    assert_eq!(of(""), None);
    for (token, separator) in [
        ("hyphen", ChapterSeparator::Hyphen),
        ("period", ChapterSeparator::Period),
        ("colon", ChapterSeparator::Colon),
        ("emDash", ChapterSeparator::EmDash),
        ("enDash", ChapterSeparator::EnDash),
        ("a sign nobody knows", ChapterSeparator::Hyphen),
    ] {
        let attrs = format!(r#" w:chapStyle="3" w:chapSep="{token}""#);
        assert_eq!(of(&attrs), Some((3, separator)), "{token}");
    }
    assert_eq!(
        of(r#" w:chapStyle="9""#),
        Some((9, ChapterSeparator::Hyphen))
    );
    /* A sign without a heading, and a heading there is none of. */
    for none in ["", "0", "10", "-1", "999999999999", "Heading 1"] {
        let attrs = format!(r#" w:chapStyle="{none}" w:chapSep="colon""#);
        assert_eq!(of(&attrs), None, "{none}");
    }
}

#[test]
fn a_changed_number_keeps_what_is_said_of_the_chapter() {
    for (attrs, chapter, now) in [
        /* The first number changes, the rest stays as it was spelled. */
        (
            r#" w:start="3" w:chapStyle="1" w:chapSep="hyphen""#,
            Some((1, ChapterSeparator::Hyphen)),
            r#" w:start="9" w:chapStyle="1" w:chapSep="hyphen""#,
        ),
        (
            r#" w:start="3" w:chapStyle="0" w:chapSep="colon""#,
            None,
            r#" w:start="9" w:chapStyle="0" w:chapSep="colon""#,
        ),
        /* Another heading, another sign, none any more. */
        (
            r#" w:start="3" w:chapStyle="1" w:chapSep="colon""#,
            Some((2, ChapterSeparator::Colon)),
            r#" w:start="9" w:chapStyle="2" w:chapSep="colon""#,
        ),
        (
            r#" w:start="3" w:chapStyle="1" w:chapSep="colon""#,
            Some((1, ChapterSeparator::Hyphen)),
            r#" w:start="9" w:chapStyle="1""#,
        ),
        (
            r#" w:start="3" w:chapStyle="1" w:chapSep="colon""#,
            None,
            r#" w:start="9""#,
        ),
        (
            r#" w:start="3" w:chapStyle="0" w:chapSep="colon""#,
            Some((4, ChapterSeparator::EnDash)),
            r#" w:start="9" w:chapStyle="4" w:chapSep="enDash""#,
        ),
        (
            "",
            Some((1, ChapterSeparator::EmDash)),
            r#" w:start="9" w:chapStyle="1" w:chapSep="emDash""#,
        ),
    ] {
        let source = read(attrs);
        let numbering = PageNumType {
            start: Some(9),
            chapter: chapter.map(|(level, separator)| InChapter { level, separator }),
            ..PageNumType::default()
        };
        let (read, said) = saved(&source, &set(&source, numbering));
        assert_eq!(read, numbering, "{attrs}");
        let words = |s: &str| {
            let mut words: Vec<String> = s.split_whitespace().map(str::to_owned).collect();
            words.sort();
            words
        };
        assert_eq!(words(&said), words(now), "{attrs}");
    }
}
