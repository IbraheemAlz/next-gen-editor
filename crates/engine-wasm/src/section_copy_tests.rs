//! Issue #1207 — section breaks cross the clipboard, through the commands of
//! the shell: the pages, the columns and the headers of the copied sections,
//! between two documents and within one, cut, dragged, undone in one step,
//! recorded and rejected, saved, and played again after a crash.

use crate::clipboard_object_tests::{
    copied, ok, open, paste, recovered, saved, select, select_all,
};
use crate::review_record_tests::{check, p};
use crate::*;
use bridge::HeaderFooterArea;
use format_docx::test_fixtures::{docx_of, protected_docx};

const NAMESPACES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
const HEADER: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
const STYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";

/// The `<w:sectPr>` of a page of `size` with the header `head`, `more` at its
/// place behind the margins and `kind` in front of them.
fn section(size: (u32, u32), head: Option<u32>, kind: &str, more: &str) -> String {
    let head = head.map_or(String::new(), |n| {
        format!("<w:headerReference w:type=\"default\" r:id=\"rIdH{n}\"/>")
    });
    let kind = match kind {
        "" => String::new(),
        kind => format!("<w:type w:val=\"{kind}\"/>"),
    };
    let (w, h) = size;
    format!(
        "<w:sectPr>{head}{kind}<w:pgSz w:w=\"{w}\" w:h=\"{h}\"/>\
         <w:pgMar w:top=\"1000\" w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" \
         w:header=\"400\" w:footer=\"400\" w:gutter=\"0\"/>{more}</w:sectPr>"
    )
}

/// A paragraph that ends `section`.
fn ending(text: &str, section: &str) -> String {
    p(text).replacen("<w:p>", &format!("<w:p><w:pPr>{section}</w:pPr>"), 1)
}

/// A document of `body` whose headers `rIdH1` ... say `heads`.
fn package(body: &str, heads: &[&str]) -> Vec<u8> {
    let xml = format!("<w:document {NAMESPACES}><w:body>{body}</w:body></w:document>");
    let part = |(n, head): (usize, &&str)| {
        let xml = format!("<w:hdr {NAMESPACES}>{}</w:hdr>", p(head));
        (format!("word/header{}.xml", n + 1), xml)
    };
    let parts: Vec<_> = heads.iter().enumerate().map(part).collect();
    let mut files: Vec<_> = parts
        .iter()
        .map(|(name, xml)| (name.as_str(), xml.as_bytes()))
        .collect();
    let rows: Vec<_> = (1..=heads.len())
        .map(|n| (format!("rIdH{n}"), format!("header{n}.xml")))
        .collect();
    let mut rows: Vec<_> = rows
        .iter()
        .map(|(id, target)| (id.as_str(), HEADER, target.as_str()))
        .collect();
    /* The header of a rejected paste stays in the file, as every header no
    section names any more, and so does its style. */
    let styles = format!(
        "<w:styles {NAMESPACES}><w:style w:type=\"paragraph\" w:default=\"1\" \
         w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style><w:style \
         w:type=\"paragraph\" w:styleId=\"Header\"><w:name w:val=\"header\"/>\
         <w:basedOn w:val=\"Normal\"/></w:style></w:styles>"
    );
    files.push(("word/styles.xml", styles.as_bytes()));
    rows.push(("rIdS", STYLES, "styles.xml"));
    docx_of(&xml, &files, &rows)
}

const TALL: (u32, u32) = (8000, 10000);
const WIDE: (u32, u32) = (10000, 8000);
const SQUARE: (u32, u32) = (9000, 9000);

/// Portrait with a header, landscape in two columns with another one, and a
/// part that begins on the same page.
fn from() -> Vec<u8> {
    let two = "<w:cols w:num=\"2\" w:space=\"500\"/><w:bidi/>";
    let body = [
        ending("A one", &section(TALL, Some(1), "", "")),
        ending("A two", &section(WIDE, Some(2), "", two)),
        p("A three"),
        section(TALL, None, "continuous", ""),
    ];
    package(&body.concat(), &["HEAD A1", "HEAD A2"])
}

/// Two sections of one header.
fn into() -> Vec<u8> {
    let body = [
        p("B one"),
        ending("B two two", &section(SQUARE, Some(1), "", "")),
        p("B three"),
        section(SQUARE, None, "oddPage", ""),
    ];
    package(&body.concat(), &["HEAD B"])
}

/// Each section: its paragraphs, its page, its columns and their direction,
/// how it begins, and what the header of its pages reads.
fn told(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let sections = doc.effective_sections();
    let shown = engine::resolve_hf_inheritance(&sections);
    let one = |(s, (headers, _)): (&engine::Section, (engine::HeaderFooterRefs, _))| {
        let texts = (s.start_block..s.end_block).map(|i| match &doc.blocks[i as usize] {
            engine::Block::Paragraph(p) => p.text.clone(),
            engine::Block::Table(_) => "[]".into(),
        });
        let head = headers.default.map(|rid| {
            let blocks = &doc.headers[rid.as_str()];
            blocks[0].as_paragraph().expect("a line").text.clone()
        });
        format!(
            "{} | {}x{} | {}{} | {} | {}",
            texts.collect::<Vec<_>>().join("/"),
            s.geometry.width * 20.0,
            s.geometry.height * 20.0,
            s.columns.count,
            if s.bidi { " rtl" } else { "" },
            s.section_type.token(),
            head.unwrap_or_else(|| "-".into()),
        )
    };
    sections.iter().zip(shown).map(one).collect()
}

/// A copy of all of [`from`].
fn all_of_from() -> String {
    let mut e = open(&from());
    select_all(&mut e);
    copied(&mut e).2
}

const PASTED: [&str; 4] = [
    "B one/B two A one | 8000x10000 | 1 | nextPage | HEAD A1",
    "A two | 10000x8000 | 2 rtl | nextPage | HEAD A2",
    "A threetwo | 9000x9000 | 1 | continuous | HEAD B",
    "B three | 9000x9000 | 1 | oddPage | HEAD B",
];

#[test]
fn a_landscape_page_is_one_in_another_document() {
    let html = all_of_from();
    let mut e = open(&into());
    let before = told(&e);
    select(&mut e, (1, 6), (1, 6));
    assert_eq!(paste(&mut e, &html), []);
    assert_eq!(told(&e), PASTED);
    let caret = e.selection.as_ref().unwrap().caret.clone();
    assert_eq!(caret, bpos_top(3, 7));
    let after = e.undo.stored().clone();

    /* One step there, one back. */
    ok(&mut e, Command::Undo);
    assert_eq!(told(&e), before);
    assert!(!e.undo.can_undo());
    ok(&mut e, Command::Redo);
    assert_eq!(told(&e), PASTED);

    /* The file has it, and a second save writes the same one. */
    let bytes = saved(&mut e);
    let mut again = open(&bytes);
    assert_eq!(told(&again), PASTED);
    assert_eq!(saved(&mut again), bytes);
    assert_eq!(after.headers.len(), 3);

    /* The headers are ones to work in. */
    ok(
        &mut again,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    let text = "NEW ".to_string();
    ok(&mut again, Command::InsertText { at: None, text });
    ok(&mut again, Command::ExitHeaderFooter);
    let now = told(&again);
    assert!(now[0].ends_with("NEW HEAD A1"), "{now:?}");
    assert_eq!(now[1..], PASTED[1..]);
}

#[test]
fn after_a_crash_it_is_there_too() {
    let e = open(&into());
    let snapshot = e.snapshot().expect("a snapshot");
    let at = bpos_top(1, 6);
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let log = vec![
        Command::SetSelection { range, caret: at },
        Command::PasteHtml {
            html: all_of_from(),
            media: Vec::new(),
        },
    ];
    assert_eq!(told(&recovered(snapshot, log)), PASTED);
}

#[test]
fn a_copy_that_ends_behind_a_break_is_a_part_with_its_end() {
    let mut e = open(&from());
    select(&mut e, (1, 0), (2, 0));
    let html = copied(&mut e).2;
    let mut there = open(&into());
    select(&mut there, (2, 0), (2, 0));
    paste(&mut there, &html);
    assert_eq!(
        told(&there),
        [
            "B one/B two two | 9000x9000 | 1 | nextPage | HEAD B",
            "A two | 10000x8000 | 2 rtl | oddPage | HEAD A2",
            "B three | 9000x9000 | 1 | continuous | HEAD B",
        ]
    );
}

#[test]
fn cut_and_pasted_back_nothing_has_changed() {
    let mut e = open(&from());
    let before = told(&e);
    for (start, end) in [((1, 0), (2, 0)), ((0, 2), (2, 3)), ((0, 0), (2, 7))] {
        select(&mut e, start, end);
        let html = copied(&mut e).2;
        let cut = Command::DeleteAtCaret {
            forward: true,
            by_word: false,
        };
        ok(&mut e, cut);
        assert!(told(&e).len() < 3, "{:?}", told(&e));
        paste(&mut e, &html);
        let mut now = told(&e);
        if start.1 > 0 {
            /* What stands in front of the copy begins as it did then. */
            assert!(now[0].contains("| continuous |"), "{now:?}");
            now[0] = now[0].replace("| continuous |", "| nextPage |");
        }
        assert_eq!(now, before, "{start:?} to {end:?}");
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::Undo);
        assert_eq!(told(&e), before);
    }
}

#[test]
fn dragged_it_takes_its_page_along() {
    for copy in [false, true] {
        let mut e = open(&from());
        let before = told(&e);
        /* "A two" with its break, in front of "A one". */
        select(&mut e, (1, 0), (2, 0));
        ok(
            &mut e,
            Command::DropSelection {
                page: 0,
                at: BridgePoint { x: 0.0, y: 0.0 },
                copy,
                to: Some(bpos_top(0, 0)),
            },
        );
        let now = told(&e);
        assert_eq!(now[0], "A two | 10000x8000 | 2 rtl | nextPage | HEAD A2");
        assert!(now[1].starts_with("A one | 8000x10000 | 1 | "), "{now:?}");
        assert!(now[1].ends_with(" | HEAD A1"), "{now:?}");
        assert_eq!(now.len(), if copy { 4 } else { 3 }, "{now:?}");
        assert!(now.last().unwrap().ends_with("| HEAD A2"), "{now:?}");
        ok(&mut e, Command::Undo);
        assert_eq!(told(&e), before);
        assert!(!e.undo.can_undo());
    }
}

#[test]
fn review_mode_records_it_and_takes_it_back() {
    let html = all_of_from();
    for at in [(0, 0), (0, 5), (1, 0), (1, 6), (1, 9), (2, 0), (2, 7)] {
        check(&into(), &|e| {
            select(e, at, at);
            paste(e, &html);
        });
    }
    /* Into a document without a header, and one that shows its own again. */
    let plain = package(
        &format!("{}{}", p("P one"), section(SQUARE, None, "", "")),
        &[],
    );
    check(&plain, &|e| {
        select(e, (0, 2), (0, 2));
        paste(e, &html);
    });
    check(&from(), &|e| {
        select(e, (0, 2), (0, 2));
        paste(e, &html);
    });
}

/// Both breaks rejected one after the other, in either order.
#[test]
fn one_break_at_a_time_is_rejected_too() {
    let html = all_of_from();
    for backwards in [false, true] {
        let mut e = open(&into());
        let before = e.undo.stored().effective_sections();
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        select(&mut e, (1, 6), (1, 6));
        paste(&mut e, &html);
        for _ in 0..20 {
            let all = revision_rows(e.undo.stored());
            let next = if backwards { all.last() } else { all.first() };
            let Some(id) = next.map(|row| row.revision_id) else {
                break;
            };
            let reject = Command::RejectRevision {
                block: 0,
                start: 0,
                end: 0,
                revision_id: Some(id),
            };
            ok(&mut e, reject);
        }
        assert!(revision_rows(e.undo.stored()).is_empty());
        let now = e.undo.stored().effective_sections();
        assert_eq!(now, before, "backwards: {backwards}");
    }
}

/// A section ends in the text of the document alone: everywhere else the text
/// arrives without its breaks, and no header is left over.
#[test]
fn a_cell_a_header_and_a_text_box_take_the_text() {
    let html = all_of_from();
    let mut e = open(&into());
    let table = Command::InsertTable {
        at: bpos_top(2, 7).path,
        rows: 1,
        cols: 1,
    };
    ok(&mut e, table);
    let before = told(&e);
    let parts = e.undo.current().headers.len();
    paste(&mut e, &html);
    assert_eq!(told(&e), before);
    assert_eq!(e.undo.current().headers.len(), parts);
    let words = e.undo.current().to_plain_text();
    assert!(words.contains("A two"), "{words}");
    ok(&mut e, Command::Undo);

    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    paste(&mut e, &html);
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(e.undo.current().effective_sections().len(), 2);
    assert_eq!(e.undo.current().headers.len(), parts);
}

#[test]
fn a_protected_document_stays_as_it_is() {
    let body = format!("{}{}", p("locked"), section(SQUARE, None, "", ""));
    let locked = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>";
    let mut e = open(&protected_docx(&body, locked));
    let before = told(&e);
    let html = all_of_from();
    let evt = e.apply_sync(Command::PasteHtml {
        html,
        media: Vec::new(),
    });
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
    assert_eq!(told(&e), before);
    assert!(!e.undo.can_undo());
}

/// The text a reader selects over a pasted break and types over takes the
/// break away again, as anywhere.
#[test]
fn it_is_a_break_like_any_other() {
    let mut e = open(&into());
    select(&mut e, (1, 6), (1, 6));
    paste(&mut e, &all_of_from());
    select(&mut e, (1, 6), (3, 7));
    let text = "x".to_string();
    ok(&mut e, Command::InsertText { at: None, text });
    let now = told(&e);
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(
        now[0].starts_with("B one/B two xtwo | 9000x9000 | 1 |"),
        "{now:?}"
    );
    assert!(now[0].ends_with("| HEAD B"), "{now:?}");
}

/// With a section in the copy and without one.
#[test]
fn the_empty_line_it_is_pasted_into_stays_right_to_left() {
    let rtl = |text: &str, end: &str| {
        let p = p(text).replace("<w:r>", "<w:r><w:rPr><w:rtl/></w:rPr>");
        p.replacen("<w:p>", &format!("<w:p><w:pPr><w:bidi/>{end}</w:pPr>"), 1)
    };
    for end in [String::new(), section(WIDE, None, "", "<w:bidi/>")] {
        let body = [
            rtl("واحد", ""),
            rtl("اثنان", &end),
            rtl("ثلاثة", ""),
            section(TALL, None, "", ""),
        ];
        let mut e = open(&package(&body.concat(), &[]));
        select(&mut e, (1, 0), (2, 0));
        let html = copied(&mut e).2;

        let letter = [rtl("رسالة", ""), section(TALL, None, "", "")];
        let mut e = open(&package(&letter.concat(), &[]));
        let behind = "رسالة".len() as u32;
        select(&mut e, (0, behind), (0, behind));
        ok(&mut e, Command::SplitParagraph { at: None });
        let line = e.undo.current().nth_paragraph(1).unwrap().clone();
        paste(&mut e, &html);
        assert_eq!(e.undo.current().paragraph_text(1), Some("اثنان"));
        let now = e.undo.current().nth_paragraph(2).unwrap().clone();
        assert_eq!((now.text.as_str(), now.props), ("", line.props));
        assert_eq!(now.mark_style, line.mark_style);
    }
}

/// Whatever is selected, from the start, the middle or the end of a paragraph:
/// every letter arrives once, one step takes it back, and what was cut comes
/// back with its pages and its headers.
#[test]
fn no_letter_is_lost_whatever_is_selected() {
    let arabic = p("واحد اثنان").replacen("<w:p>", "<w:p><w:pPr><w:bidi/></w:pPr>", 1);
    let body = [
        p("one two"),
        ending("", &section(TALL, Some(1), "", "")),
        arabic,
        ending("tail", &section(WIDE, Some(2), "", "")),
        p(""),
        p("last line"),
        section(SQUARE, None, "", ""),
    ];
    let lines = |e: &Engine| -> Vec<String> {
        let doc = e.undo.current();
        let all = doc.blocks.iter().filter_map(engine::Block::as_paragraph);
        all.map(|p| p.text.clone()).collect()
    };
    /* The place in the text with a line break behind each paragraph. */
    let offset = |lines: &[String], (line, at): (u32, u32)| {
        let front = lines[..line as usize].iter().map(|l| l.len() + 1);
        front.sum::<usize>() + at as usize
    };
    let mut e = open(&package(&body.concat(), &["HEAD 1", "HEAD 2"]));
    let (all, before) = (lines(&e), told(&e));
    let text = all.join("\n");
    let mut places = Vec::new();
    for (line, said) in (0..).zip(&all) {
        let mut at = vec![0, said.find(' ').unwrap_or(0) as u32, said.len() as u32];
        at.dedup();
        places.extend(at.into_iter().map(|at| (line, at)));
    }
    let empty = open(&into());
    let (there, there_told) = (lines(&empty), told(&empty));
    let there_text = there.join("\n");
    let mut pairs = 0;
    for (n, &from) in places.iter().enumerate() {
        for &to in &places[n + 1..] {
            let which = format!("{from:?} to {to:?}");
            select(&mut e, from, to);
            let html = copied(&mut e).2;
            let said = &text[offset(&all, from)..offset(&all, to)];
            /* At a caret, and over text with a break in it. */
            for (start, end) in [((1, 6), (1, 6)), ((0, 2), (2, 1))] {
                let mut other = open(&into());
                select(&mut other, start, end);
                paste(&mut other, &html);
                let front = &there_text[..offset(&there, start)];
                let behind = &there_text[offset(&there, end)..];
                assert_eq!(
                    lines(&other).join("\n"),
                    format!("{front}{said}{behind}"),
                    "{which}"
                );
                ok(&mut other, Command::Undo);
                assert_eq!(told(&other), there_told, "{which}");
            }
            let cut = Command::DeleteAtCaret {
                forward: true,
                by_word: false,
            };
            ok(&mut e, cut);
            paste(&mut e, &html);
            assert_eq!(lines(&e).join("\n"), text, "{which}");
            assert_eq!(told(&e), before, "{which}");
            ok(&mut e, Command::Undo);
            ok(&mut e, Command::Undo);
            assert_eq!(told(&e), before, "{which}");
            pairs += 1;
            if pairs % 9 == 1 {
                check(&into(), &|e| {
                    select(e, (0, 2), (2, 1));
                    paste(e, &html);
                });
            }
        }
    }
}
