//! Issue #1301 — a style goes along with its text into another document, through
//! the commands of the shell: into every place text can be pasted, recorded or
//! not, taken back in one step, saved, and made again after a crash.

use super::*;
use crate::clipboard_object_tests::{copied, ok, paste, recovered, saved, select, select_all};
use crate::review_record_tests::{open, parts, track};
use crate::story_tab_tests::{apply, engine_with};
use bridge::ErrorKind;
use engine::numbering::NumFmt;
use engine::{Alignment, Block, Paragraph, TextDirection};
use format_docx::test_fixtures::{docx_of, protected_docx};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// In the size a new document has: what no style says is the document's.
const NORMAL: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
     <w:name w:val=\"Normal\"/><w:qFormat/><w:rPr><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/>\
     </w:rPr></w:style>";

/// A numbered heading of an offer, what it is based on, what follows it, and a
/// style for a few words; the heading for Arabic text beside it.
const OFFER: &str = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style1\">\
     <w:name w:val=\"Offer heading\"/><w:basedOn w:val=\"Style2\"/><w:next w:val=\"Style3\"/>\
     <w:qFormat/><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr>\
     <w:tabs><w:tab w:val=\"right\" w:pos=\"9000\"/></w:tabs><w:suppressAutoHyphens/></w:pPr>\
     <w:rPr><w:color w:val=\"1F4E79\"/><w:sz w:val=\"40\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style2\">\
     <w:name w:val=\"Offer base\"/><w:basedOn w:val=\"Normal\"/><w:rPr><w:i/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style3\">\
     <w:name w:val=\"Offer text\"/><w:basedOn w:val=\"Normal\"/>\
     <w:pPr><w:ind w:left=\"567\"/></w:pPr></w:style>\
     <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Style4\">\
     <w:name w:val=\"Offer price\"/><w:qFormat/>\
     <w:rPr><w:b/><w:color w:val=\"C00000\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style5\">\
     <w:name w:val=\"عنوان العرض\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>\
     <w:pPr><w:bidi/><w:jc w:val=\"center\"/></w:pPr>\
     <w:rPr><w:bCs/><w:szCs w:val=\"44\"/></w:rPr></w:style>\
     <w:style w:type=\"table\" w:customStyle=\"1\" w:styleId=\"Style6\">\
     <w:name w:val=\"Offer table\"/><w:tblPr><w:tblBorders>\
     <w:top w:val=\"single\" w:sz=\"8\" w:space=\"0\" w:color=\"1F4E79\"/></w:tblBorders></w:tblPr>\
     </w:style>";

const LIST: &str = "<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
     <w:numFmt w:val=\"upperRoman\"/><w:pStyle w:val=\"Style1\"/><w:lvlText w:val=\"%1.\"/>\
     <w:lvlJc w:val=\"left\"/></w:lvl></w:abstractNum>\
     <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>";

fn line(style: &str, runs: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>{runs}</w:p>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// A file with `body` and the definitions `styles` behind Normal.
fn file(body: &str, styles: &str) -> Vec<u8> {
    let document = format!("<w:document {W}><w:body>{body}<w:sectPr/></w:body></w:document>");
    let styles = format!("<w:styles {W}>{NORMAL}{styles}</w:styles>");
    let lists = format!("<w:numbering {W}>{LIST}</w:numbering>");
    let (of_styles, of_lists) = (format!("{REL}/styles"), format!("{REL}/numbering"));
    let relations = [
        ("rId1", of_styles.as_str(), "styles.xml"),
        ("rId2", of_lists.as_str(), "numbering.xml"),
    ];
    let parts = [
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", lists.as_bytes()),
    ];
    docx_of(&document, &parts, &relations)
}

/// The offer: a heading, a line of its text with a price in it, a heading in
/// Arabic, an empty line, a table.
fn offer() -> Engine {
    let price = "<w:r><w:rPr><w:rStyle w:val=\"Style4\"/></w:rPr><w:t>900</w:t></w:r>";
    let table = "<w:tbl><w:tblPr><w:tblStyle w:val=\"Style6\"/><w:tblW w:w=\"0\" w:type=\"auto\"/>\
         </w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:tcPr>\
         <w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc>\
         </w:tr></w:tbl>";
    let body = [
        line("Style1", &run("Our offer")),
        line("Style3", &[run("It costs "), price.into()].concat()),
        line("Style5", &run("عرضنا")),
        "<w:p/>".to_owned(),
        table.to_owned(),
        "<w:p/>".to_owned(),
    ];
    open(&file(&body.concat(), OFFER))
}

/// What the clipboard has of the offer, from paragraph to paragraph.
fn copy(from: u32, to: (u32, u32)) -> String {
    let mut e = offer();
    select(&mut e, (from, 0), to);
    copied(&mut e).1
}

/// All of the first three paragraphs: the mark of the last one is there.
fn text_of_the_offer() -> String {
    copy(0, (3, 0))
}

fn new_document() -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    ok(&mut e, Command::CloseDocument { defaults: None });
    e
}

/// The names of the document's styles, but Normal.
fn defined(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let paragraphs = doc.styles.values().map(|s| &s.name);
    let characters = doc.char_styles.values().map(|s| &s.name);
    let names = paragraphs.chain(characters);
    let names = names.chain(doc.table_styles.values().map(|s| &s.name));
    let mut names: Vec<String> = names.filter(|n| *n != "Normal").cloned().collect();
    names.sort();
    names
}

fn id_of(doc: &DocumentTree, name: &str) -> String {
    let style = doc.styles.values().find(|s| s.name == name);
    style.unwrap_or_else(|| panic!("no {name}")).id.clone()
}

/// What is seen of the paragraph that says `text` (behind its number, in a
/// note): its style, the size, colour and slant of the first letter, its number,
/// its tab stops, its side.
fn shown(doc: &DocumentTree, text: &str) -> String {
    let mut found = None;
    doc.for_each_paragraph_anywhere(&mut |p| {
        if let Some(at) = p.text.find(text) {
            found = Some((p.clone(), at as u32));
        }
    });
    let (p, at): (Paragraph, u32) = found.unwrap_or_else(|| panic!("no {text:?}"));
    let id = p.style_id.as_deref();
    let name = id
        .and_then(|id| doc.styles.get(id))
        .map(|s| s.name.as_str());
    let own = p
        .spans
        .iter()
        .find(|s| (s.start..s.end).contains(&at))
        .map(|s| &s.style);
    let look = doc.resolve_text_style(id, own);
    let list = p.list_item.map(|item| {
        let level = doc.numbering.level_for(item.num_id, item.ilvl);
        level.map(|level| level.num_fmt.clone())
    });
    format!(
        "{name:?} {:?}/{:?} {:?} {:?} {list:?} {:?} {:?} {:?}",
        look.font_size,
        look.font_size_cs,
        look.color,
        look.italic,
        p.props
            .tab_stops
            .iter()
            .map(|s| s.position_pt)
            .collect::<Vec<_>>(),
        p.props.direction,
        p.props.alignment,
    )
}

const LINES: [&str; 3] = ["Our offer", "It costs ", "عرضنا"];

fn all_shown(doc: &DocumentTree) -> [String; 3] {
    LINES.map(|text| shown(doc, text))
}

fn reopened(e: &mut Engine) -> Engine {
    open(&saved(e))
}

#[test]
fn a_new_document_gets_the_styles_with_the_text() {
    let there = offer();
    let want = all_shown(there.undo.current());
    assert!(
        want[0].contains("UpperRoman") && want[0].contains("450.0"),
        "{want:?}"
    );
    let mut e = new_document();
    let (depth, before) = (e.undo_depth(), parts(&saved(&mut e)));
    assert_eq!(paste(&mut e, &text_of_the_offer()), []);
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(all_shown(e.undo.current()), want);
    let names = [
        "Offer base",
        "Offer heading",
        "Offer price",
        "Offer text",
        "عنوان العرض",
    ];
    assert_eq!(defined(&e), names);

    /* In the menu, for any other text. */
    let quick: Vec<String> = e
        .undo
        .current()
        .style_gallery()
        .into_iter()
        .filter(|row| row.quick && row.own)
        .map(|row| row.name)
        .collect();
    assert_eq!(quick, ["Offer heading", "عنوان العرض"]);
    let style_id = Some(id_of(e.undo.current(), "Offer heading"));
    let text = "More".to_owned();
    ok(&mut e, Command::InsertText { at: None, text });
    ok(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id,
        },
    );
    assert_eq!(shown(e.undo.current(), "More"), want[0]);
    for _ in 0..2 {
        ok(&mut e, Command::Undo);
    }

    /* Saved and opened again it is the same, and one more copy of a copy. */
    let mut again = reopened(&mut e);
    assert_eq!(all_shown(again.undo.current()), want);
    assert_eq!(defined(&again), names);
    select(&mut again, (0, 0), (3, 0));
    let html = copied(&mut again).1;
    let mut third = new_document();
    paste(&mut third, &html);
    assert_eq!(all_shown(third.undo.current()), want);
    let xml = parts(&saved(&mut third))["word/styles.xml"].clone();
    assert!(xml.contains("<w:suppressAutoHyphens/>"), "{xml}");

    /* One step takes text, styles and list away. */
    ok(&mut e, Command::Undo);
    assert_eq!(defined(&e), [""; 0]);
    assert_eq!(parts(&saved(&mut e)), before);
}

/// The document's own style of that name decides, however it is spelled, and
/// one that only has the id does not.
#[test]
fn the_name_decides() {
    let own = "<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Mine\">\
         <w:name w:val=\"offer HEADING\"/><w:rPr><w:sz w:val=\"18\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Style3\">\
         <w:name w:val=\"Minutes\"/><w:rPr><w:sz w:val=\"60\"/></w:rPr></w:style>";
    let body = [line("Mine", &run("Mine")), line("Style3", &run("Minutes"))].concat();
    let mut e = open(&file(&[&body, "<w:p/>"].concat(), own));
    let mine = shown(e.undo.current(), "Mine");
    let minutes = shown(e.undo.current(), "Minutes");
    select(&mut e, (2, 0), (2, 0));
    paste(&mut e, &text_of_the_offer());
    let doc = e.undo.current();
    assert_eq!(shown(doc, "Our offer"), mine);
    assert_eq!(
        (shown(doc, "Mine"), shown(doc, "Minutes")),
        (mine.clone(), minutes)
    );
    let there = offer();
    assert_eq!(
        shown(doc, "It costs "),
        shown(there.undo.current(), "It costs ")
    );
    assert_eq!(
        defined(&e),
        [
            "Minutes",
            "Offer price",
            "Offer text",
            "offer HEADING",
            "عنوان العرض"
        ]
    );
    let again = reopened(&mut e);
    assert_eq!(shown(again.undo.current(), "Our offer"), mine);
    assert_eq!(defined(&again), defined(&e));
}

/// Words out of a paragraph go into another one's style, and leave theirs
/// behind; the style of the words themselves goes along.
#[test]
fn a_style_nothing_is_in_does_not_come_along() {
    let mut e = new_document();
    let text = "Before  behind".to_owned();
    ok(&mut e, Command::InsertText { at: None, text });
    select(&mut e, (0, 7), (0, 7));
    paste(&mut e, &copy(0, (0, 3)));
    assert_eq!(
        e.undo.current().blocks[0].as_paragraph().unwrap().text,
        "Before Our behind"
    );
    assert_eq!(defined(&e), [""; 0]);
    let mut there = offer();
    select(&mut there, (1, 3), (1, 12));
    let html = copied(&mut there).1;
    paste(&mut e, &html);
    assert_eq!(defined(&e), ["Offer price"]);
    assert!(
        !e.undo.current().blocks[0]
            .as_paragraph()
            .unwrap()
            .text
            .contains('\n')
    );
    /* Into an empty paragraph it does. */
    let mut e = new_document();
    paste(&mut e, &copy(0, (0, 3)));
    assert_eq!(defined(&e), ["Offer base", "Offer heading", "Offer text"]);
}

const PLACES: [&str; 6] = [
    "cell", "header", "footer", "footnote", "endnote", "text box",
];

/// A new document, the caret in an empty line of the place `name`: the first
/// one of a note has its number.
fn caret_in(name: &str) -> Engine {
    let mut e = new_document();
    let text = "Here".to_owned();
    ok(&mut e, Command::InsertText { at: None, text });
    let at = Some(bpos_top(0, 4));
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    let enter = match name {
        "cell" => Command::InsertTableAtCaret { rows: 1, cols: 1 },
        "header" => band(bridge::HeaderFooterArea::Header),
        "footer" => band(bridge::HeaderFooterArea::Footer),
        "footnote" => Command::InsertFootnote { at },
        "endnote" => Command::InsertEndnote { at },
        _ => Command::InsertTextBox {
            at,
            width_emu: 2_743_200,
            height_emu: 1_371_600,
        },
    };
    ok(&mut e, enter);
    if name.ends_with("note") {
        ok(&mut e, Command::SplitParagraph { at: None });
    }
    e
}

#[test]
fn every_place_takes_them_and_gives_them() {
    let there = offer();
    let want = all_shown(there.undo.current());
    for place in PLACES {
        let mut e = caret_in(place);
        let (depth, before) = (e.undo_depth(), defined(&e));
        paste(&mut e, &text_of_the_offer());
        assert_eq!(all_shown(e.undo.current()), want, "{place}");
        assert_eq!(e.undo_depth(), depth + 1, "{place}");
        let after = defined(&e);
        assert!(after.len() == before.len() + 5, "{place}: {after:?}");
        let again = reopened(&mut e);
        assert_eq!(all_shown(again.undo.current()), want, "{place}");

        /* And out of it into another document. */
        select_all(&mut e);
        let html = copied(&mut e).1;
        let mut other = new_document();
        paste(&mut other, &html);
        assert_eq!(all_shown(other.undo.current()), want, "out of a {place}");

        ok(&mut e, Command::Undo);
        assert_eq!(defined(&e), before, "{place}");
        ok(&mut e, Command::Redo);
        assert_eq!(defined(&e), after, "{place}");
    }
}

/// The text is recorded, a definition never is (Word).
#[test]
fn a_reviewed_paste_is_recorded_and_can_be_rejected() {
    let mut e = new_document();
    let text = "Here".to_owned();
    ok(&mut e, Command::InsertText { at: None, text });
    ok(&mut e, Command::SplitParagraph { at: None });
    let before = parts(&saved(&mut e))["word/document.xml"].clone();
    track(&mut e, true);
    let depth = e.undo_depth();
    paste(&mut e, &text_of_the_offer());
    assert_eq!(e.undo_depth(), depth + 1);
    let there = offer();
    let want = all_shown(there.undo.current());
    assert_eq!(all_shown(e.undo.current()), want);
    let xml = parts(&saved(&mut e));
    assert!(xml["word/document.xml"].contains("<w:ins "), "recorded");
    assert!(
        !xml["word/styles.xml"].contains("Change"),
        "{}",
        xml["word/styles.xml"]
    );
    ok(&mut e, Command::RejectAllRevisions);
    assert_eq!(parts(&saved(&mut e))["word/document.xml"], before);
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::AcceptAllRevisions);
    assert_eq!(all_shown(e.undo.current()), want);
}

/// A table brings its style; the text in its cells theirs.
#[test]
fn a_table_brings_its_style() {
    let mut there = offer();
    select_all(&mut there);
    let html = copied(&mut there).1;
    let mut e = new_document();
    paste(&mut e, &html);
    let border = |e: &Engine| {
        let doc = e.undo.current();
        let table = doc
            .blocks
            .iter()
            .find_map(Block::as_table)
            .expect("a table");
        let id = table.props.table_style_id.as_deref().expect("in a style");
        let style = &doc.table_styles[id];
        (style.name.clone(), style.table_borders.clone())
    };
    let want = border(&there);
    assert_eq!(want.0, "Offer table");
    assert_eq!(border(&e), want);
    let again = reopened(&mut e);
    assert_eq!(border(&again), want);
}

/// Cut and put back, or copied beside, in the document they are of: nothing of
/// the styles changes, also after one of them was changed.
#[test]
fn at_home_nothing_changes() {
    let mut e = offer();
    let (names, before) = (defined(&e), parts(&saved(&mut e)));
    select(&mut e, (0, 0), (3, 0));
    let html = copied(&mut e).1;
    let style_id = "Style1".to_owned();
    let properties = bridge::BridgeStyleProperties {
        run_props: Some(bridge::BridgeSpanStylePatch {
            font_size: Some(9.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    ok(
        &mut e,
        Command::ModifyStyle {
            style_id,
            properties,
        },
    );
    select(&mut e, (3, 0), (3, 0));
    let own = shown(e.undo.current(), "Our offer");
    paste(&mut e, &html);
    assert_eq!(defined(&e), names);
    assert_eq!(shown(e.undo.current(), "Our offer"), own);
    for _ in 0..2 {
        ok(&mut e, Command::Undo);
    }
    assert_eq!(parts(&saved(&mut e)), before);
    /* Deleted since, the style comes back with its text. */
    let style_id = "Style1".to_owned();
    ok(&mut e, Command::DeleteStyle { style_id });
    paste(&mut e, &html);
    assert_eq!(defined(&e), names);
}

/// The log has the very text of the paste: a crash makes the same styles again,
/// and a snapshot keeps what their files said of them.
#[test]
fn a_crash_loses_nothing_of_it() {
    let mut e = new_document();
    let snapshot = e.snapshot().expect("a snapshot");
    let html = text_of_the_offer();
    paste(&mut e, &html);
    let want = parts(&saved(&mut e));
    assert!(want["word/styles.xml"].contains("<w:suppressAutoHyphens/>"));
    let mut back = recovered(
        snapshot,
        vec![Command::PasteHtml {
            html,
            media: Vec::new(),
        }],
    );
    assert_eq!(parts(&saved(&mut back)), want);
    let snapshot = e.snapshot().expect("a snapshot");
    let mut back = recovered(snapshot, Vec::new());
    assert_eq!(parts(&saved(&mut back)), want);
}

/// A document that may only be read takes neither text nor styles.
#[test]
fn a_protected_document_refuses_it() {
    let mut e = open(&protected_docx(
        "<w:p><w:r><w:t>fixed</w:t></w:r></w:p>",
        "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>",
    ));
    let names = defined(&e);
    let html = text_of_the_offer();
    let Event::Error { kind, .. } = apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ) else {
        panic!("not refused");
    };
    assert_eq!(kind, Some(ErrorKind::Protected));
    assert_eq!((defined(&e), e.undo.can_undo()), (names, false));
}

/// Arabic text stays on its side, in the size its style has for it.
#[test]
fn arabic_text_keeps_its_side_and_its_size() {
    let mut e = new_document();
    paste(&mut e, &copy(2, (3, 0)));
    let doc = e.undo.current();
    let id = id_of(doc, "عنوان العرض");
    let style = &doc.styles[&id];
    assert_eq!(style.para.direction, Some(TextDirection::Rtl));
    assert_eq!(style.para.alignment, Some(Alignment::Center));
    assert_eq!(style.run.font_size_cs, Some(22.0));
    assert!(shown(doc, "عرضنا").contains("22.0"));
    assert_eq!(defined(&e), ["عنوان العرض"]);
}

/// The number of a pasted heading counts on in the document's own copy of it.
#[test]
fn two_pasted_headings_are_one_list() {
    let mut e = new_document();
    let heading = copy(0, (1, 0));
    paste(&mut e, &heading);
    paste(&mut e, &heading);
    let doc = e.undo.current();
    let mut lists = Vec::new();
    doc.for_each_paragraph_anywhere(&mut |p| {
        if p.text == "Our offer" {
            lists.push(p.list_item.map(|item| (item.num_id, item.ilvl)));
        }
    });
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0], lists[1]);
    let (list, ilvl) = lists[0].expect("a list");
    let level = doc.numbering.level_for(list, ilvl).expect("a level");
    assert_eq!(level.num_fmt, NumFmt::UpperRoman);
    assert_eq!(
        level.style.as_deref(),
        Some(id_of(doc, "Offer heading").as_str())
    );
}
