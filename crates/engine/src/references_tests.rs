use super::*;
use crate::numbering::ListSynthesisKind;
use crate::{Caption, PageNumFormat};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn doc_of(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

fn para(doc: &DocumentTree, block: u32) -> &Paragraph {
    doc.paragraph_at_path(&BlockPath::top(block))
        .expect("a paragraph")
}

fn env(doc: &DocumentTree) -> ReferenceEnv {
    let mut pages = PageLabels::default();
    pages.add(&BlockPath::top(1), 0, "7");
    ReferenceEnv {
        pages,
        notes: doc.note_markers(),
    }
}

/// `doc` with a reference at `from` to the target at `to`.
fn refer(
    doc: &DocumentTree,
    from: LogicalPos,
    to: LogicalPos,
    content: ReferenceContent,
) -> DocumentTree {
    let (marked, name) = doc.with_reference_mark(&to, content).expect("a target");
    let body = StoryRef::body();
    marked
        .with_reference_field((&body, &from), &name, (content, true), &env(doc), None)
        .expect("in text")
        .0
}

/// What the only field of `block` shows.
fn shown(doc: &DocumentTree, block: u32) -> &str {
    let p = para(doc, block);
    let f = &p.fields[0];
    &p.text[f.start as usize..f.end as usize]
}

#[test]
fn a_reference_repeats_its_target_and_follows_it() {
    let doc = doc_of(&["see .", "The heading"]);
    let doc = refer(&doc, at(0, 4), at(1, 0), ReferenceContent::Text);
    assert_eq!(para(&doc, 0).text, "see The heading.");
    assert_eq!(para(&doc, 0).fields[0].instruction, "REF _Ref100000001 \\h");
    assert!(
        doc.updated_references(&env(&doc), None).is_none(),
        "it is current"
    );

    let doc = doc.insert_text(at(1, 4), "new ");
    let doc = doc
        .updated_references(&env(&doc), None)
        .expect("it changed");
    assert_eq!(para(&doc, 0).text, "see The new heading.");

    /* One more to the same place uses the mark that is there. */
    let doc = refer(&doc, at(0, 0), at(1, 0), ReferenceContent::Page);
    assert_eq!(doc.bookmarks().len(), 1);
    assert_eq!(para(&doc, 0).text, "7see The new heading.");
    assert_eq!(
        para(&doc, 0).fields[0].instruction,
        "PAGEREF _Ref100000001 \\h"
    );
}

#[test]
fn a_paragraph_number_is_alone_whole_or_what_its_place_needs() {
    let doc = doc_of(&["x", "one", "two", "three", "four"]);
    let doc = doc.toggle_list_on_range(at(1, 0), at(4, 0), ListSynthesisKind::Number);
    let doc = doc.change_list_level_on_range(at(2, 0), at(4, 0), 1);
    let doc = doc.change_list_level_on_range(at(3, 0), at(3, 0), 1);
    let markers: Vec<_> = (1..5)
        .map(|b| para(&doc, b).resolved_marker.clone().unwrap_or_default())
        .collect();
    assert_eq!(markers, ["1.", "a.", "i.", "b."]);

    let number = |from: u32, content| {
        let out = refer(&doc, at(from, 0), at(3, 0), content);
        shown(&out, from).to_owned()
    };
    assert_eq!(number(0, ReferenceContent::Number), "1.a.i");
    assert_eq!(number(2, ReferenceContent::Number), "i");
    assert_eq!(number(4, ReferenceContent::Number), "a.i");
    assert_eq!(number(4, ReferenceContent::FullNumber), "1.a.i");
    assert_eq!(number(0, ReferenceContent::NumberAlone), "i");
    let plain = refer(&doc, at(1, 0), at(0, 0), ReferenceContent::Number);
    assert_eq!(shown(&plain, 1), "0", "Word's number of a plain paragraph");

    let targets = doc.reference_targets(&HashMap::new());
    let items: Vec<_> = targets.iter().map(|t| (t.text.as_str(), t.level)).collect();
    assert_eq!(
        items,
        [
            ("1. one", 1),
            ("a. two", 2),
            ("i. three", 3),
            ("b. four", 2)
        ]
    );
}

#[test]
fn a_caption_is_referred_to_by_its_parts_and_renumbered_with_it() {
    let caption = |text: &str| Caption {
        label: "Figure".into(),
        text: text.into(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
        chapter: None,
    };
    let doc = doc_of(&["see ", "picture"]);
    let below = |doc: &DocumentTree, block: u32, text: &str| {
        doc.insert_caption(&BlockPath::top(block), &caption(text), false, None)
            .expect("a caption")
            .0
    };
    let doc = below(&doc, 1, "A chart");
    let target = &doc.reference_targets(&HashMap::new())[0];
    assert_eq!(target.kind, ReferenceKind::Caption("Figure".into()));
    assert_eq!(target.text, "Figure 1 A chart");

    let part = |content| shown(&refer(&doc, at(0, 4), at(2, 0), content), 0).to_owned();
    assert_eq!(part(ReferenceContent::Text), "Figure 1 A chart");
    assert_eq!(part(ReferenceContent::LabelAndNumber), "Figure 1");
    assert_eq!(part(ReferenceContent::CaptionText), "A chart");

    let doc = refer(&doc, at(0, 4), at(2, 0), ReferenceContent::LabelAndNumber);
    let doc = below(&doc, 0, "In front");
    let doc = doc
        .updated_references(&env(&doc), None)
        .expect("it moved on");
    assert_eq!(para(&doc, 0).text, "see Figure 2");
}

#[test]
fn a_note_is_referred_to_by_its_number() {
    let (doc, _) = doc_of(&["see ", "word"]).insert_note_at(at(1, 4), NoteKind::Footnote);
    let targets = doc.reference_targets(&doc.note_markers());
    assert_eq!(targets[0].kind, ReferenceKind::Footnote);
    assert_eq!(targets[0].at, at(1, 4));
    let doc = refer(&doc, at(0, 4), at(1, 4), ReferenceContent::NoteMark);
    let p = para(&doc, 0);
    assert_eq!(p.text, "see 1");
    assert_eq!(p.fields[0].instruction, "NOTEREF _Ref100000001 \\f \\h");
    let raised = |s: &crate::StyleRun| s.style.vert_align == Some(VertAlign::Superscript);
    assert!(
        p.spans
            .iter()
            .any(|s| (s.start, s.end) == (4, 5) && raised(s))
    );

    let (doc, _) = doc.insert_note_at(at(1, 0), NoteKind::Footnote);
    let doc = doc
        .updated_references(&env(&doc), None)
        .expect("it counts on");
    assert_eq!(para(&doc, 0).text, "see 2");
}

#[test]
fn above_and_below_are_said_in_the_language_of_the_text() {
    let doc = doc_of(&["a", "b", "c"]);
    let place = |from, to| {
        let out = refer(&doc, at(from, 0), at(to, 0), ReferenceContent::Position);
        shown(&out, from).to_owned()
    };
    assert_eq!((place(0, 2), place(2, 1)), ("below".into(), "above".into()));
    let doc = doc_of(&["انظر ", "عنوان"]).set_direction(at(0, 0), at(1, 0), TextDirection::Rtl);
    let doc = refer(&doc, at(0, 9), at(1, 0), ReferenceContent::Position);
    assert_eq!(para(&doc, 0).text, "انظر أدناه");
}

#[test]
fn what_cannot_be_told_stays_and_what_is_gone_is_said_as_word_does() {
    let doc = doc_of(&["see ", "target"]);
    let doc = refer(&doc, at(0, 4), at(1, 0), ReferenceContent::Text);
    let gone = doc.without_bookmark("_Ref100000001").expect("it is there");
    let gone = gone
        .updated_references(&env(&gone), None)
        .expect("no source");
    assert_eq!(para(&gone, 0).text, format!("see {NO_SOURCE}"));

    let with_code = |code: &str| {
        doc.with_paragraph(&BlockPath::top(0), |p| {
            p.fields[0].instruction = code.into()
        })
        .expect("there")
        .insert_text(at(1, 0), "a ")
    };
    /* A format it does not know, and a page before the first layout. */
    for code in [
        "REF _Ref100000001 \\* Upper",
        "PAGEREF nowhere_yet \\p",
        "REF _Ref100000001 \\d -",
    ] {
        let doc = with_code(code);
        let next = doc.updated_references(&ReferenceEnv::default(), None);
        let told = code.starts_with("PAGEREF");
        assert_eq!(next.is_some(), told, "{code}");
    }
    let itself = doc_of(&["one two"])
        .with_bookmark(&StoryRef::body(), "All", &at(0, 0), &at(0, 7))
        .expect("marked")
        .insert_field_at(at(0, 4), "REF All", "x");
    let itself = itself
        .updated_references(&env(&itself), None)
        .expect("refused");
    assert_eq!(para(&itself, 0).text, format!("one {ITSELF}two"));
}

#[test]
fn a_recorded_reference_is_rejected_whole() {
    let doc = doc_of(&["see .", "target"]);
    let (marked, name) = doc
        .with_reference_mark(&at(1, 0), ReferenceContent::Text)
        .expect("a target");
    let review = ReviewStamp {
        author: "R",
        date: "2026-12-24T00:00:00Z",
    };
    let (out, caret) = marked
        .with_reference_field(
            (&StoryRef::body(), &at(0, 4)),
            &name,
            (ReferenceContent::Text, false),
            &env(&doc),
            Some(review),
        )
        .expect("in text");
    assert_eq!(caret, at(0, 10));
    assert_eq!(para(&out, 0).text, "see target.");
    assert_eq!(para(&out, 0).fields[0].instruction, "REF _Ref100000001");
    let back = out.resolve_all_revisions(false);
    assert_eq!(para(&back, 0).text, "see .");
    assert!(para(&back, 0).fields.is_empty());
}

/// Hidden text in front of the caret does not hide the reference put there,
/// and a note's mark keeps its raised look.
#[test]
fn a_reference_beside_hidden_text_shows() {
    let hidden = SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    };
    let doc = doc_of(&["see secret", "target"]).set_span_style(at(0, 4), 10, hidden);
    let raised = Some(VertAlign::Superscript);
    for (content, look) in [
        (ReferenceContent::Text, None),
        (ReferenceContent::NoteMark, raised),
    ] {
        let (marked, name) = doc
            .with_reference_mark(&at(1, 0), ReferenceContent::Text)
            .expect("a target");
        let (out, caret) = marked
            .with_reference_field(
                (&StoryRef::body(), &at(0, 10)),
                &name,
                (content, false),
                &env(&doc),
                None,
            )
            .expect("in text");
        let line = para(&out, 0);
        assert_eq!(out.hidden_text().ranges(line), [(4, 10)], "{content:?}");
        assert_eq!(line.style_at(caret.offset - 1).vert_align, look);
    }
}
