//! What stands around and between the words of a paragraph is still there
//! after an edit beside it (issues #151 / #272 / #450 / #458 / #466).

use super::own_formatting_tests::{apply, open, part, save};
use super::*;
use format_docx::test_fixtures::docx_with_styles;

fn body_of(bytes: &[u8]) -> String {
    let xml = part(bytes, "word/document.xml");
    let from = xml.find("<w:body>").expect("a body") + 8;
    let to = xml.rfind("<w:sectPr").expect("a section");
    xml[from..to].to_string()
}

fn type_at(e: &mut Engine, para: u32, offset: u32, text: &str) {
    let at = bpos_top(para, offset);
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

#[test]
fn explore() {
    let r = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let cases: Vec<(&str, String)> = vec![
        ("bookmark word", format!("{}<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>{}<w:bookmarkEnd w:id=\"3\"/>{}", r("one"), r("two"), r("six"))),
        ("empty bookmark", format!("{}<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/><w:bookmarkEnd w:id=\"3\"/>{}", r("one"), r("two"))),
        ("smartTag", format!("{}<w:smartTag w:uri=\"urn:x\" w:element=\"place\"><w:smartTagPr><w:attr w:name=\"a\" w:val=\"b\"/></w:smartTagPr>{}</w:smartTag>{}", r("one"), r("two"), r("six"))),
        ("customXml", format!("{}<w:customXml w:uri=\"urn:x\" w:element=\"place\"><w:customXmlPr><w:placeholder w:val=\"p\"/></w:customXmlPr>{}</w:customXml>{}", r("one"), r("two"), r("six"))),
        ("empty smartTag", format!("{}<w:smartTag w:uri=\"urn:x\" w:element=\"place\"/>{}", r("one"), r("two"))),
        ("empty customXml", format!("{}<w:customXml w:uri=\"urn:x\" w:element=\"place\"/>{}", r("one"), r("two"))),
        ("empty sdt", format!("{}<w:sdt><w:sdtPr><w:id w:val=\"5\"/></w:sdtPr><w:sdtContent/></w:sdt>{}", r("one"), r("two"))),
        ("ruby", format!("{}<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"10\"/><w:hpsRaise w:val=\"18\"/><w:hpsBaseText w:val=\"21\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr><w:rt><w:r><w:t>up</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>base</w:t></w:r></w:rubyBase></w:ruby></w:r>{}", r("one"), r("two"))),
        ("two t", "<w:r><w:t>one</w:t><w:t>two</w:t></w:r>".to_string()),
        ("two t + space", "<w:r><w:t xml:space=\"preserve\">one </w:t><w:t>two</w:t></w:r>".to_string()),
        ("br clear", "<w:r><w:t>one</w:t><w:br w:type=\"textWrapping\" w:clear=\"all\"/><w:t>two</w:t></w:r>".to_string()),
        ("dir > link", format!("{}<w:dir w:val=\"rtl\"><w:hyperlink w:anchor=\"x\">{}</w:hyperlink></w:dir>{}", r("one"), r("two"), r("six"))),
        ("link > dir", format!("{}<w:hyperlink w:anchor=\"x\"><w:dir w:val=\"rtl\">{}</w:dir></w:hyperlink>{}", r("one"), r("two"), r("six"))),
        ("bdo > ins", format!("{}<w:bdo w:val=\"rtl\"><w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">{}</w:ins></w:bdo>{}", r("one"), r("two"), r("six"))),
        ("ins > bdo", format!("{}<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\"><w:bdo w:val=\"rtl\">{}</w:bdo></w:ins>{}", r("one"), r("two"), r("six"))),
        ("dir > field", format!("{}<w:dir w:val=\"rtl\"><w:fldSimple w:instr=\" PAGE \">{}</w:fldSimple></w:dir>{}", r("one"), r("2"), r("six"))),
        ("field > dir", format!("{}<w:fldSimple w:instr=\" PAGE \"><w:dir w:val=\"rtl\">{}</w:dir></w:fldSimple>{}", r("one"), r("2"), r("six"))),
        ("mixed hyphens", "<w:r><w:t>a\u{ad}b</w:t><w:softHyphen/><w:t>c</w:t></w:r>".to_string()),
        ("literal hyphens", "<w:r><w:t>a\u{ad}b</w:t></w:r>".to_string()),
        ("AC field", format!("{}<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice Requires=\"w14\"><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> DATE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>{}", r("one"), r("two"), r("old"), r("six"))),
        ("AC field, no separate", format!("{}<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice Requires=\"w14\"><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> DATE </w:instrText></w:r></mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>{}", r("one"), r("old"), r("six"))),
    ];
    for (name, inner) in &cases {
        let source = format!("<w:p>{inner}</w:p>");
        println!("== {name}\n   {source}");
        let len = {
            let e = open(docx_with_styles(&source, ""));
            let p = e.undo.current().nth_paragraph(0).unwrap().clone();
            println!("   text {:?}", p.text);
            p.text.len() as u32
        };
        for at in 0..=len {
            let mut e = open(docx_with_styles(&source, ""));
            if !e
                .undo
                .current()
                .nth_paragraph(0)
                .unwrap()
                .text
                .is_char_boundary(at as usize)
            {
                continue;
            }
            type_at(&mut e, 0, at, "X");
            let out = body_of(&save(&mut e));
            /* The bytes the source and the result share at both ends. */
            let head = source
                .bytes()
                .zip(out.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let tail = source.as_bytes()[head..]
                .iter()
                .rev()
                .zip(out.as_bytes()[head..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let lost = source.len() - head - tail;
            println!(
                "   {at}: rewritten {lost}{}",
                if lost > 0 {
                    format!(" {out}")
                } else {
                    String::new()
                }
            );
        }
    }
}
