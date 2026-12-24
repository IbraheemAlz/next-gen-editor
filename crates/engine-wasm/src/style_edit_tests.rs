//! "Edit style": the change is on the page at once, wherever the style is
//! used (issue #966), and it can hide, space, scale and raise its text (#917).

use super::*;
use crate::review_record_tests::{done, open, p, parts, save};
use crate::story_tab_tests::apply;

fn edit(e: &mut Engine, style_id: &str, properties: BridgeStyleProperties) {
    done(apply(
        e,
        Command::ModifyStyle {
            style_id: style_id.into(),
            properties,
        },
    ));
}

fn with_effects(effects: bridge::TextEffectsPatch) -> BridgeStyleProperties {
    BridgeStyleProperties {
        run_props: Some(bridge::BridgeSpanStylePatch {
            effects: Some(effects),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn shape(e: &Engine) -> u64 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    layout::geometry_fingerprint(&pages)
}

/// The text of every line on the first page and its width.
fn lines(e: &Engine) -> Vec<(String, f32)> {
    let (pages, _, paths, _) = e.build_pages(1.0, false, None).expect("layout");
    let doc = e.undo.current();
    let mut out = Vec::new();
    for (block, path) in pages[0].blocks.iter().zip(&paths[0]) {
        if let LayoutBlock::Paragraph(b) = block {
            let text = &doc.paragraph_at_path(path).expect("a paragraph").text;
            for line in &b.lines {
                let runs = line.runs.iter().map(|r| r.source_range.clone());
                let (from, to) = runs.fold((usize::MAX, 0), |(a, b), r| {
                    (a.min(r.start as usize), b.max(r.end as usize))
                });
                out.push((text.get(from..to).unwrap_or("").to_owned(), line.width));
            }
        }
    }
    out
}

/// Issue #966 — a document with a footnote, a header and a text box looks
/// after the change as it does when it is saved and opened again.
#[test]
fn an_edited_style_shows_in_notes_and_text_boxes_at_once() {
    let source = include_bytes!("../../format-docx/tests/fixtures/lists_and_headings.docx");
    let mut e = open(source);
    let was = shape(&e);
    let para_props = bridge::BridgeParaPropertiesPatch {
        alignment: Some(BridgeAlignment::Center),
        space_after_pt: Some(7.0),
        ..Default::default()
    };
    let properties = BridgeStyleProperties {
        para_props: Some(para_props),
        ..Default::default()
    };
    edit(&mut e, "Standard", properties);
    let (now, saved) = (shape(&e), save(&mut e));
    assert_ne!(now, was);
    assert_eq!(shape(&open(&saved)), now);
    /* Only the definition is written: no part that uses it. */
    let (before, after) = (parts(source), parts(&saved));
    for name in [
        "word/document.xml",
        "word/footnotes.xml",
        "word/header1.xml",
    ] {
        assert_eq!(before[name], after[name], "{name}");
    }
    apply(&mut e, Command::Undo);
    assert_eq!(shape(&e), was);
}

fn headings() -> Vec<u8> {
    let heading = |text: &str| {
        format!("<w:p><w:pPr><w:pStyle w:val=\"H\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    let body = heading("Chapter") + &p("text") + &heading("Second");
    let style = "<w:style w:type=\"paragraph\" w:styleId=\"H\"><w:name w:val=\"H\"/>\
                 <w:rPr><w:i/></w:rPr></w:style>";
    format_docx::test_fixtures::package_with_styles(&body, "", style)
}

/// Issue #917 — every heading follows, and the file says it in the style.
#[test]
fn a_style_spaces_scales_and_raises_its_text() {
    let mut e = open(&headings());
    let before = lines(&e);
    let spaced = with_effects(bridge::TextEffectsPatch {
        spacing_pt: Some(1.0),
        ..Default::default()
    });
    edit(&mut e, "H", spaced);
    let wider: Vec<f32> = lines(&e)
        .iter()
        .zip(&before)
        .map(|(now, was)| (now.1 - was.1).round())
        .collect();
    assert_eq!(wider, [7.0, 0.0, 6.0], "one point behind every letter");
    let effects = bridge::TextEffectsPatch {
        scale_pct: Some(150.0),
        position_pt: Some(3.0),
        ..Default::default()
    };
    edit(&mut e, "H", with_effects(effects));
    let saved = parts(&save(&mut e));
    let style = &saved["word/styles.xml"];
    for child in [
        "<w:i/>",
        "<w:spacing w:val=\"20\"/>",
        "<w:w w:val=\"150\"/>",
        "<w:position w:val=\"6\"/>",
    ] {
        assert!(style.contains(child), "{child} in {style}");
    }
    assert_eq!(
        saved["word/document.xml"],
        parts(&headings())["word/document.xml"]
    );
}

#[test]
fn a_style_hides_its_text_and_shows_it_again() {
    let mut e = open(&headings());
    let before = lines(&e);
    let hidden = |on: bool| {
        with_effects(bridge::TextEffectsPatch {
            hidden: Some(on),
            ..Default::default()
        })
    };
    edit(&mut e, "H", hidden(true));
    let shown = |e: &Engine| -> Vec<String> {
        let texts = lines(e).into_iter().map(|(text, _)| text);
        texts.filter(|t| !t.is_empty()).collect()
    };
    assert_eq!(shown(&e), ["text"]);
    /* The same again is no step. */
    let steps = e.undo.revision();
    edit(&mut e, "H", hidden(true));
    assert_eq!(e.undo.revision(), steps);
    assert_eq!(shown(&open(&save(&mut e))), ["text"]);
    edit(&mut e, "H", hidden(false));
    assert_eq!(lines(&e), before);
}
