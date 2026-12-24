//! Issue #1224 — numbered headings in the saved package: the levels name the
//! styles, the styles their levels, and the headings nothing.

use super::tests::{at, markers, saved, toggled};
use crate::test_fixtures::{RICH_NUMBERING_XML, rich_numbering_docx, styles_patch_docx};
use crate::{build_minimal_docx, read_docx};
use engine::numbering::ListSynthesisKind;
use engine::{
    BlockPath, DocumentTree, HeadingNumbering, HeadingNumbers, NewStyle, RangeTarget, SpanStyle,
    StyleKind,
};

fn numbers(word: &str, arabic_digits: bool) -> HeadingNumbers {
    HeadingNumbers {
        word: word.into(),
        arabic_digits,
    }
}

fn entry(archive: &crate::DocxArchive, name: &str) -> String {
    let found = archive.other_entries.iter().find(|(n, _)| n == name);
    String::from_utf8(found.expect(name).1.clone()).expect("utf-8")
}

/// The `<w:style>` of `id` in a styles part.
fn style<'a>(part: &'a str, id: &str) -> &'a str {
    let at = part.find(&format!("w:styleId=\"{id}\"")).expect(id);
    let from = part[..at].rfind("<w:style ").expect("its start");
    let len = part[from..].find("</w:style>").expect("its end");
    &part[from..from + len]
}

#[test]
fn levels_and_styles_name_each_other() {
    let mut doc = DocumentTree::from_paragraphs(["one", "two", "text"].map(str::to_owned));
    for (block, id) in [(0, "Heading1"), (1, "Heading2")] {
        doc = doc.set_paragraph_style(at(block), at(block), Some(id.into()));
    }
    for (how, shown) in [
        (numbers("Chapter", false), "Chapter 1 1.1 -"),
        (numbers("الفصل", true), "الفصل ١ ١.١ -"),
    ] {
        let doc = doc.try_set_heading_numbers(Some(&how)).expect("a change");
        let bytes = build_minimal_docx(&doc).expect("a package");
        let again = read_docx(&bytes).expect("read");
        assert_eq!(markers(&again.document), shown);
        let own = HeadingNumbering::Own(how.clone());
        assert_eq!(again.document.heading_numbering(), own);

        let part = entry(&again, "word/numbering.xml");
        let word = &how.word;
        assert!(part.contains("<w:multiLevelType w:val=\"multilevel\"/>"));
        assert!(part.contains(&format!(
            "<w:pStyle w:val=\"Heading1\"/><w:suff w:val=\"space\"/>\
             <w:lvlText w:val=\"{word} %1\"/>"
        )));
        assert!(part.contains(
            "<w:pStyle w:val=\"Heading2\"/><w:lvlText w:val=\"%1.%2\"/>\
             <w:pPr><w:ind w:left=\"576\" w:hanging=\"576\"/></w:pPr>"
        ));
        assert_eq!(part.matches("<w:pStyle ").count(), 9);
        let styles = entry(&again, "word/styles.xml");
        let num = "<w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/></w:numPr>";
        assert!(style(&styles, "Heading2").contains(num), "{styles}");
        assert!(style(&styles, "Heading9").contains("<w:ilvl w:val=\"8\"/>"));
        for block in &again.document.blocks {
            let p = block.as_paragraph().expect("a paragraph");
            assert_eq!(p.direct_list_binding(), None, "said by the style");
        }
    }
}

/// A style belongs to one level: the old one lets it go and keeps every other
/// byte. The definition the headings get stands behind the source's.
#[test]
fn a_level_of_the_file_lets_the_style_go() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = archive
        .document
        .set_paragraph_style(at(3), at(3), Some("Heading1".into()));
    let doc = doc
        .try_set_heading_numbers(Some(&numbers("", false)))
        .expect("a change");
    assert_eq!(markers(&doc), "Article I. Section 1.01 (a) 1 • Part I: - -");
    let part = saved(&archive, &doc);
    let link = "<w:pStyle w:val=\"Heading1\"/>";
    assert_eq!(part.matches(link).count(), 1);
    let without = RICH_NUMBERING_XML.replace(link, "");
    let head = &without[..without.find("<w:num w:numId=\"1\"").expect("a num")];
    assert!(part.starts_with(head), "{part}");
    assert!(part.contains(link) && part.contains("%1.%2.%3.%4.%5.%6.%7.%8.%9"));
}

/// Another list of the document changes: the levels of the headings stay as
/// the file spells them.
#[test]
fn a_list_beside_them_changes_nothing() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = toggled(&archive.document, 6, ListSynthesisKind::Number);
    let part = saved(&archive, &doc);
    let link = "<w:pStyle w:val=\"Heading1\"/>";
    assert_eq!(part.matches(link).count(), 1);
    assert!(part.contains(&RICH_NUMBERING_XML[..RICH_NUMBERING_XML.find(link).expect("one")]));
    let without_num = |text: &str| text.matches("<w:num ").count();
    assert_eq!(without_num(&part), without_num(RICH_NUMBERING_XML) + 1);
}

/// Off again: no level names a heading, no style a list, and a part the edit
/// made is the source's again.
#[test]
fn taken_off_the_part_is_as_it_was() {
    let archive = read_docx(&styles_patch_docx()).expect("read");
    let source = entry(&archive, "word/styles.xml");
    let on = archive
        .document
        .try_set_heading_numbers(Some(&numbers("", false)));
    let on = on.expect("a change");
    let bytes = crate::write_docx(&archive, &on).expect("write");
    let again = read_docx(&bytes).expect("read");
    let part = entry(&again, "word/styles.xml");
    let ids: Vec<&str> = (source.split("w:styleId=\"").skip(1))
        .filter_map(|rest| rest.split('"').next())
        .collect();
    for id in ids {
        let (old, new) = (style(&source, id), style(&part, id));
        if new.contains("<w:numPr>") {
            let from = new.find("<w:numPr>").expect("it");
            let to = new.find("</w:numPr>").expect("its end") + "</w:numPr>".len();
            let without = format!("{}{}", &new[..from], &new[to..]);
            let bare = |s: &str| s.replace("<w:pPr></w:pPr>", "");
            assert_eq!(bare(&without), bare(old), "{id}");
        } else {
            assert_eq!(new, old, "{id}");
        }
    }
    let off = again
        .document
        .try_set_heading_numbers(None)
        .expect("a change");
    let bytes = crate::write_docx(&again, &off).expect("write");
    let last = read_docx(&bytes).expect("read");
    assert_eq!(last.document.heading_numbering(), HeadingNumbering::Off);
    assert!(!entry(&last, "word/numbering.xml").contains("<w:pStyle "));
    assert_eq!(markers(&last.document), markers(&archive.document));
}

/// Issue #1398 — a style made from an item of the second level: the list says
/// that the level is the style's, or Word shows its text on the first one.
#[test]
fn a_style_made_from_a_list_item_owns_its_level() {
    let doc = DocumentTree::from_paragraphs(["one", "two"].map(str::to_owned));
    let doc = toggled(
        &toggled(&doc, 0, ListSynthesisKind::Number),
        1,
        ListSynthesisKind::Number,
    );
    let doc = doc.change_list_level_on_range(at(1), at(1), 1);
    let target = RangeTarget {
        path: BlockPath::top(1),
        lo: 0,
        hi: 3,
        mark: true,
    };
    let new = NewStyle {
        id: "Step",
        name: "Step",
        kind: StyleKind::Paragraph,
        based_on: None,
        next: None,
    };
    let made = doc.try_new_style(&[target], &new, None, &SpanStyle::default(), None);
    let made = made.expect("a style");
    let bytes = build_minimal_docx(&made).expect("a package");
    let again = read_docx(&bytes).expect("read");
    assert_eq!(markers(&again.document), markers(&doc));
    let part = entry(&again, "word/numbering.xml");
    assert_eq!(part.matches("<w:pStyle ").count(), 1, "{part}");
    let level = part
        .split("<w:lvl w:ilvl=\"1\">")
        .nth(1)
        .expect("a second level");
    let level = level.split("</w:lvl>").next().expect("its end");
    assert!(level.contains("<w:pStyle w:val=\"Step\"/>"), "{part}");
    let styles = entry(&again, "word/styles.xml");
    assert!(
        style(&styles, "Step").contains("<w:ilvl w:val=\"1\"/>"),
        "{styles}"
    );
}
