//! Issue #1046 — what a command puts in takes the place of the selection, and
//! stands in the content control whose text or prompt was selected: every
//! command that puts something in, in every story, with and without review
//! mode, live and when the event log is replayed.

use super::object_selection_tests::{inserts, state};
use super::replay_journal_tests::point_at;
use super::review_record_tests::{A4, check, done, open, p, parts, save, track};
use super::story_tab_tests::apply;
use super::text_box_history_tests::point_in_box;
use super::*;
use bridge::{CommandKind as K, ErrorKind, FieldKind, HeaderFooterArea as Area};
use format_docx::test_fixtures as fixtures;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Where the lines stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Home {
    Body,
    Cell,
    Header,
    Note,
    TextBox,
}

pub(super) const HOMES: [Home; 5] = [
    Home::Body,
    Home::Cell,
    Home::Header,
    Home::Note,
    Home::TextBox,
];

/// The line each thing stands in; line 0 is plain.
const WORDS: u32 = 1;
const NAME: u32 = 2;
const NOTE: u32 = 3;
const CITY: u32 = 4;
const TOWN: u32 = 5;
const ALONE: u32 = 6;
const FIRST: u32 = 7;
const ARABIC: u32 = 8;
const LOCKED: u32 = 9;

pub(super) fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// A line that is the bookmark `first`.
fn marked(text: &str) -> String {
    p(text)
        .replace(
            "<w:r>",
            "<w:bookmarkStart w:id=\"90\" w:name=\"first\"/><w:r>",
        )
        .replace("</w:r>", "</w:r><w:bookmarkEnd w:id=\"90\"/>")
}

fn sdt(id: u32, props: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{props}</w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

/// Bold words in a line; a prompt in a plain text and in a rich text control,
/// text in both, one that is all of its line, one that begins it; Arabic; one
/// that is locked. What is typed over the prompt of the rich one is italic.
fn lines() -> String {
    const HINT: &str = "<w:placeholder><w:docPart w:val=\"X\"/></w:placeholder><w:showingPlcHdr/>";
    let bold = "<w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">Omar</w:t></w:r>";
    let prompt = "<w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr>\
                  <w:t xml:space=\"preserve\">Enter your full name</w:t></w:r>";
    let line = |content: &[&str]| format!("<w:p>{}</w:p>", content.concat());
    let text = "<w:text/>";
    [
        p("the start"),
        line(&[&run("Mary and "), bold, &run(" came.")]),
        line(&[
            &run("Name: "),
            &sdt(1, &format!("{HINT}{text}"), prompt),
            &run(" (required)"),
        ]),
        line(&[
            &run("Note: "),
            &sdt(2, &format!("<w:rPr><w:i/></w:rPr>{HINT}"), prompt),
            &run(" (required)"),
        ]),
        line(&[&run("City: "), &sdt(3, text, &run("Riyadh")), &run(" now")]),
        line(&[&run("Town: "), &sdt(4, "", &run("Jeddah")), &run(" now")]),
        line(&[&sdt(5, "", &run("Alone"))]),
        line(&[&sdt(6, "", &run("First")), &run(" word")]),
        line(&[
            "<w:pPr><w:bidi/></w:pPr>",
            &run("\u{62C}\u{627}\u{621} "),
            &sdt(7, "", &run("\u{639}\u{645}\u{631}")),
            &run(" \u{627}\u{644}\u{64A}\u{648}\u{645}"),
        ]),
        line(&[
            &run("Keep "),
            &sdt(8, "<w:lock w:val=\"contentLocked\"/>", &run("this")),
            &run(" word"),
        ]),
        p("the end"),
    ]
    .concat()
}

const BOX: (&str, &str) = (
    "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" \
     relativeHeight=\"1\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
     <wp:simplePos x=\"0\" y=\"0\"/>\
     <wp:positionH relativeFrom=\"column\"><wp:posOffset>0</wp:posOffset></wp:positionH>\
     <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
     <wp:extent cx=\"3657600\" cy=\"3657600\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"Box\"/>\
     <a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
     <wps:wsp><wps:txbx><w:txbxContent>",
    "</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor>\
     </w:drawing></w:r>",
);

/// A file with [`lines`] in `home`.
fn source(home: Home) -> Vec<u8> {
    source_of(home, &lines())
}

/// A file with `lines` in `home`; the first line of its text is the bookmark
/// `first`.
pub(super) fn source_of(home: Home, lines: &str) -> Vec<u8> {
    let root = |name: &str, content: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:{name} xmlns:w=\"{W}\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
             xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
             xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
             xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
             {content}</w:{name}>"
        )
    };
    let mark = |start: &str, end: &str| {
        let line = marked("the start");
        let line = line.replacen("<w:p>", &format!("<w:p>{start}"), 1);
        line.replacen("</w:p>", &format!("{end}</w:p>"), 1) + &p("after")
    };
    let note_mark = "<w:r><w:footnoteReference w:id=\"1\"/></w:r>";
    let body = match home {
        Home::Body => lines.replacen(&p("the start"), &marked("the start"), 1),
        Home::Cell => {
            let table = "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
                         <w:gridCol w:w=\"9000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
                         <w:tcW w:w=\"9000\" w:type=\"dxa\"/></w:tcPr>";
            let before = marked("the start");
            format!(
                "{before}{table}{}</w:tc></w:tr></w:tbl>{}",
                lines,
                p("after")
            )
        }
        Home::Note => mark("", note_mark),
        Home::TextBox => mark(&format!("{}{lines}{}", BOX.0, BOX.1), ""),
        Home::Header => mark("", ""),
    };
    let header = "<w:headerReference w:type=\"default\" r:id=\"rId3\"/>";
    let section = A4.replacen("<w:sectPr>", &format!("<w:sectPr>{header}"), 1);
    let mut package = parts(&fixtures::lists_and_headings_docx());
    package.insert(
        "word/document.xml".into(),
        root("document", &format!("<w:body>{body}{section}</w:body>")),
    );
    let band = match home {
        Home::Header => lines.to_owned(),
        _ => p("the header"),
    };
    package.insert("word/header1.xml".into(), root("hdr", &band));
    let numbered = "<w:p><w:r><w:footnoteRef/></w:r>";
    let note = match home {
        Home::Note => lines.replacen("<w:p>", numbered, 1),
        _ => p("a note").replacen("<w:p>", numbered, 1),
    };
    let notes = fixtures::note_separators("footnote", "")
        + &format!("<w:footnote w:id=\"1\">{note}</w:footnote>");
    package.insert("word/footnotes.xml".into(), root("footnotes", &notes));
    let entry = "<w:docParts><w:docPart><w:docPartPr><w:name w:val=\"X\"/></w:docPartPr>\
                 <w:docPartBody><w:p><w:r><w:t>Enter your full name</w:t></w:r></w:p>\
                 </w:docPartBody></w:docPart></w:docParts>";
    let glossary = "word/glossary/document.xml";
    package.insert(glossary.into(), root("glossaryDocument", entry));
    let prompt = "<w:style w:type=\"character\" w:styleId=\"PlaceholderText\">\
                  <w:name w:val=\"Placeholder Text\"/>\
                  <w:rPr><w:color w:val=\"666666\"/></w:rPr></w:style></w:styles>";
    let styles = package.get_mut("word/styles.xml").expect("the styles");
    *styles = styles.replacen("</w:styles>", prompt, 1);
    let entries = package.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

/// Goes into the story the lines of `home` are in.
pub(super) fn enter(e: &mut Engine, home: Home) {
    match home {
        Home::Body | Home::Cell => {}
        Home::Header => {
            let (page, slot) = (0, None);
            let area = Area::Header;
            done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
        }
        Home::Note => {
            let kind = engine::NoteKind::Footnote;
            e.enter_note_story(engine::NoteAnchor { kind, id: 1 }, 0, 0);
        }
        Home::TextBox => {
            e.document_geometry().expect("a layout");
            let (page, at) = point_in_box(e, 0);
            done(apply(e, Command::PlaceCaretAtPoint { page, at }));
        }
    }
    assert_eq!(e.story_active(), !matches!(home, Home::Body | Home::Cell));
}

/// `offset` in line `line`.
pub(super) fn at(home: Home, line: u32, offset: u32) -> BridgeLogicalPos {
    let mut pos = bpos_top(line, offset);
    if home == Home::Cell {
        let cell = BridgePathStep::Cell { row: 0, col: 0 };
        pos.path
            .steps
            .splice(0..0, [BridgePathStep::Block { idx: 1 }, cell]);
    }
    pos
}

/// Selects it, and what the event log keeps of that: what a double click takes
/// depends on the page, which a replay does not have.
pub(super) fn select(e: &mut Engine, home: Home, line: u32, (from, to): (u32, u32)) -> Command {
    let cmd = if (line, (from, to)) == DOUBLE_CLICKED {
        let at = point_at(e, &at(home, line, from).path, from + 1);
        Command::SelectWordAt { at }
    } else {
        let caret = at(home, line, to);
        let range = BridgeLogicalRange {
            start: at(home, line, from),
            end: caret.clone(),
        };
        Command::SetSelection { range, caret }
    };
    done(apply(e, cmd.clone()));
    e.journal_entry_for(&cmd, true)
}

/// The lines of the saved story: `[ ]` a content control, `{code:result}` a
/// field, `<` `>` recorded as new, `-` recorded as deleted, `P` a drawing, `E`
/// an equation, `*` a note's mark, `|` a break of the line, `^` one of the page
/// or the column, `#` a table.
pub(super) fn outline(xml: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut inside: Option<(String, u32)> = None;
    for piece in xml.split('<').skip(1) {
        let (tag, text) = piece.split_once('>').expect("a tag");
        let name = tag.split([' ', '/']).find(|s| !s.is_empty()).unwrap_or("");
        let (closes, empty) = (tag.starts_with('/'), tag.ends_with('/'));
        if let Some((outer, depth)) = &mut inside {
            if name == outer.as_str() && !empty {
                *depth = if closes { *depth - 1 } else { *depth + 1 };
            }
            if *depth == 0 {
                inside = None;
            }
            continue;
        }
        let line = out.last_mut().expect("a line");
        let sign = match name {
            "w:drawing" | "mc:AlternateContent" | "w:pict" | "w:object" => "P",
            "m:oMath" | "m:oMathPara" => "E",
            _ => "",
        };
        if !sign.is_empty() {
            line.push_str(sign);
            inside = (!empty).then(|| (name.to_owned(), 1));
            continue;
        }
        match name {
            "w:sdtContent" if empty => line.push_str("[]"),
            "w:sdtContent" => line.push(if closes { ']' } else { '[' }),
            "w:t" | "w:delText" if !closes => line.push_str(text),
            "w:ins" if !empty => line.push(if closes { '>' } else { '<' }),
            "w:del" if !empty => line.push('-'),
            "w:instrText" | "w:delInstrText" if !closes => line.push_str(text.trim()),
            "w:fldChar" if tag.contains("\"begin\"") => line.push('{'),
            "w:fldChar" if tag.contains("\"separate\"") => line.push(':'),
            "w:fldChar" if tag.contains("\"end\"") => line.push('}'),
            "w:fldSimple" if closes => line.push('}'),
            "w:fldSimple" => {
                let code = tag.split("w:instr=\"").nth(1).expect("a code");
                let code = code.split('"').next().expect("a code").trim().to_owned();
                line.push_str(&format!("{{{code}:"));
                if empty {
                    line.push('}');
                }
            }
            "w:footnoteReference" | "w:endnoteReference" => line.push('*'),
            "w:tab" => line.push('\t'),
            "w:br" if tag.contains("page") || tag.contains("column") => line.push('^'),
            "w:br" => line.push('|'),
            "w:tbl" if !closes => line.push('#'),
            "w:p" if closes || empty => out.push(String::new()),
            _ => {}
        }
    }
    out
}

pub(super) fn saved_story(e: &mut Engine, home: Home) -> String {
    let mut parts = parts(&save(e));
    let name = match home {
        Home::Body | Home::Cell | Home::TextBox => "word/document.xml",
        Home::Header => "word/header1.xml",
        Home::Note => "word/footnotes.xml",
    };
    let xml = parts.remove(name).expect("the part");
    let (from, to) = match home {
        Home::Body => ("<w:body>", "<w:sectPr>"),
        Home::Cell => ("<w:tcPr>", "</w:tbl>"),
        Home::Header => ("<w:p>", "</w:hdr>"),
        Home::Note => ("w:id=\"1\">", "</w:footnote>"),
        Home::TextBox => ("<w:txbxContent>", "</w:txbxContent>"),
    };
    let start = xml.find(from).expect("a start");
    let end = start + xml[start..].rfind(to).expect("an end");
    xml[start..end].to_owned()
}

/// The commands whose content takes the place of the selection, and how
/// [`outline`] shows it.
fn replacing() -> Vec<(Command, &'static str)> {
    let shown = |cmd: Command| {
        let sign = match cmd.kind() {
            K::InsertText => "typed",
            K::InsertField => "{AUTHOR:You}",
            K::InsertReference => "{REF first:the start}",
            K::InsertImage | K::InsertHorizontalLine | K::InsertChart => "P",
            K::InsertEquation => "E",
            K::InsertColumnBreak => "^",
            K::InsertTextWrappingBreak => "|",
            _ => return None,
        };
        Some((cmd, sign))
    };
    let all: Vec<_> = inserts().into_iter().filter_map(shown).collect();
    assert_eq!(all.len(), 9);
    all
}

/// A selection in a line, the line behind the edit (`X`: what was put in),
/// and as it is recorded in review mode.
type Case = (u32, (u32, u32), &'static str, &'static str);

/// "Omar " of [`WORDS`], as a double click selects it.
const DOUBLE_CLICKED: (u32, (u32, u32)) = (WORDS, (9, 14));

const CASES: [Case; 11] = [
    (
        WORDS,
        (9, 13),
        "Mary and X came.",
        "Mary and <X>-Omar- came.",
    ),
    /* A double-clicked word: its space stays, as when one types (a break takes
    it along, [`assert_put`]). */
    (
        DOUBLE_CLICKED.0,
        DOUBLE_CLICKED.1,
        "Mary and X came.",
        "Mary and <X>-Omar- came.",
    ),
    (
        NAME,
        (6, 26),
        "Name: [X] (required)",
        "Name: [<X>] (required)",
    ),
    (
        NOTE,
        (6, 26),
        "Note: [X] (required)",
        "Note: [<X>] (required)",
    ),
    (CITY, (6, 12), "City: [X] now", "City: [<X>-Riyadh-] now"),
    (TOWN, (6, 12), "Town: [X] now", "Town: [<X>-Jeddah-] now"),
    (TOWN, (6, 9), "Town: [Xdah] now", "Town: [<X>-Jed-dah] now"),
    (TOWN, (9, 12), "Town: [JedX] now", "Town: [Jed<X>-dah-] now"),
    (ALONE, (0, 5), "[X]", "[<X>-Alone-]"),
    (FIRST, (0, 2), "[Xrst] word", "[<X>-Fi-rst] word"),
    (
        ARABIC,
        (7, 13),
        "\u{62C}\u{627}\u{621} [X] \u{627}\u{644}\u{64A}\u{648}\u{645}",
        "\u{62C}\u{627}\u{621} [<X>-\u{639}\u{645}\u{631}-] \u{627}\u{644}\u{64A}\u{648}\u{645}",
    ),
];

/// A document in which one thing after the other goes in and is undone.
struct Bench {
    home: Home,
    e: Engine,
    /// The one an event log is played back in, and where that log begins.
    back: Engine,
    snapshot: Vec<u8>,
    log: Vec<Command>,
    /// The story before each edit.
    before: String,
}

impl Bench {
    fn new(home: Home, tracked: bool) -> Self {
        let source = source(home);
        let mut e = open(&source);
        let snapshot = e.snapshot_bytes().expect("a snapshot");
        enter(&mut e, home);
        let mut log = Vec::new();
        if tracked {
            track(&mut e, true);
            log.push(Command::ToggleTrackChanges { enabled: true });
        }
        Self {
            home,
            before: saved_story(&mut e, home),
            e,
            back: open(&source),
            snapshot,
            log,
        }
    }

    /// `insert` over the selection of `case`: what the story reads then.
    fn put(&mut self, insert: &Command, (line, sel, ..): Case) -> Vec<String> {
        let (home, e) = (self.home, &mut self.e);
        let tag = format!("{home:?}, {:?} over {line} {sel:?}", insert.kind());
        let selected = select(e, home, line, sel);
        let evt = apply(e, insert.clone());
        assert!(!matches!(evt, Event::Error { .. }), "{tag}: {evt:?}");
        /* The event log alone leads to the same document and selection. */
        if !e.story_active() {
            let mut log_tail = self.log.clone();
            log_tail.extend([selected, insert.clone()]);
            let recover = Command::Recover {
                snapshot: self.snapshot.clone(),
                log_tail,
                renderer_downgrade: None,
                package: None,
            };
            done(apply(&mut self.back, recover));
            assert!(state(&self.back) == state(e), "{tag}: replayed");
        }
        let now = outline(&saved_story(e, home));
        done(apply(e, Command::Undo));
        assert_eq!(saved_story(e, home), self.before, "{tag}: one step");
        now
    }
}

/// A column is broken in the text of the body and of a header (issue #1302).
fn takes(home: Home, insert: &Command) -> bool {
    insert.kind() != K::InsertColumnBreak || matches!(home, Home::Body | Home::Header)
}

fn assert_put(home: Home, cases: &[Case]) {
    for tracked in [false, true] {
        let mut bench = Bench::new(home, tracked);
        for (insert, sign) in replacing() {
            if !takes(home, &insert) {
                continue;
            }
            for case in cases {
                let (line, sel, plain, recorded) = *case;
                /* A line does not begin with the space of the word replaced. */
                let breaks = matches!(sign, "^" | "|") && sel == (9, 14);
                let want = match (breaks, tracked) {
                    (false, false) => plain,
                    (false, true) => recorded,
                    (true, false) => "Mary and Xcame.",
                    (true, true) => "Mary and <X>-Omar -came.",
                };
                let now = bench.put(&insert, *case);
                let tag = format!(
                    "{home:?}: {:?} over {sel:?}, tracked {tracked}",
                    insert.kind()
                );
                assert_eq!(now[line as usize], want.replace('X', sign), "{tag}");
                assert_eq!(now[0], "the start", "{tag}");
                assert_eq!(now[now.len() - 2], "the end", "{tag}: {now:?}");
            }
        }
    }
}

#[test]
fn what_goes_in_stands_where_the_selection_was() {
    assert_put(Home::Body, &CASES);
}

#[test]
fn so_it_does_in_a_cell_a_header_a_note_and_a_text_box() {
    for home in HOMES.into_iter().filter(|h| *h != Home::Body) {
        assert_put(home, &[CASES[0], CASES[2], CASES[10]]);
    }
}

/// Rejected, the file is what it was; accepted, what it is without review mode.
#[test]
fn a_reviewer_can_take_each_of_them_back() {
    for home in HOMES {
        let source = source(home);
        for (insert, _) in replacing() {
            let everywhere = [K::InsertText, K::InsertField, K::InsertImage];
            let cases = match home {
                Home::Body => &[CASES[0], CASES[2], CASES[6]][..],
                _ if everywhere.contains(&insert.kind()) => &CASES[2..3],
                _ => continue,
            };
            for &(line, sel, ..) in cases {
                check(&source, &|e| {
                    enter(e, home);
                    select(e, home, line, sel);
                    done(apply(e, insert.clone()));
                });
            }
        }
    }
}

/// What goes behind the selection, or beside it, leaves it alone.
#[test]
fn the_number_of_a_note_and_what_floats_replace_nothing() {
    let behind = [
        (K::InsertFootnote, "*"),
        (K::InsertEndnote, "*"),
        (K::InsertTextBox, "P"),
        (K::InsertShape, "P"),
    ];
    let mut bench = Bench::new(Home::Body, false);
    for (insert, sign) in inserts().into_iter().filter_map(|c| {
        let sign = behind.iter().find(|(k, _)| *k == c.kind())?.1;
        Some((c, sign))
    }) {
        for (case, want) in [
            (CASES[0], "Mary and OmarX came."),
            (CASES[2], "Name: [Enter your full name]X (required)"),
            (CASES[5], "Town: [JeddahX] now"),
        ] {
            let now = bench.put(&insert, case);
            assert_eq!(now[case.0 as usize], want.replace('X', sign), "{insert:?}");
        }
    }
}

/// The runs of the line `line`, each with its text and properties.
fn runs(e: &mut Engine, home: Home, line: u32) -> Vec<(String, String)> {
    let xml = saved_story(e, home);
    let line = xml.split("</w:p>").nth(line as usize).expect("the line");
    let run = |r: &str| {
        let r = r.split("</w:r>").next().expect("a run");
        let props = r
            .split_once("<w:rPr>")
            .and_then(|(_, r)| r.split_once("</w:rPr>"));
        (
            outline(r)[0].clone(),
            props.map_or_else(String::new, |p| p.0.to_owned()),
        )
    };
    line.split("<w:r>").skip(1).map(run).collect()
}

/// A field has the look of what it replaces; over a prompt that of the text of
/// its control, and what is armed at the caret goes over both.
#[test]
fn a_field_looks_like_the_text_it_replaces() {
    for home in HOMES {
        for (case, look) in [(CASES[0], "<w:b/>"), (CASES[2], ""), (CASES[3], "<w:i/>")] {
            for armed in [false, true] {
                let mut e = open(&source(home));
                enter(&mut e, home);
                select(&mut e, home, case.0, case.1);
                if armed {
                    let patch = SpanStyle {
                        underline: Some(engine::UnderlineStyle::Single),
                        ..Default::default()
                    };
                    e.arm_typing_format(patch);
                }
                let (at, kind) = (None, FieldKind::Author);
                done(apply(&mut e, Command::InsertField { at, kind }));
                let runs = runs(&mut e, home, case.0);
                let field: Vec<_> = runs
                    .iter()
                    .skip_while(|(text, _)| !text.contains("AUTHOR"))
                    .take_while(|(text, _)| !text.contains('('))
                    .collect();
                let result = field.iter().find(|(text, _)| text == "You");
                let (_, props) = result.unwrap_or_else(|| panic!("{home:?}: {runs:?}"));
                let mut want = look.to_owned();
                if armed {
                    want.push_str("<w:u w:val=\"single\"/>");
                }
                assert_eq!(*props, want, "{home:?}, {:?}: {runs:?}", case.1);
            }
        }
    }
}

/// Another place than the ends of the selection: nothing goes, nor does the
/// format armed at the caret go there.
#[test]
fn a_field_put_in_elsewhere_replaces_nothing() {
    let mut e = open(&source(Home::Body));
    select(&mut e, Home::Body, WORDS, (9, 13));
    let place = Some(at(Home::Body, WORDS, 4));
    let kind = FieldKind::Author;
    done(apply(&mut e, Command::InsertField { at: place, kind }));
    let now = outline(&saved_story(&mut e, Home::Body));
    assert_eq!(now[1], "Mary{AUTHOR:You} and Omar came.");
}

/// Of a control whose content is locked, no part goes.
#[test]
fn nothing_goes_over_a_locked_control() {
    for home in HOMES {
        let mut e = open(&source(home));
        enter(&mut e, home);
        let before = saved_story(&mut e, home);
        for (insert, _) in replacing() {
            if !takes(home, &insert) {
                continue;
            }
            select(&mut e, home, LOCKED, (2, 7));
            let evt = apply(&mut e, insert.clone());
            let refused = matches!(
                &evt,
                Event::Error {
                    kind: Some(ErrorKind::ControlContentLocked),
                    ..
                }
            );
            assert!(refused, "{home:?}: {insert:?}: {evt:?}");
            assert_eq!(saved_story(&mut e, home), before, "{home:?}: {insert:?}");
        }
    }
}
