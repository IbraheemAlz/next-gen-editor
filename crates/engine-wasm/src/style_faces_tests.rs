//! Issue #474 — a family's bold and italic files: the document asks for the
//! ones its text needs, wherever that text stands; a page set with them is
//! the same whichever came first; and what the pickers show stays the family.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use bridge::{FormattingToggle, HeaderFooterArea, MissingStyle};
use format_docx::test_fixtures::docx_with_body;

const SANS: &str = "liberation";
const SERIF: &str = "liberation-serif";
const MONO: &str = "liberation-mono";
const NASKH: &str = "noto-naskh";

/// The editor as the shell starts it: regular faces, ids of the manifest.
pub(crate) fn editor(doc: DocumentTree) -> Engine {
    let mut e = engine_with(doc);
    e.fonts.clear();
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.font_id = SANS.into();
    }
    for (id, file) in [
        (SANS, "LiberationSans-Regular"),
        (SERIF, "LiberationSerif-Regular"),
        (MONO, "LiberationMono-Regular"),
        (NASKH, "NotoNaskhArabic-Regular"),
        ("amiri", "Amiri-Regular"),
    ] {
        load(&mut e, id, file);
    }
    ok(
        &mut e,
        Command::SetFontPriority {
            priorities: vec![
                priority(bridge::Script::Latin, &[SANS]),
                priority(bridge::Script::Arabic, &["amiri", NASKH]),
                priority(bridge::Script::Common, &[SANS]),
            ],
        },
    );
    e
}

fn priority(script: bridge::Script, ids: &[&str]) -> bridge::FontPriority {
    bridge::FontPriority {
        script,
        ids: ids.iter().map(|id| id.to_string()).collect(),
    }
}

pub(crate) fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

pub(crate) fn load(e: &mut Engine, id: &str, file: &str) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
    let bytes = std::fs::read(format!("{dir}/{file}.ttf")).expect("a shipped font");
    let id = id.to_string();
    ok(e, Command::LoadFont { id, bytes });
}

/// Opens `bytes` with only the first pages laid out, as the shell does.
pub(crate) fn open(e: &mut Engine, bytes: Vec<u8>) {
    ok(
        e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        },
    );
}

fn saved(e: &mut Engine) -> Vec<u8> {
    match ok(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

pub(crate) fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    ok(e, Command::InsertText { at: None, text });
}

fn toggle(e: &mut Engine, attr: FormattingToggle) {
    ok(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style: None,
        },
    );
}

fn want(font_id: &str, bold: bool, italic: bool) -> MissingStyle {
    MissingStyle {
        font_id: font_id.into(),
        bold,
        italic,
    }
}

/// What the shell is told after a command whose pages were laid out.
fn asked(e: &mut Engine) -> Vec<MissingStyle> {
    e.build_pages(1.0, false, None).expect("layout");
    match e.missing_glyphs_event() {
        Some(Event::MissingGlyphs {
            text,
            emoji,
            styles,
            ..
        }) => {
            assert_eq!((text.as_str(), emoji.as_str()), ("", ""));
            styles
        }
        Some(other) => panic!("{other:?}"),
        None => Vec::new(),
    }
}

/// `(face, made-up bold, made-up italic)` of every run of the first page.
pub(crate) fn drawn(e: &Engine) -> Vec<(String, bool, bool)> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut runs: Vec<_> = pages[0]
        .blocks
        .iter()
        .filter_map(|b| b.as_paragraph())
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.runs)
        .map(|r| (r.font.clone(), r.attrs.faux_bold, r.attrs.faux_italic))
        .collect();
    runs.dedup();
    runs
}

pub(crate) fn face(id: &str, bold: bool, italic: bool) -> (String, bool, bool) {
    (id.to_string(), bold, italic)
}

fn fingerprint(e: &Engine) -> u64 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    layout::geometry_fingerprint(&pages)
}

/// `<w:r>` with `rpr` around `text`.
pub(crate) fn run(rpr: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

pub(crate) fn fonts(family: &str) -> String {
    format!("<w:rFonts w:ascii=\"{family}\" w:hAnsi=\"{family}\" w:cs=\"{family}\"/>")
}

/// Text made bold asks for the family's bold file: once, not at every letter
/// typed into it. When the file is there the text is drawn with it.
#[test]
fn bold_text_asks_for_its_file_once_and_is_drawn_with_it() {
    let mut e = editor(DocumentTree::from_text("Hamburgefonstiv"));
    assert_eq!(asked(&mut e), [], "regular text needs nothing");
    ok(&mut e, Command::SelectAll);
    toggle(&mut e, FormattingToggle::Bold);
    assert_eq!(asked(&mut e), [want(SANS, true, false)]);
    assert_eq!(drawn(&e), [face(SANS, true, false)]);
    type_text(&mut e, "typed over it");
    assert_eq!(asked(&mut e), []);

    let made_up = fingerprint(&e);
    load(&mut e, "liberation:bold", "LiberationSans-Bold");
    assert_eq!(asked(&mut e), []);
    assert_eq!(drawn(&e), [face("liberation:bold", false, false)]);
    assert_ne!(fingerprint(&e), made_up, "bold letters are wider");

    /* Both styles: the bold file, slanted, until the fourth one is there. */
    ok(&mut e, Command::SelectAll);
    toggle(&mut e, FormattingToggle::Italic);
    assert_eq!(asked(&mut e), [want(SANS, true, true)]);
    assert_eq!(drawn(&e), [face("liberation:bold", false, true)]);
    load(
        &mut e,
        "liberation:bold-italic",
        "LiberationSans-BoldItalic",
    );
    assert_eq!(asked(&mut e), []);
    assert_eq!(drawn(&e), [face("liberation:bold-italic", false, false)]);
}

/// The styles a document needs are named when it opens, those of pages nobody
/// has seen too: an export right after waits for their files. Hidden text
/// needs none.
#[test]
fn an_opened_document_asks_for_the_styles_of_all_its_text() {
    let far = "<w:p><w:r><w:t>line</w:t></w:r></w:p>".repeat(400);
    let cell = run(&format!("{}<w:b/>", fonts("Times New Roman")), "cell");
    let arabic = run(
        &format!("{}<w:bCs/><w:rtl/>", fonts("Simplified Arabic")),
        "\u{645}\u{631}\u{62d}\u{628}\u{627}",
    );
    let hidden = run("<w:b/><w:i/><w:vanish/>", "hidden");
    let mut e = editor(DocumentTree::from_text(""));
    open(
        &mut e,
        docx_with_body(&format!(
            "{far}<w:tbl><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc>\
             <w:p>{cell}</w:p></w:tc></w:tr></w:tbl><w:p>{arabic}{hidden}</w:p>"
        )),
    );
    assert_eq!(
        asked(&mut e),
        [want(SERIF, true, false), want(NASKH, true, false)]
    );
}

/// The same of the parts beside the body: a header, a footnote, a text box.
#[test]
fn the_text_of_headers_notes_and_boxes_asks_too() {
    let mut e = editor(DocumentTree::from_text("body"));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    ok(&mut e, enter);
    toggle(&mut e, FormattingToggle::Italic);
    type_text(&mut e, "header");
    ok(&mut e, Command::ExitHeaderFooter);
    ok(&mut e, Command::InsertFootnote { at: None });
    toggle(&mut e, FormattingToggle::Bold);
    toggle(&mut e, FormattingToggle::Italic);
    type_text(&mut e, "note");
    ok(&mut e, Command::ExitHeaderFooter);
    let bytes = saved(&mut e);

    let mut e = editor(DocumentTree::from_text(""));
    open(&mut e, bytes);
    let named = asked(&mut e);
    assert_eq!(named, [want(SANS, false, true), want(SANS, true, true)]);

    let courier = engine::StyleRun {
        start: 0,
        end: 3,
        style: engine::SpanStyle {
            bold: Some(true),
            font_family: engine::FontFamily::from_id(MONO),
            ..Default::default()
        },
    };
    let story = engine::TextBoxStory {
        body: vec![engine::Block::Paragraph(engine::Paragraph {
            text: "box".into(),
            spans: vec![courier],
            ..Default::default()
        })],
        ..Default::default()
    };
    let mut host = engine::Paragraph {
        text: "\u{FFFC}".into(),
        ..Default::default()
    };
    host.inline_objects.push(engine::InlineObject {
        at: 0,
        kind: engine::InlineKind::TextBox {
            story: Box::new(story),
            width_emu: 914_400,
            height_emu: 914_400,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    let doc = DocumentTree::from_blocks([engine::Block::Paragraph(host)]);
    let bytes = format_docx::save_docx(&doc).expect("save");
    let mut e = editor(DocumentTree::from_text(""));
    open(&mut e, bytes);
    assert_eq!(asked(&mut e), [want(MONO, true, false)]);
}

/// The files of a page arrive in any order, and some of them only for text
/// that came later: the page is the same as with all of them there from the
/// start.
#[test]
fn a_page_does_not_depend_on_the_order_its_files_arrive_in() {
    let files = [
        ("liberation:bold", "LiberationSans-Bold"),
        ("liberation:italic", "LiberationSans-Italic"),
        ("liberation:bold-italic", "LiberationSans-BoldItalic"),
        ("noto-naskh:bold", "NotoNaskhArabic-Bold"),
    ];
    let words = "Sphinx of black quartz, judge my vow. ".repeat(6);
    let body: String = ["", "<w:b/>", "<w:i/>", "<w:b/><w:i/>"]
        .map(|style| format!("<w:p>{}{}</w:p>", run(style, &words), run("", "tail")))
        .concat();
    let page = |order: &[usize]| {
        let mut e = editor(DocumentTree::from_text(""));
        open(&mut e, docx_with_body(&body));
        for &i in order {
            load(&mut e, files[i].0, files[i].1);
            fingerprint(&e);
        }
        (fingerprint(&e), drawn(&e))
    };
    let expected = page(&[0, 1, 2]);
    assert_eq!(
        expected.1,
        [
            SANS,
            "liberation:bold",
            SANS,
            "liberation:italic",
            SANS,
            "liberation:bold-italic",
            SANS
        ]
        .map(|id| face(id, false, false))
    );
    for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        assert_eq!(page(&order), expected, "{order:?}");
    }
    /* A file no text of the document needs changes nothing. */
    assert_eq!(page(&[3, 0, 1, 2]), expected);
}

/// The pickers and the list of substituted fonts name the family, whichever
/// of its files the text at the caret is drawn with.
#[test]
fn the_family_is_shown_not_the_file() {
    let mut e = editor(DocumentTree::from_text("no family named"));
    load(&mut e, "liberation:bold", "LiberationSans-Bold");
    load(&mut e, "liberation-serif:bold", "LiberationSerif-Bold");
    ok(&mut e, Command::SelectAll);
    toggle(&mut e, FormattingToggle::Bold);
    assert_eq!(drawn(&e), [face("liberation:bold", false, false)]);
    let at = bpos_top(0, 4);
    let range = bridge::LogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let evt = ok(&mut e, Command::SetSelection { range, caret: at });
    let Event::SelectionChanged {
        slot_formats,
        resolved_font_latin,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    /* Issue #791 — in the box and in its tooltip. */
    assert_eq!(slot_formats.latin.font_family, SANS);
    assert_eq!(resolved_font_latin, "Liberation Sans");

    let times = run(&format!("{}<w:b/>", fonts("Times New Roman")), "Times");
    open(&mut e, docx_with_body(&format!("<w:p>{times}</w:p>")));
    assert_eq!(drawn(&e), [face("liberation-serif:bold", false, false)]);
    let named: Vec<(String, String)> = e
        .font_substitutions()
        .into_iter()
        .filter(|s| s.family == "Times New Roman")
        .map(|s| (s.substitute, s.substitute_id))
        .collect();
    assert_eq!(named, [("Liberation Serif".to_string(), SERIF.to_string())]);
}
