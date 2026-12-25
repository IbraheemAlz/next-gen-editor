//! Issues #827 / #828 — the date of an Arabic document: inserted, updated,
//! saved, opened again, replayed; and a date control that counts by the
//! civil calendar of Saudi Arabia.
//!
//! Gated on `fuzz-native` like the other tests that drive real `Command`s
//! through `Engine::apply_sync`.

use super::*;

/// 9:05 on this day of December 2026.
fn clock(day: u32) -> Command {
    Command::SetRenderDate {
        year: 2026,
        month: 12,
        day,
        hour: Some(9),
        minute: Some(5),
        second: Some(0),
        utc_offset: None,
    }
}

fn insert(text: &str, kind: bridge::FieldKind) -> Command {
    Command::InsertField {
        at: Some(bpos_top(0, text.len() as u32)),
        kind,
    }
}

fn text(e: &Engine) -> String {
    e.undo.current().nth_paragraph(0).expect("p").text.clone()
}

fn saved(e: &mut Engine) -> Vec<u8> {
    match e.apply_sync(Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

fn document_xml(package: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("part");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut part, &mut out).expect("utf-8");
    out
}

const LABEL: &str = "التاريخ: ";

#[test]
fn a_hijri_date_is_inserted_updated_saved_and_opened_again() {
    let mut e = Engine::new_headless(DocumentTree::from_text(LABEL));
    e.apply_sync(clock(24));
    e.apply_sync(insert(LABEL, bridge::FieldKind::HijriDate));
    assert_eq!(text(&e), "التاريخ: 15 رجب 1448");
    e.apply_sync(clock(25));
    e.apply_sync(Command::UpdateFields);
    assert_eq!(text(&e), "التاريخ: 16 رجب 1448");
    e.apply_sync(Command::Undo);
    assert_eq!(text(&e), "التاريخ: 15 رجب 1448");

    /* A save writes the day it is saved on. Word takes the language of the
    run with the field code, which says that it is right-to-left. */
    let package = saved(&mut e);
    let xml = document_xml(&package);
    assert!(xml.contains("16 رجب 1448"), "{xml}");
    assert!(
        xml.contains(
            "<w:r><w:rPr><w:rtl/></w:rPr><w:instrText xml:space=\"preserve\">\
             DATE \\u \\@ \"d MMMM yyyy\"</w:instrText></w:r>"
        ),
        "{xml}"
    );

    let mut again = Engine::new_headless(DocumentTree::from_text(""));
    again.apply_sync(clock(25));
    let opened = again.apply_sync(Command::OpenDocument {
        bytes: package,
        format: bridge::DocFormat::Docx,
        name: None,
        password: None,
        limits: None,
        defaults: None,
    });
    assert!(matches!(opened, Event::DocumentLoaded { .. }), "{opened:?}");
    assert_eq!(text(&again), "التاريخ: 16 رجب 1448");
    assert_eq!(document_xml(&saved(&mut again)), xml, "nothing was edited");
    again.apply_sync(clock(31));
    again.apply_sync(Command::UpdateFields);
    assert_eq!(text(&again), "التاريخ: 22 رجب 1448");
}

#[test]
fn a_replayed_insertion_shows_the_same_date() {
    let base = DocumentTree::from_text(LABEL);
    let snapshot = Engine::new_headless(base).snapshot_bytes().expect("bytes");
    let mut e = Engine::new_headless(DocumentTree::from_text("other"));
    e.apply_sync(clock(1));
    e.apply_sync(Command::Recover {
        snapshot,
        log_tail: vec![clock(24), insert(LABEL, bridge::FieldKind::HijriDate)],
        renderer_downgrade: None,
        package: None,
    });
    assert_eq!(text(&e), "التاريخ: 15 رجب 1448");
}

/// A changed code is as right-to-left as the one it replaces, and what it
/// holds is escaped.
#[test]
fn a_changed_code_keeps_the_direction_of_its_text() {
    let mut e = Engine::new_headless(DocumentTree::from_text(LABEL));
    e.apply_sync(clock(24));
    e.apply_sync(insert(LABEL, bridge::FieldKind::LongDate));
    e.apply_sync(Command::SetFieldInstruction {
        at: Some(bpos_top(0, LABEL.len() as u32 + 1)),
        instruction: "DATE \\h \\@ \"d MMMM '<&>' yyyy\"".into(),
    });
    e.apply_sync(Command::UpdateFields);
    assert_eq!(text(&e), "التاريخ: 15 رجب <&> 1448");
    let xml = document_xml(&saved(&mut e));
    assert!(
        xml.contains(
            "<w:r><w:rPr><w:rtl/></w:rPr><w:instrText xml:space=\"preserve\">\
             DATE \\h \\@ \"d MMMM '&lt;&amp;&gt;' yyyy\"</w:instrText></w:r>"
        ),
        "{xml}"
    );
}

/// The date with the month's name, in the language of the text beside it.
#[test]
fn a_long_date_speaks_the_language_of_the_text() {
    for (label, want) in [
        (LABEL, "التاريخ: 24 ديسمبر 2026"),
        ("Date: ", "Date: 24 December 2026"),
    ] {
        let mut e = Engine::new_headless(DocumentTree::from_text(label));
        e.apply_sync(clock(24));
        e.apply_sync(insert(label, bridge::FieldKind::LongDate));
        assert_eq!(text(&e), want);
        let marked = document_xml(&saved(&mut e)).contains("<w:rtl/>");
        assert_eq!(marked, label == LABEL);
    }
}

/// `umalqura` is the published calendar: 1 Ramadan 1446 was 1 March 2025,
/// which the calculated calendar takes for the second.
#[test]
fn a_date_control_counts_by_the_calendar_it_names() {
    for (calendar, want, civil) in [
        ("umalqura", "1 رمضان 1446", true),
        ("hijri", "2 رمضان 1446", false),
    ] {
        let body = format!(
            "<w:p><w:pPr><w:bidi/></w:pPr><w:sdt><w:sdtPr><w:id w:val=\"7\"/><w:date>\
             <w:dateFormat w:val=\"d MMMM yyyy\"/><w:lid w:val=\"ar-SA\"/>\
             <w:storeMappedDataAs w:val=\"dateTime\"/><w:calendar w:val=\"{calendar}\"/>\
             </w:date></w:sdtPr><w:sdtContent><w:r><w:rPr><w:rtl/></w:rPr><w:t>اليوم</w:t>\
             </w:r></w:sdtContent></w:sdt></w:p>"
        );
        let package = format_docx::test_fixtures::docx_with_body(&body);
        let doc = format_docx::read_docx(&package).expect("read").document;
        let mut e = Engine::new_headless(doc);
        let evt = e.apply_sync(Command::SetControlValue {
            at: Some(bpos_top(0, 2)),
            value: bridge::ControlValue::Date {
                year: 2025,
                month: 3,
                day: 1,
            },
        });
        assert_eq!(text(&e), want);
        let Event::SelectionChanged {
            control: Some(control),
            ..
        } = evt
        else {
            panic!("{evt:?}");
        };
        assert!(
            matches!(
                control.kind,
                bridge::ControlKind::Date { hijri: true, umm_al_qura, .. } if umm_al_qura == civil
            ),
            "{control:?}"
        );
    }
}
