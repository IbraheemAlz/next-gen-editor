//! Issue #1107 — with review mode on, a paste that gives a paragraph another
//! look records it: Reject All gives back the package as it was, Accept All
//! what the paste makes without review mode.

use super::review_record_tests::{
    A4, assert_reads_the_same, assert_same_package, check, done, open, p, parts, save, track,
    without_unused_styles,
};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fixtures;

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const HEADING: u32 = 0;
const ITEM: u32 = 1;
const CENTRED: u32 = 3;
const ARABIC: u32 = 4;
const CHAPTER: u32 = 5;
const PLAIN: u32 = 6;
const EMPTY: u32 = 7;
const KNOWN_EMPTY: u32 = 8;
const BOLD_EMPTY: u32 = 9;
const EMPTY_ITEM: u32 = 10;

/// A document with every kind of line, three kinds of empty ones among them,
/// around the styles, the lists and the header of a fixture.
fn source() -> Vec<u8> {
    let line = |ppr: &str, text: &str| {
        let text = format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
        format!("<w:p w:rsidR=\"00A1\"><w:pPr>{ppr}</w:pPr>{text}</w:p>")
    };
    let item = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>";
    let body = [
        line("<w:pStyle w:val=\"berschrift1\"/>", "Report title"),
        line(item, "Item one"),
        line(item, "Item two"),
        line("<w:jc w:val=\"center\"/>", "Centred line"),
        "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
         <w:t xml:space=\"preserve\">\u{645}\u{631}\u{62D}\u{628}\u{627}</w:t></w:r></w:p>"
            .into(),
        line("<w:pStyle w:val=\"Kapitel\"/>", "Chapter"),
        p("Last plain"),
        "<w:p/>".into(),
        "<w:p w14:paraId=\"1A2B3C4D\" w14:textId=\"77777777\" w:rsidR=\"00B2\"/>".into(),
        "<w:p><w:pPr><w:jc w:val=\"both\"/><w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:pPr></w:p>"
            .into(),
        format!("<w:p><w:pPr>{item}</w:pPr></w:p>"),
        p("the end"),
    ]
    .concat();
    let header = "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    let section = A4.replacen("<w:sectPr>", &format!("<w:sectPr>{header}"), 1);
    let part = |root: &str, content: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root} \
             xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
             xmlns:w14=\"{W14}\">{content}</{root}>"
        )
    };
    let document = format!("<w:body>{body}{section}</w:body>");
    let mut package = parts(&fixtures::lists_and_headings_docx());
    package.insert("word/document.xml".into(), part("w:document", &document));
    let header = part("w:hdr", &p("Header text"));
    assert!(package.insert("word/header1.xml".into(), header).is_some());
    let entries = package.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

fn select(e: &mut Engine, start: (u32, u32), end: (u32, u32)) {
    let caret = bpos_top(end.0, end.1);
    let range = BridgeLogicalRange {
        start: bpos_top(start.0, start.1),
        end: caret.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret }));
}

fn len(e: &Engine, block: u32) -> u32 {
    let para = e.undo.stored().nth_paragraph(block);
    para.expect("a paragraph").text.len() as u32
}

/// The clipboard with the lines `from..=to`.
fn copied(e: &mut Engine, from: u32, to: u32) -> String {
    let end = len(e, to);
    select(e, (from, 0), (to, end));
    let include_docx = Some(false);
    let copy = apply(e, Command::GetSelectionAsClipboard { include_docx });
    let Event::ClipboardPayload { html, .. } = copy else {
        panic!("no payload: {copy:?}");
    };
    html
}

const COPIES: [(u32, u32); 7] = [
    (HEADING, HEADING),
    (ITEM, ITEM),
    (CENTRED, CENTRED),
    (ARABIC, ARABIC),
    (CHAPTER, CHAPTER),
    (ITEM, ITEM + 1),
    (HEADING, CENTRED),
];

#[test]
fn an_empty_line_that_takes_a_look_gives_it_back() {
    let source = source();
    for (from, to) in COPIES {
        for line in [EMPTY, KNOWN_EMPTY, BOLD_EMPTY, EMPTY_ITEM] {
            println!("{from}..={to} into {line}");
            check(&source, &|e| {
                let html = copied(e, from, to);
                select(e, (line, 0), (line, 0));
                done(apply(
                    e,
                    Command::PasteHtml {
                        html,
                        media: Vec::new(),
                    },
                ));
            });
        }
    }
}

#[test]
fn a_paste_into_text_is_taken_back() {
    let source = source();
    for (from, to) in COPIES {
        for (line, start, end) in [
            (PLAIN, 0, 0),
            (PLAIN, 4, 4),
            (PLAIN, 10, 10),
            (HEADING, 0, 0),
            (ARABIC, 0, 0),
            /* Over the first word, over all of it. */
            (PLAIN, 0, 4),
            (PLAIN, 0, 10),
            (CENTRED, 0, 7),
            (HEADING, 0, 12),
        ] {
            if from == to && line == from && end > start {
                /* A line over itself changes nothing. */
                continue;
            }
            println!("{from}..={to} into {line} at {start}..{end}");
            check(&source, &|e| {
                let html = copied(e, from, to);
                select(e, (line, start), (line, end));
                done(apply(
                    e,
                    Command::PasteHtml {
                        html,
                        media: Vec::new(),
                    },
                ));
            });
        }
    }
}

#[test]
fn a_header_takes_it_back_too() {
    let source = source();
    for (from, to) in COPIES {
        for (start, end) in [(0, 0), (0, 6), (0, 11), (11, 11)] {
            println!("{from}..={to} at {start}..{end}");
            check(&source, &|e| {
                let html = copied(e, from, to);
                let enter = Command::EnterHeaderFooter {
                    page: 0,
                    area: bridge::HeaderFooterArea::Header,
                    slot: None,
                };
                done(apply(e, enter));
                select(e, (0, start), (0, end));
                done(apply(
                    e,
                    Command::PasteHtml {
                        html,
                        media: Vec::new(),
                    },
                ));
            });
        }
    }
}

/// Two edits: a line is deleted, and something is pasted behind what is
/// struck there.
#[test]
fn a_paste_behind_deleted_text_is_taken_back() {
    let source = source();
    let before = parts(&save(&mut open(&source)));
    for (from, to) in COPIES {
        for line in [HEADING, ITEM, CENTRED, PLAIN] {
            let what = format!("{from}..={to} into {line}");
            let [mut plain, mut e] = [false, true].map(|tracked| {
                let mut e = open(&source);
                let html = copied(&mut e, from, to);
                track(&mut e, tracked);
                let text = len(&e, line);
                select(&mut e, (line, 0), (line, text));
                let (forward, by_word) = (true, false);
                done(apply(&mut e, Command::DeleteAtCaret { forward, by_word }));
                let behind = len(&e, line);
                assert_eq!(behind, if tracked { text } else { 0 }, "{what}");
                select(&mut e, (line, behind), (line, behind));
                done(apply(
                    &mut e,
                    Command::PasteHtml {
                        html,
                        media: Vec::new(),
                    },
                ));
                track(&mut e, false);
                e
            });
            done(apply(&mut e, Command::RejectAllRevisions));
            let after = without_unused_styles(parts(&save(&mut e)), &before);
            assert_same_package(&before, &after, &what);
            done(apply(&mut e, Command::Undo));
            done(apply(&mut e, Command::AcceptAllRevisions));
            /* The first pasted paragraph goes on where the struck text stood,
            so it has the line's revision number. */
            let [kept, made] = [&mut e, &mut plain].map(|e| {
                let mut parts = parts(&save(e));
                let body = parts.get_mut("word/document.xml").expect("a body");
                *body = body.replace(" w:rsidR=\"00A1\"", "");
                parts
            });
            assert_reads_the_same(&made, &kept, &what);
        }
    }
}

/// The line on the page and the one in the saved file look the same.
#[test]
fn what_an_empty_line_takes_is_in_the_saved_file() {
    let source = source();
    let look = |e: &Engine, line: u32| {
        let para = e.undo.stored().nth_paragraph(line).expect("a paragraph");
        let mut props = para.props.clone();
        props.grab_bag = None;
        let mark = para.mark_style.as_deref().cloned().unwrap_or_default();
        let runs: Vec<_> = para.spans.iter().map(|s| (s.start, s.end)).collect();
        format!(
            "{:?} {props:?} {:?} {:?} {:?} {mark:?} {runs:?}",
            para.text, para.style_id, para.list_item, para.resolved_marker
        )
    };
    for (from, to) in COPIES {
        for line in [EMPTY, KNOWN_EMPTY, BOLD_EMPTY, EMPTY_ITEM] {
            let mut e = open(&source);
            let html = copied(&mut e, from, to);
            select(&mut e, (line, 0), (line, 0));
            done(apply(
                &mut e,
                Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
            ));
            let again = open(&save(&mut e));
            for i in line..=line + (to - from) {
                assert_eq!(look(&e, i), look(&again, i), "{from}..={to} into {line}");
            }
            assert!(!look(&e, line).contains("bold: Some(true)"));
        }
    }
}
