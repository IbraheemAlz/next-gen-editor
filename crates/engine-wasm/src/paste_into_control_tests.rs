//! Issue #1120 — what is pasted at the text of a content control goes where
//! typed text goes, into the control: in the body and in a header, with and
//! without review mode; and a control that a review decision empties shows its
//! prompt again.

use super::review_record_tests::{
    A4, assert_reads_the_same, assert_same_package, check, done, open, p, parts, save, track,
    without_unused_styles,
};
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fixtures;

const PROMPT: &str = "Enter your full name";
const HINT: &str = "<w:placeholder><w:docPart w:val=\"X\"/></w:placeholder><w:showingPlcHdr/>";

/// The line each control stands in.
const NAME: u32 = 1;
const NOTE: u32 = 2;
const CITY: u32 = 3;
const TOWN: u32 = 4;
const ALONE: u32 = 5;
const FIRST: u32 = 6;
const ADDRESS: u32 = 7;
const BLANK: u32 = 8;
const NESTED: u32 = 9;

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn sdt(id: u32, props: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{props}</w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

/// A prompt in a plain text and in a rich text control, text in both, one
/// that is all there is in its line, one that begins it, one for several
/// lines, one that the file left empty, one in another.
fn lines() -> String {
    let bold = "<w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">Omar</w:t></w:r>";
    let prompt = "<w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr>\
                  <w:t>Enter your full name</w:t></w:r>";
    let line = |content: &[&str]| format!("<w:p>{}</w:p>", content.concat());
    let text = "<w:text/>";
    [
        line(&[&run("Mary and "), bold, &run(" came.")]),
        line(&[
            &run("Name: "),
            &sdt(1, &format!("{HINT}{text}"), prompt),
            &run(" (required)"),
        ]),
        line(&[&run("Note: "), &sdt(2, HINT, prompt), &run(" (required)")]),
        line(&[&run("City: "), &sdt(3, text, &run("Riyadh")), &run(" now")]),
        line(&[&run("Town: "), &sdt(4, "", &run("Jeddah")), &run(" now")]),
        line(&[&sdt(5, "", &run("Alone"))]),
        line(&[&sdt(6, "", &run("First")), &run(" word")]),
        line(&[
            &run("Address: "),
            &sdt(7, "<w:text w:multiLine=\"1\"/>", &run("Street")),
            &run(" end"),
        ]),
        line(&[&run("Blank: "), &sdt(8, text, ""), &run(" end")]),
        line(&[
            &sdt(9, "", &(sdt(10, "", &run("inner")) + &run(" outer"))),
            &run(" end"),
        ]),
        p("the end"),
    ]
    .concat()
}

/// The lines in the body, or in the header of a document of one line.
fn source(in_header: bool) -> Vec<u8> {
    let part = |root: &str, content: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root} \
             xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
             {content}</{root}>"
        )
    };
    let header = "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    let section = A4.replacen("<w:sectPr>", &format!("<w:sectPr>{header}"), 1);
    let (body, band) = match in_header {
        true => (p("the text"), lines()),
        false => (lines(), p("the header")),
    };
    let mut package = parts(&fixtures::lists_and_headings_docx());
    let body = format!("<w:body>{body}{section}</w:body>");
    let prompt = "<w:style w:type=\"character\" w:styleId=\"PlaceholderText\">\
                  <w:name w:val=\"Placeholder Text\"/>\
                  <w:rPr><w:color w:val=\"666666\"/></w:rPr></w:style></w:styles>";
    let styles = package.get_mut("word/styles.xml").expect("the styles");
    *styles = styles.replacen("</w:styles>", prompt, 1);
    package.insert("word/document.xml".into(), part("w:document", &body));
    package.insert("word/header1.xml".into(), part("w:hdr", &band));
    let entries = package.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

/// `source` open, in its header when the lines are there.
fn opened(in_header: bool) -> Engine {
    let mut e = open(&source(in_header));
    if in_header {
        let area = bridge::HeaderFooterArea::Header;
        let (page, slot) = (0, None);
        done(apply(
            &mut e,
            Command::EnterHeaderFooter { page, area, slot },
        ));
    }
    e
}

fn select(e: &mut Engine, line: u32, (from, to): (u32, u32)) {
    let caret = bpos_top(line, to);
    let range = BridgeLogicalRange {
        start: bpos_top(line, from),
        end: caret.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret }));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Typed,
    Plain,
    Rich,
}

const WAYS: [Way; 3] = [Way::Typed, Way::Plain, Way::Rich];

/// `text` put in; a rich paste brings it bold.
fn put(e: &mut Engine, way: Way, text: &str) -> Event {
    let command = match way {
        Way::Typed => Command::InsertText {
            at: None,
            text: text.into(),
        },
        Way::Plain => Command::PastePlain { text: text.into() },
        Way::Rich => Command::PasteHtml {
            html: format!("<p><b>{text}</b></p>"),
            media: Vec::new(),
        },
    };
    apply(e, command)
}

fn story_xml(e: &mut Engine) -> String {
    let mut parts = parts(&save(e));
    let name = match e.story_active() {
        true => "word/header1.xml",
        false => "word/document.xml",
    };
    parts.remove(name).expect("the part")
}

/// The saved line `line` with its controls in brackets and struck text
/// between dashes.
fn shown(e: &mut Engine, line: u32) -> String {
    let xml = story_xml(e);
    let para = xml.split("</w:p>").nth(line as usize).expect("a line");
    let mut out = String::new();
    for piece in para.split('<').skip(1) {
        let (tag, text) = piece.split_once('>').expect("a tag");
        match tag {
            "w:sdtContent" => out.push('['),
            "/w:sdtContent" => out.push(']'),
            "w:sdtContent/" => out.push_str("[]"),
            "w:br/" => out.push('|'),
            _ if tag.starts_with("w:t") => out.push_str(text),
            _ if tag.starts_with("w:delText") => out.push_str(&format!("-{text}-")),
            _ => {}
        }
    }
    out
}

fn selected(e: &Engine) -> (u32, u32) {
    let sel = e.selection.as_ref().expect("a selection");
    (sel.anchor.offset, sel.caret.offset)
}

/// Where "Omar" goes in, and what is in the control then.
const PLACES: [(u32, (u32, u32), &str); 13] = [
    (NAME, (6, 26), "Name: [Omar] (required)"),
    (NOTE, (6, 26), "Note: [Omar] (required)"),
    (CITY, (6, 12), "City: [Omar] now"),
    (TOWN, (6, 12), "Town: [Omar] now"),
    (CITY, (6, 9), "City: [Omaradh] now"),
    (TOWN, (6, 9), "Town: [Omardah] now"),
    (TOWN, (9, 9), "Town: [JedOmardah] now"),
    (TOWN, (9, 12), "Town: [JedOmar] now"),
    (TOWN, (12, 12), "Town: [JeddahOmar] now"),
    (ALONE, (0, 5), "[Omar]"),
    (FIRST, (0, 2), "[Omarrst] word"),
    (NESTED, (0, 2), "[[Omarner] outer] end"),
    (NESTED, (0, 8), "[Omarter] end"),
];

#[test]
fn a_paste_goes_into_the_control_as_typing_does() {
    for in_header in [false, true] {
        for (line, at, wanted) in PLACES {
            for way in WAYS {
                let what = format!("{way:?} at {at:?} of line {line}, header: {in_header}");
                let mut e = opened(in_header);
                let before = shown(&mut e, line);
                select(&mut e, line, at);
                done(put(&mut e, way, "Omar"));
                assert_eq!(shown(&mut e, line), wanted, "{what}");
                assert_eq!(selected(&e).0, at.0 + 4, "{what}");
                done(apply(&mut e, Command::Undo));
                assert_eq!(shown(&mut e, line), before, "{what}: undone");
                done(apply(&mut e, Command::Redo));
                /* What is typed next goes on in the control. */
                done(put(&mut e, Way::Typed, "!"));
                let more = wanted.replacen("Omar", "Omar!", 1);
                assert_eq!(shown(&mut e, line), more, "{what}");
            }
        }
    }
}

/// In review mode the replaced text stays, struck, and the control with it.
#[test]
fn a_reviewed_paste_stays_in_the_control() {
    let reviewed = [
        (NAME, (6, 26), "Name: [Omar] (required)"),
        (CITY, (6, 12), "City: [Omar-Riyadh-] now"),
        (TOWN, (6, 9), "Town: [Omar-Jed-dah] now"),
        (TOWN, (9, 12), "Town: [JedOmar-dah-] now"),
        (ALONE, (0, 5), "[Omar-Alone-]"),
        (FIRST, (0, 2), "[Omar-Fi-rst] word"),
        (NESTED, (0, 2), "[[Omar-in-ner] outer] end"),
    ];
    for in_header in [false, true] {
        for (line, at, wanted) in reviewed {
            for way in WAYS {
                let what = format!("{way:?} at {at:?} of line {line}, header: {in_header}");
                let place = PLACES.iter().find(|p| p.0 == line && p.1 == at);
                let untracked = place.expect("a place").2;
                let mut e = opened(in_header);
                let before = parts(&save(&mut e));
                track(&mut e, true);
                select(&mut e, line, at);
                done(put(&mut e, way, "Omar"));
                assert_eq!(shown(&mut e, line), wanted, "{what}");
                track(&mut e, false);
                done(apply(&mut e, Command::AcceptAllRevisions));
                assert_eq!(shown(&mut e, line), untracked, "{what}: accepted");
                done(apply(&mut e, Command::Undo));
                done(apply(&mut e, Command::RejectAllRevisions));
                if line == NAME {
                    /* A prompt that comes back is the one Word would show. */
                    let prompt = format!("Name: [{PROMPT}] (required)");
                    assert_eq!(shown(&mut e, line), prompt, "{what}: rejected");
                    continue;
                }
                assert_same_package(&parts(&save(&mut e)), &before, &format!("{what}: rejected"));
            }
        }
    }
}

/// A reviewer who replaces their own new text: that goes at once.
#[test]
fn own_new_text_is_replaced_in_the_control() {
    for way in WAYS {
        let mut e = opened(false);
        track(&mut e, true);
        select(&mut e, NAME, (6, 26));
        done(put(&mut e, way, "Mary Ali"));
        select(&mut e, NAME, (6, 10));
        done(put(&mut e, way, "Omar"));
        assert_eq!(
            shown(&mut e, NAME),
            "Name: [Omar Ali] (required)",
            "{way:?}"
        );
    }
}

/// A rich text control takes the formatting, a plain text control the text
/// in its own look.
#[test]
fn only_a_rich_text_control_takes_formatting() {
    for (line, at, bold) in [
        (NAME, (6, 26), false),
        (NOTE, (6, 26), true),
        (CITY, (6, 12), false),
        (CITY, (12, 12), false),
        (TOWN, (6, 9), true),
        (ADDRESS, (9, 11), false),
    ] {
        let mut e = opened(false);
        select(&mut e, line, at);
        done(put(&mut e, Way::Rich, "Omar"));
        let p = &e.undo.current().blocks[line as usize];
        let p = p.as_paragraph().expect("a paragraph");
        let from = at.0;
        assert_eq!(&p.text[from as usize..from as usize + 4], "Omar");
        assert_eq!(p.style_at(from).bold == Some(true), bold, "line {line}");
        let prompt = Some("PlaceholderText".to_owned());
        assert_ne!(p.style_at(from).char_style.clone(), prompt, "line {line}");
    }
}

/// A control that holds text alone has no paragraphs: the lines of a paste
/// stay in it, with a space between them or, where it takes several lines, a
/// line break.
#[test]
fn several_lines_stay_in_a_plain_text_control() {
    let rich = "<p>One</p><ul><li>Two</li></ul><table><tr><td>3</td><td>4</td></tr></table>";
    for (line, at, plain, html) in [
        (
            NAME,
            (6, 26),
            "Name: [One Two] (required)",
            "Name: [One Two 3\t4] (required)",
        ),
        (
            CITY,
            (6, 12),
            "City: [One Two] now",
            "City: [One Two 3\t4] now",
        ),
        (
            CITY,
            (6, 13),
            "City: [One Two] now",
            "City: [One Two 3\t4] now",
        ),
        (
            CITY,
            (9, 9),
            "City: [RiyOne Twoadh] now",
            "City: [RiyOne Two 3\t4adh] now",
        ),
        (
            ADDRESS,
            (9, 15),
            "Address: [One|Two] end",
            "Address: [One|Two|3\t4] end",
        ),
    ] {
        let mut e = opened(false);
        let blocks = e.undo.current().blocks.len();
        select(&mut e, line, at);
        e.note_words();
        /* As a spreadsheet writes it: a line end behind the last line. */
        done(put(&mut e, Way::Plain, "One\r\nTwo\r\n"));
        assert_eq!(shown(&mut e, line), plain);
        done(apply(&mut e, Command::Undo));
        select(&mut e, line, at);
        done(apply(
            &mut e,
            Command::PasteHtml {
                html: rich.into(),
                media: Vec::new(),
            },
        ));
        let saved = shown(&mut e, line);
        let text = &e.undo.current().blocks[line as usize];
        let text = text.as_paragraph().expect("a paragraph").text.clone();
        assert!(text.contains("3\t4"), "{text}");
        assert_eq!(saved, html.replace('\t', ""));
        assert_eq!(e.undo.current().blocks.len(), blocks);
    }
    /* Nothing but line ends is nothing, and leaves the prompt. */
    let mut e = opened(false);
    let before = shown(&mut e, NAME);
    select(&mut e, NAME, (6, 26));
    let step = e.undo.current_step();
    done(put(&mut e, Way::Plain, "\n\n"));
    assert_eq!(shown(&mut e, NAME), before);
    assert_eq!(e.undo.current_step(), step);
}

/// The lines from `line` on, `n` of them, as [`shown`] shows each, with the end
/// of a control that stands around them.
fn shown_lines(e: &mut Engine, line: u32, n: u32) -> String {
    let lines: Vec<String> = (line..=line + n).map(|line| shown(e, line)).collect();
    let (next, lines) = lines.split_last().expect("the next line");
    let ends = next.len() - next.trim_start_matches(']').len();
    lines.join("¶") + &next[..ends]
}

/// Where "One" and "Two", two paragraphs, go in, and what the line is then.
const THROUGH: [(u32, (u32, u32), &str); 14] = [
    (NOTE, (6, 26), "Note: [One]¶Two (required)"),
    (TOWN, (6, 12), "Town: [One]¶Two now"),
    (TOWN, (6, 9), "Town: [One]¶Two[dah] now"),
    (TOWN, (9, 9), "Town: [JedOne]¶Two[dah] now"),
    (TOWN, (9, 12), "Town: [JedOne]¶Two now"),
    (TOWN, (12, 12), "Town: [JeddahOne]¶Two now"),
    (TOWN, (6, 6), "Town: One¶Two[Jeddah] now"),
    (TOWN, (9, 14), "Town: [JedOne]¶Twoow"),
    (ALONE, (0, 5), "[One¶Two]"),
    (ALONE, (0, 2), "[One¶Twoone]"),
    (ALONE, (3, 3), "[AloOne¶Twone]"),
    (FIRST, (0, 2), "[One]¶Two[rst] word"),
    (NESTED, (0, 2), "[[One]]¶Two[[ner] outer] end"),
    (NESTED, (0, 8), "[One]¶Two[ter] end"),
];

fn put_two(e: &mut Engine, way: Way) {
    done(apply(
        e,
        match way {
            Way::Rich => Command::PasteHtml {
                html: "<p><b>One</b></p><p>Two</p>".into(),
                media: Vec::new(),
            },
            _ => Command::PastePlain {
                text: "One\nTwo".into(),
            },
        },
    ));
}

/// Issue #1296 — several paragraphs go through a rich text control of a line
/// as Enter does: it is in the first and in the last of them, or around them
/// all where it is all of the line. Nothing that was in it stands outside.
#[test]
fn several_paragraphs_leave_nothing_of_a_control_outside() {
    for in_header in [false, true] {
        for (line, at, wanted) in THROUGH {
            for way in [Way::Plain, Way::Rich] {
                let what = format!("{way:?} at {at:?} of line {line}, header: {in_header}");
                let mut e = opened(in_header);
                let before = shown_lines(&mut e, line, 1);
                select(&mut e, line, at);
                put_two(&mut e, way);
                assert_eq!(shown_lines(&mut e, line, 2), wanted, "{what}");
                let caret = e.selection.as_ref().expect("a caret").caret.clone();
                assert_eq!(caret, bpos_top(line + 1, 3), "{what}");
                let ids = |xml: &str| {
                    let ids = xml.split("<w:id w:val=\"").skip(1);
                    ids.map(|id| id.split('"').next().unwrap_or_default().to_owned())
                        .collect::<Vec<_>>()
                };
                let all = ids(&story_xml(&mut e));
                let one_each: std::collections::HashSet<_> = all.iter().collect();
                assert_eq!(all.len(), one_each.len(), "{what}: an id of its own each");
                done(apply(&mut e, Command::Undo));
                assert_eq!(shown_lines(&mut e, line, 1), before, "{what}: undone");
            }
        }
    }
}

/// [`check`] of an edit at `line`. A control that is all of a line stands
/// around the paragraphs once several went through it, as after Enter, and that
/// is all a file says of it: opened again and rejected it is around the one
/// paragraph it was in.
fn check_at(source: &[u8], line: u32, edit: &dyn Fn(&mut Engine)) {
    if line != ALONE {
        return check(source, edit);
    }
    let edited = |e: &mut Engine| {
        edit(e);
        if e.story_active() {
            done(apply(e, Command::ExitHeaderFooter));
        }
    };
    let mut plain = open(source);
    let before = parts(&save(&mut plain));
    edited(&mut plain);
    let after = parts(&save(&mut plain));
    let mut e = open(source);
    track(&mut e, true);
    edited(&mut e);
    track(&mut e, false);
    let recorded = save(&mut e);

    done(apply(&mut e, Command::RejectAllRevisions));
    let rejected = without_unused_styles(parts(&save(&mut e)), &before);
    assert_same_package(&before, &rejected, "rejected");
    done(apply(&mut e, Command::Undo));
    done(apply(&mut e, Command::AcceptAllRevisions));
    assert_same_package(&after, &parts(&save(&mut e)), "accepted");

    let text = run("Alone");
    let in_it = format!("<w:p>{}</w:p>", sdt(5, "", &text));
    let around = sdt(5, "", &format!("<w:p>{text}</w:p>"));
    let opens = around.split(&text).next().expect("its start");
    let mut left = before.clone();
    if parts(&recorded).values().any(|xml| xml.contains(opens)) {
        for xml in left.values_mut() {
            *xml = xml.replace(&in_it, &around);
        }
    }
    let mut again = open(&recorded);
    done(apply(&mut again, Command::RejectAllRevisions));
    let rejected = without_unused_styles(parts(&save(&mut again)), &before);
    assert_reads_the_same(&left, &rejected, "reopened and rejected");
    done(apply(&mut again, Command::Undo));
    done(apply(&mut again, Command::AcceptAllRevisions));
    let accepted = parts(&save(&mut again));
    assert_reads_the_same(&after, &accepted, "reopened and accepted");
}

/// The same with review mode on: accepted it is what it is without, rejected
/// the package that was there before. One place is left out: any deletion over
/// the end of a control is one here and two in a file.
#[test]
fn several_paragraphs_go_through_a_control_in_review_mode() {
    for (in_header, way) in [(false, Way::Plain), (false, Way::Rich), (true, Way::Rich)] {
        let source = source(in_header);
        /* The prompt that comes back is the one Word would show (above). */
        let over_an_end = (TOWN, (9, 14));
        let mut places = THROUGH.to_vec();
        places.retain(|(line, at, _)| *line != NOTE && (*line, *at) != over_an_end);
        for (line, at, _) in places {
            check_at(&source, line, &|e| {
                if in_header {
                    let area = bridge::HeaderFooterArea::Header;
                    let (page, slot) = (0, None);
                    done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
                }
                select(e, line, at);
                put_two(e, way);
            });
        }
    }
}

/// An empty first line, and a table as the first thing, over the text of a
/// control: nothing is lost and nothing is left empty beside it.
#[test]
fn what_begins_without_text_goes_through_a_control() {
    let table = "<table><tr><td>a</td></tr></table><p>Two</p>";
    for (line, at) in [
        (TOWN, (6, 12)),
        (TOWN, (6, 9)),
        (TOWN, (9, 9)),
        (TOWN, (9, 12)),
        (ALONE, (0, 5)),
        (ALONE, (0, 2)),
        (ALONE, (3, 5)),
        (NESTED, (0, 2)),
    ] {
        for command in [
            Command::PastePlain {
                text: "\nTwo".into(),
            },
            Command::PasteHtml {
                html: table.into(),
                media: Vec::new(),
            },
        ] {
            check_at(&source(false), line, &|e| {
                select(e, line, at);
                done(apply(e, command.clone()));
            });
        }
    }
    let mut e = opened(false);
    select(&mut e, TOWN, (6, 12));
    let text = "\nTwo".into();
    done(apply(&mut e, Command::PastePlain { text }));
    let prompt = "Town: [Click or tap here to enter text.]¶Two now";
    assert_eq!(shown_lines(&mut e, TOWN, 2), prompt);
}

/// A picture cannot stand in a control that holds text alone; the text comes,
/// and the reply says what stayed out.
#[test]
fn a_picture_stays_out_of_a_plain_text_control() {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let html = format!("<p>Omar<img src=\"data:image/png;base64,{PNG}\"></p>");
    let mut e = opened(false);
    select(&mut e, NAME, (6, 26));
    let reply = apply(
        &mut e,
        Command::PasteHtml {
            html: html.clone(),
            media: Vec::new(),
        },
    );
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    let left = bridge::PictureNotPasted {
        reason: bridge::PictureSkipReason::TextOnly,
        count: 1,
    };
    assert_eq!(pictures_not_pasted, [left]);
    assert_eq!(shown(&mut e, NAME), "Name: [Omar] (required)");
    /* A rich text control has it. */
    select(&mut e, NOTE, (6, 26));
    done(apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ));
    let p = &e.undo.current().blocks[NOTE as usize];
    assert_eq!(
        p.as_paragraph().expect("a paragraph").inline_objects.len(),
        1
    );
}

/// What a review decision empties shows its prompt again, selected as a click
/// selects it; what the file left empty stays empty.
#[test]
fn an_emptied_control_shows_its_prompt_again() {
    for in_header in [false, true] {
        /* The new text rejected, and with a decision about one change. */
        for one in [false, true] {
            let mut e = opened(in_header);
            let blank = shown(&mut e, BLANK);
            assert_eq!(blank, "Blank: [] end");
            track(&mut e, true);
            select(&mut e, NAME, (6, 26));
            done(put(&mut e, Way::Rich, "Omar"));
            let reviewed = shown(&mut e, NAME);
            done(match one {
                true => {
                    select(&mut e, NAME, (7, 7));
                    let (accept, changes) = (false, None);
                    apply(&mut e, Command::ResolveSelectedChanges { accept, changes })
                }
                false => apply(&mut e, Command::RejectAllRevisions),
            });
            let prompt = format!("Name: [{PROMPT}] (required)");
            assert_eq!(shown(&mut e, NAME), prompt);
            assert_eq!(selected(&e), (6, 26));
            assert_eq!(shown(&mut e, BLANK), blank);
            done(apply(&mut e, Command::Undo));
            assert_eq!(shown(&mut e, NAME), reviewed, "one step");
            done(apply(&mut e, Command::Redo));
            assert_eq!(shown(&mut e, NAME), prompt);
            track(&mut e, false);
            done(put(&mut e, Way::Typed, "Ali"));
            assert_eq!(shown(&mut e, NAME), "Name: [Ali] (required)");
        }
        /* The old text's deletion accepted. */
        let mut e = opened(in_header);
        track(&mut e, true);
        select(&mut e, CITY, (6, 12));
        let (forward, by_word) = (true, false);
        done(apply(&mut e, Command::DeleteAtCaret { forward, by_word }));
        select(&mut e, CITY, (14, 14));
        done(apply(&mut e, Command::AcceptAllRevisions));
        let hint = "Click or tap here to enter text.";
        assert_eq!(shown(&mut e, CITY), format!("City: [{hint}] now"));
        let end = 8 + hint.len() as u32;
        assert_eq!(selected(&e), (end, end), "the caret stays on its letter");
    }
}

/// A protected form is filled in by pasting as by typing, and nothing a paste
/// brings leaves the field.
#[test]
fn a_protected_form_is_filled_in_by_pasting() {
    let forms = "<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>";
    let source = fixtures::content_controls_docx(forms);
    let line = fixtures::control_line::NAME as u32;
    let quiet = fixtures::control_line::QUIET as u32;
    let html = |html: &str| Command::PasteHtml {
        html: html.into(),
        media: Vec::new(),
    };
    for (command, wanted) in [
        (html("<p>Omar <b>Ali</b></p>"), "Omar Ali"),
        (html("<p>Omar</p><p>Ali</p>"), "Omar Ali"),
        (
            Command::PastePlain {
                text: "Omar\nAli\n".into(),
            },
            "Omar Ali",
        ),
    ] {
        for (line, at) in [(line, (6, 26)), (quiet, (7, 23)), (quiet, (7, 9))] {
            let mut e = open(&source);
            select(&mut e, line, at);
            let old = e.undo.current().blocks[line as usize].clone();
            let old = old.as_paragraph().expect("a paragraph").text.clone();
            done(apply(&mut e, command.clone()));
            let new = e.undo.current().blocks[line as usize].clone();
            let new = new.as_paragraph().expect("a paragraph").text.clone();
            let rest = &old[at.1 as usize..];
            assert_eq!(new, format!("{}{wanted}{rest}", &old[..at.0 as usize]));
            assert!(shown(&mut e, line).contains(&format!("[{wanted}")));
        }
    }
    /* Beside the controls nothing goes in. */
    let mut e = open(&source);
    select(&mut e, 0, (0, 0));
    let refused = apply(&mut e, html("<p>Omar</p>"));
    let kind = Some(bridge::ErrorKind::Protected);
    assert!(matches!(refused, Event::Error { kind: k, .. } if k == kind));
}
