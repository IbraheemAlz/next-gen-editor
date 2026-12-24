//! Issue #1095 — fields brought up to date (F9) and field codes changed with
//! review mode on: the old result deleted, the new one inserted, inside the
//! field, through the whole life of a record ([`crate::review_record_tests`]).

use crate::review_record_tests::{A4, check, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use crate::*;
use engine::RevisionKind;
use format_docx::test_fixtures as fixtures;

/// A field as Word writes it, its result in one run.
fn field(code: &str, result: &str) -> String {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    format!(
        "{}<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>{}\
         <w:r w:rsidR=\"00D1\"><w:rPr><w:noProof/></w:rPr><w:t>{result}</w:t></w:r>{}",
        mark("begin"),
        mark("separate"),
        mark("end")
    )
}

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

fn caption(id: u32, number: &str, says: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00A{id}\"><w:pPr><w:pStyle w:val=\"Caption\"/></w:pPr>\
         <w:bookmarkStart w:id=\"{id}\" w:name=\"_Ref{id}\"/>{}{}<w:bookmarkEnd w:id=\"{id}\"/>{}</w:p>",
        text("Figure "),
        field("SEQ Figure \\* ARABIC", number),
        text(says)
    )
}

fn sees(id: u32, says: &str, page: &str) -> String {
    format!(
        "<w:p>{}{}{}{}{}</w:p>",
        text("See "),
        field(&format!("REF _Ref{id} \\h"), says),
        text(" on page "),
        field(&format!("PAGEREF _Ref{id} \\h"), page),
        text(".")
    )
}

fn update(e: &mut Engine) {
    let evt = apply(e, Command::UpdateFields);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// The first top-level paragraphs, what is deleted struck through as `-…-`
/// and what is inserted as `+…+`.
fn marked(e: &Engine, block: u32) -> String {
    let p = e.undo.stored();
    let p = p.paragraph_at_path(&EngineBlockPath::top(block)).unwrap();
    let mut out = String::new();
    for (i, c) in p.text.char_indices() {
        let around = |edge: fn(&engine::Revision) -> u32, at: u32| {
            let signs = p.revisions.iter().filter(move |r| edge(r) == at);
            let sign = signs.map(|r| match r.kind {
                RevisionKind::Delete => '-',
                RevisionKind::Insert => '+',
                _ => '~',
            });
            sign.collect::<String>()
        };
        out += &around(|r| r.start, i as u32);
        out.push(c);
        out += &around(|r| r.end, (i + c.len_utf8()) as u32);
    }
    out
}

#[test]
fn numbers_and_references_brought_up_to_date_are_recorded() {
    let body = format!(
        "{}{}{}{}{}",
        sees(2, "Figure 3", "9"),
        caption(1, "4", ": Boats"),
        p("Between them."),
        caption(2, "4", ": Ships"),
        p("After.")
    );
    let source = fixtures::settings_docx(&body, A4, "", "");
    check(&source, &update);

    let mut e = open(&source);
    track(&mut e, true);
    update(&mut e);
    assert_eq!(marked(&e, 0), "See -Figure 3-+Figure 2+ on page -9-+1+.");
    assert_eq!(marked(&e, 1), "Figure -4-+1+: Boats");
    /* All of them are current now: nothing to do. */
    let step = e.undo.revision();
    update(&mut e);
    assert_eq!(e.undo.revision(), step);
}

/// A number that changes again changes its record, and a number that is what
/// it was has none.
#[test]
fn a_number_that_changes_twice_has_one_record() {
    let body = format!(
        "{}{}{}{}",
        caption(1, "1", ": Boats"),
        caption(2, "2", ": Ships"),
        sees(2, "Figure 2", "1"),
        p("After.")
    );
    let source = fixtures::settings_docx(&body, A4, "", "");
    let mut e = open(&source);
    track(&mut e, true);
    let before = parts(&save(&mut e));
    let caption = |e: &mut Engine| {
        let evt = apply(
            e,
            Command::InsertCaption {
                label: "Figure".into(),
                text: ": New".into(),
                number: bridge::CaptionNumber::Arabic,
                above: true,
                without_label: false,
                picture: None,
            },
        );
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    };
    crate::review_record_tests::caret(&mut e, 0, 0);
    caption(&mut e);
    assert_eq!(marked(&e, 1), "Figure -1-+2+: Boats");
    assert_eq!(marked(&e, 2), "Figure -2-+3+: Ships");
    crate::review_record_tests::caret(&mut e, 0, 0);
    caption(&mut e);
    assert_eq!(marked(&e, 2), "Figure -1-+3+: Boats");
    update(&mut e);
    assert_eq!(marked(&e, 4), "See -Figure 2-+Figure 4+ on page 1.");
    for _ in 0..3 {
        apply(&mut e, Command::Undo);
    }
    update(&mut e);
    assert!(before == parts(&save(&mut e)), "nothing to update");
}

fn heading(id: u32, says: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00B{id}\"><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>\
         <w:bookmarkStart w:id=\"{id}\" w:name=\"_Toc{id}\"/>{}<w:bookmarkEnd w:id=\"{id}\"/></w:p>",
        text(says)
    )
}

/// An entry as Word writes it, `lead` in front of it in its paragraph.
fn entry(lead: &str, id: u32, says: &str, page: &str, behind: &str) -> String {
    format!(
        "<w:p w:rsidR=\"00C{id}\"><w:pPr><w:pStyle w:val=\"TOC1\"/><w:tabs>\
         <w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9016\"/></w:tabs>\
         <w:rPr><w:noProof/></w:rPr></w:pPr>{lead}\
         <w:hyperlink w:anchor=\"_Toc{id}\" w:history=\"1\">{}<w:r><w:tab/></w:r>{}</w:hyperlink>\
         {behind}</w:p>",
        text(says),
        field(&format!("PAGEREF _Toc{id} \\h"), page)
    )
}

const TOC_BEGINS: &str = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
    <w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"1-3\" \\h \\z \\u </w:instrText></w:r>\
    <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
const FIELD_ENDS: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

/// Where the field ends: in a paragraph behind the last entry, in one with
/// text, or in the last entry's own.
#[derive(Clone, Copy, Debug)]
enum End {
    Behind,
    InFrontOf,
    Inside,
}

/// A table of contents that lists `listed`, over the headings `headings`.
fn contents(listed: &[(u32, &str, &str)], headings: &[(u32, &str)], end: End) -> Vec<u8> {
    let mut body = p("In front.");
    for (i, (id, says, page)) in listed.iter().enumerate() {
        let lead = if i == 0 { TOC_BEGINS } else { "" };
        let last = i + 1 == listed.len();
        let behind = match end {
            End::Inside if last => FIELD_ENDS.to_owned(),
            End::InFrontOf if last => format!("{FIELD_ENDS}{}", text("Behind it.")),
            _ => String::new(),
        };
        body += &entry(lead, *id, says, page, &behind);
    }
    if matches!(end, End::Behind) {
        body += &format!("<w:p w:rsidR=\"00E1\">{FIELD_ENDS}</w:p>");
    }
    for (id, says) in headings {
        body += &heading(*id, says);
        body += &p("Some text.");
    }
    fixtures::docx_with_styles(&format!("{body}{A4}"), STYLES)
}

const STYLES: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
    <w:name w:val=\"Normal\"/></w:style>\
    <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
    <w:basedOn w:val=\"Normal\"/><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr></w:style>\
    <w:style w:type=\"paragraph\" w:styleId=\"TOC1\"><w:name w:val=\"toc 1\"/>\
    <w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"100\"/></w:pPr></w:style>";

#[test]
fn a_table_of_contents_brought_up_to_date_is_recorded() {
    let headings = [(1, "Boats"), (2, "Ships"), (3, "Harbours")];
    let one = [(1, "Boats", "7")];
    let two = [(1, "Rafts", "1"), (2, "Ships", "1")];
    for end in [End::Behind, End::InFrontOf, End::Inside] {
        for listed in [&one[..], &two[..]] {
            for headings in [&headings[..1], &headings[..]] {
                println!("{end:?}: {listed:?} over {headings:?}");
                check(&contents(listed, headings, end), &update);
            }
        }
    }
}
