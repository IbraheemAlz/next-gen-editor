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

pub(super) fn type_at(e: &mut Engine, at: BridgeLogicalPos, text: &str) {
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
pub(super) fn added<'a>(source: &str, out: &'a str) -> Option<&'a str> {
    let head = source
        .bytes()
        .zip(out.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let more = out.len().checked_sub(source.len())?;
    (out.as_bytes()[head + more..] == source.as_bytes()[head..]).then(|| &out[head..head + more])
}

/// The tags of `xml` with the text behind each, sorted.
fn tokens(xml: &str) -> Vec<&str> {
    let mut all: Vec<&str> = xml.split('<').collect();
    all.sort_unstable();
    all
}

/// Whether `out` is `source` in another order with one more run, "X", as
/// the last one of a content control. A tracked change that ends in there
/// ends in front of the "X", as a change of its own.
fn in_the_control(source: &str, out: &str) -> bool {
    let mut left = tokens(out);
    let cut = left.iter().position(|t| t.starts_with("w:ins w:id=\"2\""));
    if let Some(i) = cut {
        left.remove(i);
        left.retain(|t| *t != "/w:ins>");
        left.push("/w:ins>");
        left.sort_unstable();
    }
    for t in ["/w:r>", "/w:t>", "w:r>", "w:t>X"] {
        let Some(i) = left.iter().position(|l| *l == t) else {
            return false;
        };
        left.remove(i);
    }
    left == tokens(source) && out.contains("X</w:t></w:r></w:sdtContent>")
}

/// Type at every place of the paragraph `<w:p>{inner}</w:p>`, whose text is
/// `text`: the save holds the source and what was typed, and opens as the
/// same document.
fn typing_keeps(what: &str, inner: &str, text: &str) {
    typing_keeps_but(what, inner, text, None);
}

/// [`typing_keeps`]; at `own` a content control ends that takes the text in
/// where the element around it does not.
fn typing_keeps_but(what: &str, inner: &str, text: &str, own: Option<usize>) {
    for place in [Place::Body, Place::Cell] {
        let source = place.body(&format!("<w:p>{inner}</w:p>"));
        let file = docx_with_styles(&source, "");
        let mut e = open(file);
        assert_eq!(place.text(&e), text, "{what}, {place:?}");
        for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            type_at(&mut e, place.at(at as u32), "X");
            let typed = place.text(&e);
            let saved = save(&mut e);
            let out = body_of(&saved);
            let kept = if own == Some(at) {
                in_the_control(&source, &out)
            } else {
                added(&source, &out).is_some_and(|m| m.contains('X'))
            };
            assert!(kept, "{what}, {place:?}, typed at {at}:\n{source}\n{out}");
            let mut again = open(saved);
            assert_eq!(place.text(&again), typed, "{what}, {place:?}, at {at}");
            assert_eq!(body_of(&save(&mut again)), out, "{what}: an unedited save");
            apply(&mut e, Command::Undo);
            assert_eq!(body_of(&save(&mut e)), source, "{what}: undone");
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

/// The file whose paragraph is `inner` in `place`, open.
fn opened(place: Place, inner: &str) -> Engine {
    let source = place.body(&format!("<w:p>{inner}</w:p>"));
    open(docx_with_styles(&source, ""))
}

/// Select `[from, to)` of the paragraph and press Backspace.
fn delete(e: &mut Engine, place: Place, from: u32, to: u32) {
    let (start, end) = (place.at(from), place.at(to));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret });
    let back = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    apply(e, back);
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

/// A content control or a smart tag that begins or ends where a link, a
/// tracked change or a field does stays on its side of it (issue #272).
/// Text typed at the end of a control goes into the control, and not into
/// the link it ends in: only then the control is around the link.
#[test]
fn a_wrapper_keeps_its_side_of_a_link_a_change_and_a_field() {
    let sdt = "<w:sdt><w:sdtPr><w:id w:val=\"5\"/></w:sdtPr><w:sdtContent>";
    let tag = "<w:smartTag w:uri=\"urn:x\" w:element=\"place\">";
    let around = [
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
    let (one, two, six) = (run("one"), run("two"), run("six"));
    for (open, close) in [(sdt, "</w:sdtContent></w:sdt>"), (tag, "</w:smartTag>")] {
        for (start, end) in around {
            for inner in [
                format!("{one}{start}{open}{two}{close}{end}{six}"),
                format!("{one}{open}{start}{two}{end}{close}{six}"),
                format!("{start}{open}{one}{close}{two}{end}{six}"),
                format!("{one}{start}{two}{open}{six}{close}{end}"),
                format!("{open}{start}{one}{end}{two}{close}{six}"),
                format!("{one}{open}{two}{start}{six}{end}{close}"),
            ] {
                let shared = format!("{close}{end}");
                let own = (open == sdt)
                    .then(|| inner.find(&shared))
                    .flatten()
                    .map(|at| inner[..at].matches("<w:t>").count() * 3);
                typing_keeps_but("shared ends", &inner, "onetwosix", own);
            }
        }
    }
}

/// Three and four elements around the same word, in every order the schema
/// allows: a link holds changes and fields, all of them hold wrappers.
#[test]
fn wrappers_between_a_link_a_change_and_a_field_keep_their_places() {
    let link = ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>");
    let ins = (INS, "</w:ins>");
    let field = (
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
         <w:r><w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText></w:r>\
         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
        "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
    );
    let tag = (
        "<w:smartTag w:uri=\"urn:x\" w:element=\"place\">",
        "</w:smartTag>",
    );
    let xml = (
        "<w:customXml w:element=\"a\"><w:customXmlPr><w:attr w:name=\"n\" w:val=\"v\"/></w:customXmlPr>",
        "</w:customXml>",
    );
    for nest in [
        [tag, link, ins],
        [link, tag, ins],
        [link, ins, tag],
        [link, tag, field],
        [ins, tag, field],
        [tag, link, xml],
        [link, tag, xml],
    ] {
        let mut inner = run("two");
        for (open, close) in nest.iter().rev() {
            inner = format!("{open}{inner}{close}");
        }
        typing_keeps(
            "one in the other",
            &format!("{}{inner}{}", run("one"), run("six")),
            "onetwosix",
        );
    }
    let deep = [link, tag, ins, xml, field];
    let mut inner = run("two");
    for (open, close) in deep.iter().rev() {
        inner = format!("{open}{inner}{close}");
    }
    typing_keeps("five", &inner, "two");
    let again = inner.replace("w:id=\"1\"", "w:id=\"2\"");
    typing_keeps("twice", &format!("{inner}{again}"), "twotwo");
}

/// What marked a word goes with the word, and stays around the part of it
/// that is left.
#[test]
fn what_marked_a_word_goes_with_the_word() {
    let marks = [
        (
            "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>",
            "<w:bookmarkEnd w:id=\"3\"/>",
        ),
        (
            "<w:smartTag w:uri=\"urn:x\" w:element=\"place\">",
            "</w:smartTag>",
        ),
        (
            "<mc:AlternateContent><mc:Choice Requires=\"w14\">",
            "</mc:Choice><mc:Fallback><w:r><w:t>two</w:t></w:r></mc:Fallback>\
             </mc:AlternateContent>",
        ),
    ];
    let runs = |left: [&str; 3]| -> String {
        let of = |t: &&str| if t.is_empty() { String::new() } else { run(t) };
        left.iter().map(of).collect()
    };
    for place in [Place::Body, Place::Cell] {
        for (open_tag, close_tag) in marks {
            for (from, to, left) in [
                (3, 6, ["one", "", "six"]),
                (2, 7, ["on", "", "ix"]),
                (3, 7, ["one", "", "ix"]),
                (2, 6, ["on", "", "six"]),
            ] {
                let mut e = opened(place, &around(open_tag, close_tag));
                delete(&mut e, place, from, to);
                let expected = place.body(&format!("<w:p>{}</w:p>", runs(left)));
                assert_eq!(body_of(&save(&mut e)), expected, "{place:?} {from}..{to}");
                apply(&mut e, Command::Undo);
                let source = place.body(&format!("<w:p>{}</w:p>", around(open_tag, close_tag)));
                assert_eq!(body_of(&save(&mut e)), source, "{place:?}: undone");
            }
            for (from, to, left) in [
                (4, 5, ["one", "to", "six"]),
                (3, 5, ["one", "o", "six"]),
                (2, 4, ["on", "wo", "six"]),
                (5, 7, ["one", "tw", "ix"]),
            ] {
                let mut e = opened(place, &around(open_tag, close_tag));
                delete(&mut e, place, from, to);
                let inner = format!(
                    "{}{open_tag}{}{close_tag}{}",
                    run(left[0]),
                    run(left[1]),
                    run(left[2])
                );
                let expected = place.body(&format!("<w:p>{inner}</w:p>"));
                assert_eq!(body_of(&save(&mut e)), expected, "{place:?} {from}..{to}");
            }
        }
    }
}

/// Enter inside a bookmark leaves its two ends in two paragraphs, and
/// Backspace joins them again: the file is the one from before.
#[test]
fn a_bookmark_outlives_enter_and_backspace() {
    let start = "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/>";
    let end = "<w:bookmarkEnd w:id=\"3\"/>";
    for place in [Place::Body, Place::Cell] {
        let inner = around(start, end);
        let mut e = opened(place, &inner);
        let at = place.at(4);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret: at });
        apply(&mut e, Command::SplitParagraph { at: None });
        let split = body_of(&save(&mut e));
        let (first, second) = split.split_once("</w:p>").expect("two paragraphs");
        assert!(first.contains(&format!("{start}{}", run("t"))), "{split}");
        assert!(second.contains(&format!("{}{end}", run("wo"))), "{split}");
        let back = Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        };
        apply(&mut e, back);
        let joined = body_of(&save(&mut e));
        assert_eq!(
            joined,
            place.body(&format!("<w:p>{inner}</w:p>")),
            "{place:?}"
        );
    }
}

/// A run keeps its text elements and everything between them (issue #450).
#[test]
fn a_run_keeps_its_text_elements_and_what_is_between_them() {
    let pr = "<w:rPr><w:b/></w:rPr>";
    for content in [
        "<w:t>one</w:t><w:t>two</w:t>",
        "<w:t>one </w:t><w:t>two</w:t>",
        "<w:t xml:space=\"preserve\">one </w:t><w:t>two</w:t>",
        "<w:t>one</w:t><w:t xml:space=\"preserve\"> two</w:t><w:t>six</w:t>",
        "<w:t xml:space=\"preserve\">one </w:t><w:t>two</w:t><w:tab/><w:t xml:space=\"preserve\">six</w:t>",
        "<w:t>one</w:t><w:tab/><w:t xml:space=\"preserve\">two</w:t>",
        "<w:t>one</w:t><w:br w:clear=\"all\"/><w:t>two</w:t><w:t>six</w:t>",
        "<w:t>one</w:t><w:lastRenderedPageBreak/><w:t>two</w:t>",
        "<w:lastRenderedPageBreak/><w:t>one</w:t><w:t>two</w:t>",
        "<w:t>one</w:t><w:pgNum/>",
        "<w:pgNum/><w:t>one</w:t><w:pgNum/><w:dayShort/><w:t>two</w:t>",
        "<w:t>one</w:t><w:t/><w:t>two</w:t>",
        "<w:t>one</w:t><w:t></w:t><w:t>two</w:t>",
        "<w:t></w:t><w:t>one</w:t>",
        "<w:t>one</w:t>\n  <w:t>two</w:t>\n  <w:t>six</w:t>\n",
        "<w:t>one</w:t><w:t  xml:space = 'preserve'>two</w:t>",
    ] {
        let mut text = String::new();
        let mut rest = content;
        while let Some(i) = rest.find('<') {
            rest = &rest[i..];
            if rest.starts_with("<w:tab/>") {
                text.push('\t');
            } else if rest.starts_with("<w:br ") {
                text.push('\u{2028}');
            }
            let end = rest.find('>').expect("a tag") + 1;
            let words = &rest[end..];
            let words = &words[..words.find('<').unwrap_or(words.len())];
            if rest.starts_with("<w:t>") || rest.starts_with("<w:t ") {
                text.push_str(words);
            }
            rest = &rest[end..];
        }
        typing_keeps(content, &format!("<w:r>{pr}{content}</w:r>"), &text);
        let inner = format!("{}<w:r>{content}</w:r>{}", run("AB"), run("CD"));
        typing_keeps(content, &inner, &format!("AB{text}CD"));
        let deleted = content
            .replace("<w:t", "<w:delText")
            .replace("/w:t>", "/w:delText>");
        if !deleted.contains("<w:delTextab") {
            let del = INS.replace("w:ins", "w:del");
            let inner = format!(
                "{}{del}<w:r>{deleted}</w:r></w:del>{}",
                run("AB"),
                run("CD")
            );
            let mut e = opened(Place::Body, &inner);
            type_at(&mut e, Place::Body.at(0), "X");
            let out = body_of(&save(&mut e));
            assert_eq!(
                out,
                format!("<w:p>{inner}</w:p>").replacen(">AB<", ">XAB<", 1)
            );
        }
    }
}

/// A run with hyphens as letters and as elements keeps each as it is
/// written (issue #458).
#[test]
fn hyphens_keep_their_spelling_one_by_one() {
    for content in [
        "<w:t>a\u{AD}b</w:t><w:softHyphen/><w:t>c</w:t>",
        "<w:softHyphen/><w:t>a\u{AD}b\u{2011}c</w:t><w:noBreakHyphen/>",
        "<w:t>a</w:t><w:softHyphen /><w:t>b</w:t><w:noBreakHyphen/><w:t>c</w:t>",
        "<w:t>a\u{2011}\u{AD}b</w:t>",
    ] {
        let text = content
            .replace("<w:softHyphen/>", "\u{AD}")
            .replace("<w:softHyphen />", "\u{AD}")
            .replace("<w:noBreakHyphen/>", "\u{2011}")
            .replace("<w:t>", "")
            .replace("</w:t>", "");
        let inner = format!("<w:r>{content}</w:r>");
        typing_keeps(content, &inner, &text);
        /* One that is typed is an element, whatever the others are. */
        for (typed, element) in [
            ("\u{AD}", "<w:softHyphen/>"),
            ("\u{2011}", "<w:noBreakHyphen/>"),
        ] {
            let mut e = opened(Place::Body, &inner);
            type_at(&mut e, Place::Body.at(text.len() as u32), typed);
            let expected = format!("<w:p><w:r>{content}{element}</w:r></w:p>");
            assert_eq!(body_of(&save(&mut e)), expected, "{content}");
            let mut e = opened(Place::Body, &inner);
            type_at(
                &mut e,
                Place::Body.at(text.len() as u32),
                &format!("x{typed}y"),
            );
            let out = body_of(&save(&mut e));
            assert!(
                out.contains(&format!("{element}<w:t>y</w:t></w:r>")),
                "{out}"
            );
        }
    }
}

/// A phonetic guide over the word `base`, as Word writes one.
fn guide(base: &str) -> String {
    format!(
        "<w:r><w:rPr><w:rFonts w:hint=\"eastAsia\"/></w:rPr><w:ruby><w:rubyPr>\
         <w:rubyAlign w:val=\"distributeSpace\"/><w:hps w:val=\"10\"/><w:hpsRaise w:val=\"18\"/>\
         <w:hpsBaseText w:val=\"21\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr>\
         <w:rt><w:r w:rsidR=\"00A1\"><w:rPr><w:sz w:val=\"10\"/></w:rPr><w:t>up</w:t></w:r></w:rt>\
         <w:rubyBase><w:r w:rsidR=\"00A2\"><w:rPr><w:b/></w:rPr><w:t>{base}</w:t></w:r></w:rubyBase>\
         </w:ruby></w:r>"
    )
}

/// The word under a phonetic guide is the paragraph's text, the small text
/// is not, and an edit beside it keeps both (issue #450).
#[test]
fn a_phonetic_guide_stays_over_its_word() {
    let (one, six) = (run("one"), run("six"));
    let word = guide("two");
    typing_keeps("a guide", &format!("{one}{word}{six}"), "onetwosix");
    typing_keeps("only a guide", &word, "two");
    typing_keeps("two guides", &format!("{word}{}", guide("six")), "twosix");
    for (open_tag, close_tag) in [
        ("<w:hyperlink w:anchor=\"x\">", "</w:hyperlink>"),
        (INS, "</w:ins>"),
        ("<w:fldSimple w:instr=\" AUTHOR \">", "</w:fldSimple>"),
        (
            "<w:smartTag w:uri=\"urn:x\" w:element=\"place\">",
            "</w:smartTag>",
        ),
    ] {
        let inner = format!("{one}{open_tag}{word}{close_tag}{six}");
        typing_keeps("a guide in it", &inner, "onetwosix");
        let more = format!("{one}{open_tag}{word}{six}{close_tag}");
        typing_keeps("a guide at its start", &more, "onetwosix");
    }
    let base = run("two");
    let marked = word.replace(
        "<w:rubyBase><w:r ",
        "<w:rubyBase><w:bookmarkStart w:id=\"1\" w:name=\"b\"/><w:bookmarkEnd w:id=\"1\"/><w:r ",
    );
    typing_keeps("a mark in it", &format!("{marked}{base}"), "twotwo");
    let pretty = word.replace("><", ">\n<");
    typing_keeps("pretty", &format!("{one}{pretty}{six}"), "onetwosix");
}

/// A guide beside other text of its run, as nobody writes one: none of the
/// run's text is lost, nor does the small text show.
#[test]
fn a_guide_inside_a_run_of_text_leaves_the_text() {
    for (inner, text) in [
        ("<w:t>a</w:t>{}<w:t>b</w:t>", "atwob"),
        ("{}<w:t>b</w:t>", "twob"),
        ("<w:t>a</w:t>{}", "atwo"),
        ("<w:tab/>{}", "\ttwo"),
    ] {
        let word = guide("two");
        let from = word.find("<w:ruby>").expect("a guide");
        let to = word.rfind("</w:r>").expect("its run");
        let content = inner.replace("{}", &word[from..to]);
        for place in [Place::Body, Place::Cell] {
            let mut e = opened(place, &format!("{}<w:r>{content}</w:r>", run("x")));
            assert_eq!(place.text(&e), format!("x{text}"), "{inner}, {place:?}");
            type_at(&mut e, place.at(1), "X");
            let again = open(save(&mut e));
            assert_eq!(
                place.text(&again),
                format!("xX{text}"),
                "{inner}, {place:?}"
            );
        }
    }
}

/// What Word hides as the code of a field stays hidden and in its place when
/// the model holds no such field (issue #466): the field goes on behind the
/// paragraph, lies across the end of an element, never ends, has no name.
#[test]
fn field_code_stays_where_it_is() {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let (begin, separate, end) = (mark("begin"), mark("separate"), mark("end"));
    let code = "<w:r><w:instrText xml:space=\"preserve\"> AUTHOR </w:instrText></w:r>";
    let block = |inner: &str| {
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"w14\">{inner}</mc:Choice>\
             <mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
            run("old")
        )
    };
    let (one, two, six) = (run("one"), run("two"), run("six"));
    let link = format!("<w:hyperlink w:anchor=\"x\">{two}</w:hyperlink>");
    let place = "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/><w:bookmarkEnd w:id=\"3\"/>";
    for (inner, text) in [
        (
            format!("{one}{}{six}", block(&format!("{begin}{code}"))),
            "one",
        ),
        (block(&format!("{begin}{code}")), ""),
        (format!("{one}{begin}{code}"), "one"),
        (format!("{one}{begin}{code}{separate}{two}"), "onetwo"),
        (
            format!("{one}{begin}{code}{separate}{place}{link}"),
            "onetwo",
        ),
        (
            format!("{one}{begin}{separate}{place}{link}{end}{six}"),
            "onetwosix",
        ),
        (format!("{one}{begin}{separate}{end}{six}"), "onesix"),
        (
            format!(
                "{one}{}{six}",
                block(&format!("{begin}{code}{separate}{two}"))
            ),
            "onetwosix",
        ),
        (
            format!(
                "{one}{}{end}{six}",
                block(&format!("{begin}{code}{separate}"))
            ),
            "onesix",
        ),
        (
            format!(
                "{one}{}{separate}{end}{six}",
                block(&format!("{begin}{code}"))
            ),
            "onesix",
        ),
    ] {
        typing_keeps(&inner, &inner, text);
        let on = format!("{inner}</w:p><w:p>{six}{end}{one}");
        typing_keeps("a second paragraph", &on, text);
    }
}

/// A simple field with nothing to show (a merge field without data, one
/// nobody has updated yet) has no place in the text, but its element stays.
#[test]
fn a_simple_field_without_a_result_stays() {
    let (one, two, six) = (run("one"), run("two"), run("six"));
    let bare = "<w:r><w:rPr><w:b/></w:rPr><w:t></w:t></w:r>";
    let place = "<w:bookmarkStart w:id=\"3\" w:name=\"Here\"/><w:bookmarkEnd w:id=\"3\"/>";
    let deep = format!("<w:smartTag w:uri=\"u\" w:element=\"e\">{bare}</w:smartTag>{place}");
    for inside in ["", bare, "<w:r/>", place, &deep] {
        for instr in [" MERGEFIELD Name ", ""] {
            let field = format!("<w:fldSimple w:instr=\"{instr}\">{inside}</w:fldSimple>");
            typing_keeps(&field, &format!("{one}{field}{six}"), "onesix");
            typing_keeps(&field, &format!("{one}{field}{place}{field}"), "one");
            typing_keeps(&field, &field, "");
            for (open, close) in [
                ("<w:hyperlink w:anchor=\"Here\">", "</w:hyperlink>"),
                ("<w:smartTag w:uri=\"v\" w:element=\"f\">", "</w:smartTag>"),
            ] {
                let first = format!("{one}{open}{field}{two}{close}{six}");
                typing_keeps(&first, &first, "onetwosix");
                let last = format!("{one}{open}{two}{field}{close}{six}");
                typing_keeps(&last, &last, "onetwosix");
            }
        }
    }
}

/// What a change says beside who made it and when (issue #306).
const DATE_UTC: &str = "xmlns:w16du=\"http://schemas.microsoft.com/office/word/2023/wordml/word16du\" w16du:dateUtc=\"2025-12-31T21:00:00Z\"";
const WHO: &str = "w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\"";

/// The ids of the changes in `xml`, in order.
fn change_ids(xml: &str) -> Vec<&str> {
    xml.split("<w:")
        .filter(|t| {
            let name = t.split([' ', '>']).next();
            name.is_some_and(|n| ["ins", "del", "rPrChange"].contains(&n))
        })
        .map(|t| {
            let id = t.split_once("w:id=\"").expect("an id").1;
            id.split('"').next().expect("its end")
        })
        .collect()
}

#[test]
fn a_tracked_change_keeps_every_attribute_of_its_start_tag() {
    for name in ["ins", "del", "moveFrom", "moveTo"] {
        for attrs in [
            format!("w:id=\"7\" {WHO} {DATE_UTC}"),
            format!("w:userId=\"x &amp; y\" {WHO} w:id=\"7\""),
            "w:id='7'  w:date='2026-01-01T00:00:00Z'\n w:author='A' ".to_string(),
        ] {
            let open = format!("<w:{name} {attrs}>");
            let mut inner = around(&open, &format!("</w:{name}>"));
            if name == "del" {
                inner = inner.replace("<w:t>two</w:t>", "<w:delText>two</w:delText>");
            }
            typing_keeps(&open, &inner, "onetwosix");
        }
    }
    /* The change of a paragraph's mark, beside the mark's own formatting. */
    let mark = format!(
        "<w:pPr><w:rPr><w:ins w:id=\"7\" {WHO} {DATE_UTC}/><w:i/></w:rPr></w:pPr>{}",
        run("one")
    );
    typing_keeps("a mark", &mark, "one");
}

/// Two pieces of one change each say all of it, and no two have one id.
#[test]
fn a_change_cut_in_two_keeps_its_attributes_on_both_pieces() {
    let open = format!("<w:ins w:id=\"7\" {WHO} {DATE_UTC}>");
    for place in [Place::Body, Place::Cell] {
        let inner = around(&open, "</w:ins>");
        let mut e = opened(place, &inner);
        let at = place.at(4);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret: at });
        apply(&mut e, Command::SplitParagraph { at: None });
        let split = body_of(&save(&mut e));
        assert_eq!(split.matches(DATE_UTC).count(), 2, "{split}");
        assert_eq!(change_ids(&split), ["7", "8"], "{split}");
        apply(
            &mut e,
            Command::DeleteAtCaret {
                forward: false,
                by_word: false,
            },
        );
        let joined = body_of(&save(&mut e));
        assert_eq!(joined, place.body(&format!("<w:p>{inner}</w:p>")));
    }
}

/// Formatting the paragraph's mark writes its `<w:rPr>` again, not the
/// changes in it.
#[test]
fn the_changes_of_a_mark_keep_theirs_when_the_mark_is_formatted() {
    let ins = format!("<w:ins w:id=\"7\" {WHO} {DATE_UTC}/>");
    let was =
        format!("<w:rPrChange w:id=\"9\" {WHO} {DATE_UTC}><w:rPr><w:i/></w:rPr></w:rPrChange>");
    let inner = format!("<w:pPr><w:rPr>{ins}{was}</w:rPr></w:pPr>{}", run("one"));
    let mut e = opened(Place::Body, &format!("{inner}</w:p><w:p>{}", run("two")));
    let range = BridgeLogicalRange {
        start: Place::Body.at(0),
        end: BridgeLogicalPos {
            path: BridgeBlockPath {
                steps: vec![BridgePathStep::Block { idx: 1 }],
            },
            offset: 0,
        },
    };
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: Some(range),
            attrs: bridge::TextAttrsPatch {
                bold: Some(true),
                ..Default::default()
            },
        },
    );
    let out = body_of(&save(&mut e));
    let (mark, _) = out.split_once("</w:pPr>").expect("a mark");
    assert_eq!(
        mark,
        format!("<w:p><w:pPr><w:rPr>{ins}<w:b/><w:bCs/>{was}</w:rPr>")
    );
}

/// A change without an id gets one, and keeps the rest.
#[test]
fn a_change_without_an_id_gets_one() {
    let inner = around(&format!("<w:ins w:userId=\"x\" {WHO}>"), "</w:ins>");
    let mut e = opened(Place::Body, &inner);
    type_at(&mut e, Place::Body.at(0), "X");
    let out = body_of(&save(&mut e));
    assert!(
        out.contains(&format!("<w:ins w:id=\"1\" w:userId=\"x\" {WHO}>")),
        "{out}"
    );
}

/// A row that was inserted, given a height.
#[test]
fn the_change_of_a_row_keeps_its_attributes_when_the_row_changes() {
    for name in ["ins", "del"] {
        let change = format!("<w:{name} w:id=\"7\" {WHO} {DATE_UTC}/>");
        let row = |tr_pr: &str| {
            let table = Place::Cell.body(&format!("<w:p>{}</w:p>", run("one")));
            table.replace("<w:tr>", &format!("<w:tr><w:trPr>{tr_pr}</w:trPr>"))
        };
        let mut e = open(docx_with_styles(&row(&change), ""));
        let table_path = BridgeBlockPath {
            steps: vec![BridgePathStep::Block { idx: 0 }],
        };
        let rows = bridge::TableRowsPatch {
            height: Some(bridge::TableRowHeight::Exactly { points: 30.0 }),
            ..Default::default()
        };
        let patch = bridge::TablePropertiesPatch {
            rows: Some(rows),
            ..Default::default()
        };
        apply(&mut e, Command::SetTableProperties { table_path, patch });
        let height = "<w:trHeight w:val=\"600\" w:hRule=\"exact\"/>";
        assert_eq!(body_of(&save(&mut e)), row(&format!("{height}{change}")));
    }
}

/// Issue #290 — between two runs, elements the editor does not know, that hold
/// nothing, or that are written in the long form.
#[test]
fn what_stands_between_two_runs_stays_there() {
    let alt = "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
               <mc:Choice xmlns:acme=\"urn:acme\" Requires=\"acme\"><acme:x/></mc:Choice>\
               <mc:Fallback/></mc:AlternateContent>";
    for x in [
        "<!-- a note --><?acme x?>",
        "<acme:empty xmlns:acme=\"urn:acme\" a='1' />",
        "<acme:note xmlns:acme=\"urn:acme\">said <b>twice</b></acme:note>",
        alt,
        "<w:bookmarkStart w:id=\"4\" w:name=\"Here\"></w:bookmarkStart><w:bookmarkEnd w:id=\"4\"></w:bookmarkEnd>",
        "<w:proofErr w:type=\"spellStart\"></w:proofErr><w:r w:rsidR=\"00AA11BB\"></w:r><w:r/>",
        "<w:smartTag w:uri=\"urn:x\" w:element=\"place\"/><w:customXml w:element=\"place\"></w:customXml>",
        "<w:subDoc xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId77\"/>",
    ] {
        let (a, b) = (run("a"), run("b"));
        for inner in [format!("{x}{a}{b}"), format!("{a}\n{x} {b}{x}")] {
            typing_keeps(x, &inner, "ab");
        }
    }
    let foreign = around("<acme:g xmlns:acme=\"urn:acme\"> ", "\n</acme:g>");
    typing_keeps("an element around a run", &foreign, "onetwosix");
    let control = around(
        "<w:sdt><!-- head --><w:sdtPr><w:id w:val=\"5\"/></w:sdtPr><?acme x?><w:sdtContent><!-- in -->",
        "</w:sdtContent><!-- tail --></w:sdt>",
    );
    typing_keeps("comments in a control", &control, "onetwosix");
}
