//! Issue #127 — what a saved file says of itself.

use super::*;
use crate::incremental_layout_tests::Twins;
use engine::file_record::{FileRecord, Moment};
use format_doc::test_builder::{DocSpec, Para, build};
use format_docx::parts::core_props::{CoreProps, parse_core_props_xml};
use format_docx::test_fixtures::bound::{bound_docx, core_xml};
use format_docx::test_fixtures::{docx_with_body, package_with_body, zip_entries};
use std::collections::BTreeMap;
use std::io::Read;

const CORE: &str = "docProps/core.xml";
const ROOT_RELS: &str = "_rels/.rels";
const TYPES: &str = "[Content_Types].xml";
const TEXT: &str = "word/document.xml";

/// `hour`:30 in the evening of 24 December 2026, in Riyadh.
fn clock(hour: u32) -> Command {
    Command::SetRenderDate {
        year: 2026,
        month: 12,
        day: 24,
        hour: Some(hour),
        minute: Some(30),
        second: Some(5),
        utc_offset: Some(180),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    e.apply_sync(cmd)
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let name = cmd.kind().name();
    let reply = apply(e, cmd);
    assert!(!matches!(reply, Event::Error { .. }), "{name}: {reply:?}");
    reply
}

fn called(e: &mut Engine, name: &str) {
    let named = Command::SetReviewIdentity {
        author: name.into(),
        date: String::new(),
        next_only: false,
    };
    ok(e, named);
}

fn typed(e: &mut Engine, text: &str) {
    let insert = Command::InsertText {
        at: None,
        text: text.into(),
    };
    ok(e, insert);
}

/// A new document, made at 7:30:05 PM.
fn new_document() -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    ok(&mut e, clock(19));
    ok(&mut e, Command::CloseDocument { defaults: None });
    e
}

fn save(e: &mut Engine) -> Vec<u8> {
    let format = DocFormat::Docx;
    match ok(e, Command::SaveDocument { format }) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// Opened at 9:30:05 PM.
fn open(bytes: &[u8]) -> Engine {
    open_as(DocFormat::Docx, bytes)
}

fn open_as(format: DocFormat, bytes: &[u8]) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    ok(&mut e, clock(21));
    let open = Command::OpenDocument {
        bytes: bytes.to_vec(),
        format,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    };
    ok(&mut e, open);
    e
}

/// The parts of a package our own reader opens, by name; each is there once.
fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    format_docx::read_docx(bytes).expect("our reader opens it");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    let mut parts = BTreeMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("an entry");
        let (name, mut data) = (entry.name().to_owned(), Vec::new());
        entry.read_to_end(&mut data).expect("bytes");
        assert!(parts.insert(name.clone(), data).is_none(), "{name} twice");
    }
    parts
}

fn said(bytes: &[u8]) -> CoreProps {
    let parts = parts(bytes);
    let part = parts.get(CORE).expect("the file says something");
    parse_core_props_xml(part).expect("readable")
}

fn count(bytes: &[u8], part: &str, text: &str) -> usize {
    let xml = String::from_utf8(parts(bytes)[part].clone()).expect("UTF-8");
    xml.matches(text).count()
}

fn at(text: &str) -> Option<Moment> {
    Some(Moment::parse(text).expect("a time"))
}

/// `source` with the core properties `xml`.
fn with_core(source: &[u8], xml: &str) -> Vec<u8> {
    let mut parts = parts(source);
    let row = "<Relationship Id=\"rId70\" Type=\"http://schemas.openxmlformats.org/package/2006/\
               relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>";
    let rels = String::from_utf8(parts[ROOT_RELS].clone()).expect("UTF-8");
    let rels = rels.replace("</Relationships>", &format!("{row}</Relationships>"));
    parts.insert(ROOT_RELS.into(), rels.into_bytes());
    parts.insert(CORE.into(), xml.as_bytes().to_vec());
    let entries = parts.iter().map(|(name, data)| (&**name, &**data));
    zip_entries(entries.collect())
}

fn core(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)[CORE].clone()).expect("UTF-8")
}

/// The package names the part once in each of its two tables.
fn assert_named_once(bytes: &[u8]) {
    let rel = "/metadata/core-properties\"";
    assert_eq!(count(bytes, ROOT_RELS, rel), 1, "relationships");
    assert_eq!(count(bytes, TYPES, "\"/docProps/core.xml\""), 1, "types");
}

#[test]
fn a_document_made_here_says_who_made_it_when_and_how_often_it_was_saved() {
    let mut e = new_document();
    called(&mut e, "Test Writer");
    typed(&mut e, "words");
    ok(&mut e, clock(20));
    let first = save(&mut e);
    assert_named_once(&first);
    let one = said(&first);
    assert_eq!(one.creator.as_deref(), Some("Test Writer"));
    assert_eq!(one.title, None);
    let record = FileRecord {
        author: None,
        created: at("2026-12-24T16:30:05Z"),
        saved: at("2026-12-24T17:30:05Z"),
        saved_by: Some("Test Writer".into()),
        printed: None,
        revision: Some(1),
    };
    assert_eq!(one.record, record);

    /* Saved again as it is: the same file, whatever the time. */
    ok(&mut e, clock(21));
    assert_eq!(parts(&save(&mut e)), parts(&first));

    typed(&mut e, " more");
    ok(&mut e, clock(22));
    let second = save(&mut e);
    assert_named_once(&second);
    let more = FileRecord {
        saved: at("2026-12-24T19:30:05Z"),
        revision: Some(2),
        ..record
    };
    assert_eq!(said(&second).record, more);

    /* What it says is there when it is opened, and stays. */
    let mut again = open(&second);
    assert_eq!(again.field_env().author.as_deref(), Some("Test Writer"));
    assert_eq!(parts(&save(&mut again)), parts(&second));
}

/// "You" is what the engine signs with until somebody says who they are.
#[test]
fn as_long_as_nobody_gave_a_name_the_file_has_none() {
    let mut e = new_document();
    typed(&mut e, "words");
    let bytes = save(&mut e);
    let xml = core(&bytes);
    assert!(
        !xml.contains("creator") && !xml.contains("lastModifiedBy"),
        "{xml}"
    );
    assert_eq!(said(&bytes).record.revision, Some(1));
    assert_eq!(e.field_env().author, None);
    called(&mut e, "You");
    assert_eq!(e.field_env().author, None);
}

/// Every other byte of the part, and every other part, is the file's.
#[test]
fn an_opened_file_keeps_its_own_part_and_gets_what_the_save_changed() {
    let body = "<w:p><w:r><w:t>text</w:t></w:r></w:p>";
    let source = bound_docx(body, "A &amp; B");
    let before = parts(&source);
    let mut e = open(&source);
    called(&mut e, "Test Writer");
    ok(&mut e, clock(22));
    assert_eq!(parts(&save(&mut e)), before, "nothing was changed");

    typed(&mut e, "new ");
    let bytes = save(&mut e);
    let old = core_xml("A &amp; B");
    let new = old
        .replace("<cp:revision>3<", "<cp:revision>4<")
        .replace("2026-12-24T10:00:00Z", "2026-12-24T19:30:05Z")
        .replace(
            "</cp:coreProperties>",
            "<cp:lastModifiedBy>Test Writer</cp:lastModifiedBy></cp:coreProperties>",
        );
    assert_eq!(core(&bytes), new);
    let changed: Vec<_> = parts(&bytes)
        .into_iter()
        .filter(|(name, data)| before.get(name) != Some(data))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(changed, [CORE, TEXT]);
    assert_eq!(e.field_env().author.as_deref(), Some("Test Author"));
}

/// Whoever saved it before did not save this, and when it was made stays
/// spelled as it was.
#[test]
fn a_save_by_nobody_known_is_not_signed_with_the_name_before() {
    let source = docx_with_body("<w:p><w:r><w:t>text</w:t></w:r></w:p>");
    let made = "<dcterms:created xsi:type=\"dcterms:W3CDTF\">2026-01-01T03:00:00.0+03:00</dcterms:created>";
    let own = core_xml("T").replace(
        "<cp:revision>",
        &format!("<cp:lastModifiedBy>Somebody Else</cp:lastModifiedBy>{made}<cp:revision>"),
    );
    let mut e = open(&with_core(&source, &own));
    typed(&mut e, "new ");
    let bytes = save(&mut e);
    let xml = core(&bytes);
    assert!(
        xml.contains("<cp:lastModifiedBy></cp:lastModifiedBy>"),
        "{xml}"
    );
    assert!(xml.contains(made), "{xml}");
    let record = said(&bytes).record;
    assert_eq!(record.created, at("2026-01-01T00:00:00Z"));
    assert_eq!((record.revision, record.saved_by), (Some(4), None));
}

/// An edit adds no part and no row to somebody's package.
#[test]
fn a_file_that_says_nothing_of_itself_goes_on_saying_nothing() {
    let source = docx_with_body("<w:p><w:r><w:t>text</w:t></w:r></w:p>");
    let mut before = parts(&source);
    let mut e = open(&source);
    typed(&mut e, "new ");
    let mut after = parts(&save(&mut e));
    assert_ne!(before.remove(TEXT), after.remove(TEXT));
    assert_eq!(after, before);
}

/// A file counts in UTC: a clock that does not say how far it is from it is
/// none for a file.
#[test]
fn a_clock_without_its_distance_from_utc_dates_nothing() {
    let set = |utc_offset| Command::SetRenderDate {
        year: 2026,
        month: 12,
        day: 24,
        hour: Some(9),
        minute: Some(0),
        second: None,
        utc_offset,
    };
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("words"));
    ok(&mut e, set(None));
    ok(&mut e, Command::CloseDocument { defaults: None });
    assert!(!parts(&save(&mut e)).contains_key(CORE));
    for wrong in [1440, -1440, i32::MIN, i32::MAX] {
        let reply = apply(&mut e, set(Some(wrong)));
        assert!(matches!(reply, Event::Error { .. }), "{wrong}: {reply:?}");
    }
    ok(&mut e, set(Some(-300)));
    let record = said(&save(&mut e)).record;
    assert_eq!(record.saved, at("2026-12-24T14:00:00Z"));
    assert_eq!(record.created, record.saved);
}

#[test]
fn a_template_and_a_macro_document_say_it_too() {
    for format in [DocFormat::Dotx, DocFormat::Docm, DocFormat::Dotm] {
        let mut e = new_document();
        let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocument { format })
        else {
            panic!("saved");
        };
        assert_named_once(&bytes);
        assert_eq!(said(&bytes).record.revision, Some(1));
    }
}

/// `<w:removePersonalInformation/>`: no name of anybody who worked on it.
#[test]
fn a_file_that_keeps_no_names_gets_none() {
    let settings = "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:removePersonalInformation/></w:settings>";
    let source = package_with_body("<w:p><w:r><w:t>text</w:t></w:r></w:p>", Some(settings));
    let mut e = open(&with_core(&source, &core_xml("T")));
    called(&mut e, "Test Writer");
    typed(&mut e, "new ");
    let xml = core(&save(&mut e));
    assert!(!xml.contains("Test Writer"), "{xml}");
    assert!(xml.contains("<cp:revision>4</cp:revision>"), "{xml}");
}

/// An old `.doc`, a page of HTML and a text are not by whoever saves them as a
/// Word file, and they were not made then: about both the new file is silent,
/// and AUTHOR keeps the name it shows.
#[test]
fn a_file_of_another_format_was_not_made_here() {
    let doc = build(&DocSpec::new(vec![Para::plain("text")]));
    for (format, bytes) in [
        (DocFormat::Docx, doc.as_slice()),
        (DocFormat::Html, "<p>text</p>".as_bytes()),
        (DocFormat::PlainText, "text".as_bytes()),
    ] {
        let mut e = open_as(format, bytes);
        called(&mut e, "Test Writer");
        assert!(!parts(&save(&mut e)).contains_key(CORE), "nothing changed");
        for crashed in [false, true] {
            if crashed {
                e = crash(&e);
            }
            assert_eq!(e.field_env().author, None);
            assert_eq!(e.pdf_metadata(e.undo.current()).author, None);
            typed(&mut e, "new ");
        }
        let saved = said(&save(&mut e));
        assert_eq!(saved.creator, None);
        let record = FileRecord {
            saved: at("2026-12-24T19:30:05Z"),
            saved_by: Some("Test Writer".into()),
            revision: Some(1),
            ..FileRecord::default()
        };
        assert_eq!(saved.record, record);
        assert_eq!(e.field_env().file.created, None);
    }
}

/// Another engine with the crash snapshot of `e`, at 10:30:05 PM.
fn crash(e: &Engine) -> Engine {
    let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
    let bytes = e.snapshot_bytes().expect("a snapshot");
    again.restore_from_bytes(&bytes).expect("restores");
    ok(&mut again, clock(22));
    again
}

#[test]
fn a_crash_loses_nothing_of_it() {
    let mut e = new_document();
    called(&mut e, "Test Writer");
    typed(&mut e, "words");
    save(&mut e);
    /* Saved, and nothing since: the same file. */
    assert_eq!(parts(&save(&mut crash(&e))), parts(&save(&mut e)));
    typed(&mut e, " more");
    let record = said(&save(&mut crash(&e))).record;
    assert_eq!(record.created, at("2026-12-24T16:30:05Z"));
    assert_eq!(record.saved, at("2026-12-24T19:30:05Z"));
    assert_eq!(record.revision, Some(2));

    /* An opened file says it itself, and whether it was changed is kept. */
    let source = bound_docx("<w:p><w:r><w:t>text</w:t></w:r></w:p>", "T");
    let mut e = open(&source);
    assert_eq!(parts(&save(&mut crash(&e))), parts(&source));
    typed(&mut e, "new ");
    assert_eq!(said(&save(&mut crash(&e))).record.revision, Some(4));
    /* Also where nothing can be undone any more, as in the snapshot of a long
    document, which holds the text as it is and no step before it. */
    e.undo.forget_history();
    assert_eq!(said(&save(&mut crash(&e))).record.revision, Some(4));
}

/// Right behind a crash no font is there yet, and the page cannot be painted
/// with the new date: the user gets the file all the same.
#[test]
fn a_page_that_cannot_be_painted_does_not_cost_the_file() {
    let mut e = open(&with_core(
        &docx_with_body(&hour_field("SAVEDATE")),
        &core_xml("T"),
    ));
    typed(&mut e, "new ");
    let mut e = crash(&e);
    e.fonts.clear();
    assert_eq!(said(&save(&mut e)).record.revision, Some(4));
    ok(&mut e, clock(22));
}

/// A paragraph with a field that shows an hour and a minute.
fn hour_field(code: &str) -> String {
    format!(
        "<w:p><w:fldSimple w:instr=\" {code} \\@ &quot;HH:mm&quot; \">\
         <w:r><w:t>old</w:t></w:r></w:fldSimple></w:p>"
    )
}

/// Every save has a new time for the file. Where no field shows one, the pages
/// are those they were: the next letter lays out its own.
#[test]
fn a_letter_behind_a_save_lays_out_its_own_page() {
    let text = "Some words of a paragraph.\n".repeat(400);
    let mut e = open_as(DocFormat::PlainText, text.as_bytes());
    e.lazy_layout.min_target_y = 1.0e9;
    typed(&mut e, "a");
    ok(&mut e, clock(22));
    save(&mut e);
    ok(&mut e, clock(21));
    let before = incremental_layout::tally();
    typed(&mut e, "b");
    let after = incremental_layout::tally();
    let pages = after.pages - before.pages;
    let fresh = after.fresh_pages - before.fresh_pages;
    assert!(pages > 5 && fresh <= 3, "{fresh} of {pages}");
}

/// So a layout goes on from places that are older than the save: a date put in
/// behind it, into the text or into the header, is this save's all the same.
#[test]
fn a_date_put_in_behind_a_save_is_laid_out_as_in_full() {
    let body = "<w:p><w:r><w:t>Some words.</w:t></w:r></w:p>".repeat(300);
    let bytes = with_core(&docx_with_body(&body), &core_xml("T"));
    let format = DocFormat::Docx;
    let insert = |text: &str| Command::InsertText {
        at: None,
        text: text.into(),
    };
    let caret_to = |block| Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(block, 4),
            end: bpos_top(block, 4),
        },
        caret: bpos_top(block, 4),
    };
    let date = |block: u32, offset: u32| {
        let kind = bridge::FieldKind::Date;
        let instruction = "SAVEDATE \\@ \"HH:mm\"".into();
        let at = Some(bpos_top(block, offset + 2));
        [
            Command::InsertField { at: None, kind },
            Command::SetFieldInstruction { at, instruction },
        ]
    };
    for in_header in [false, true] {
        let mut steps = vec![
            clock(21),
            Command::OpenDocument {
                bytes: bytes.clone(),
                format,
                name: None,
                defaults: None,
                limits: None,
                password: None,
            },
            insert("a"),
            clock(22),
            Command::SaveDocument { format },
            clock(21),
            insert("b"),
        ];
        if in_header {
            let area = bridge::HeaderFooterArea::Header;
            let (page, slot) = (0, None);
            steps.push(Command::EnterHeaderFooter { page, area, slot });
            steps.extend(date(0, 0));
            steps.extend([Command::ExitHeaderFooter, caret_to(150)]);
        } else {
            steps.push(caret_to(150));
            steps.extend(date(150, 4));
        }
        steps.push(insert("c"));
        let mut twins = Twins::new(DocumentTree::from_text(""), 1.0e9);
        for (step, cmd) in steps.iter().enumerate() {
            twins.apply(cmd, &format!("in the header: {in_header}, step {step}"));
        }
        assert!(twins.quick.undo.current().shows_file_times());
        let pages = live_field_tests::painted(&twins.quick).concat();
        let line = if in_header {
            "Somec words."
        } else {
            "Some22:30c words."
        };
        assert!(pages.contains(&format!("\n{line}\n")), "{pages}");
    }
}

/// The clock of a save is not that of the page: the shell puts the page's back
/// behind it. TIME shows what it showed, SAVEDATE the save.
#[test]
fn a_save_leaves_the_time_on_the_page_alone() {
    let text = "<w:p><w:r><w:t>text</w:t></w:r></w:p>".to_owned();
    let body = [text, hour_field("TIME"), hour_field("SAVEDATE")].concat();
    let mut e = open(&with_core(&docx_with_body(&body), &core_xml("T")));
    typed(&mut e, "new ");
    let painted = e.paint_geometry_seq;
    ok(&mut e, clock(22));
    save(&mut e);
    assert_eq!(e.paint_geometry_seq, painted, "not with the save's clock");
    ok(&mut e, clock(21));
    assert_eq!(e.paint_geometry_seq, painted + 1);
    let page = live_field_tests::painted(&e).concat();
    assert!(page.ends_with("\n21:30\n22:30\n"), "{page}");

    /* A save with nothing new in it has nothing new to show. */
    ok(&mut e, clock(23));
    save(&mut e);
    ok(&mut e, clock(21));
    assert_eq!(e.paint_geometry_seq, painted + 1);
}

#[test]
fn author_is_the_name_given_on_the_page_and_in_a_pdf() {
    let mut e = new_document();
    called(&mut e, "First Name");
    let kind = bridge::FieldKind::Author;
    ok(&mut e, Command::InsertField { at: None, kind });
    let text = |e: &Engine| {
        e.undo
            .current()
            .nth_paragraph(0)
            .expect("text")
            .text
            .clone()
    };
    assert_eq!(text(&e), "First Name");
    /* Until it was saved it is whoever writes; then the file has its author. */
    called(&mut e, "Second Name");
    assert_eq!(e.field_env().author.as_deref(), Some("Second Name"));
    save(&mut e);
    called(&mut e, "Third Name");
    assert_eq!(e.field_env().author.as_deref(), Some("Second Name"));
    let pdf = e.pdf_metadata(e.undo.current());
    assert_eq!(pdf.author.as_deref(), Some("Second Name"));
    typed(&mut e, "!");
    let last = said(&save(&mut e));
    assert_eq!(last.creator.as_deref(), Some("Second Name"));
    assert_eq!(last.record.saved_by.as_deref(), Some("Third Name"));
}

/// Issue #1068 — the three dates of a file: as it was made, as the last save
/// left it, and one it does not say, which keeps its result.
#[test]
fn a_date_field_shows_when_the_file_was_made_and_saved() {
    let field = |code: &str| {
        format!(
            "<w:p><w:fldSimple w:instr=\" {code} \\@ &quot;yyyy-MM-dd HH:mm&quot; \">\
             <w:r><w:t>old</w:t></w:r></w:fldSimple></w:p>"
        )
    };
    let body = ["CREATEDATE", "SAVEDATE", "PRINTDATE"].map(field).concat();
    let made =
        "<dcterms:created xsi:type=\"dcterms:W3CDTF\">2026-01-01T00:00:00Z</dcterms:created>";
    let own = core_xml("T").replace("<cp:revision>", &format!("{made}<cp:revision>"));
    let source = with_core(&docx_with_body(&body), &own);
    let texts = |doc: &DocumentTree| {
        [0, 1, 2].map(|n| doc.nth_paragraph(n).expect("a paragraph").text.clone())
    };

    /* Nobody changed anything: the results stay as somebody wrote them. */
    let mut e = open(&source);
    assert_eq!(parts(&save(&mut e)), parts(&source));

    ok(&mut e, Command::UpdateFields);
    let now = texts(e.undo.current());
    assert_eq!(now, ["2026-01-01 03:00", "2026-12-24 13:00", "old"]);

    /* The save says its own time, in the file and to the page. */
    ok(&mut e, clock(22));
    let saved = format_docx::read_docx(&save(&mut e))
        .expect("read")
        .document;
    assert_eq!(
        texts(&saved),
        ["2026-01-01 03:00", "2026-12-24 22:30", "old"]
    );
    let times = e.field_env().file;
    assert_eq!(times.saved, Some(((2026, 12, 24), [22, 30, 5])));
    assert_eq!(times.printed, None);
}
