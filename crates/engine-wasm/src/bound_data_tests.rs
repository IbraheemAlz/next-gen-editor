//! Issue #1190 — the data parts behind the content controls, on whole files:
//! what one typed is what Word shows when it opens the saved file.

use super::*;
use bridge::{ControlValue, SaveNote};
use format_docx::test_fixtures::bound::{
    BOUND_TEXTS, FORM_PART, bound_controls_body, bound_controls_docx, bound_docx, run, sdt,
    title_binding,
};
use std::collections::HashMap;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    block_on(e.apply(cmd))
}

/// An editor with a font and a page, `bytes` open in it.
fn open(bytes: Vec<u8>) -> Engine {
    let mut e = assemble_engine(None, None);
    let face = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
    let font = LoadedFont::parse("test-latin".to_string(), face).expect("parse test font");
    e.fonts.insert("test-latin".to_string(), Arc::new(font));
    e.layout_cfg = Some(RenderConfig {
        font_id: "test-latin".to_string(),
        base_direction: ShapingDirection::Ltr,
        px_size: 16.0,
        line_height: 26.0,
        alignment: Alignment::Start,
        scale: 1.0,
        base_scale: 1.0,
        zoom: 1.0,
    });
    let opened = apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("bound.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    e
}

/// The parts of `bytes` by name.
fn parts(bytes: &[u8]) -> HashMap<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a package");
    let mut out = HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("an entry");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text).expect("utf-8");
        out.insert(entry.name().to_owned(), text);
    }
    out
}

fn save(e: &mut Engine) -> (HashMap<String, String>, Vec<SaveNote>) {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, notes, .. } => {
            format_docx::check_part_xml_well_formed(&bytes, "word/document.xml")
                .expect("well formed");
            (parts(&bytes), notes)
        }
        other => panic!("{other:?}"),
    }
}

fn undo_all(e: &mut Engine) {
    while e.undo.can_undo() {
        apply(e, Command::Undo);
    }
}

/// The save is `source`, part for part and byte for byte, with nothing to
/// tell about it.
fn assert_saves_as_it_was(e: &mut Engine, source: &[u8]) {
    let (saved, notes) = save(e);
    let source = parts(source);
    for (name, was) in &source {
        assert_eq!(saved.get(name), Some(was), "{name}");
    }
    assert_eq!((saved.len(), notes), (source.len(), vec![]));
}

/// The `<w:sdt>` with `id`, from its start to its first end tag.
fn control(xml: &str, id: u32) -> &str {
    let at = xml.find(&format!("<w:id w:val=\"{id}\"/>"));
    let at = at.expect("the control");
    let from = xml[..at].rfind("<w:sdt>").expect("its start");
    let to = at + xml[at..].find("</w:sdt>").expect("its end");
    &xml[from..to]
}

fn lines(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let mut lines = doc.blocks.iter().filter_map(engine::Block::as_paragraph);
    lines.by_ref().map(|p| p.text.to_string()).collect()
}

/// Type `text` into line `line` in front of byte `at`.
fn type_at(e: &mut Engine, line: u32, at: u32, text: &str) -> Event {
    let caret = bpos_top(line, at);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(e, Command::SetSelection { range, caret });
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

/// Put `text` in the place of bytes `from..to` of line `line`.
fn replace(e: &mut Engine, line: u32, from: u32, to: u32, text: &str) -> Event {
    let (start, end) = (bpos_top(line, from), bpos_top(line, to));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    apply(e, Command::SetSelection { range, caret: end });
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

/// The part `name` of the file every test starts from, with the pieces
/// `changes` replaced: each stands in it once.
fn source_with(name: &str, changes: &[(&str, &str)]) -> String {
    let mut part = parts(&bound_controls_docx())[name].clone();
    for (from, to) in changes {
        assert_eq!(part.matches(from).count(), 1, "{from}");
        part = part.replace(from, to);
    }
    part
}

fn set(e: &mut Engine, line: u32, at: u32, value: ControlValue) {
    let at = bpos_top(line, at);
    let evt = apply(
        e,
        Command::SetControlValue {
            at: Some(at),
            value,
        },
    );
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
}

const DOCUMENT: &str = "word/document.xml";
const HEADER: &str = "word/header1.xml";
const CORE_PART: &str = "docProps/core.xml";

#[test]
fn a_file_with_bound_controls_reads_and_saves_as_it_is() {
    let source = bound_controls_docx();
    let mut e = open(source.clone());
    assert_eq!(lines(&e), BOUND_TEXTS);
    assert_saves_as_it_was(&mut e, &source);
}

/// The finding: a title typed on the cover came back as the old one in Word.
#[test]
fn a_title_typed_on_the_cover_is_the_title_of_the_file() {
    let source = bound_controls_docx();
    let mut e = open(source.clone());
    let depth = e.undo.depth();
    replace(&mut e, 0, 0, 6, "R&D");
    assert_eq!(e.undo.depth(), depth + 1, "one step, the header with it");
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    assert_eq!(
        saved[CORE_PART],
        source_with(CORE_PART, &[("Annual report", "R&amp;D report")])
    );
    let cover = control(&saved[DOCUMENT], 101);
    assert!(cover.contains("<w:dataBinding"), "{cover}");
    assert!(cover.contains("R&amp;D"), "{cover}");
    /* The header says it in its own look. */
    let header = control(&saved[HEADER], 201);
    assert!(header.contains("<w:dataBinding"), "{header}");
    assert!(header.contains("<w:i/>"), "{header}");
    assert!(header.contains(">R&amp;D report<"), "{header}");
    assert_eq!(
        control(&saved[HEADER], 202),
        control(&parts(&source)[HEADER], 202)
    );
    for same in ["docProps/app.xml", FORM_PART, "customXml/item2.xml"] {
        assert_eq!(saved[same], source_with(same, &[]), "{same}");
    }

    /* What Word makes of the file: the part's value in every control. */
    let opened = apply(&mut e, Command::SaveDocx);
    let Event::DocumentSaved { bytes, .. } = opened else {
        panic!("{opened:?}");
    };
    let mut again = open(bytes.clone());
    assert_eq!(lines(&again)[0], "R&D report");
    assert_saves_as_it_was(&mut again, &bytes);

    apply(&mut e, Command::Undo);
    assert!(!e.undo.can_undo());
    assert_saves_as_it_was(&mut e, &source);
    apply(&mut e, Command::Redo);
    let (redone, _) = save(&mut e);
    assert_eq!(redone, saved);
}

/// Letter by letter it is one step, and the part has the last word.
#[test]
fn typing_letter_by_letter_ends_in_the_part() {
    let mut e = open(bound_controls_docx());
    let depth = e.undo.depth();
    for (i, c) in " 26".chars().enumerate() {
        type_at(&mut e, 0, 13 + i as u32, &c.to_string());
    }
    let (saved, _) = save(&mut e);
    assert_eq!(
        saved[CORE_PART],
        source_with(CORE_PART, &[("Annual report", "Annual report 26")])
    );
    assert!(e.undo.depth() <= depth + 3);
    undo_all(&mut e);
    assert_saves_as_it_was(&mut e, &bound_controls_docx());
}

#[test]
fn every_kind_of_control_writes_its_value() {
    let mut e = open(bound_controls_docx());
    let day = |year, month, day| ControlValue::Date { year, month, day };
    replace(&mut e, 1, 9, 13, "Aqua");
    set(&mut e, 2, 8, day(2027, 1, 5));
    set(
        &mut e,
        4,
        8,
        ControlValue::Check {
            checked: Some(true),
        },
    );
    set(&mut e, 5, 9, ControlValue::Item { index: 1 });
    set(&mut e, 6, 7, ControlValue::Item { index: 1 });
    type_at(&mut e, 7, 10, "\u{2028}and a half");
    replace(&mut e, 8, 7, 16, "Now full");
    type_at(&mut e, 9, 11, "s");
    set(&mut e, 10, 6, day(2027, 1, 6));
    assert_eq!(
        lines(&e)[1..11],
        [
            "Company: Aqua Ltd.",
            "Date: 5 January 2027.",
            "Name: Second.",
            "Agree: \u{2612}.",
            "Region: South.",
            "Size: Large.",
            "Notes: One\u{2028}and a half\u{2028}Two.",
            "Empty: Now full.",
            "Kind: offers.",
            "Due: 6 January 2027.",
        ]
    );
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    assert_eq!(
        saved[FORM_PART],
        source_with(
            FORM_PART,
            &[
                (">false<", ">true<"),
                (">N<", ">S<"),
                (">Small<", ">L<"),
                ("One\nTwo", "One\nand a half\nTwo"),
                ("<f:empty/>", "<f:empty>Now full</f:empty>"),
                ("'offer'", "'offers'"),
                ("2026-12-24", "2027-01-06"),
            ]
        )
    );
    assert_eq!(
        saved["docProps/app.xml"],
        source_with("docProps/app.xml", &[("Acme Ltd", "Aqua Ltd")])
    );
    assert_eq!(
        saved["customXml/item2.xml"],
        source_with("customXml/item2.xml", &[("2026-12-24T", "2027-01-05T")])
    );
    assert_eq!(saved[CORE_PART], source_with(CORE_PART, &[]));
    let bindings = |xml: &str| xml.matches("dataBinding").count();
    assert_eq!(
        bindings(&saved[DOCUMENT]),
        bindings(&source_with(DOCUMENT, &[]))
    );
    undo_all(&mut e);
    assert_saves_as_it_was(&mut e, &bound_controls_docx());
}

/// An emptied control shows its prompt, and the part says nothing.
#[test]
fn an_emptied_control_empties_its_value() {
    let mut e = open(bound_controls_docx());
    replace(&mut e, 0, 0, 13, "X");
    type_at(&mut e, 0, 1, "");
    let caret = bpos_top(0, 1);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret });
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    assert!(saved[CORE_PART].contains("<dc:title></dc:title>"));
    for (part, id) in [(DOCUMENT, 101), (HEADER, 201)] {
        let control = control(&saved[part], id);
        assert!(control.contains("<w:showingPlcHdr/>"), "{control}");
        assert!(control.contains("<w:dataBinding"), "{control}");
    }
    /* What is typed next is the title again. */
    let prompt = lines(&e)[0].len() as u32;
    replace(&mut e, 0, 0, prompt, "New");
    let (saved, _) = save(&mut e);
    assert!(saved[CORE_PART].contains("<dc:title>New</dc:title>"));
    assert!(control(&saved[HEADER], 201).contains(">New<"));
    assert!(!control(&saved[HEADER], 201).contains("showingPlcHdr"));
}

/// Word leaves a control alone whose element is not there: so do we.
#[test]
fn a_binding_to_nothing_stays_as_it_is() {
    let mut e = open(bound_controls_docx());
    type_at(&mut e, 13, 13, " at all");
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    let gone = control(&saved[DOCUMENT], 114);
    assert!(
        gone.contains("Nowhere at all") && gone.contains("<w:dataBinding"),
        "{gone}"
    );
    assert_eq!(saved[FORM_PART], source_with(FORM_PART, &[]));
}

/// The author typed into the header is the file's, also for an AUTHOR field
/// and an exported PDF.
#[test]
fn a_header_edit_reaches_the_body_and_the_author() {
    let mut e = open(bound_controls_docx());
    /* The body's caret waits in the title while the header is open. */
    let title = bpos_top(0, 13);
    let range = BridgeLogicalRange {
        start: title.clone(),
        end: title.clone(),
    };
    apply(
        &mut e,
        Command::SetSelection {
            range,
            caret: title,
        },
    );
    let area = bridge::HeaderFooterArea::Header;
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    apply(&mut e, enter);
    assert!(e.story_active());
    /* "Report: Annual report by Test Author" */
    replace(&mut e, 0, 25, 36, "Ada");
    replace(&mut e, 0, 8, 21, "Q4");
    assert_eq!(lines(&e)[0], "Q4");
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    assert_eq!(
        saved[CORE_PART],
        source_with(
            CORE_PART,
            &[("Annual report", "Q4"), ("Test Author", "Ada")]
        )
    );
    let doc = e.undo.current();
    assert_eq!(doc.settings.author.as_deref(), Some("Ada"));
    let info = pdf_semantics::document_metadata(doc);
    assert_eq!(info.title.as_deref(), Some("Q4"));
    assert_eq!(info.author.as_deref(), Some("Ada"));
    apply(&mut e, Command::ExitHeaderFooter);
    let caret = e
        .selection
        .as_ref()
        .expect("the body's caret")
        .caret
        .clone();
    assert_eq!(caret, bpos_top(0, 2), "inside the shorter title");
}

/// In review mode the value is the text without what is struck out, and
/// rejecting the changes gives the part its value back.
#[test]
fn a_tracked_title_is_the_text_as_it_would_be() {
    let source = bound_controls_docx();
    let mut e = open(source.clone());
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    replace(&mut e, 0, 0, 6, "Monthly");
    let (saved, notes) = save(&mut e);
    assert_eq!(notes, []);
    assert_eq!(
        saved[CORE_PART],
        source_with(CORE_PART, &[("Annual report", "Monthly report")])
    );
    assert!(saved[DOCUMENT].contains("<w:delText"));
    apply(&mut e, Command::RejectAllRevisions);
    let (saved, _) = save(&mut e);
    assert_eq!(saved[CORE_PART], source_with(CORE_PART, &[]));
    assert!(control(&saved[HEADER], 201).contains(">Annual report<"));
}

/// A program filled in the part and left the words: Word shows the part.
#[test]
fn a_file_shows_what_its_part_says_and_is_not_changed_by_it() {
    let source = bound_docx(&bound_controls_body(), "Filled &amp; in");
    let mut e = open(source.clone());
    assert_eq!(lines(&e)[0], "Filled & in");
    assert_eq!(lines(&e)[1..], BOUND_TEXTS[1..]);
    let doc = e.undo.current();
    let title = doc.blocks[0].as_paragraph().expect("the title");
    assert_eq!(title.style_at(0).bold, Some(true), "in the look it had");
    assert!(!e.undo.can_undo());
    assert_saves_as_it_was(&mut e, &source);
    /* An edit elsewhere takes nothing back; one in the title goes on from
    what is shown. */
    type_at(&mut e, 14, 0, "Here: ");
    let (saved, _) = save(&mut e);
    assert_eq!(saved[CORE_PART], parts(&source)[CORE_PART]);
    assert_eq!(saved[HEADER], parts(&source)[HEADER]);
    type_at(&mut e, 0, 0, "Well ");
    let (saved, _) = save(&mut e);
    assert!(saved[CORE_PART].contains("<dc:title>Well Filled &amp; in</dc:title>"));
    assert!(control(&saved[DOCUMENT], 101).contains("Filled &amp; in"));
}

/// The same inside a table: its bytes stay too.
#[test]
fn a_part_shown_in_a_table_keeps_the_tables_bytes() {
    let title = sdt(101, &(title_binding() + "<w:text/>"), &run("Old"));
    let cell = |content: &str| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4000\" w:type=\"dxa\"/></w:tcPr>{content}</w:tc>")
    };
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"8000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>\
         <w:p>{}</w:p>",
        cell(&format!("<w:p>{title}</w:p>")),
        cell(&format!("<w:p>{}</w:p>", run("Beside"))),
        run("Behind"),
    );
    let source = bound_docx(&body, "New");
    let mut e = open(source.clone());
    let doc = e.undo.current();
    let engine::Block::Table(table) = &doc.blocks[0] else {
        panic!("a table");
    };
    let first = table.rows[0].cells[0].blocks[0].as_paragraph();
    assert_eq!(first.expect("a line").text.as_str(), "New");
    assert_saves_as_it_was(&mut e, &source);
}

/// A restored session goes on where it was: the part with the document.
#[test]
fn a_restored_session_still_has_the_new_value() {
    let mut e = open(bound_controls_docx());
    replace(&mut e, 0, 0, 13, "Restored");
    let snapshot = e.snapshot_bytes().expect("a snapshot");
    let mut again = open(bound_controls_docx());
    let evt = apply(
        &mut again,
        Command::Recover {
            snapshot,
            log_tail: Vec::new(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
    assert_eq!(save(&mut again), save(&mut e));
    apply(&mut again, Command::Undo);
    assert_saves_as_it_was(&mut again, &bound_controls_docx());
}

#[test]
fn an_edited_control_whose_data_cannot_follow_loses_its_binding() {
    let mut e = open(bound_controls_docx());
    /* "Rich: Own words." and "Found: Second." */
    type_at(&mut e, 11, 9, "er");
    type_at(&mut e, 11, 11, "!");
    let (saved, notes) = save(&mut e);
    let rich = control(&saved["word/document.xml"], 112);
    assert!(rich.contains("Owner!"), "{rich}");
    assert!(!rich.contains("dataBinding"), "{rich}");
    assert_eq!(notes, [SaveNote::BindingsRemoved { count: 1 }]);
    type_at(&mut e, 12, 13, "!");
    let (saved, notes) = save(&mut e);
    assert!(!control(&saved["word/document.xml"], 113).contains("dataBinding"));
    assert_eq!(notes, [SaveNote::BindingsRemoved { count: 2 }]);
    /* Undo brings both back, and the note goes. */
    undo_all(&mut e);
    assert_saves_as_it_was(&mut e, &bound_controls_docx());
}

#[test]
fn typing_beside_a_bound_control_keeps_the_binding() {
    let mut e = open(bound_controls_docx());
    let line = BOUND_TEXTS[1].len() as u32;
    type_at(&mut e, 1, 0, "Our ");
    type_at(&mut e, 1, line + 4, " And more.");
    let (saved, notes) = save(&mut e);
    let company = control(&saved["word/document.xml"], 102);
    assert!(company.contains("<w:dataBinding"), "{company}");
    assert_eq!(notes, []);
}

/// The look of a control's words is no value.
#[test]
fn formatting_a_bound_control_keeps_the_binding() {
    let mut e = open(bound_controls_docx());
    let (start, end) = (bpos_top(1, 9), bpos_top(1, 13));
    let range = BridgeLogicalRange {
        start,
        end: end.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret: end });
    let bold = Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Bold,
        underline_style: None,
    };
    apply(&mut e, bold);
    let (saved, notes) = save(&mut e);
    let company = control(&saved["word/document.xml"], 102);
    assert!(company.contains("<w:b/>") && company.contains("<w:dataBinding"));
    assert_eq!(notes, []);
}
