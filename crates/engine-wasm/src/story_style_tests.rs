//! Issue #1069 — text typed into a new header, footer or note is in Word's
//! Header, Footer, Footnote Text or Endnote Text; the style is added to the
//! document when it is used, and a document's own one of that name is kept.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea as Area;

const STORIES: [(Area, &str, &str); 4] = [
    (Area::Header, "Header", "header"),
    (Area::Footer, "Footer", "footer"),
    (Area::Footnote, "FootnoteText", "footnote text"),
    (Area::Endnote, "EndnoteText", "endnote text"),
];

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

fn typed(e: &mut Engine, text: &str) {
    let text = text.into();
    ok(e, Command::InsertText { at: None, text });
}

fn enter(e: &mut Engine, area: Area) {
    let cmd = match area {
        Area::Footnote => Command::InsertFootnote { at: None },
        Area::Endnote => Command::InsertEndnote { at: None },
        _ => Command::EnterHeaderFooter {
            page: 0,
            area,
            slot: None,
        },
    };
    ok(e, cmd);
}

/// The paragraphs of the one story of `area`.
fn story(doc: &DocumentTree, area: Area) -> Vec<engine::Paragraph> {
    let blocks: Vec<engine::Block> = match area {
        Area::Header => doc.headers.values().flatten().cloned().collect(),
        Area::Footer => doc.footers.values().flatten().cloned().collect(),
        Area::Footnote => doc.footnote_stories[&1].body.clone(),
        _ => doc.endnote_stories[&1].body.clone(),
    };
    let paragraphs = blocks.iter().filter_map(engine::Block::as_paragraph);
    paragraphs.cloned().collect()
}

fn saved(e: &mut Engine) -> DocumentTree {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("not saved");
    };
    format_docx::read_docx(&bytes).expect("a document").document
}

#[test]
fn a_new_story_is_in_words_style_for_it() {
    for tracked in [false, true] {
        for (area, id, name) in STORIES {
            let mut e = engine_with(DocumentTree::from_text("body"));
            let before = e.undo.current().styles.len();
            ok(&mut e, Command::ToggleTrackChanges { enabled: tracked });
            enter(&mut e, area);
            typed(&mut e, "one");
            /* Enter goes on in the style. */
            ok(&mut e, Command::SplitParagraph { at: None });
            typed(&mut e, "ثان");
            let now = e.undo.current().clone();
            let note = matches!(area, Area::Footnote | Area::Endnote);
            /* A band's: the middle and the right. */
            let stops = if note { 0 } else { 2 };
            for doc in [now, saved(&mut e)] {
                let style = &doc.styles[id];
                assert_eq!(style.name, name);
                assert_eq!(style.run.font_size, note.then_some(10.0));
                assert_eq!(style.para.tab_stops.len(), stops, "{area:?}");
                let paragraphs = story(&doc, area);
                assert_eq!(paragraphs.len(), 2, "{area:?}");
                for p in &paragraphs {
                    assert_eq!(p.style_id.as_deref(), Some(id), "{area:?}");
                    let line = p.props.line_height;
                    assert_eq!(line, Some(engine::LineHeight::Auto { twips: 240 }));
                    assert_eq!(p.props.spacing.after_twips, 0);
                    assert_eq!(p.props.tab_stops.len(), stops, "{area:?}");
                }
            }
            while matches!(apply(&mut e, Command::Undo), Event::SelectionChanged { .. })
                && e.undo.can_undo()
            {}
            assert_eq!(e.undo.current().styles.len(), before, "{area:?}");
        }
    }
}

/// A document that has the style, under any id, keeps its own.
#[test]
fn a_documents_own_style_is_used() {
    for (area, id, name) in STORIES {
        let mut doc = DocumentTree::from_text("body");
        let own = engine::ParagraphStyle {
            id: "Eigene".into(),
            name: name.into(),
            run: engine::SpanStyle {
                font_size: Some(7.0),
                ..Default::default()
            },
            ..Default::default()
        };
        doc.styles.insert(own.id.clone(), own);
        let mut e = engine_with(doc);
        enter(&mut e, area);
        typed(&mut e, "text");
        let doc = e.undo.current();
        assert!(!doc.styles.contains_key(id), "{area:?}");
        assert_eq!(story(doc, area)[0].style_id.as_deref(), Some("Eigene"));
    }
}
