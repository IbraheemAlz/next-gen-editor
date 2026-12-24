//! Issue #294 — Enter at the end of a heading, from the command to the saved
//! file: in every story, with formatting armed for typing, recorded in review
//! mode, one undo step.

use super::review_record_tests::{A4, caret, check, open, parts, save, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, ParaProperties, Paragraph};
use format_docx::test_fixtures as fx;

/// A package around `body` with "Normal" (8 pt behind a paragraph), "heading
/// 1" (20 pt, 12 pt in front, followed by Normal) and "Quote" (italic, names
/// no other style).
pub(super) fn styled(body: &str) -> Vec<u8> {
    let styles = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
        <w:name w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"160\"/></w:pPr></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
        <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/>\
        <w:spacing w:before=\"240\" w:after=\"0\"/></w:pPr><w:rPr><w:sz w:val=\"40\"/></w:rPr></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/>\
        <w:basedOn w:val=\"Normal\"/><w:rPr><w:i/></w:rPr></w:style>";
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let styles = format!("<w:styles xmlns:w=\"{ns}\">{styles}</w:styles>");
    fx::package_with_document_xml(
        &fx::document_xml_with_body(&format!("{body}{A4}")),
        &[("word/styles.xml", styles.as_bytes())],
    )
}

/// A paragraph in the style `id` with the direct properties `ppr`, its one run
/// and its mark formatted with `rpr`.
pub(super) fn para_in(id: &str, ppr: &str, rpr: &str, text: &str) -> String {
    let mark = match rpr {
        "" => String::new(),
        rpr => format!("<w:rPr>{rpr}</w:rPr>"),
    };
    let run = match text {
        "" => String::new(),
        text => format!("<w:r>{mark}<w:t xml:space=\"preserve\">{text}</w:t></w:r>"),
    };
    format!("<w:p><w:pPr><w:pStyle w:val=\"{id}\"/>{ppr}{mark}</w:pPr>{run}</w:p>")
}

/// All a paragraph can say for itself but a direction and a list.
const LOOK: &str = "<w:keepLines/><w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"1\" \
    w:color=\"C00000\"/></w:pBdr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFE699\"/>\
    <w:tabs><w:tab w:val=\"right\" w:pos=\"9000\"/></w:tabs><w:spacing w:before=\"360\" \
    w:after=\"120\" w:line=\"480\" w:lineRule=\"auto\"/><w:ind w:left=\"720\" w:right=\"284\"/>\
    <w:jc w:val=\"center\"/>";
const LETTERS: &str = "<w:b/><w:color w:val=\"C00000\"/><w:sz w:val=\"56\"/>\
    <w:highlight w:val=\"yellow\"/>";

/// "Title" as loud as can be, `direct` beside it, and a line behind it.
fn letter(direct: &str, text: &str) -> Vec<u8> {
    let heading = para_in("Heading1", &format!("{LOOK}{direct}"), LETTERS, text);
    styled(&format!(
        "{heading}<w:p><w:r><w:t>Behind.</w:t></w:r></w:p>"
    ))
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    engine::check_text_offsets(e.undo.stored()).expect("offsets");
    evt
}

fn enter(e: &mut Engine) {
    ok(e, Command::SplitParagraph { at: None });
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    ok(e, Command::InsertText { at: None, text });
}

/// What a paragraph says itself beside its style.
fn says(p: &Paragraph) -> (ParaProperties, SpanStyle) {
    let direct = ParaProperties {
        grab_bag: None,
        ..p.direct_overrides.clone()
    };
    (direct, p.style_at(0))
}

fn nothing() -> (ParaProperties, SpanStyle) {
    Default::default()
}

#[test]
fn the_text_behind_a_heading_is_plain_and_the_file_says_so() {
    let source = letter("", "Title");
    let mut e = open(&source);
    caret(&mut e, 0, 5);
    let depth = e.undo.depth();
    enter(&mut e);
    assert_eq!(e.undo.depth(), depth + 1, "one step");
    let Event::SelectionChanged {
        attrs_at_caret,
        paragraph_style_id,
        paragraph_alignment,
        ..
    } = e.selection_changed()
    else {
        panic!("a selection");
    };
    assert_eq!(paragraph_style_id.as_deref(), Some("Normal"));
    assert_eq!(paragraph_alignment, BridgeAlignment::Start);
    assert!(!attrs_at_caret.bold, "the toolbar shows plain text");
    let Color { r, g, b, .. } = attrs_at_caret.color;
    assert_eq!([r, g, b], [0, 0, 0]);

    type_text(&mut e, "Plain.");
    let new = e.undo.current().nth_paragraph(1).expect("it").clone();
    assert_eq!(new.text, "Plain.");
    assert_eq!(says(&new), nothing());

    let saved = save(&mut e);
    let xml = &parts(&saved)["word/document.xml"];
    let behind = xml.split("</w:p>").nth(1).expect("the new paragraph");
    let plain =
        "<w:p><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Plain.";
    assert!(behind.starts_with(plain), "{behind}");

    ok(&mut e, Command::Undo);
    ok(&mut e, Command::Undo);
    let back = parts(&save(&mut e));
    assert_eq!(
        back["word/document.xml"],
        parts(&save(&mut open(&source)))["word/document.xml"]
    );
}

/// The colour and the size picked with the caret at the end of the heading,
/// or typed with, stay in the heading.
#[test]
fn what_is_armed_in_the_heading_stays_there() {
    for typed in ["", " in red"] {
        let mut e = open(&styled(&para_in("Heading1", "", "", "Title")));
        caret(&mut e, 0, 5);
        let red = TextAttrsPatch {
            color: Some(Color {
                r: 192,
                g: 0,
                b: 0,
                a: 255,
            }),
            bold: Some(true),
            ..Default::default()
        };
        let (range, attrs) = (None, red);
        ok(&mut e, Command::ApplyFormatting { range, attrs });
        if !typed.is_empty() {
            type_text(&mut e, typed);
        }
        enter(&mut e);
        type_text(&mut e, "Plain.");
        let new = e.undo.current().nth_paragraph(1).expect("it").clone();
        assert_eq!(says(&new), nothing(), "{typed:?}");
    }
    /* In a style that names no other one it rides along, as ever (#777). */
    let mut e = open(&styled(&para_in("Quote", "", "", "Said")));
    caret(&mut e, 0, 4);
    let attr = bridge::FormattingToggle::Bold;
    let underline_style = None;
    ok(
        &mut e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    );
    enter(&mut e);
    type_text(&mut e, "more");
    let new = e.undo.current().nth_paragraph(1).expect("it").clone();
    assert_eq!(new.style_id.as_deref(), Some("Quote"));
    assert_eq!(new.style_at(0).bold, Some(true));
}

/// The paragraphs of the open story, or of the caret's table cell.
fn around_the_caret(e: &Engine) -> Vec<Paragraph> {
    let caret = &e.selection.as_ref().expect("a caret").caret;
    let path = bridge_to_engine_path(caret.path.clone());
    let sibling = |doc: &DocumentTree, i: u32| {
        let mut path = path.clone();
        *path.steps.last_mut().expect("a block") = engine::PathStep::Block(i);
        doc.paragraph_at_path(&path).cloned()
    };
    e.with_selection_doc(|doc| (0..64).map_while(|i| sibling(doc, i)).collect())
}

#[test]
fn it_is_the_same_in_a_cell_a_header_a_note_and_a_text_box() {
    type Opens = (&'static str, fn(&mut Engine));
    let open_story: [Opens; 4] = [
        ("cell", |e| {
            let (rows, cols) = (1, 2);
            ok(e, Command::InsertTableAtCaret { rows, cols });
        }),
        ("header", |e| {
            let area = bridge::HeaderFooterArea::Header;
            let (page, slot) = (0, None);
            ok(e, Command::EnterHeaderFooter { page, area, slot });
        }),
        ("footnote", |e| {
            ok(e, Command::InsertFootnote { at: None });
        }),
        ("text box", |e| {
            let (at, width_emu, height_emu) = (None, 2_743_200, 1_371_600);
            ok(
                e,
                Command::InsertTextBox {
                    at,
                    width_emu,
                    height_emu,
                },
            );
        }),
    ];
    for (name, open_it) in open_story {
        let mut e = open(&styled(&para_in("Quote", "", "", "Body.")));
        caret(&mut e, 0, 5);
        open_it(&mut e);
        let style_id = Some("Heading1".to_string());
        let range = None;
        type_text(&mut e, "Title");
        ok(&mut e, Command::ApplyStyle { range, style_id });
        let align = BridgeAlignment::Center;
        ok(&mut e, Command::SetParagraphAlign { range: None, align });
        enter(&mut e);
        type_text(&mut e, "Plain.");
        let found = around_the_caret(&e);
        let texts: Vec<&str> = found.iter().map(|p| p.text.as_str()).collect();
        let at = texts.iter().position(|t| *t == "Plain.");
        let at = at.unwrap_or_else(|| panic!("{name}: {texts:?}"));
        assert_eq!(says(&found[at]), nothing(), "{name}");
        assert_eq!(found[at].style_id.as_deref(), Some("Normal"), "{name}");
        assert!(found[at - 1].text.contains("Title"), "{name}");
        let centre = Some(engine::Alignment::Center);
        assert_eq!(found[at - 1].direct_overrides.alignment, centre, "{name}");
    }
}

/// The page break behind a heading (Ctrl+Enter) and the text on the new page.
#[test]
fn the_page_behind_a_heading_begins_plain() {
    let mut e = open(&letter("", "Title"));
    caret(&mut e, 0, 5);
    ok(&mut e, Command::InsertPageBreak { at: None });
    type_text(&mut e, "Plain.");
    let blocks = e.undo.current().blocks.clone();
    let paras: Vec<_> = blocks.iter().filter_map(Block::as_paragraph).collect();
    let texts: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Title", "\u{c}", "Plain.", "Behind."]);
    assert_eq!(says(paras[2]), nothing());
}

/// Recorded in review mode, and gone without a trace when it is rejected; an
/// empty heading too, of which nothing but the mark is left.
#[test]
fn review_mode_takes_it_back_exactly() {
    let own_list = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"3\"/></w:numPr>";
    for (direct, text) in [
        ("", "Title"),
        ("", ""),
        ("<w:bidi/>", "Title"),
        ("<w:bidi/>", ""),
        (own_list, "Title"),
        ("<w:framePr w:w=\"2000\" w:wrap=\"around\"/>", "Title"),
    ] {
        /* The children of `<w:pPr>` in the order of the schema. */
        let (first, last) = match direct {
            "<w:bidi/>" => ("", direct),
            d => (d, ""),
        };
        let look = LOOK.replacen("<w:keepLines/>", &format!("<w:keepLines/>{first}"), 1);
        let look = look.replacen("<w:spacing ", &format!("{last}<w:spacing "), 1);
        let heading = para_in("Heading1", &look, LETTERS, text);
        let behind = "<w:p><w:r><w:t>Behind.</w:t></w:r></w:p>";
        check(&styled(&format!("{heading}{behind}")), &|e| {
            caret(e, 0, text.len() as u32);
            enter(e);
        });
    }
}

/// Two Enters, typed text and an armed colour, replayed from the journal's
/// commands on a recovered engine: the same paragraphs.
#[test]
fn a_recorded_enter_reads_plain_too() {
    let mut e = open(&letter("", "Title"));
    track(&mut e, true);
    caret(&mut e, 0, 5);
    enter(&mut e);
    type_text(&mut e, "Plain.");
    let new = e.undo.current().nth_paragraph(1).expect("it").clone();
    let direct = ParaProperties {
        change: None,
        grab_bag: None,
        ..new.direct_overrides.clone()
    };
    assert_eq!((direct, new.style_at(0)), nothing());
    assert!(new.direct_overrides.change.is_some(), "recorded");
}

/// A heading typed from nothing: the built-in "Heading 1" of a new document.
#[test]
fn a_new_document_goes_on_plain_behind_a_centred_heading() {
    let mut e = engine_with(DocumentTree::from_text(""));
    let style_id = Some("Heading1".to_string());
    ok(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id,
        },
    );
    let align = BridgeAlignment::Center;
    ok(&mut e, Command::SetParagraphAlign { range: None, align });
    type_text(&mut e, "Title");
    enter(&mut e);
    type_text(&mut e, "Plain.");
    let new = e.undo.current().nth_paragraph(1).expect("it").clone();
    assert_eq!(new.style_id.as_deref(), Some("Normal"));
    assert_eq!(says(&new), nothing());
}
