//! Issue #966 — an edited style reaches the text of every story at once: a
//! footnote, an endnote, a text box in a header, a box in a box.

use super::*;

fn says(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/// A paragraph with a text box holding `body`; `unstyled` is DrawingML text.
fn boxed(text: &str, body: Vec<Block>, unstyled: bool) -> Block {
    let story = Box::new(TextBoxStory {
        body,
        unstyled,
        ..Default::default()
    });
    let kind = InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story,
    };
    Block::Paragraph(Paragraph {
        text: format!("\u{FFFC}{text}"),
        inline_objects: vec![InlineObject {
            at: 0,
            kind,
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }],
        ..Default::default()
    })
}

/// How every paragraph of the document is aligned, by its text.
fn alignments(doc: &DocumentTree) -> std::collections::BTreeMap<String, Option<Alignment>> {
    let mut out = std::collections::BTreeMap::new();
    doc.for_each_paragraph_anywhere(&mut |p| {
        out.insert(p.text.replace('\u{FFFC}', ""), p.props.alignment);
    });
    out
}

/// A style that hides until it is used is listed when a text box uses it.
#[test]
fn a_style_is_in_use_in_a_text_box() {
    let shy = StyleGallery {
        semi_hidden: true,
        ..Default::default()
    };
    let style = ParagraphStyle {
        id: "Shy".into(),
        name: "Shy".into(),
        gallery: shy,
        ..Default::default()
    };
    let listed = |mut doc: DocumentTree| {
        doc.styles.insert("Shy".into(), style.clone());
        doc.style_gallery().iter().any(|row| row.id == "Shy")
    };
    let styled = Paragraph {
        style_id: Some("Shy".into()),
        ..Default::default()
    };
    let body = vec![Block::Paragraph(styled)];
    assert!(!listed(DocumentTree::from_blocks([says("body")])));
    assert!(listed(DocumentTree::from_blocks([boxed("", body, false)])));
}

#[test]
fn an_edited_style_reaches_every_story() {
    let inner = boxed("outer", vec![says("inner")], false);
    let mut doc = DocumentTree::from_blocks([
        says("body"),
        boxed("anchor", vec![inner], false),
        boxed("diagram", vec![says("drawn")], true),
    ]);
    let normal = ParagraphStyle {
        id: "Normal".into(),
        name: "Normal".into(),
        is_default: true,
        ..Default::default()
    };
    doc.styles.insert("Normal".into(), normal);
    let header = boxed("header", vec![says("header box")], false);
    doc = doc.with_updated_header_part("h1", vec![header]);
    doc = doc.with_updated_footer_part("f1", vec![says("footer")]);
    doc = doc.with_updated_note_story(NoteKind::Footnote, 1, vec![says("footnote")]);
    doc = doc.with_updated_note_story(NoteKind::Endnote, 1, vec![says("endnote")]);
    /* As read from a file: nothing changed yet. */
    doc.hf_dirty = HfDirty::default();
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        doc.note_stories_mut(kind).get_mut(&1).expect("note").dirty = false;
    }
    let before = alignments(&doc);
    assert!(before.values().all(Option::is_none), "{before:?}");

    let centred = ParaProperties {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    let edited = doc
        .try_modify_style("Normal", Some(centred), None, None, None)
        .expect("a change");
    let mut after = alignments(&edited);
    /* The text of a diagram has no paragraph style of the document. */
    assert_eq!(after.remove("drawn"), Some(None));
    assert_eq!(after.len(), 10);
    for (text, alignment) in after {
        assert_eq!(alignment, Some(Alignment::Center), "{text}");
    }
    /* The parts say what they said: a save leaves them alone. */
    assert!(edited.hf_dirty.headers.is_empty() && edited.hf_dirty.footers.is_empty());
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        assert!(!edited.note_stories(kind)[&1].dirty);
    }
    let mut boxes = 0;
    edited.for_each_paragraph_anywhere(&mut |p| {
        for story in p.inline_objects.iter().flat_map(|o| o.stories()) {
            assert!(!story.dirty);
            boxes += 1;
        }
    });
    assert_eq!(boxes, 4);
}
