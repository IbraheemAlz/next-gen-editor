//! Issue #1340 — a note that becomes one of the other kind.

use super::*;
use crate::{
    CharacterStyle, InlineObject, MarkerRole, NoteStory, ParagraphStyle, SourceMarker,
    SourceMarkup, TextBoxStory, VertAlign,
};

const FOOT: NoteKind = NoteKind::Footnote;
const END: NoteKind = NoteKind::Endnote;
const NOW: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T18:00:00Z",
};

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn note(kind: NoteKind, id: u32) -> NoteAnchor {
    NoteAnchor { kind, id }
}

fn para(d: &DocumentTree, block: u32) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(block)).expect("text")
}

fn first(blocks: &[Block]) -> &Paragraph {
    blocks[0].as_paragraph().expect("a paragraph")
}

/// The first paragraph of a note.
fn body(d: &DocumentTree, of: NoteAnchor) -> &Paragraph {
    first(&d.note_story(of).expect("a note").body)
}

/// `p` with `words` at `at`.
fn typed(p: &Paragraph, at: u32, words: &str) -> Paragraph {
    let mut p = p.clone();
    p.insert_inheriting(at, words, &Default::default());
    p
}

/// `doc` with a note at `pos` that says `words`.
fn with(doc: DocumentTree, pos: LogicalPos, kind: NoteKind, words: &str) -> DocumentTree {
    let (mut doc, id) = doc.insert_note_at(pos, kind);
    let p = typed(body(&doc, note(kind, id)), 4, words);
    doc.set_note_story(kind, id as i32, vec![Block::Paragraph(p)]);
    doc
}

/// "one", "two" and "three", a footnote behind the first two and an endnote
/// behind the third.
fn three() -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(["one", "two", "three"].map(str::to_owned));
    let doc = with(doc, at(0, 3), FOOT, "first");
    let doc = with(doc, at(1, 3), FOOT, "second");
    with(doc, at(2, 5), END, "third")
}

/// What stands for each reference of the body: its kind, what the note says and
/// the number it has.
fn shown(d: &DocumentTree) -> Vec<(NoteKind, String, String)> {
    let numbers = d.note_markers();
    let mut out = Vec::new();
    for_each_paragraph_nested(d.blocks.iter(), &mut |_, p| {
        for o in &p.inline_objects {
            if let Some(of) = o.kind.note_reference() {
                let said = body(d, of).text.replace('\u{FFFC}', "");
                out.push((of.kind, said.trim().to_owned(), numbers[&of].clone()));
            }
        }
    });
    out
}

fn row(kind: NoteKind, said: &str, number: &str) -> (NoteKind, String, String) {
    (kind, said.to_owned(), number.to_owned())
}

fn convert(d: &DocumentTree, notes: &[NoteAnchor]) -> ConvertedNotes {
    let made = d.try_convert_notes(&notes.iter().copied().collect(), None);
    made.expect("nothing is locked").expect("a note")
}

/// The mark stays where it is, the text goes over with its formatting, both in
/// the styles of the other kind, and both kinds are counted anew.
#[test]
fn a_footnote_becomes_an_endnote_where_it_stands() {
    let mut doc = three();
    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let said = body(&doc, note(FOOT, 1)).apply_style(4, 6, bold.clone());
    doc.set_note_story(FOOT, 1, vec![Block::Paragraph(said)]);
    let made = convert(&doc, &[note(FOOT, 1)]);
    let is = made.now[&note(FOOT, 1)];
    assert_eq!(is, note(END, 2));
    let d = made.doc;
    assert_eq!(
        shown(&d),
        [
            row(END, "first", "i"),
            row(FOOT, "second", "1"),
            row(END, "third", "ii"),
        ]
    );
    let mark = para(&d, 0).style_at(3);
    assert_eq!(mark.char_style.as_deref(), Some("EndnoteReference"));
    assert_eq!(para(&d, 0).text, "one\u{FFFC}");
    let p = body(&d, is);
    assert_eq!(p.style_id.as_deref(), Some("EndnoteText"));
    assert_eq!(
        p.style_at(0).char_style.as_deref(),
        Some("EndnoteReference")
    );
    assert_eq!(p.style_at(4), bold);
    let own = InlineKind::NoteSelfRef { kind: END };
    assert_eq!(p.inline_objects[0].kind, own);
    /* Nothing of it is left where it was, and what it names is found there. */
    assert!(d.note_story(note(FOOT, 1)).is_none());
    assert!(d.notes_dirty.footnotes && d.notes_dirty.endnotes);
    assert_eq!((d.note_rows(is), d.note_rows(note(END, 1))), (FOOT, END));
    assert_eq!(shown(&doc)[0], row(FOOT, "first", "1"), "undo has the old");

    let back = convert(&d, &[is]);
    assert_eq!(shown(&back.doc), shown(&doc));
    let is = back.now[&is];
    assert_eq!(back.doc.note_rows(is), FOOT);
    assert_eq!(body(&back.doc, is), body(&doc, note(FOOT, 1)));
    assert!(back.doc.notes_dirty.moved.is_empty());
}

#[test]
fn both_kinds_change_places() {
    let doc = three();
    let d = convert(&doc, &[note(FOOT, 1), note(FOOT, 2), note(END, 1)]).doc;
    assert_eq!(
        shown(&d),
        [
            row(END, "first", "i"),
            row(END, "second", "ii"),
            row(FOOT, "third", "1"),
        ]
    );
    let kinds = [FOOT, END].map(|kind| d.note_stories(kind).len());
    assert_eq!(kinds, [1, 2]);
    let mut all: Vec<NoteAnchor> = d.notes_referred_to(FOOT).into_iter().collect();
    all.extend(d.notes_referred_to(END));
    assert_eq!(all.len(), 3);
    assert_eq!(shown(&convert(&d, &all).doc), shown(&doc));
}

/// Nothing to do is no edit: no note, one nothing refers to, a separator.
#[test]
fn what_is_no_note_is_none() {
    let mut doc = three();
    let separator = NoteStory {
        id: 9,
        kind: FOOT,
        note_type: NoteType::Separator,
        ..Default::default()
    };
    doc.footnote_stories.insert(9, separator);
    let orphan = NoteStory {
        id: 8,
        kind: FOOT,
        ..Default::default()
    };
    doc.footnote_stories.insert(8, orphan);
    let asked = [note(FOOT, 7), note(FOOT, 8), note(FOOT, 9)];
    for asked in [&[][..], &asked] {
        let made = doc.try_convert_notes(&asked.iter().copied().collect(), None);
        assert!(matches!(made, Ok(None)));
    }
}

fn holding(kind: InlineKind) -> Block {
    let object = InlineObject {
        at: 0,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    Block::Paragraph(Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![object],
        ..Default::default()
    })
}

/// One reference in a cell, one in a header, one in a text box, and two to the
/// same note.
fn everywhere() -> DocumentTree {
    let mark = |id| holding(note(FOOT, id).mark(false));
    let mut doc = with(DocumentTree::from_text("a"), at(0, 1), FOOT, "body");
    for id in 2..=4 {
        let own = doc.note_story(note(FOOT, 1)).expect("it").body.clone();
        doc.set_note_story(FOOT, id, own);
    }
    let mut cell = crate::default_table_cell();
    cell.blocks = vec![mark(2)];
    let row = crate::TableRow {
        cells: vec![cell],
        ..Default::default()
    };
    let table = crate::Table {
        rows: vec![row].into(),
        ..Default::default()
    };
    let boxed = holding(InlineKind::TextBox {
        width_emu: 1,
        height_emu: 1,
        story: Box::new(TextBoxStory {
            body: vec![mark(4)],
            ..Default::default()
        }),
    });
    let more = [Block::Table(table), boxed, mark(1)];
    doc.blocks = doc.blocks.iter().cloned().chain(more).collect();
    doc.headers.insert("rId9".into(), vec![mark(3)]);
    doc
}

#[test]
fn a_reference_is_found_wherever_it_stands() {
    let doc = everywhere();
    let all = doc.all_note_reference_anchors();
    assert_eq!(all.len(), 4);
    for review in [None, Some(NOW)] {
        let made = doc.try_convert_notes(&all, review);
        let made = made.expect("free").expect("four notes");
        let count = if review.is_some() { 5 } else { 0 };
        assert_eq!(made.inserted.len(), count);
        let accepted = made.doc.resolve_all_revisions(true);
        let now = accepted.all_note_reference_anchors();
        assert_eq!(now, made.now.values().copied().collect());
        assert!(now.iter().all(|note| note.kind == END), "{review:?}");
        let rejected = made.doc.resolve_all_revisions(false);
        if review.is_some() {
            assert_eq!(rejected.all_note_reference_anchors(), all);
        }
    }
}

/// A rejected conversion leaves nothing of the endnote it had made: the next
/// one takes that number, and what it names is in its own part.
#[test]
fn a_rejected_note_leaves_its_number_to_the_next() {
    let doc = three();
    let made = doc.try_convert_notes(&[note(FOOT, 1)].into_iter().collect(), Some(NOW));
    let made = made.expect("free").expect("a note");
    let is = made.now[&note(FOOT, 1)];
    assert_eq!(made.doc.note_rows(is), FOOT, "it was read there");
    let rejected = made.doc.resolve_all_revisions(false);
    assert!(rejected.notes_dirty.moved.is_empty());
    let (next, id) = rejected.insert_note_at(at(0, 0), END);
    assert_eq!(note(END, id), is, "the same number");
    assert_eq!(next.note_rows(is), END);
}

/// A mark its author chose is text behind the reference, in the look of one.
#[test]
fn the_author_s_own_mark_goes_along() {
    let mut doc = with(DocumentTree::from_text("word more"), at(0, 4), FOOT, "n");
    let mut p = typed(para(&doc, 0), 7, "*");
    let look = p.style_at(4);
    p = p.set_style(7, 8, look.clone());
    p.inline_objects[0].kind = note(FOOT, 1).mark(true);
    doc.blocks = vec![Block::Paragraph(p)].into();
    let d = convert(&doc, &[note(FOOT, 1)]).doc;
    let p = para(&d, 0);
    assert_eq!(p.inline_objects[0].kind, note(END, 1).mark(true));
    let name = |at| p.style_at(at).char_style;
    assert_eq!(name(7).as_deref(), Some("EndnoteReference"));
    assert_eq!((name(8), p.text.as_str()), (None, "word\u{FFFC}* more"));
}

/// A Word in another language calls the styles by other ids; text in a style of
/// its own keeps it.
#[test]
fn the_document_s_own_styles_change_and_no_other() {
    let mut doc = DocumentTree::from_text("word");
    for (id, name) in [("a7", "footnote reference"), ("a8", "endnote reference")] {
        let style = CharacterStyle {
            id: id.into(),
            name: name.into(),
            ..CharacterStyle::default()
        };
        doc.char_styles.insert(id.into(), style);
    }
    for (id, name) in [("a5", "footnote text"), ("a6", "endnote text")] {
        let style = ParagraphStyle {
            id: id.into(),
            name: name.into(),
            ..ParagraphStyle::default()
        };
        doc.styles.insert(id.into(), style);
    }
    let mut doc = with(doc, at(0, 4), FOOT, "said");
    let mut own = doc.note_story(note(FOOT, 1)).expect("it").body.clone();
    own.push(Block::Paragraph(Paragraph {
        text: "quoted".into(),
        style_id: Some("Quote".into()),
        ..Default::default()
    }));
    doc.set_note_story(FOOT, 1, own);
    let known = (doc.styles.len(), doc.char_styles.len());
    let made = convert(&doc, &[note(FOOT, 1)]);
    let d = made.doc;
    let mark = para(&d, 0).style_at(4).char_style;
    assert_eq!(mark.as_deref(), Some("a8"));
    let story = d.note_story(note(END, 1)).expect("it");
    let names: Vec<_> = story.body.iter().map(|b| b.as_paragraph()).collect();
    let names: Vec<_> = names.iter().map(|p| p.unwrap().style_id.clone()).collect();
    assert_eq!(names, [Some("a6".to_owned()), Some("Quote".to_owned())]);
    assert_eq!((d.styles.len(), d.char_styles.len()), known);
}

/// The styles of the kind that is not needed are not added.
#[test]
fn only_the_styles_that_are_needed_come() {
    let doc = with(DocumentTree::from_text("a"), at(0, 1), FOOT, "n");
    assert!(!doc.styles.contains_key("EndnoteText"));
    let mut bare = doc.clone();
    bare.styles.remove("FootnoteText");
    bare.char_styles.remove("FootnoteReference");
    let d = convert(&bare, &[note(FOOT, 1)]).doc;
    assert!(d.styles.contains_key("EndnoteText") && !d.styles.contains_key("FootnoteText"));
    let raised = d.char_styles["EndnoteReference"].run.vert_align;
    assert_eq!(raised, Some(VertAlign::Superscript));
    assert!(!d.char_styles.contains_key("FootnoteReference") && d.styles_dirty);
}

/// Review mode: accepting is the conversion, rejecting the note from before,
/// the comments and everything else beside it included.
#[test]
fn review_mode_strikes_the_old_mark_and_inserts_the_new_one() {
    let doc = three();
    let asked: HashSet<NoteAnchor> = [note(FOOT, 1), note(END, 1)].into();
    let made = doc.try_convert_notes(&asked, Some(NOW));
    let made = made.expect("free").expect("two notes");
    let d = &made.doc;
    assert_eq!(para(d, 0).text, "one\u{FFFC}\u{FFFC}");
    let kinds: Vec<_> = para(d, 0).revisions.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&RevisionKind::Delete) && kinds.contains(&RevisionKind::Insert));
    assert_eq!(made.inserted.len(), 2);
    assert!(made.inserted.contains(&(StoryRef::body(), at(0, 6))));
    /* Both notes are there as long as nothing is decided. */
    assert!(d.note_story(note(FOOT, 1)).is_some());
    assert!(d.note_story(note(END, 2)).is_some());

    let plain = convert(&doc, &[note(FOOT, 1), note(END, 1)]).doc;
    let accepted = d.resolve_all_revisions(true);
    assert_eq!(shown(&accepted), shown(&plain));
    for block in 0..3 {
        let (got, want) = (para(&accepted, block), para(&plain, block));
        assert_eq!((&got.text, &got.spans), (&want.text, &want.spans));
    }
    let rejected = d.resolve_all_revisions(false);
    assert_eq!(shown(&rejected), shown(&doc));
    for block in 0..3 {
        let (got, want) = (para(&rejected, block), para(&doc, block));
        assert_eq!((&got.text, &got.spans), (&want.text, &want.spans));
        assert_eq!(got.inline_objects, want.inline_objects);
    }

    /* A second time: the struck one is no reference to convert, the reviewer's
    own is changed where it is. */
    let struck = d.try_convert_notes(&[note(FOOT, 1)].into(), Some(NOW));
    assert!(matches!(struck, Ok(None)));
    let again = d.try_convert_notes(&[note(END, 2)].into(), Some(NOW));
    let again = again.expect("free").expect("the new one");
    assert!(again.inserted.is_empty());
    let p = para(&again.doc, 0);
    assert_eq!(p.text, para(d, 0).text);
    assert_eq!(p.revisions, para(d, 0).revisions);
    let kinds = p.inline_objects.iter();
    let kinds: Vec<_> = kinds
        .map(|o| o.kind.note_reference().unwrap().kind)
        .collect();
    assert_eq!(kinds, [FOOT, FOOT]);
    /* Somebody else's is a proposal of theirs: struck and put in anew. */
    let other = ReviewStamp {
        author: "Another",
        ..NOW
    };
    let theirs = d.try_convert_notes(&[note(END, 2)].into(), Some(other));
    assert_eq!(theirs.expect("free").expect("it").inserted.len(), 1);
}

/// The text behind a mark that review mode puts in keeps its comments.
#[test]
fn what_is_anchored_behind_a_mark_moves_with_it() {
    let doc = with(DocumentTree::from_text("one two"), at(0, 3), FOOT, "n");
    let said = ["why", "Author", NOW.date].map(str::to_owned);
    let [why, author, date] = said;
    let (doc, id) = doc.insert_comment(at(0, 7), at(0, 10), why, author, date);
    let words = |d: &DocumentTree| {
        let r = d.comment_ranges.iter().find(|r| r.id == id).expect("it");
        let p = para(d, 0);
        p.text[r.start.offset as usize..r.end.offset as usize].to_owned()
    };
    assert_eq!(words(&doc), "two");
    let made = doc.try_convert_notes(&[note(FOOT, 1)].into(), Some(NOW));
    let d = made.expect("free").expect("it").doc;
    assert_eq!(words(&d), "two");
    assert_eq!(words(&d.resolve_all_revisions(true)), "two");
    assert_eq!(words(&d.resolve_all_revisions(false)), "two");
}

/// A mark in locked content stays, and its note with it; the others go.
#[test]
fn a_locked_mark_keeps_its_note() {
    let mut doc = three();
    let mut p = para(&doc, 0).clone();
    let close = b"</w:sdtContent></w:sdt>".to_vec();
    let open = r#"<w:sdt><w:sdtPr><w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent>"#;
    let marker = |at, role, xml: Vec<u8>| SourceMarker {
        at,
        xml,
        role,
        ..SourceMarker::default()
    };
    let end = p.text.len() as u32;
    let begins = MarkerRole::Open {
        id: 90,
        close_xml: close.clone(),
    };
    let markers = vec![
        marker(0, begins, open.as_bytes().to_vec()),
        marker(end, MarkerRole::Close { id: 90 }, close),
    ];
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: end,
        markers,
        ..SourceMarkup::default()
    }));
    *doc.blocks.get_mut(0).expect("the first") = Block::Paragraph(p);
    let one = doc.try_convert_notes(&[note(FOOT, 1)].into(), None);
    assert!(matches!(one, Err(1)));
    let made = convert(&doc, &[note(FOOT, 1), note(FOOT, 2)]);
    assert_eq!(made.locked, 1);
    let kinds: Vec<_> = shown(&made.doc)
        .into_iter()
        .map(|(kind, ..)| kind)
        .collect();
    assert_eq!(kinds, [FOOT, END, END]);
}

/// Text whose runs somebody else marked, or nobody did, is not marked anew
/// because its note is of the other kind now (issue #1210).
#[test]
fn right_to_left_text_keeps_the_marks_it_has() {
    let doc = three();
    let words = "\u{062D}\u{0627}\u{0634}\u{064A}\u{0629} 12 abc";
    let mut p = typed(body(&doc, note(FOOT, 1)), 4, words);
    p.props.direction = Some(crate::TextDirection::Rtl);
    p.direct_overrides.direction = p.props.direction;
    let mut before = doc.clone();
    before.set_note_story(FOOT, 1, vec![Block::Paragraph(p)]);
    let marks = |d: &DocumentTree, of| -> Vec<bool> {
        let spans = body(d, of).spans.iter();
        spans.filter_map(|s| s.style.rtl).collect()
    };
    assert!(marks(&before, note(FOOT, 1)).is_empty(), "nobody did");

    let done = convert(&before, &[note(FOOT, 1)]);
    let now = done.now[&note(FOOT, 1)];
    let marked = done.doc.with_run_marks(&before, None);
    assert!(marks(&marked, now).is_empty());
    /* As new text they would get them. */
    let fresh = convert(&before, &[note(FOOT, 1)]);
    let fresh = fresh.doc.with_run_marks(&doc, None);
    assert!(marks(&fresh, now).contains(&true));
}

/// A cross-reference to the note is one to whichever of the two marks is left.
#[test]
fn a_cross_reference_follows_the_mark() {
    let number = crate::ReferenceContent::NoteNumber;
    let (doc, name) = three()
        .with_reference_mark(&at(0, 3), number)
        .expect("a note");
    let repeats = |d: &DocumentTree| {
        let (_, over) = d.bookmark(&name).expect("the bookmark");
        let (start, end) = (over.start.offset, over.end.offset);
        let objects = para(d, 0).inline_objects.iter();
        let objects = objects.filter(|o| start <= o.at && o.at < end);
        let kinds = objects.filter_map(|o| Some(o.kind.note_reference()?.kind));
        (end - start, kinds.collect::<Vec<_>>())
    };
    assert_eq!(repeats(&doc), (3, vec![FOOT]));
    let notes = [note(FOOT, 1)].into();
    let at_once = doc.try_convert_notes(&notes, None);
    let at_once = at_once.expect("free").expect("it").doc;
    assert_eq!(repeats(&at_once), (3, vec![END]));
    let recorded = doc.try_convert_notes(&notes, Some(NOW));
    let recorded = recorded.expect("free").expect("it").doc;
    assert_eq!(repeats(&recorded), (6, vec![FOOT, END]));
    let accepted = recorded.resolve_all_revisions(true);
    assert_eq!(repeats(&accepted), (3, vec![END]));
    let rejected = recorded.resolve_all_revisions(false);
    assert_eq!(repeats(&rejected), (3, vec![FOOT]));
}
