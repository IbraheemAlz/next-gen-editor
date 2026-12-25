//! Issue #1086 — a cut or copied footnote or endnote is a note again where it
//! is pasted: one undo step, in the saved file, recorded in review mode.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, NoteAnchor, NoteKind, Paragraph};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn caret(e: &mut Engine, at: BridgeLogicalPos) {
    select(e, at.clone(), at);
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    ok(e, Command::SetSelection { range, caret });
}

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    ok(e, Command::InsertText { text, at: None });
}

/// "One two three" with a footnote behind "two" and an endnote behind
/// "three", the word "book" in the footnote bold.
fn source() -> Engine {
    let doc = DocumentTree::from_paragraphs(["One two three".into(), "Last".into()]);
    let mut e = engine_with(doc);
    let at = Some(bpos_top(0, 7));
    ok(&mut e, Command::InsertFootnote { at });
    type_text(&mut e, "See the ");
    let bold = Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Bold,
        underline_style: None,
    };
    ok(&mut e, bold);
    type_text(&mut e, "book");
    ok(&mut e, Command::ExitHeaderFooter);
    let at = Some(bpos_top(0, 16));
    ok(&mut e, Command::InsertEndnote { at });
    type_text(&mut e, "The end");
    ok(&mut e, Command::ExitHeaderFooter);
    e
}

struct Copy {
    html: String,
    own_html: Option<String>,
    docx: DocumentTree,
}

fn copied(e: &mut Engine) -> Copy {
    let include_docx = Some(true);
    match ok(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            html,
            own_html,
            docx_fragment,
            ..
        } => Copy {
            html,
            own_html,
            docx: format_docx::read_docx(&docx_fragment)
                .expect("a fragment")
                .document,
        },
        other => panic!("{other:?}"),
    }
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

/// What `doc` says of its notes: the text around each reference in the order
/// of the text, the number it shows and what its note says.
fn notes(doc: &DocumentTree) -> Vec<(String, String, String)> {
    let numbers = doc.note_markers();
    let mut out = Vec::new();
    engine::fields::for_each_paragraph_deep(&doc.blocks, &mut |_, p: &Paragraph| {
        for o in &p.inline_objects {
            let at = match o.kind {
                engine::InlineKind::FootnoteRef { id, .. } => NoteAnchor {
                    kind: NoteKind::Footnote,
                    id,
                },
                engine::InlineKind::EndnoteRef { id, .. } => NoteAnchor {
                    kind: NoteKind::Endnote,
                    id,
                },
                _ => continue,
            };
            let before = p.text[..o.at as usize].rsplit(' ').next().unwrap_or("");
            let story = doc.note_story(at).expect("a note");
            let paras = story.body.iter().filter_map(Block::as_paragraph);
            let says: Vec<_> = paras.map(|p| p.text.as_str()).collect();
            out.push((before.into(), numbers[&at].clone(), says.join("|")));
        }
    });
    out
}

fn note(word: &str, number: &str, says: &str) -> (String, String, String) {
    (word.into(), number.into(), format!("\u{FFFC} {says}"))
}

fn saved(e: &Engine) -> DocumentTree {
    let bytes = format_docx::save_docx(e.undo.current()).expect("a package");
    format_docx::read_docx(&bytes).expect("a document").document
}

#[test]
fn a_cut_note_comes_back_with_its_paste() {
    let mut e = source();
    let before = notes(e.undo.current());
    assert_eq!(
        before,
        [
            note("two", "1", "See the book"),
            note("three", "i", "The end")
        ]
    );
    /* "two¹ " */
    select(&mut e, bpos_top(0, 4), bpos_top(0, 11));
    let copy = copied(&mut e);
    let backspace = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(&mut e, backspace);
    assert_eq!(notes(e.undo.current()), [note("three", "i", "The end")]);
    caret(&mut e, bpos_top(1, 4));
    let depth = e.undo.depth();
    paste(&mut e, &copy.html);
    assert_eq!(e.undo.depth(), depth + 1);
    let want = [
        note("three", "i", "The end"),
        note("Lasttwo", "1", "See the book"),
    ];
    for doc in [e.undo.current(), &saved(&e)] {
        assert_eq!(notes(doc), want);
        let stories = doc.note_stories(NoteKind::Footnote);
        let of = |p: &Paragraph| p.text.find("book").map(|at| p.style_at(at as u32 + 1).bold);
        let texts = stories.values().flat_map(|s| s.body.iter());
        let bold: Vec<_> = texts
            .filter_map(Block::as_paragraph)
            .filter_map(of)
            .collect();
        assert!(bold.contains(&Some(true)), "{bold:?}");
    }
    ok(&mut e, Command::Undo);
    assert_eq!(notes(e.undo.current()), [note("three", "i", "The end")]);
    ok(&mut e, Command::Redo);
    assert_eq!(notes(e.undo.current()), want);
}

/// A copy gets notes of its own: writing in one changes no other.
#[test]
fn every_paste_of_a_copy_has_notes_of_its_own() {
    let mut e = source();
    select(&mut e, bpos_top(0, 0), bpos_top(0, 19));
    let html = copied(&mut e).html;
    let mut other = source();
    for _ in 0..2 {
        caret(&mut other, bpos_top(1, 0));
        paste(&mut other, &html);
    }
    let doc = other.undo.current();
    let numbers = |kind: &str| -> Vec<String> {
        let all = notes(doc)
            .into_iter()
            .filter(|(.., says)| says.contains(kind));
        all.map(|(_, number, _)| number).collect()
    };
    assert_eq!(numbers("book"), ["1", "2", "3"]);
    assert_eq!(numbers("end"), ["i", "ii", "iii"]);
    assert_eq!(
        doc.note_stories(NoteKind::Footnote)
            .keys()
            .filter(|id| **id > 0)
            .count(),
        3
    );
    assert_eq!(notes(&saved(&other)), notes(doc));
}

/// A picture in a note goes along with it, in every flavour and in the file:
/// the notes are a part with relationships of its own.
#[test]
fn a_picture_in_a_note_comes_along() {
    let mut e = source();
    /* Only the signature is looked at. */
    let bytes = b"\x89PNG\r\n\x1a\nmarks".to_vec();
    let at = Some(bpos_top(1, 4));
    ok(&mut e, Command::InsertFootnote { at });
    let picture = Command::InsertImage {
        at: None,
        image: bridge::ImageBlob {
            bytes: bytes.clone(),
            mime: "image/png".into(),
            width: 32,
            height: 32,
        },
        fit: bridge::ImageFit::Original,
        more: Vec::new(),
        pasted: false,
    };
    ok(&mut e, picture);
    ok(&mut e, Command::ExitHeaderFooter);
    /* As a file has it: the picture is one of the part of the notes. */
    let mut e = engine_with(saved(&e));
    select(&mut e, bpos_top(1, 0), bpos_top(1, 7));
    let copy = copied(&mut e);
    let mut other = source();
    paste(&mut other, &copy.html);
    let picture_of = |doc: &DocumentTree| {
        let stories = doc.note_stories(NoteKind::Footnote).values();
        let mut paras = stories.flat_map(|s| s.body.iter().filter_map(Block::as_paragraph));
        let found = paras.find_map(|p| {
            let key = p
                .inline_objects
                .iter()
                .find_map(|o| o.kind.image_media_key());
            key.map(|key| doc.media.get(key).map(|blob| blob.data.to_vec()))
        });
        found.flatten()
    };
    for doc in [&copy.docx, other.undo.current(), &saved(&other)] {
        assert_eq!(picture_of(doc), Some(bytes.clone()));
    }
}

/// The document other programs may take from the clipboard has the notes too.
#[test]
fn the_docx_flavour_has_the_notes() {
    let mut e = source();
    select(&mut e, bpos_top(0, 0), bpos_top(0, 11));
    assert_eq!(
        notes(&copied(&mut e).docx),
        [note("two", "1", "See the book")]
    );
}

#[test]
fn a_table_cell_takes_a_note_and_other_stories_its_number() {
    let mut e = source();
    select(&mut e, bpos_top(0, 0), bpos_top(0, 19));
    let html = copied(&mut e).html;
    let at = bpos_top(1, 0).path;
    let (rows, cols) = (1, 1);
    ok(&mut e, Command::InsertTable { at, rows, cols });
    let mut inside = bpos_top(1, 0);
    inside.path.steps.extend([
        BridgePathStep::Cell { row: 0, col: 0 },
        BridgePathStep::Block { idx: 0 },
    ]);
    caret(&mut e, inside);
    paste(&mut e, &html);
    let in_the_cell = notes(e.undo.current());
    assert_eq!(in_the_cell.len(), 4);
    assert_eq!(
        in_the_cell[2..],
        [
            note("two", "2", "See the book"),
            note("three", "ii", "The end")
        ]
    );
    assert_eq!(notes(&saved(&e)), in_the_cell);

    let header = Command::EnterHeaderFooter {
        page: 0,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    let mine = Command::InsertFootnote {
        at: Some(bpos_top(0, 0)),
    };
    for (enter, more) in [(header, 0), (mine, 1)] {
        let mut e = source();
        ok(&mut e, enter);
        paste(&mut e, &html);
        let doc = e.undo.current();
        let story = e.story_blocks().expect("a story");
        let text = story[0].as_paragraph().expect("text").text.clone();
        assert!(text.ends_with("One two1 threei"), "{text}");
        assert_eq!(doc.note_stories(NoteKind::Footnote).len(), 1 + more);
        assert_eq!(doc.note_stories(NoteKind::Endnote).len(), 1);
    }
}

#[test]
fn a_reviewed_paste_of_notes_is_rejected_and_accepted_whole() {
    let mut e = source();
    select(&mut e, bpos_top(0, 0), bpos_top(0, 19));
    let html = copied(&mut e).html;
    let mut e = source();
    let before = saved(&e);
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret(&mut e, bpos_top(1, 4));
    paste(&mut e, &html);
    let all = notes(e.undo.current());
    assert_eq!(all.len(), 4);
    /* The text of the note is recorded with its reference. */
    let doc = saved(&e);
    let recorded = |doc: &DocumentTree| {
        let stories = doc.note_stories(NoteKind::Footnote);
        let texts = stories.values().flat_map(|s| s.body.iter());
        let paras = texts.filter_map(Block::as_paragraph);
        paras.filter(|p| !p.revisions.is_empty()).count()
    };
    assert_eq!((recorded(&doc), recorded(e.undo.current())), (1, 1));
    ok(&mut e, Command::RejectAllRevisions);
    assert!(!e.undo.current().has_revisions());
    let after = saved(&e);
    assert_eq!(notes(&after), notes(&before));
    let ids = |doc: &DocumentTree| {
        let mut ids: Vec<_> = doc
            .note_stories(NoteKind::Footnote)
            .keys()
            .copied()
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&after), ids(&before));
    ok(&mut e, Command::Undo);
    ok(&mut e, Command::AcceptAllRevisions);
    assert!(!e.undo.current().has_revisions());
    assert_eq!(notes(&saved(&e)), all);
}

/// Hidden text of a note is told to nobody, and is back in the paste of a cut.
#[test]
fn hidden_text_of_a_note_is_for_this_editor_alone() {
    let mut e = source();
    let mut body = e.undo.current().note_stories(NoteKind::Footnote)[&1]
        .body
        .clone();
    if let Some(p) = body[0].as_paragraph_mut() {
        let hide = SpanStyle {
            vanish: Some(true),
            ..SpanStyle::default()
        };
        *p = p.apply_style(4, 8, hide);
    }
    let doc = e
        .undo
        .current()
        .with_updated_note_story(NoteKind::Footnote, 1, body);
    e.undo = UndoStack::new(doc, 100);
    select(&mut e, bpos_top(0, 0), bpos_top(0, 11));
    let copy = copied(&mut e);
    assert!(
        !copy.html.contains("See") && copy.html.contains("the"),
        "{}",
        copy.html
    );
    assert_eq!(notes(&copy.docx)[0].2, "\u{FFFC} the book");
    let own = copy.own_html.expect("something is hidden");
    caret(&mut e, bpos_top(1, 4));
    paste(&mut e, &own);
    assert_eq!(notes(e.undo.current())[2].2, "\u{FFFC} See the book");
}

/// Copied cells take the places of a table's cells (issue #833): their notes
/// come along like any other text's.
#[test]
fn a_copied_cell_brings_its_note_to_the_cell_it_is_pasted_on() {
    use super::review_record_tests::{open, track};
    use super::table_delete_command_tests::{at as cell, source as table};
    let mut from = source();
    /* "two¹" */
    select(&mut from, bpos_top(0, 4), bpos_top(0, 10));
    let html = copied(&mut from).html;
    let mut e = open(&table());
    caret(&mut e, cell(0, 0, 4));
    paste(&mut e, &html);
    let one = [note("r0c0two", "1", "See the book")];
    assert_eq!(notes(e.undo.current()), one);
    select(&mut e, cell(0, 0, 0), cell(0, 1, 0));
    let html = copied(&mut e).html;
    /* In review mode the cell's own text stays, struck out. */
    for (review, word) in [(false, "r0c0two"), (true, "r2c1r0c0two")] {
        let two = [one[0].clone(), note(word, "2", "See the book")];
        track(&mut e, review);
        caret(&mut e, cell(2, 1, 0));
        paste(&mut e, &html);
        assert_eq!(notes(e.undo.current()), two, "review {review}");
        assert_eq!(notes(&saved(&e)), two, "review {review}");
        ok(&mut e, Command::Undo);
        assert_eq!(notes(e.undo.current()), one, "review {review}");
    }
}
