//! Issue #1189 — the phonetic guide of a copied word on its way: its own
//! markup and nothing else.

use super::*;
use crate::test_fixtures::docx_of;
use engine::html_object::{ObjectReader, ObjectWriter};
use engine::{Block, Paragraph};

const HEAD: &str = "<w:document \
    xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><w:body><w:p>";
const TAIL: &str = "</w:p></w:body></w:document>";

fn doc() -> DocumentTree {
    DocumentTree::from_blocks([Block::Paragraph(Paragraph {
        text: "x".into(),
        ..Default::default()
    })])
}

fn pasted(inner: &str) -> Option<String> {
    let doc = doc();
    let main = format!("{HEAD}{inner}{TAIL}");
    let open = ObjectPaster::new(&doc).guide(main.as_bytes())?;
    Some(String::from_utf8(open).expect("utf-8"))
}

const LOOK: &str = "<w:rubyPr><w:rubyAlign w:val=\"distributeSpace\"/><w:hps w:val=\"10\"/>\
    <w:hpsRaise w:val=\"18\"/><w:hpsBaseText w:val=\"21\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr>";
const SMALL: &str = "<w:rt><w:r><w:rPr><w:rFonts w:hint=\"eastAsia\"/><w:b/><w:sz w:val=\"10\"/>\
    </w:rPr><w:t xml:space=\"preserve\">a &amp; b</w:t><w:tab/></w:r></w:rt>";

fn open(look: &str, small: &str) -> String {
    format!("<w:r><w:rPr><w:i/></w:rPr><w:ruby>{look}{small}<w:rubyBase>")
}

fn close() -> &'static str {
    std::str::from_utf8(ruby::CLOSE).expect("text")
}

#[test]
fn a_guide_comes_back_as_it_left() {
    let guide = open(LOOK, SMALL);
    let doc = doc();
    let copier = ObjectCopier::new(&doc, &StoryPart::Body);
    let payload = copier.guide(guide.as_bytes()).expect("it travels");
    let back = ObjectPaster::new(&doc).guide(&payload).expect("a guide");
    assert_eq!(String::from_utf8(back).expect("utf-8"), guide);
    /* Neither is anything else. */
    assert!(copier.guide(b"<w:sdt><w:sdtContent>").is_none());
    assert!(ObjectPaster::new(&doc).control(&payload).is_none());
}

#[test]
fn a_payload_is_one_guide_without_a_word_or_none() {
    let one = open(LOOK, SMALL) + close();
    assert!(pasted(&one).is_some());
    let word = "<w:r><w:t>more</w:t></w:r>";
    for bad in [
        String::new(),
        word.to_string(),
        one.clone() + &one,
        "<w:r><w:ruby/></w:r>".to_string(),
        "<w:r><w:ruby><w:rubyBase/></w:ruby></w:r>".to_string(),
        "<w:r><w:ruby>".to_string(),
        open(LOOK, SMALL) + &one + close(),
        "<w:r><w:ruby>".repeat(5_000),
    ] {
        let there = pasted(&bad);
        let harmless = there.as_deref().is_none_or(|open| {
            open.starts_with("<w:r>")
                && open.ends_with("<w:rubyBase>")
                && open.matches("<w:ruby>").count() == 1
                && !open.contains("more")
        });
        assert!(harmless, "{bad:.300}: {there:?}");
    }
    let doc = doc();
    let read = |bytes: &[u8]| ObjectPaster::new(&doc).guide(bytes);
    let whole = format!("{HEAD}{one}{TAIL}");
    for bytes in [
        &whole.as_bytes()[..whole.len() / 2],
        b"",
        one.as_bytes(),
        &[0xFF, 0xFE, 0],
        &docx_of(&whole, &[], &[]),
    ] {
        assert_eq!(read(bytes), None);
    }
}

/// Of a forged one what a guide can say, and no more.
#[test]
fn what_is_no_guide_stays_out() {
    let evil = "<w:rt><w:ins w:id=\"1\"><w:r><w:t>evil</w:t></w:r></w:ins>\
        <w:hyperlink r:id=\"rId9\"><w:r><w:t>evil</w:t></w:r></w:hyperlink>\
        <w:r onclick=\"evil\" r:id=\"rId9\"><w:rPr><w:b/><w:t>evil</w:t><a:blip r:embed=\"rId9\"/></w:rPr>\
        <w:t>up</w:t><w:drawing><a:blip r:embed=\"rId9\"/></w:drawing><w:object/>\
        <w:instrText>evil</w:instrText><w:commentReference w:id=\"4\"/>\
        <w:footnoteReference w:id=\"4\"/><w:br w:type=\"page\"/></w:r></w:rt>";
    let look = LOOK.replace("</w:rubyPr>", "<w:dirty/><w:pict/></w:rubyPr>");
    let there = pasted(&(open(&look, evil) + close())).expect("a guide");
    assert!(there.contains("<w:t>up</w:t>"), "{there}");
    for what in [
        "evil",
        "rId9",
        "blip",
        "drawing",
        "object",
        "Reference",
        "pict",
        "w:ins",
    ] {
        assert!(!there.contains(what), "{what}: {there}");
    }
    let guide = engine::phonetic_guide::PhoneticGuide::read(there.as_bytes());
    assert_eq!(guide.expect("a guide").text().trim_end(), "up");
}
