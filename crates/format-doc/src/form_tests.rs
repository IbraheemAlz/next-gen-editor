//! Form fields and the protection of a document (issue #1083), over files
//! built in memory. The three fields of the first test hold the bytes
//! LibreOffice writes for them.

use engine::form_field::{self, FormField};
use engine::{Block, DocumentTree, InlineKind, MarkerRole, Paragraph, ProtectionEdit};
use format_docx::opens_protection;

use crate::describe::assert_survives_a_save;
use crate::test_builder::forms::{First, data, field, plain, special};
use crate::test_builder::{DocSpec, Para, Run, build, sprm};
use crate::{LegacyContent, NotImported, read_doc};

/// The document as it is after a save, and what the import left out.
#[track_caller]
fn import(spec: &DocSpec) -> (DocumentTree, Vec<(LegacyContent, u32)>) {
    let import = read_doc(&build(spec)).expect("the built document imports");
    let lost = import.not_imported.iter();
    let lost = lost.map(|n: &NotImported| (n.content, n.count)).collect();
    (assert_survives_a_save(&import.document), lost)
}

fn paragraphs(d: &DocumentTree) -> Vec<Paragraph> {
    let own = |b: &Block| b.as_paragraph().cloned();
    d.blocks.iter().filter_map(own).collect()
}

/// `before`, the field, `after`.
fn asks(before: &str, field: Vec<Run>, after: &str) -> Para {
    let mut runs = vec![plain(before)];
    runs.extend(field);
    runs.push(plain(after));
    Para::new(runs, Vec::new())
}

fn the_field(p: &Paragraph) -> (&FormField, String) {
    let [object] = &p.inline_objects[..] else {
        panic!("one object in {p:?}");
    };
    let InlineKind::FormField { field } = &object.kind else {
        panic!("a form field, not {:?}", object.kind);
    };
    let runs = object.source_xml.clone().expect("its runs");
    (field, String::from_utf8(runs).expect("text"))
}

#[test]
fn a_text_a_box_and_a_list_stay_what_they_are() {
    let text = data(
        0,
        [20, 0],
        "Text1",
        First::Text("Jane Doe"),
        ["", "", ""],
        &[],
    );
    let tick = data(
        0x0185,
        [0, 0],
        "Check1",
        First::State(0),
        ["", "Press F1", "Tick it"],
        &[],
    );
    let cities = ["Riyadh", "Jeddah", "Dammam"];
    let list = data(
        0x8006,
        [0, 0],
        "Drop1",
        First::State(0),
        ["", "", ""],
        &cities,
    );
    let second = text.len();
    let third = second + tick.len();
    let mut spec = DocSpec::new(vec![
        asks("Name: ", field("FORMTEXT", 0, "Sara"), "."),
        asks("Agreed: ", field("FORMCHECKBOX", second, ""), ""),
        asks("City: ", field("FORMDROPDOWN", third, ""), " (KSA)"),
    ]);
    spec.data = [text, tick, list].concat();
    let (d, lost) = import(&spec);
    assert_eq!(lost, []);
    let p = paragraphs(&d);

    assert_eq!(p[0].text, "Name: Sara.");
    let [typed] = &p[0].fields[..] else {
        panic!("one field in {:?}", p[0]);
    };
    assert_eq!((typed.start, typed.end), (6, 10));
    assert_eq!(typed.instruction, "FORMTEXT");
    let open = typed.source.as_deref().expect("its form data").open.clone();
    let open = String::from_utf8(open).expect("text");
    for says in [
        "<w:name w:val=\"Text1\"/><w:enabled/>",
        "<w:textInput><w:default w:val=\"Jane Doe\"/><w:maxLength w:val=\"20\"/></w:textInput>",
    ] {
        assert!(open.contains(says), "{says} in {open}");
    }

    assert_eq!(p[1].text, "Agreed: \u{FFFC}");
    let (ticked, runs) = the_field(&p[1]);
    let automatic = FormField::CheckBox {
        checked: true,
        size_half_pt: None,
    };
    assert_eq!(*ticked, automatic);
    assert_eq!(form_field::name(runs.as_bytes()), "Check1");
    assert!(form_field::is_enabled(runs.as_bytes()));
    assert!(runs.contains("<w:helpText w:type=\"text\" w:val=\"Press F1\"/>"));
    assert!(runs.contains("<w:statusText w:type=\"text\" w:val=\"Tick it\"/>"));

    assert_eq!(p[2].text, "City: \u{FFFC} (KSA)");
    let chosen = FormField::DropDown {
        entries: cities.map(String::from).to_vec(),
        selected: 1,
    };
    assert_eq!(*the_field(&p[2]).0, chosen);
}

/// A box nobody has touched is as it is at first; this one has a size of its
/// own and is locked. It looks like the text around it, on every one of its
/// runs.
#[test]
fn a_box_says_its_size_its_first_state_and_its_look() {
    let untouched = 1 | 25 << 2 | 1 << 9 | 1 << 10;
    let mut runs = field("FORMCHECKBOX", 0, "");
    for r in &mut runs {
        r.chpx.extend(sprm::bold(true));
    }
    let mut spec = DocSpec::new(vec![asks("", runs, "yes")]);
    spec.data = data(
        untouched,
        [0, 24],
        "A & \"B\"",
        First::State(1),
        ["", "", ""],
        &[],
    );
    let (d, lost) = import(&spec);
    assert_eq!(lost, []);
    let p = &paragraphs(&d)[0];
    let (field, runs) = the_field(p);
    let large = FormField::CheckBox {
        checked: true,
        size_half_pt: Some(24),
    };
    assert_eq!(*field, large);
    assert_eq!(form_field::name(runs.as_bytes()), "A & \"B\"");
    assert!(!form_field::is_enabled(runs.as_bytes()));
    assert_eq!(runs.matches("<w:rPr><w:b/>").count(), 4, "{runs}");
    let bold: Vec<_> = p.spans.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(bold, [(0, 3)]);
}

/// Every kind of text a field may ask for, and what it is allowed to be.
#[test]
fn a_text_field_says_what_it_takes() {
    let kinds = [
        (1u16, "number", "#,##0"),
        (2, "date", "d/M/yyyy"),
        (3, "currentDate", "d/M/yyyy"),
        (4, "currentTime", "HH:mm"),
        (5, "calculated", "0.00"),
    ];
    for (kind, name, format) in kinds {
        let mut spec = DocSpec::new(vec![asks("", field("FORMTEXT", 0, "1"), "")]);
        spec.data = data(
            kind << 11 | 1 << 14,
            [0, 0],
            "",
            First::Text(""),
            [format, "", ""],
            &[],
        );
        let (d, lost) = import(&spec);
        assert_eq!(lost, []);
        let p = &paragraphs(&d)[0];
        let source = p.fields[0].source.as_deref().expect("its form data");
        let open = String::from_utf8(source.open.clone()).expect("text");
        let says = format!(
            "<w:enabled/><w:calcOnExit/><w:textInput><w:type w:val=\"{name}\"/>\
             <w:format w:val=\"{format}\"/></w:textInput>"
        );
        assert!(open.contains(&says), "{says} in {open}");
    }
}

/// A place to type in that is empty is kept as markup, as the `.docx` reader
/// keeps one.
#[test]
fn an_empty_text_field_is_kept() {
    let mut spec = DocSpec::new(vec![asks("Name: ", field("FORMTEXT", 0, ""), ".")]);
    spec.data = data(0, [0, 0], "Text1", First::Text(""), ["", "", ""], &[]);
    let (d, lost) = import(&spec);
    assert_eq!(lost, []);
    let p = &paragraphs(&d)[0];
    assert_eq!(p.text, "Name: .");
    let markers = &p.source_markup.as_deref().expect("markup").markers;
    let mut kept = markers.iter().filter(|m| m.role == MarkerRole::Content);
    let kept = kept.next().expect("the field");
    assert_eq!(kept.at, 6);
    let xml = String::from_utf8_lossy(&kept.xml);
    assert!(xml.contains("<w:name w:val=\"Text1\"/>"), "{xml}");
}

/// A field without its data: a text is still a text and its field, a box and a
/// list are counted. No length of the data is trusted.
#[test]
fn damaged_form_fields_are_counted() {
    let good = data(1, [0, 0], "Check1", First::State(0), ["", "", ""], &[]);
    let mut long = data(2, [0, 0], "Drop1", First::State(9), ["", "", ""], &["One"]);
    let entries = long.len() - 12;
    long[entries..entries + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    let second = good.len();
    let mut spec = DocSpec::new(vec![
        asks("a", field("FORMTEXT", 0, "typed"), ""),
        asks("b", field("FORMCHECKBOX", 999_999, ""), ""),
        asks("c", field("FORMDROPDOWN", 0, ""), ""),
        asks("d", field("FORMDROPDOWN", second, ""), ""),
        asks("e", field("PAGE", 0, "7"), ""),
        Para::new(
            vec![
                plain("f"),
                special("\u{13}"),
                plain("FORMCHECKBOX"),
                special("\u{15}"),
            ],
            Vec::new(),
        ),
    ]);
    spec.data = [good.clone(), long].concat();
    let (d, lost) = import(&spec);
    assert_eq!(lost, [(LegacyContent::Forms, 3)]);
    let p = paragraphs(&d);
    let texts: Vec<&str> = p.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["atyped", "b", "c", "d\u{FFFC}", "e7", "f"]);
    assert_eq!(p[0].fields[0].instruction, "FORMTEXT");
    assert!(p[0].fields[0].source.as_deref().is_none_or(|s| {
        let open = String::from_utf8_lossy(&s.open);
        !open.contains("<w:ffData>")
    }));
    let one = FormField::DropDown {
        entries: vec!["One".into()],
        selected: 0,
    };
    assert_eq!(*the_field(&p[3]).0, one);

    /* The same cut off at every byte. */
    for cut in 0..good.len() {
        let mut spec = DocSpec::new(vec![asks("", field("FORMCHECKBOX", 0, ""), "")]);
        spec.data = good[..cut].to_vec();
        if cut >= 4 {
            spec.data[..4].copy_from_slice(&(cut as u32).to_le_bytes());
        }
        let import = read_doc(&build(&spec)).expect("the built document imports");
        assert_eq!(import.not_imported.len(), 1, "cut at {cut}");
    }
}

/// Whatever stands in the texts of a form field, the document can be saved.
#[test]
fn a_form_field_says_nothing_that_no_xml_can_hold() {
    let bad = "a\u{1}\r\u{B}\u{FFFF}\"<&\u{0}b";
    let mut spec = DocSpec::new(vec![asks("", field("FORMDROPDOWN", 0, ""), "")]);
    spec.data = data(2, [0, 0], bad, First::State(0), [bad, bad, bad], &[bad]);
    let (d, lost) = import(&spec);
    assert_eq!(lost, []);
    let p = paragraphs(&d);
    let (list, xml) = the_field(&p[0]);
    let clean = "a   \u{FFFD}\"<& b".to_owned();
    let one = FormField::DropDown {
        entries: vec![clean],
        selected: 0,
    };
    assert_eq!((list, xml.chars().any(|c| c < ' ')), (&one, false));
}

/// What may be changed in a protected document, by the bits of its properties.
#[test]
fn a_protected_document_stays_protected() {
    let asked = |more: u32, later: u8, key: u32| {
        let mut spec = DocSpec::new(vec![Para::plain("Text")]);
        spec.dop = vec![0u8; 610];
        spec.dop[4..8].copy_from_slice(&more.to_le_bytes());
        spec.dop[78..82].copy_from_slice(&key.to_le_bytes());
        spec.dop[594] = later;
        let (d, lost) = import(&spec);
        (d.protection_mode(), lost)
    };
    let (forms, tracked, comments) = (1u32 << 25, 1 << 30, 1 << 20);
    assert_eq!(asked(0, 0, 0), (None, vec![]));
    assert_eq!(asked(forms, 0, 0), (Some(ProtectionEdit::Forms), vec![]));
    assert_eq!(
        asked(tracked, 0, 0),
        (Some(ProtectionEdit::TrackedChanges), vec![])
    );
    assert_eq!(
        asked(comments, 0, 0),
        (Some(ProtectionEdit::Comments), vec![])
    );
    assert_eq!(
        asked(comments, 1, 0),
        (Some(ProtectionEdit::ReadOnly), vec![])
    );
    assert_eq!(asked(comments, 0x40, 0), (None, vec![]));
    assert_eq!(asked(0, 0, 0x1234_5678), (None, vec![]));
}

/// Issue #1328 — the password that ends the protection in Word ends it here and
/// in the `.docx` a save writes. The file has 32 bits of it, here those Word
/// wrote for "test".
#[test]
fn the_password_of_a_protection_comes_along() {
    let mut spec = DocSpec::new(vec![Para::plain("Text")]);
    spec.dop = vec![0u8; 84];
    spec.dop[7] = 0x02;
    let ended_by = |spec: &DocSpec| {
        let (d, lost) = import(spec);
        assert_eq!(lost, []);
        assert_eq!(d.protection_mode(), Some(ProtectionEdit::Forms));
        d.settings.protection.expect("protected")
    };
    assert!(!ended_by(&spec).has_password());
    spec.dop[78..82].copy_from_slice(&[0xEB, 0xCB, 0xC6, 0x1F]);
    let protection = ended_by(&spec);
    assert!(protection.has_password());
    assert_eq!(opens_protection(&protection, "test"), Ok(true));
}

/// A section of a protected form that is free stays free.
#[test]
fn a_free_section_of_a_form_stays_free() {
    let mut free = Para::plain("Free");
    free.mark = '\u{C}';
    let mut spec = DocSpec::new(vec![free, Para::plain("The form")]);
    let end = spec.cp_of("The form");
    spec.sections = vec![
        (end, sprm::free_in_a_form(true)),
        (spec.ccp_text(), sprm::free_in_a_form(false)),
    ];
    spec.dop = vec![0u8; 84];
    spec.dop[7] = 0x02;
    let (d, lost) = import(&spec);
    assert_eq!(lost, []);
    let p = paragraphs(&d);
    let free = p[0].section_end.as_deref().expect("a section");
    let says = |xml: &Option<Vec<u8>>| {
        let xml = String::from_utf8_lossy(xml.as_deref().unwrap_or_default());
        xml.contains("<w:formProt w:val=\"0\"/>")
    };
    assert!(says(&free.source_xml), "{:?}", free.source_xml);
    assert!(!says(&d.body_section.source_xml));
}
