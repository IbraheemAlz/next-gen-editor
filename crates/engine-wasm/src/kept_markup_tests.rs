//! What stands around and between the words of a paragraph is still there
//! after an edit beside it (issues #151 / #272 / #450 / #458 / #466): text
//! typed anywhere in the paragraph is the only thing a save adds.

use super::own_formatting_tests::{apply, open, part, save};
use super::*;
use format_docx::test_fixtures::docx_with_styles;

/// Where the paragraph under test stands.
#[derive(Clone, Copy, Debug)]
enum Place {
    Body,
    Cell,
}

impl Place {
    fn body(self, para: &str) -> String {
        match self {
            Place::Body => para.to_string(),
            Place::Cell => format!(
                "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>\
                 <w:tblGrid><w:gridCol w:w=\"9000\"/></w:tblGrid>\
                 <w:tr><w:tc><w:tcPr><w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr>{para}</w:tc>\
                 </w:tr></w:tbl><w:p/>"
            ),
        }
    }

    fn at(self, offset: u32) -> BridgeLogicalPos {
        let mut steps = vec![BridgePathStep::Block { idx: 0 }];
        if matches!(self, Place::Cell) {
            steps.push(BridgePathStep::Cell { row: 0, col: 0 });
            steps.push(BridgePathStep::Block { idx: 0 });
        }
        BridgeLogicalPos {
            path: BridgeBlockPath { steps },
            offset,
        }
    }

    fn text(self, e: &Engine) -> String {
        let path = bridge_path_to_engine(&self.at(0).path);
        let doc = e.undo.current();
        doc.paragraph_at_path(&path).expect("there").text.clone()
    }
}

fn body_of(bytes: &[u8]) -> String {
    let xml = part(bytes, "word/document.xml");
    let from = xml.find("<w:body>").expect("a body") + 8;
    let to = xml.rfind("<w:sectPr").expect("a section");
    xml[from..to].to_string()
}

fn type_at(e: &mut Engine, at: BridgeLogicalPos, text: &str) {
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(e, Command::SetSelection { range, caret: at });
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    );
}

/// What `out` holds more than `source`, when it is `source` with something
/// put in at one place.
fn added<'a>(source: &str, out: &'a str) -> Option<&'a str> {
    let head = source
        .bytes()
        .zip(out.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let more = out.len().checked_sub(source.len())?;
    (out.as_bytes()[head + more..] == source.as_bytes()[head..]).then(|| &out[head..head + more])
}

/// Type at every place of the paragraph `<w:p>{inner}</w:p>`, whose text is
/// `text`: the save holds the source and what was typed, and opens as the
/// same document.
fn typing_keeps(what: &str, inner: &str, text: &str) {
    for place in [Place::Body, Place::Cell] {
        let source = place.body(&format!("<w:p>{inner}</w:p>"));
        let file = docx_with_styles(&source, "");
        assert_eq!(place.text(&open(file.clone())), text, "{what}, {place:?}");
        for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            let mut e = open(file.clone());
            type_at(&mut e, place.at(at as u32), "X");
            let typed = place.text(&e);
            let saved = save(&mut e);
            let out = body_of(&saved);
            let more = added(&source, &out);
            assert!(
                more.is_some_and(|m| m.contains('X')),
                "{what}, {place:?}, typed at {at}:\n{source}\n{out}"
            );
            let mut again = open(saved);
            assert_eq!(place.text(&again), typed, "{what}, {place:?}, at {at}");
            assert_eq!(body_of(&save(&mut again)), out, "{what}: an unedited save");
        }
    }
}

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

/// `open` and `close` around the second of three runs.
fn around(open: &str, close: &str) -> String {
    let (one, two, six) = (run("one"), run("two"), run("six"));
    format!("{one}{open}{two}{close}{six}")
}

const INS: &str = "<w:ins w:id=\"1\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\">";

#[test]
fn bookmarks_stay_where_they_are() {
    let start = "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>";
    let end = "<w:bookmarkEnd w:id=\"3\"/>";
    typing_keeps("around a word", &around(start, end), "onetwosix");
    let place = format!("{}{start}{end}{}", run("one"), run("two"));
    typing_keeps("a place", &place, "onetwo");
    let inside = format!(
        "<w:hyperlink w:anchor=\"Here\">{}{start}{}{end}</w:hyperlink>{}",
        run("one"),
        run("two"),
        run("six")
    );
    typing_keeps("in a link", &inside, "onetwosix");
    let other = "<w:bookmarkStart w:id=\"4\" w:name=\"There\"/>";
    let crossing = format!(
        "{start}{}{other}{}{end}{}<w:bookmarkEnd w:id=\"4\"/>",
        run("one"),
        run("two"),
        run("six")
    );
    typing_keeps("one over the other", &crossing, "onetwosix");
    /* The end stands in the next paragraph. */
    typing_keeps("a start alone", &around(start, ""), "onetwosix");
}

#[test]
fn smart_tags_and_custom_xml_stay_around_their_text() {
    let tag = "<w:smartTag w:uri=\"urn:x\" w:element=\"place\">";
    let tag_pr = "<w:smartTagPr><w:attr w:name=\"a\" w:val=\"b\"/></w:smartTagPr>";
    let xml = "<w:customXml w:uri=\"urn:x\" w:element=\"place\">";
    let xml_pr = "<w:customXmlPr><w:placeholder w:val=\"p\"/></w:customXmlPr>";
    for (open, close) in [
        (tag.to_string(), "</w:smartTag>"),
        (format!("{tag}{tag_pr}"), "</w:smartTag>"),
        (xml.to_string(), "</w:customXml>"),
        (format!("{xml}{xml_pr}"), "</w:customXml>"),
    ] {
        typing_keeps(&open, &around(&open, close), "onetwosix");
        /* One in the other, both around the same word. */
        let (more, end) = (format!("{open}{xml}"), format!("</w:customXml>{close}"));
        typing_keeps(&more, &around(&more, &end), "onetwosix");
    }
    for name in ["smartTag", "customXml"] {
        let empty = format!("<w:{name} w:uri=\"urn:x\" w:element=\"place\"/>");
        let inner = format!("{}{empty}{}", run("one"), run("two"));
        typing_keeps(&empty, &inner, "onetwo");
    }
}

/// `<w:dir>` and `<w:bdo>` around a link, a field and a tracked change and
/// the other way round (issue #458).
#[test]
fn a_direction_wrapper_keeps_its_side_of_a_link_a_field_and_a_change() {
    let wrappers = [
        ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>"),
        (INS, "</w:ins>"),
        ("<w:fldSimple w:instr=\" AUTHOR \">", "</w:fldSimple>"),
        (
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
            "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        ),
    ];
    for (dir, end_dir, open_char) in [
        ("<w:dir w:val=\"rtl\">", "</w:dir>", '\u{202b}'),
        ("<w:bdo w:val=\"rtl\">", "</w:bdo>", '\u{202e}'),
    ] {
        let text = format!("one{open_char}two\u{202c}six");
        for (open, close) in wrappers {
            let outside = around(&format!("{dir}{open}"), &format!("{close}{end_dir}"));
            typing_keeps(&format!("{dir} around {open}"), &outside, &text);
            let inside = around(&format!("{open}{dir}"), &format!("{end_dir}{close}"));
            typing_keeps(&format!("{dir} in {open}"), &inside, &text);
        }
        let mark = "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>";
        let end = "<w:bookmarkEnd w:id=\"3\"/>";
        let outside = around(&format!("{mark}{dir}"), &format!("{end_dir}{end}"));
        typing_keeps("a bookmark around it", &outside, &text);
        let inside = around(&format!("{dir}{mark}"), &format!("{end}{end_dir}"));
        typing_keeps("a bookmark in it", &inside, &text);
    }
}
