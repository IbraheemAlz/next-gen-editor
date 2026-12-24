//! Issue #430 — a font is one family however it is picked: by the id a host
//! loaded it under, by its name, or read from a saved file; a style's font,
//! size, weight and slant can be set for one script; and a selection says,
//! script by script, what it does not agree on.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::{BridgeDropCap, BridgeSlotMixed, BridgeSpanStylePatch, DropCapKind, FontSlot};
use format_docx::test_fixtures::docx_with_body;
use text_pipeline::test_fonts::renamed;

/// A host's font: its id says nothing about its name.
const HOUSE: &str = "house";
const HOUSE_NAME: &str = "HP Simplified";
const TEXT: &str = "Hamburgefonstiv and more of it";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The editor over `doc`; `house`: with the host's font beside its own.
fn editor(doc: DocumentTree, house: bool) -> Engine {
    let shipped = |file: &str| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
        std::fs::read(format!("{dir}/{file}-Regular.ttf")).expect("a shipped font")
    };
    let mut e = engine_with(doc);
    e.fonts.clear();
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.font_id = "liberation".into();
    }
    let mut faces = vec![
        ("liberation", shipped("LiberationSans")),
        ("amiri", shipped("Amiri")),
    ];
    if house {
        let bytes = renamed(&shipped("LiberationSerif"), &[(0x409, HOUSE_NAME)]);
        faces.push((HOUSE, bytes));
    }
    for (id, bytes) in faces {
        let id = id.to_string();
        ok(&mut e, Command::LoadFont { id, bytes });
    }
    e
}

fn typed(text: &str, house: bool) -> Engine {
    editor(DocumentTree::from_text(text), house)
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) -> Event {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret })
}

fn pick(named: &str) -> Command {
    Command::ApplyFormatting {
        range: None,
        attrs: TextAttrsPatch {
            font_family: Some(named.into()),
            ..Default::default()
        },
    }
}

/// `TEXT` with its first word in the font `named`.
fn with_first_word_in(named: &str, house: bool) -> Engine {
    let mut e = typed(TEXT, house);
    select(&mut e, (0, 0), (0, 15));
    ok(&mut e, pick(named));
    e
}

fn in_heading_1() -> Command {
    Command::ApplyStyle {
        range: None,
        style_id: Some("Heading1".into()),
    }
}

fn modify_heading_1(run: BridgeSpanStylePatch) -> Command {
    Command::ModifyStyle {
        style_id: "Heading1".into(),
        properties: BridgeStyleProperties {
            run_props: Some(run),
            ..Default::default()
        },
    }
}

/// What the pickers show for the first word: `(id, name, flat id)`.
fn shown(e: &mut Engine) -> (String, String, String) {
    match select(e, (0, 0), (0, 15)) {
        Event::SelectionChanged {
            slot_formats,
            resolved_font_latin,
            attrs_at_caret,
            ..
        } => (
            slot_formats.latin.font_family,
            resolved_font_latin,
            attrs_at_caret.font_family,
        ),
        other => panic!("{other:?}"),
    }
}

fn id_name_id(id: &str, name: &str) -> (String, String, String) {
    (id.into(), name.into(), id.into())
}

fn saved(e: &mut Engine) -> Vec<u8> {
    match ok(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

fn reopened(e: &mut Engine) -> DocumentTree {
    let bytes = saved(e);
    format_docx::read_docx(&bytes).expect("reads back").document
}

/// The part `name` of a saved package.
fn part(bytes: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    let mut entry = zip.by_name(name).expect("the part");
    entry.read_to_string(&mut xml).expect("utf-8");
    xml
}

/// The family of the first word, Latin and complex-script.
fn families(doc: &DocumentTree) -> [Option<EngineFontFamily>; 2] {
    let style = doc.nth_paragraph(0).expect("a paragraph").style_at(0);
    [style.font_family, style.font_family_cs]
}

/// The face the first word is drawn with.
fn drawn_with(e: &Engine) -> String {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let first = pages[0].blocks[0].as_paragraph().expect("a paragraph");
    first.lines[0].runs[0].font.clone()
}

/// The issue: picked by its id or by its name, the document holds one family,
/// the font's own name goes into the file, and after a save and reopen the
/// pickers show the entry that was picked.
#[test]
fn a_font_is_one_family_before_and_after_a_save() {
    let by_id = with_first_word_in(HOUSE, true);
    let by_name = with_first_word_in(HOUSE_NAME, true);
    for mut e in [by_id, by_name] {
        let own = EngineFontFamily::from_display_name(HOUSE_NAME);
        assert_eq!(families(e.undo.current()), [own.clone(), own.clone()]);
        assert_eq!(shown(&mut e), id_name_id(HOUSE, HOUSE_NAME));
        assert_eq!(drawn_with(&e), HOUSE);
        let xml = part(&saved(&mut e), "word/document.xml");
        assert!(xml.contains(r#"w:ascii="HP Simplified""#), "{xml}");

        let mut again = editor(reopened(&mut e), true);
        assert_eq!(families(again.undo.current()), [own.clone(), own]);
        assert_eq!(shown(&mut again), id_name_id(HOUSE, HOUSE_NAME));
        assert_eq!(drawn_with(&again), HOUSE);
    }
}

/// Without the font: the name stays as it was written, the id is the one the
/// reopened file gives, and a loaded font of that name takes over.
#[test]
fn a_font_that_is_not_loaded_keeps_its_spelling() {
    let mut e = with_first_word_in(HOUSE_NAME, false);
    assert_eq!(shown(&mut e), id_name_id("hp-simplified", HOUSE_NAME));
    let mut again = editor(reopened(&mut e), false);
    assert_eq!(shown(&mut again), id_name_id("hp-simplified", HOUSE_NAME));
    let mut with_font = editor(reopened(&mut e), true);
    assert_eq!(shown(&mut with_font), id_name_id(HOUSE, HOUSE_NAME));
    assert_eq!(drawn_with(&with_font), HOUSE);
}

/// A crash recovery replays the journal without any font loaded, and still
/// makes the document the user had.
#[test]
fn a_recovery_names_the_font_without_having_it() {
    let house_style = modify_heading_1(BridgeSpanStylePatch {
        font_family: Some(HOUSE.into()),
        ..Default::default()
    });
    let drop_cap = Command::SetDropCap {
        at: Some(bpos_top(0, 0)),
        drop_cap: BridgeDropCap {
            kind: DropCapKind::Dropped,
            lines: 3,
            distance_pt: 0.0,
            font_family: Some(HOUSE.into()),
        },
        measured: None,
    };
    let mut e = typed("", true);
    let mut journal: Vec<Command> = Vec::new();
    let mut raw: Vec<Command> = Vec::new();
    for cmd in [
        Command::OpenDocument {
            bytes: TEXT.into(),
            format: DocFormat::PlainText,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        },
        in_heading_1(),
        house_style,
        Command::SelectAll,
        pick(HOUSE),
        drop_cap,
    ] {
        ok(&mut e, cmd.clone());
        journal.push(e.journal_entry_for(&cmd, true));
        raw.push(cmd);
    }
    let recovered = |tail: Vec<Command>| {
        let mut cold = typed("another document", false);
        ok(
            &mut cold,
            Command::Recover {
                snapshot: Vec::new(),
                log_tail: tail,
                renderer_downgrade: None,
                package: None,
            },
        );
        engine::snapshot::encode(cold.undo.current()).expect("plain data encodes")
    };
    let live = engine::snapshot::encode(e.undo.current()).expect("plain data encodes");
    assert!(recovered(journal) == live, "the recovered document differs");
    assert!(recovered(raw) != live, "the ids alone do not say the name");
}

/// A style's text formatting for one script leaves the other alone, in the
/// model and in the file; without a script it is set for both.
#[test]
fn a_style_is_changed_for_one_script() {
    let run = |slot| BridgeSpanStylePatch {
        font_family: Some("amiri".into()),
        font_size: Some(21.0),
        bold: Some(false),
        italic: Some(true),
        font_slot: slot,
        ..Default::default()
    };
    let latin = |s: &SpanStyle| (s.font_family.clone(), s.font_size, s.bold, s.italic);
    let complex = |s: &SpanStyle| {
        let family = s.font_family_cs.clone();
        (family, s.font_size_cs, s.bold_cs, s.italic_cs)
    };
    let look = |e: &Engine| e.undo.current().styles["Heading1"].run.clone();
    let set = (
        Some(EngineFontFamily::Amiri),
        Some(21.0),
        Some(false),
        Some(true),
    );
    for slot in [
        Some(FontSlot::Latin),
        Some(FontSlot::ComplexScript),
        Some(FontSlot::Both),
        None,
    ] {
        let mut e = typed(TEXT, false);
        ok(&mut e, in_heading_1());
        let was = look(&e);
        ok(&mut e, modify_heading_1(run(slot)));
        let (wants_latin, wants_complex) = match slot {
            Some(FontSlot::Latin) => (set.clone(), complex(&was)),
            Some(FontSlot::ComplexScript) => (latin(&was), set.clone()),
            _ => (set.clone(), set.clone()),
        };
        let is = look(&e);
        assert_eq!((latin(&is), complex(&is)), (wants_latin, wants_complex));
        assert_eq!(is.raw_font_family, None, "the id is no name");
        let back = look(&editor(reopened(&mut e), false));
        assert_eq!((latin(&back), complex(&back)), (latin(&is), complex(&is)));
        /* One step, which takes back all of it. */
        ok(&mut e, Command::Undo);
        assert_eq!(look(&e), was);
    }
}

fn mixed(evt: &Event) -> [Option<BridgeSlotMixed>; 2] {
    match evt {
        Event::SelectionChanged { slot_formats, .. } => {
            [slot_formats.latin.mixed, slot_formats.complex_script.mixed]
        }
        other => panic!("{other:?}"),
    }
}

fn run(rpr: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn body(xml: &str) -> DocumentTree {
    let doc = format_docx::read_docx(&docx_with_body(xml));
    doc.expect("reads").document
}

/// What the runs of a selection have otherwise in a script slot, whether
/// their text shows that slot or not: a write to it reaches all of them.
#[test]
fn a_selection_says_what_differs_script_by_script() {
    let two = [
        run(r#"<w:sz w:val="24"/><w:szCs w:val="28"/>"#, "aaaa"),
        run(r#"<w:b/><w:sz w:val="30"/><w:szCs w:val="28"/>"#, "bbbb"),
    ];
    let same = run(r#"<w:sz w:val="24"/><w:szCs w:val="40"/>"#, "cccc");
    let mut e = editor(body(&format!("<w:p>{}{same}</w:p>", two.concat())), false);
    let latin = BridgeSlotMixed {
        font_size: true,
        bold: true,
        ..Default::default()
    };
    let complex = BridgeSlotMixed {
        font_size: true,
        ..Default::default()
    };
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 8))), [Some(latin), None]);
    let all = select(&mut e, (0, 0), (0, 12));
    assert_eq!(mixed(&all), [Some(latin), Some(complex)]);
    /* The Latin text of `cccc` is at 12 pt too: only the other slot differs. */
    let Event::SelectionChanged { attrs_mixed, .. } = all else {
        panic!("a selection");
    };
    assert!(attrs_mixed.font_size && attrs_mixed.bold);
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 4))), [None, None]);
    assert_eq!(mixed(&select(&mut e, (0, 4), (0, 4))), [None, None]);

    /* Both runs set alike: nothing differs any more. */
    select(&mut e, (0, 0), (0, 12));
    let attrs = TextAttrsPatch {
        font_size: Some(18.0),
        bold: Some(false),
        ..Default::default()
    };
    ok(&mut e, Command::ApplyFormatting { range: None, attrs });
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 12))), [None, None]);
}

/// Two spellings of one family are no difference, two families are, in the
/// slot that names them.
#[test]
fn a_family_differs_by_what_it_is_not_by_its_spelling() {
    let named = |ascii: &str, cs: &str, text: &str| {
        run(
            &format!(r#"<w:rFonts w:ascii="{ascii}" w:hAnsi="{ascii}" w:cs="{cs}"/>"#),
            text,
        )
    };
    let runs = [
        named("HP Simplified", "Amiri", "aaaa"),
        named("hp simplified", "Amiri", "bbbb"),
        named("Cairo", "Amiri", "cccc"),
        named("Cairo", "Cairo", "dddd"),
    ];
    let mut e = editor(body(&format!("<w:p>{}</w:p>", runs.concat())), false);
    let family = Some(BridgeSlotMixed {
        font_family: true,
        ..Default::default()
    });
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 8))), [None, None]);
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 12))), [family, None]);
    assert_eq!(mixed(&select(&mut e, (0, 8), (0, 16))), [None, family]);
}

/// Hidden text says nothing while other text is selected, and an empty
/// paragraph speaks through its mark.
#[test]
fn a_difference_nobody_sees_is_none() {
    let shown = run(r#"<w:sz w:val="24"/><w:szCs w:val="24"/>"#, "aaaa");
    let hidden = run(
        r#"<w:vanish/><w:sz w:val="40"/><w:szCs w:val="40"/>"#,
        "bbbb",
    );
    let mark = r#"<w:p><w:pPr><w:rPr><w:sz w:val="40"/></w:rPr></w:pPr></w:p>"#;
    let xml = format!("<w:p>{shown}{hidden}</w:p>{mark}<w:p>{shown}</w:p>");
    let mut e = editor(body(&xml), false);
    assert_eq!(mixed(&select(&mut e, (0, 0), (0, 8))), [None, None]);
    let [latin, _] = mixed(&select(&mut e, (0, 0), (2, 4)));
    assert!(latin.is_some_and(|m| m.font_size), "the empty paragraph");
}

/// The bold first row of a styled table is bold for the toolbar and the
/// dialog, though no run says so.
#[test]
fn a_table_styles_bold_row_is_mixed_with_the_row_below() {
    let cell = |text: &str| format!("<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>");
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Bold"/><w:tblLook w:firstRow="1"/></w:tblPr>
        <w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}</w:tr></w:tbl><w:p/>"#,
        cell("head"),
        cell("body")
    );
    let mut doc = body(&table);
    let mut style = engine::TableStyle::default();
    let head = style.parts.entry(engine::TableRegion::FirstRow);
    head.or_default().run.bold = Some(true);
    doc.table_styles.insert("Bold".into(), style);
    let mut e = editor(doc, false);
    let evt = ok(&mut e, Command::SelectAll);
    let bold = BridgeSlotMixed {
        bold: true,
        ..Default::default()
    };
    assert_eq!(mixed(&evt), [Some(bold), None]);
}
