//! Issue #1115 — the marks of notes are in Word's character styles, whatever
//! brings them into the document.

use crate::html::{HtmlTarget, from_html_blocks_into};
use crate::{
    Block, BlockPath, CharacterStyle, DocumentTree, LogicalPos, NoteAnchor, NoteKind, Paragraph,
    SpanStyle, VertAlign,
};

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

fn at(offset: u32) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(0),
        offset,
    }
}

fn first(blocks: &[Block]) -> &Paragraph {
    blocks[0].as_paragraph().expect("a paragraph")
}

fn text(d: &DocumentTree) -> &Paragraph {
    d.paragraph_at_path(&BlockPath::top(0)).expect("the text")
}

fn note(d: &DocumentTree, kind: NoteKind, id: u32) -> &Paragraph {
    first(&d.note_story(NoteAnchor { kind, id }).expect("a note").body)
}

fn named(style: &str) -> SpanStyle {
    SpanStyle::char_style_patch(Some(style))
}

/// Over the formatting it stands in, but for a raised or lowered one: the
/// style alone says how high it stands.
#[test]
fn an_inserted_mark_is_text_in_word_s_style() {
    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    let lowered = SpanStyle {
        vert_align: Some(VertAlign::Subscript),
        ..bold.clone()
    };
    for kind in KINDS {
        let mut d = DocumentTree::from_text("H2O is water");
        let p = text(&d).apply_style(0, 1, bold.clone());
        d.blocks = vec![Block::Paragraph(p.apply_style(1, 2, lowered.clone()))].into();
        let (d, id) = d.insert_note_at(at(2), kind);
        let mark = SpanStyle {
            bold: Some(true),
            ..named(kind.mark_style())
        };
        assert_eq!(text(&d).style_at(2), mark);
        assert_eq!(
            text(&d).style_at(5),
            SpanStyle::default(),
            "the text behind"
        );
        assert_eq!(text(&d).style_at(1), lowered, "the text in front");
        let own = note(&d, kind, id);
        assert_eq!(own.style_at(0), named(kind.mark_style()));
        assert_eq!(own.style_at(3), SpanStyle::default(), "the note's text");
        let style = &d.char_styles[kind.mark_style()];
        assert_eq!(style.run.vert_align, Some(VertAlign::Superscript));
        assert!(d.styles_dirty, "the file gets the definition");
    }
}

/// A Word in another language calls the style by another id.
#[test]
fn a_mark_takes_the_document_s_own_style() {
    let mut d = DocumentTree::from_text("word");
    let own = CharacterStyle {
        id: "a7".into(),
        name: "footnote reference".into(),
        ..CharacterStyle::default()
    };
    d.char_styles.insert("a7".into(), own);
    let (d, id) = d.insert_note_at(at(4), NoteKind::Footnote);
    assert_eq!(text(&d).style_at(4), named("a7"));
    assert_eq!(note(&d, NoteKind::Footnote, id).style_at(0), named("a7"));
    assert!(!d.char_styles.contains_key("FootnoteReference"));
}

/// Word's markup, whose number is small and raised by a class, and the number
/// of a page that raises it by hand: one mark in the style, in the look of the
/// text around it.
#[test]
fn a_pasted_number_is_a_mark_in_the_style() {
    let word = "<span class=MsoFootnoteReference>\
                <span style='mso-special-character:footnote'>[1]</span></span>";
    let by_hand = "<sup style='mso-special-character:footnote'>1</sup>";
    for number in [word, by_hand] {
        let html = format!(
            "<p>H<sub>2</sub><a style='mso-footnote-id:ftn1' href='#_ftn1'>{number}</a>\
             <b>bold<a style='mso-footnote-id:ftn2' href='#_ftn2'>{number}</a></b> end</p>\
             <div style='mso-element:footnote-list'>\
             <div style='mso-element:footnote' id=ftn1>\
             <p><a style='mso-footnote-id:ftn1' href='#_ftnref1'>{number}</a> one</p></div>\
             <div style='mso-element:footnote' id=ftn2>\
             <p><a style='mso-footnote-id:ftn2' href='#_ftnref2'>{number}</a> two</p></div>\
             </div>"
        );
        let here = DocumentTree::from_text("");
        let mut target = HtmlTarget::new(&here);
        let blocks = from_html_blocks_into(&html, &mut target);
        let adopted = target.finish();
        let p = first(&blocks);
        assert_eq!(p.text, "H2\u{FFFC}bold\u{FFFC} end");
        let mark = named("FootnoteReference");
        assert_eq!(p.style_at(2), mark, "not lowered with the 2");
        let bold = SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        };
        let in_bold = p.style_at(9);
        assert_eq!((in_bold.bold, in_bold.vert_align), (Some(true), None));
        assert_eq!(in_bold.char_style, mark.char_style);
        assert_eq!(p.style_at(5).bold, bold.bold);
        assert_eq!(p.style_at(13), SpanStyle::default());
        assert_eq!(adopted.notes.len(), 2);
        for n in &adopted.notes {
            assert_eq!(first(&n.body).style_at(0), mark);
            assert_eq!(first(&n.body).style_at(5).char_style, None);
        }
    }
}

/// What an older session made says nothing, and it showed it small and raised:
/// it stays so. What a file says is the file's.
#[test]
fn the_marks_of_an_older_session_get_their_style() {
    for kind in KINDS {
        let (new, id) = DocumentTree::from_text("word").insert_note_at(at(4), kind);
        let silent = |d: &DocumentTree, dirty: bool| {
            let mut d = d.clone();
            let plain = |p: &Paragraph| Paragraph {
                spans: Vec::new(),
                dirty,
                ..p.clone()
            };
            let body = plain(note(&d, kind, id));
            d.blocks = vec![Block::Paragraph(plain(text(&d)))].into();
            let story = d.note_stories_mut(kind).get_mut(&(id as i32)).unwrap();
            story.body = vec![Block::Paragraph(body)];
            story.dirty = dirty;
            d.char_styles.remove(kind.mark_style());
            d
        };
        let mut older = silent(&new, true);
        older.complete_note_marks();
        assert_eq!(text(&older).spans, text(&new).spans);
        assert_eq!(note(&older, kind, id).spans, note(&new, kind, id).spans);
        assert_eq!(older.char_styles, new.char_styles);
        assert!(older.styles_dirty);
        /* A mark that says how high it stands. */
        let mut lowered = silent(&new, true);
        let down = SpanStyle {
            vert_align: Some(VertAlign::Baseline),
            ..SpanStyle::default()
        };
        let p = text(&lowered).set_style(4, 7, down.clone());
        lowered.blocks = vec![Block::Paragraph(p)].into();
        lowered.complete_note_marks();
        assert_eq!(text(&lowered).style_at(4), down);
        /* Text as the file has it. */
        let mut read = silent(&new, false);
        read.complete_note_marks();
        assert_eq!(text(&read).spans, []);
        assert_eq!(note(&read, kind, id).spans, []);
        assert!(!read.char_styles.contains_key(kind.mark_style()));
    }
}
