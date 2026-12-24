//! Issues #1221 / #1223 — a chosen bullet, number format or scheme in the
//! saved `numbering.xml`.

use super::tests::{markers, saved};
use crate::test_fixtures::{
    RICH_NUMBERING_XML, list_style_link_docx, rich_numbering_docx, web_numbering_docx,
    web_numbering_xml,
};
use crate::{build_minimal_docx, read_docx};
use engine::numbering::NumFmt;
use engine::{ARABIC_DIGITS, BlockPath, DocumentTree, ListFormat, ListMarker, ListScheme};

fn choose(doc: &DocumentTree, paragraph: u32, format: ListFormat) -> DocumentTree {
    let paths = [BlockPath::top(paragraph)];
    doc.try_set_list_format(&paths, &format).expect("a change")
}

fn number(format: NumFmt, after: &str) -> ListFormat {
    ListFormat::Marker(ListMarker::number(format, after))
}

fn bullet(text: &str) -> ListFormat {
    ListFormat::Marker(ListMarker::Bullet { text: text.into() })
}

/// What `part` has more than `source`: the save adds, in one place, and
/// changes nothing.
#[track_caller]
fn added<'a>(part: &'a str, source: &str) -> &'a str {
    let mut at = part.bytes().zip(source.bytes()).take_while(|(a, b)| a == b);
    let same = at.by_ref().count();
    let at = part.as_bytes()[..same].iter().rposition(|b| *b == b'<');
    let at = at.expect("an element in front of it");
    let rest = &source[at..];
    assert!(part.ends_with(rest), "{part}");
    &part[at..part.len() - rest.len()]
}

/// The list goes to a num of its own over the definition it had: every byte
/// of the part stays, and the level keeps what the model does not hold.
#[test]
fn a_choice_adds_one_num() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = choose(&archive.document, 0, number(NumFmt::Decimal, ")"));
    assert_eq!(markers(&doc), "1) Section 1.01 (a) - • Part I: - -");
    let part = saved(&archive, &doc);
    let more = added(&part, RICH_NUMBERING_XML);
    assert!(more.contains("w:val=\"5\"/><w:lvlOverride w:ilvl=\"0\"><w:lvl w:ilvl=\"0\">"));
    assert!(more.contains("<w:numFmt w:val=\"decimal\"/><w:pStyle w:val=\"Heading1\"/>"));
    assert!(more.contains("<w:lvlText w:val=\"%1)\"/>"));
    assert!(more.contains("<w:color w:val=\"C00000\"/>"), "{more}");
    assert_eq!(more.matches("<w:lvl ").count(), 1);

    let archive = read_docx(&web_numbering_docx()).expect("read");
    let doc = choose(&archive.document, 0, bullet("–"));
    added(&saved(&archive, &doc), &web_numbering_xml());
}

/// Word draws a picture bullet in place of the level's text: it goes with
/// the marker it stood for, and so does the symbol font.
#[test]
fn a_picture_bullet_makes_way() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    for (format, shown) in [(bullet("✓"), "✓"), (number(NumFmt::Decimal, "."), "1.")] {
        let doc = choose(&archive.document, 4, format);
        let item = doc.blocks[4].as_paragraph().expect("the bullet's item");
        assert_eq!(item.resolved_marker.as_deref(), Some(shown));
        let part = saved(&archive, &doc);
        let more = added(&part, RICH_NUMBERING_XML);
        assert!(!more.contains("lvlPicBulletId"), "{more}");
        assert!(!more.contains("Symbol"), "{more}");
        assert!(more.contains("<w:color w:val=\"auto\"/>"), "{more}");
    }
}

/// The levels of a list style stay the style's: the list that changes gets
/// its own.
#[test]
fn a_list_of_a_list_style_goes_its_own_way() {
    let archive = read_docx(&list_style_link_docx()).expect("read");
    let before = markers(&archive.document);
    let doc = choose(
        &archive.document,
        0,
        ListFormat::Scheme(ListScheme::Outline),
    );
    let after = markers(&doc);
    let part = saved(&archive, &doc);
    assert_eq!(part.matches("<w:styleLink ").count(), 1, "{part}");
    assert!(after.starts_with("1 1.1 1.2 2 "), "{after}");
    assert!(
        before.contains("Article I. Article V. Section 5.01"),
        "{before}"
    );
    assert!(
        after.contains("Article I. Article V. Section 5.01"),
        "{after}"
    );
}

/// In a package without the part: a definition of its own, whose type says
/// whether its numbers hold those of other levels, and Arabic digits as Word
/// writes a format of its own.
#[test]
fn a_new_list_says_what_it_is() {
    let plain = DocumentTree::from_paragraphs(["one", "two"].map(str::to_owned));
    let part = |format: ListFormat| {
        let both = [BlockPath::top(0), BlockPath::top(1)];
        let doc = plain.try_set_list_format(&both, &format).expect("a list");
        let bytes = build_minimal_docx(&doc).expect("a package");
        let archive = read_docx(&bytes).expect("read");
        assert_eq!(markers(&archive.document), markers(&doc));
        let again = &archive.document;
        assert!(
            again.try_set_list_format(&both, &format).is_none(),
            "the same list"
        );
        let entry = |(name, bytes): &(String, Vec<u8>)| {
            (name == "word/numbering.xml").then(|| String::from_utf8(bytes.clone()).expect("utf-8"))
        };
        archive
            .other_entries
            .iter()
            .find_map(entry)
            .expect("a part")
    };
    let digits = part(number(NumFmt::Custom(ARABIC_DIGITS.into()), "."));
    assert!(digits.contains(
        "<w:numFmt w:val=\"custom\" w:format=\"١, ٢, ٣, ...\"/></mc:Choice>\
         <mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback>"
    ));
    assert!(digits.contains("<w:multiLevelType w:val=\"hybridMultilevel\"/>"));
    let letters = part(number(NumFmt::from_token("arabicAlpha"), " -"));
    assert!(letters.contains("<w:numFmt w:val=\"arabicAlpha\"/><w:lvlText w:val=\"%1 -\"/>"));
    let roman = part(number(NumFmt::LowerRoman, "."));
    assert!(roman.contains(
        "<w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"right\"/>\
         <w:pPr><w:ind w:left=\"720\" w:hanging=\"180\"/></w:pPr>"
    ));
    let outline = part(ListFormat::Scheme(ListScheme::Outline));
    assert!(outline.contains("<w:multiLevelType w:val=\"multilevel\"/>"));
    assert!(outline.contains("<w:lvlText w:val=\"%1.%2.%3\"/>"));
}
