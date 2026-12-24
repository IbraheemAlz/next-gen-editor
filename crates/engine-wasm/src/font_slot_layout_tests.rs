//! Issue #415 — a run whose `<w:rFonts>` names several fonts shows every
//! character in the one of its slot, wherever the run stands; East Asian text
//! is drawn with a font that has it; and such a font, picked in the toolbar,
//! is that text's font in the file.

use crate::story_tab_tests::{apply, engine_with};
use crate::*;
use format_docx::test_fixtures::{docx_with_body, list_document};
use layout::LayoutBlock;
use text_pipeline::test_fonts::{remapped, renamed};

const TEXT: &str = "Naïve café – 100 € ok";
/// `ascii` and `hAnsi` name two of the loaded fonts.
const TWO: &str = r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Amiri"/>"#;

const HAN: &str = "han";
const HAN_NAME: &str = "Source Han Sans";
const CHINESE: &str = "Tokyo 東京 ok";

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn shipped(file: &str) -> Vec<u8> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ts/public/fonts");
    std::fs::read(format!("{dir}/{file}-Regular.ttf")).expect("a shipped font")
}

/// A font for Chinese and Latin text, as a host brings one.
fn han_font() -> Vec<u8> {
    let latin = "Tokyo kABCbc".chars().map(|c| (c, c));
    let chars: Vec<(char, char)> = latin
        .chain([('一', 'E'), ('東', 'M'), ('京', 'W')])
        .collect();
    let bytes = renamed(&shipped("LiberationSerif"), &[(0x409, HAN_NAME)]);
    remapped(&bytes, &chars)
}

/// The editor over `doc` with Liberation Sans (the default) and Amiri.
fn editor(doc: DocumentTree) -> Engine {
    let mut e = engine_with(doc);
    e.fonts.clear();
    if let Some(cfg) = e.layout_cfg.as_mut() {
        cfg.font_id = "liberation".into();
    }
    load(&mut e, "liberation", shipped("LiberationSans"));
    load(&mut e, "amiri", shipped("Amiri"));
    let first = |script| bridge::FontPriority {
        script,
        ids: vec!["liberation".into(), "amiri".into()],
    };
    let priorities = vec![first(bridge::Script::Latin), first(bridge::Script::Common)];
    ok(&mut e, Command::SetFontPriority { priorities });
    e
}

fn load(e: &mut Engine, id: &str, bytes: Vec<u8>) {
    let id = id.to_string();
    ok(e, Command::LoadFont { id, bytes });
}

fn read(body: &str) -> DocumentTree {
    let bytes = docx_with_body(body);
    format_docx::read_docx(&bytes).expect("reads").document
}

fn run(fonts: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{fonts}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn paragraph(fonts: &str, text: &str) -> String {
    format!("<w:p>{}</w:p>", run(fonts, text))
}

/// Every drawn line's text with the fonts it is in, `font: text`.
fn drawn(para: &layout::ParagraphBox, text: &str) -> Vec<String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for run in para.lines.iter().flat_map(|l| &l.runs) {
        let piece = &text[run.source_range.start as usize..run.source_range.end as usize];
        match out.last_mut() {
            Some((font, t)) if *font == run.font => t.push_str(piece),
            _ => out.push((run.font.clone(), piece.to_string())),
        }
    }
    out.into_iter().map(|(f, t)| format!("{f}: {t}")).collect()
}

fn pages(e: &Engine) -> Vec<PageBox> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn first_paragraph(e: &Engine) -> Vec<String> {
    let text = e.undo.current().paragraph_text(0).expect("text");
    let pages = pages(e);
    drawn(
        pages[0].blocks[0].as_paragraph().expect("a paragraph"),
        text,
    )
}

#[test]
fn every_character_is_drawn_in_the_font_of_its_slot() {
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>",
        paragraph(TWO, TEXT)
    );
    let e = editor(read(&format!("{}{cell}<w:p/>", paragraph(TWO, TEXT))));
    let want = [
        "liberation: Na",
        "amiri: ï",
        "liberation: ve caf",
        "amiri: é",
        "liberation:  ",
        "amiri: –",
        "liberation:  100 ",
        "amiri: €",
        "liberation:  ok",
    ];
    assert_eq!(first_paragraph(&e), want);
    let pages = pages(&e);
    let table = pages[0].blocks[1].as_table().expect("a table");
    let LayoutBlock::Paragraph(in_cell) = &table.rows[0].cells[0].content[0] else {
        panic!("a paragraph in the cell");
    };
    assert_eq!(drawn(in_cell, TEXT), want);
    let print = layout::geometry_fingerprint(&pages);
    eprintln!("MIXED SLOTS FINGERPRINT = {print:#x}");
    assert_eq!(
        print, PINNED_MIXED_SLOTS,
        "the geometry of mixed slots changed"
    );
}

/// Recorded with this issue; #912 / #1232 moved it (no kerning the file does
/// not ask for, no height from the paragraph mark).
const PINNED_MIXED_SLOTS: u64 = 0x71fb_e14a_bbac_659b;

/// A run that names one font is what it was, however it spells that.
#[test]
fn one_font_in_all_slots_draws_the_same_page() {
    let page = |fonts: &str| {
        let e = editor(read(&paragraph(fonts, TEXT)));
        layout::geometry_fingerprint(&pages(&e))
    };
    let one = page(r#"<w:rFonts w:ascii="Amiri" w:hAnsi="Amiri"/>"#);
    for same in [
        r#"<w:rFonts w:ascii="Amiri" w:hAnsi="Amiri" w:eastAsia="Amiri" w:cs="Amiri"/>"#,
        r#"<w:rFonts w:ascii="Amiri" w:hAnsi="Amiri" w:eastAsia="MS Mincho"/>"#,
        r#"<w:rFonts w:ascii="Amiri" w:hAnsi="Amiri" w:eastAsia="Times New Roman" w:hint="cs"/>"#,
    ] {
        assert_eq!(page(same), one, "{same}");
    }
    assert_ne!(page(TWO), one);
}

/// The text of a list's number goes the same way.
#[test]
fn a_list_number_has_its_slots_too() {
    let numbering = format!(
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
         <w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1 –\"/><w:rPr>{TWO}</w:rPr></w:lvl></w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
    );
    let body = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>\
                <w:r><w:t>item</w:t></w:r></w:p>";
    let doc = format_docx::read_docx(&list_document(body, &numbering))
        .expect("reads")
        .document;
    let e = editor(doc);
    let pages = pages(&e);
    let item = pages[0].blocks[0].as_paragraph().expect("a paragraph");
    let marker = item.marker.as_ref().expect("a number");
    let fonts: Vec<&str> = marker.line.runs.iter().map(|r| r.font.as_str()).collect();
    assert_eq!(fonts.first(), Some(&"liberation"), "{fonts:?}");
    assert_eq!(fonts.last(), Some(&"amiri"), "{fonts:?}");
}

/// Without a font for it East Asian text stays in the run's; a font that has
/// it draws it, and only it, whatever name the run gives.
#[test]
fn east_asian_text_is_drawn_with_a_font_that_has_it() {
    for fonts in [
        r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/>"#,
        r#"<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:eastAsia="SimSun"/>"#,
        "",
    ] {
        let mut e = editor(read(&paragraph(fonts, CHINESE)));
        assert_eq!(
            first_paragraph(&e),
            ["liberation: Tokyo 東京 ok"],
            "{fonts}"
        );
        load(&mut e, HAN, han_font());
        assert_eq!(
            first_paragraph(&e),
            ["liberation: Tokyo ", "han: 東京", "liberation:  ok"],
            "{fonts}"
        );
    }
    /* The slot names the font of the letters that it does not have. */
    let named = r#"<w:rFonts w:ascii="Source Han Sans" w:hAnsi="Amiri" w:eastAsia="Amiri"/>"#;
    let mut e = editor(read(&paragraph(named, CHINESE)));
    load(&mut e, HAN, han_font());
    assert_eq!(first_paragraph(&e), ["han: Tokyo 東京 ok"]);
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

/// The `<w:rFonts>` of the last run in the saved file.
fn saved_fonts(e: &mut Engine) -> String {
    let bytes = match ok(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let archive = format_docx::read_docx(&bytes).expect("reads back");
    let again = format_docx::write_docx(&archive, &archive.document).expect("writes");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(again)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("the part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
    let at = xml.rfind("<w:rFonts").expect("fonts");
    let end = xml[at..].find("/>").expect("an end") + 2;
    xml[at..at + end].to_string()
}

/// Word puts a font that is picked for East Asian text into its slot as well,
/// and leaves that slot alone for any other font.
#[test]
fn a_font_for_east_asian_text_is_picked_for_it() {
    let sim_sun = r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="SimSun"/>"#;
    let mut e = editor(read(&paragraph(sim_sun, CHINESE)));
    load(&mut e, HAN, han_font());
    ok(&mut e, Command::SelectAll);

    ok(&mut e, pick("amiri"));
    let kept = saved_fonts(&mut e);
    assert!(kept.contains(r#"w:ascii="Amiri""#), "{kept}");
    assert!(kept.contains(r#"w:eastAsia="SimSun""#), "{kept}");

    let cmd = pick(HAN);
    ok(&mut e, cmd.clone());
    assert_eq!(first_paragraph(&e), ["han: Tokyo 東京 ok"]);
    let all = saved_fonts(&mut e);
    for slot in ["ascii", "hAnsi", "eastAsia", "cs"] {
        assert!(all.contains(&format!("w:{slot}=\"{HAN_NAME}\"")), "{all}");
    }
    /* Picked again, nothing changes; and one step takes it back. */
    let steps = e.undo.depth();
    ok(&mut e, cmd.clone());
    assert_eq!(e.undo.depth(), steps, "no step for no change");
    ok(&mut e, Command::Undo);
    assert_eq!(saved_fonts(&mut e), kept);
    /* The journal says it in a way that needs no font to replay. */
    let Command::ApplyFormatting { attrs, .. } = e.journal_entry_for(&cmd, true) else {
        panic!("another command");
    };
    assert_eq!(attrs.font_family.as_deref(), Some(HAN_NAME));
    assert_eq!(attrs.font_slot, Some(bridge::FontSlot::All));
    let mut cold = editor(e.undo.current().clone());
    ok(&mut cold, Command::SelectAll);
    ok(&mut cold, Command::ApplyFormatting { range: None, attrs });
    ok(&mut e, Command::Redo);
    assert_eq!(saved_fonts(&mut cold), all);
    assert_eq!(saved_fonts(&mut e), all);
}
