//! Issue #1085 — a copied paragraph brings its indents, gaps, line height,
//! borders and tab stops into the body and into every other story, in the
//! saved file too, one undo step, recorded in review mode.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, LineHeight, ParaProperties, Paragraph};
use format_docx::test_fixtures as fx;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

const P_PR: &str = "<w:widowControl w:val=\"0\"/><w:pBdr><w:left w:val=\"single\" w:sz=\"24\" w:space=\"4\" \
    w:color=\"C00000\"/></w:pBdr><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" \
    w:pos=\"9000\"/></w:tabs><w:spacing w:before=\"240\" w:after=\"60\" w:line=\"300\" \
    w:lineRule=\"exact\"/><w:ind w:left=\"1440\" w:right=\"284\" w:hanging=\"720\"/>\
    <w:contextualSpacing/><w:outlineLvl w:val=\"2\"/>";

/// Three paragraphs: formatted, right-to-left and formatted, and in a style
/// that no other document has.
fn source() -> DocumentTree {
    let body = format!(
        "<w:p><w:pPr>{P_PR}</w:pPr><w:r><w:t>formatted</w:t></w:r></w:p>\
         <w:p><w:pPr><w:bidi/>{P_PR}</w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
         <w:t>\u{645}\u{646}\u{633}\u{642}</w:t></w:r></w:p>\
         <w:p><w:pPr><w:pStyle w:val=\"Warning\"/></w:pPr><w:r><w:t>mind</w:t></w:r></w:p>"
    );
    let styles = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
        <w:name w:val=\"Normal\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"Warning\">\
        <w:name w:val=\"Warning\"/><w:basedOn w:val=\"Normal\"/><w:pPr>\
        <w:widowControl w:val=\"0\"/><w:spacing w:after=\"400\"/>\
        <w:ind w:left=\"700\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>";
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let styles = format!("<w:styles xmlns:w=\"{ns}\">{styles}</w:styles>");
    let docx = fx::package_with_document_xml(
        &fx::document_xml_with_body(&body),
        &[("word/styles.xml", styles.as_bytes())],
    );
    format_docx::read_docx(&docx).expect("a document").document
}

fn copied() -> String {
    let mut e = engine_with(source());
    ok(&mut e, Command::SelectAll);
    let include_docx = Some(false);
    let copy = ok(&mut e, Command::GetSelectionAsClipboard { include_docx });
    let Event::ClipboardPayload { html, .. } = copy else {
        panic!("no payload");
    };
    html
}

/// The text of each of the three and the look it has beyond a paragraph that
/// says nothing.
fn looks() -> Vec<(String, ParaProperties)> {
    let doc = source();
    let paras = doc.blocks.iter().filter_map(Block::as_paragraph);
    let look = |p: &Paragraph| ParaProperties {
        grab_bag: None,
        ..p.props.clone()
    };
    paras.map(|p| (p.text.clone(), look(p))).collect()
}

/// Those of [`looks`] that the story `name` gets: the first line of a note
/// stands behind its number, in the paragraph that is there.
fn looks_in(name: &str) -> Vec<(String, ParaProperties)> {
    looks().split_off(usize::from(name == "footnote"))
}

const STORIES: [&str; 4] = ["body", "header", "footnote", "text box"];

/// A document whose story `name` is open, the caret in an empty paragraph.
fn opened(name: &str) -> Engine {
    let mut doc = DocumentTree::from_paragraphs(["first".into(), String::new()]);
    /* The gaps and the lines of the source document. */
    doc.style_defaults = source().style_defaults;
    let mut e = engine_with(doc);
    let at = Some(bpos_top(0, 5));
    let enter = match name {
        "header" => Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
        "footnote" => Command::InsertFootnote { at },
        "text box" => Command::InsertTextBox {
            at,
            width_emu: 2_743_200,
            height_emu: 1_371_600,
        },
        _ => {
            let caret = bpos_top(1, 0);
            let range = BridgeLogicalRange {
                start: caret.clone(),
                end: caret.clone(),
            };
            Command::SetSelection { range, caret }
        }
    };
    ok(&mut e, enter);
    e
}

fn paste(e: &mut Engine, html: &str) {
    let html = html.to_string();
    ok(
        e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
}

/// The paragraphs of the story `name` of `doc`.
fn story(doc: &DocumentTree, name: &str) -> Vec<Paragraph> {
    let of = |at: &engine::StoryRef| {
        let blocks = doc.story_blocks(at).expect("a story");
        let paras = blocks.iter().filter_map(Block::as_paragraph).cloned();
        paras.collect::<Vec<_>>()
    };
    let body = engine::StoryRef::of(engine::StoryRoot::Body);
    if name == "body" {
        return of(&body);
    }
    let mut others = doc.story_refs().into_iter().filter(|at| *at != body);
    of(&others.next().expect("the story"))
}

/// How the paragraph with `text` looks (its mark's run properties apart).
fn look_of(paras: &[Paragraph], text: &str) -> ParaProperties {
    let found = paras.iter().find(|p| p.text.contains(text));
    ParaProperties {
        grab_bag: None,
        ..found.unwrap_or_else(|| panic!("{text}")).props.clone()
    }
}

#[test]
fn every_story_gets_the_look_of_what_was_copied() {
    let html = copied();
    let (_, first) = &looks()[0];
    assert_eq!(first.line_height, Some(LineHeight::Exact { twips: 300 }));
    /* Issue #1103. */
    assert_eq!(first.contextual_spacing, Some(true));
    assert_eq!(first.widow_control, Some(false));
    assert_eq!(first.outline_level, Some(2));
    for name in STORIES {
        let mut e = opened(name);
        let depth = e.undo.depth();
        paste(&mut e, &html);
        assert_eq!(e.undo.depth(), depth + 1, "{name}");
        let saved = format_docx::save_docx(e.undo.current()).expect("a package");
        let again = format_docx::read_docx(&saved).expect("a document").document;
        for doc in [e.undo.current(), &again] {
            let paras = story(doc, name);
            for (text, want) in looks_in(name) {
                assert_eq!(look_of(&paras, &text), want, "{name}: {text}");
            }
            /* Issue #1301 — its style came along and says how it looks. */
            let warning = paras.iter().find(|p| p.text == "mind").expect("mind");
            let id = warning.style_id.as_deref();
            let style = id.and_then(|id| doc.styles.get(id));
            assert_eq!(style.map(|s| &*s.name), Some("Warning"), "{name}");
            assert_eq!(warning.style_at(0).italic, None, "{name}");
            let shown = doc.resolve_text_style(id, None);
            assert_eq!(shown.italic, Some(true), "{name}");
        }
        /* A copy of the copy is the same again. */
        ok(&mut e, Command::Undo);
        assert!(
            !story(e.undo.current(), name)
                .iter()
                .any(|p| p.text == "mind")
        );
    }
}

#[test]
fn a_reviewed_paste_of_formatted_paragraphs_is_rejected_whole() {
    let html = copied();
    let saved = |e: &Engine, name: &str| {
        let docx = format_docx::save_docx(e.undo.current()).expect("a package");
        let doc = format_docx::read_docx(&docx).expect("a document").document;
        let paras = story(&doc, name).into_iter();
        paras
            .map(|p| (p.text, p.style_id, p.direct_overrides))
            .collect::<Vec<_>>()
    };
    for name in STORIES {
        let mut e = opened(name);
        let before = saved(&e, name);
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        paste(&mut e, &html);
        assert!(e.undo.current().has_revisions(), "{name}");
        ok(&mut e, Command::RejectAllRevisions);
        assert_eq!(saved(&e, name), before, "{name}");
        ok(&mut e, Command::Undo);
        ok(&mut e, Command::AcceptAllRevisions);
        let paras = story(e.undo.current(), name);
        for (text, want) in looks_in(name) {
            assert_eq!(look_of(&paras, &text), want, "{name}: {text}");
        }
    }
}

/// A page that is opened says what it says, over the look of a new document.
#[test]
fn an_opened_page_keeps_its_paragraphs_look() {
    let mut e = engine_with(DocumentTree::from_text(""));
    let html = format!("<!DOCTYPE html><html><body>{}</body></html>", copied());
    let open = Command::OpenDocument {
        bytes: html.into_bytes(),
        format: DocFormat::Html,
        name: Some("page.html".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    ok(&mut e, open);
    let paras = story(e.undo.current(), "body");
    let formatted = look_of(&paras, "formatted");
    let (_, want) = &looks()[0];
    assert_eq!(formatted.indent, want.indent);
    assert_eq!(formatted.borders, want.borders);
    assert_eq!(formatted.line_height, want.line_height);
    assert_eq!(formatted.tab_stops, want.tab_stops);
    assert_eq!(
        look_of(&paras, "mind").alignment,
        Some(engine::Alignment::Center)
    );
}
