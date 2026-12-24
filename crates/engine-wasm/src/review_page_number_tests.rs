//! Issue #1054 — page numbers put in and taken out with review mode on: the
//! whole life of the record ([`crate::review_record_tests`]) for every kind of
//! header there is, and what a second choice makes of the first.

use crate::review_record_tests::{assert_same_package, check, letter, open, p, parts, save, track};
use crate::story_tab_tests::apply;
use crate::*;
use bridge::{HeaderFooterArea, PageNumberPlace};
use format_docx::test_fixtures as fixtures;

const HEADER: HeaderFooterArea = HeaderFooterArea::Header;

fn number(place: PageNumberPlace, with_count: bool) -> Command {
    Command::InsertPageNumbers {
        area: HEADER,
        place,
        with_count,
        role: None,
    }
}

fn run(e: &mut Engine, cmd: Command) {
    let evt = apply(e, cmd);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

/// A document whose header is `content`.
fn with_header(content: &str) -> Vec<u8> {
    let mut source = parts(&fixtures::page_margins_docx(1440, 1440, 1, 0));
    let header = source.get_mut("word/header1.xml").unwrap();
    header.truncate(header.find("<w:p>").unwrap());
    *header += &format!("{content}</w:hdr>");
    let styles = source.get_mut("word/styles.xml").unwrap();
    *styles = styles.replace(
        "</w:styles>",
        "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/>\
         </w:style><w:style w:type=\"paragraph\" w:styleId=\"Header\"><w:name w:val=\"header\"/>\
         <w:basedOn w:val=\"Normal\"/></w:style></w:styles>",
    );
    let entries = source
        .iter()
        .map(|(name, xml)| (name.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

/// A field as Word writes it.
fn field(code: &str, result: &str) -> String {
    let mark = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    format!(
        "{}<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>{}\
         <w:r><w:rPr><w:noProof/></w:rPr><w:t>{result}</w:t></w:r>{}",
        mark("begin"),
        mark("separate"),
        mark("end")
    )
}

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

/// "Page 1 of 3", in the middle of its line. The file has the numbers of the
/// first page: a save writes them into a header somebody edited (#1119).
fn numbered() -> String {
    format!(
        "<w:p w:rsidR=\"00A7\"><w:pPr><w:pStyle w:val=\"Header\"/><w:jc w:val=\"center\"/></w:pPr>\
         {}{}{}{}</w:p>",
        text("Page "),
        field("PAGE", "1"),
        text(" of "),
        field("NUMPAGES", "3")
    )
}

fn row_of(cells: &[String]) -> String {
    let grid = "<w:gridCol w:w=\"3000\"/>".repeat(cells.len());
    let cells = cells
        .iter()
        .map(|c| format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{c}</w:tc>"));
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>{grid}\
         </w:tblGrid><w:tr>{}</w:tr></w:tbl>",
        cells.collect::<String>()
    )
}

/// The wrapper Word puts around a number from its gallery.
fn wrapped(content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"77\"/><w:docPartObj><w:docPartGallery \
         w:val=\"Page Numbers (Top of Page)\"/><w:docPartUnique/></w:docPartObj></w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

const EMPTY: &str = "<w:p w:rsidR=\"00C1\"><w:pPr><w:ind w:left=\"720\"/></w:pPr></w:p>";

fn headers() -> Vec<String> {
    let [report, year] = [p("Report"), p("2026")];
    let cells = |c: [&str; 3]| row_of(&c.map(|t| if t.is_empty() { EMPTY.into() } else { p(t) }));
    let beside = [p("Report"), numbered(), EMPTY.to_owned()];
    let in_line = format!(
        "<w:p>{}{}{}</w:p>",
        text("Report - Page "),
        field("PAGE", "1"),
        text(" - Draft")
    );
    vec![
        "<w:p/>".into(),
        EMPTY.into(),
        p(" "),
        format!("{report}{year}"),
        format!("{EMPTY}{report}"),
        format!("{}{EMPTY}", cells(["", "", ""])),
        format!("{}{EMPTY}", cells(["Acme", "", "x"])),
        numbered(),
        format!("{}{report}", numbered()),
        format!("{report}{}", numbered()),
        format!("{}{EMPTY}", wrapped(&numbered())),
        format!("{}{EMPTY}", row_of(&beside)),
        format!("{}{EMPTY}", row_of(&[numbered()])),
        in_line,
    ]
}

#[test]
fn a_page_number_put_in_is_recorded() {
    for header in headers() {
        for (place, count) in [
            (PageNumberPlace::Left, false),
            (PageNumberPlace::Center, true),
            (PageNumberPlace::Right, false),
        ] {
            println!("{place:?} {count} {header}");
            check(&with_header(&header), &|e| run(e, number(place, count)));
        }
    }
}

#[test]
fn page_numbers_taken_out_are_recorded() {
    for header in headers().into_iter().filter(|h| h.contains("PAGE")) {
        println!("{header}");
        check(&with_header(&header), &|e| {
            run(e, Command::RemovePageNumbers)
        });
    }
}

/// A second choice changes the number that is there, and what this reviewer
/// put in goes without a trace.
#[test]
fn a_number_put_in_under_review_goes_without_a_record() {
    for header in headers() {
        println!("{header}");
        let mut e = open(&with_header(&header));
        track(&mut e, true);
        let before = parts(&save(&mut e));
        run(&mut e, number(PageNumberPlace::Left, false));
        let once = e.undo.stored().revision_entries().len();
        run(&mut e, number(PageNumberPlace::Right, false));
        assert_eq!(e.undo.stored().revision_entries().len(), once, "{header}");
        let steps = e.undo.current_step();
        run(&mut e, number(PageNumberPlace::Right, false));
        assert_eq!(e.undo.current_step(), steps, "the same number again");
        run(&mut e, Command::RemovePageNumbers);
        let left = e.undo.stored().revision_entries().len();
        if header.contains("PAGE") {
            let mut alone = open(&with_header(&header));
            track(&mut alone, true);
            run(&mut alone, Command::RemovePageNumbers);
            let alone = alone.undo.stored().revision_entries().len();
            assert_eq!(left, alone, "as if the new one had never been there");
        } else if header.contains("<w:tbl>") && !header.contains("Acme") {
            assert_eq!(left, 1, "the three empty cells went for good");
        } else {
            assert_eq!(left, 0, "{header}");
            assert_same_package(&parts(&save(&mut e)), &before, "taken out again");
            assert!(e.page_marks_state().is_none_or(|m| !m.page_numbers));
        }
    }
}

/// A document without a header gets one, which a rejection leaves empty.
#[test]
fn a_new_header_is_left_empty() {
    let mut e = open(&letter());
    track(&mut e, true);
    run(&mut e, number(PageNumberPlace::Center, false));
    let doc = e.undo.stored();
    assert_eq!(doc.revision_entries().len(), 1);
    let rejected = doc.resolve_all_revisions(false);
    let lines = rejected.headers.values().next().expect("a header");
    let [engine::Block::Paragraph(line)] = lines.as_slice() else {
        panic!("{lines:?}")
    };
    assert_eq!(line.text, "");
    let accepted = doc.resolve_all_revisions(true);
    let line = accepted.headers.values().next().expect("a header")[0].as_paragraph();
    assert_eq!(line.map(|p| p.text.as_str()), Some("1"));
}

/// The caret of a header being edited stands behind the new number, and beside
/// the same text when a number goes.
#[test]
fn the_caret_of_an_open_header_stays_in_its_place() {
    let source = with_header(&format!("{}{}", numbered(), p("Report")));
    let mut e = open(&source);
    let (page, slot) = (0, None);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page,
            area: HEADER,
            slot,
        },
    );
    let at = |block: u32, offset: u32| {
        let at = bpos_top(block, offset);
        let range = BridgeLogicalRange {
            start: at.clone(),
            end: at.clone(),
        };
        Command::SetSelection { range, caret: at }
    };
    run(&mut e, at(1, 3));
    track(&mut e, true);
    let caret = |e: &Engine| {
        let caret = &e.selection.as_ref().expect("a caret").caret;
        let p = e.with_selection_doc(|d| {
            let path = bridge_to_engine_path(caret.path.clone());
            d.paragraph_at_path(&path).expect("its paragraph").clone()
        });
        p.text[..caret.offset as usize].to_owned()
    };
    run(&mut e, number(PageNumberPlace::Left, true));
    assert_eq!(caret(&e), "1 of 1");
    run(&mut e, at(2, 3));
    assert_eq!(caret(&e), "Rep");
    run(&mut e, Command::RemovePageNumbers);
    assert_eq!(caret(&e), "Rep");
    let doc = e.undo.stored().resolve_all_revisions(false);
    let header = doc.headers.values().next().expect("the header");
    assert_eq!(header.len(), 2);
}
