//! Issue #1269 — in an Arabic document the line above the notes stands at the
//! right, where the notes begin; issue #1263 — a separator of the file that
//! its settings do not name is not shown.

use super::shared_page_tests::{apply, at_scale_1};
use super::*;
use format_docx::test_fixtures::{
    note_reference, note_separators, note_xml, notes_docx, unnamed_notes_docx,
};

/// Arial 10: a line, in points.
const LINE: f32 = 11.5;
/// 400 x 250 pt, margins of 30 pt.
const SECT: &str = "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"5000\"/><w:pgMar w:top=\"600\" \
    w:right=\"600\" w:bottom=\"600\" w:left=\"600\" w:header=\"250\" w:footer=\"250\" \
    w:gutter=\"0\"/></w:sectPr>";
const LEFT: f32 = 30.0;
const RIGHT: f32 = 370.0;
const RULE: f32 = 144.0;

const ARABIC: &str = "هذه جملة لها حاشية";
const ENGLISH: &str = "A sentence with a note";

fn pages(doc: &DocumentTree) -> Vec<PageBox> {
    let e = at_scale_1(doc.clone());
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    pages
}

fn band(page: &PageBox, kind: engine::NoteKind) -> &layout::NoteBand {
    match kind {
        engine::NoteKind::Footnote => &page.footnotes,
        engine::NoteKind::Endnote => &page.endnotes,
    }
}

/// The line over the notes of `kind` on the first page, `(left, width)`.
fn line(doc: &DocumentTree, kind: engine::NoteKind) -> (f32, f32) {
    let pages = pages(doc);
    let (x, _, width, _) = band(&pages[0], kind)
        .separator_rule(&pages[0])
        .expect("a line");
    (x, width)
}

#[track_caller]
fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.02, "{what}: {got}, not {want}");
}

const KINDS: [engine::NoteKind; 2] = [engine::NoteKind::Footnote, engine::NoteKind::Endnote];

fn type_text(e: &mut Engine, text: &str) {
    let text = text.to_string();
    apply(e, Command::InsertText { at: None, text });
}

fn put_note(e: &mut Engine, kind: engine::NoteKind, text: &str) {
    apply(
        e,
        match kind {
            engine::NoteKind::Footnote => Command::InsertFootnote { at: None },
            engine::NoteKind::Endnote => Command::InsertEndnote { at: None },
        },
    );
    type_text(e, text);
    apply(e, Command::ExitHeaderFooter);
}

/// An empty document with these margins, `text` typed into it.
fn typed(text: &str) -> (format_docx::DocxArchive, Engine) {
    let docx = notes_docx(&format!("<w:p/>{SECT}"), "", "", "", "");
    let archive = format_docx::read_docx(&docx).expect("read");
    let mut e = at_scale_1(archive.document.clone());
    let at = BridgeLogicalPos {
        path: BridgeBlockPath::top(0),
        offset: 0,
    };
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret: at });
    type_text(&mut e, text);
    (archive, e)
}

/// The steps of the issue, for footnotes and for endnotes, and the file.
#[test]
fn the_first_note_of_an_arabic_page_has_its_line_on_the_right() {
    for kind in KINDS {
        for (first, second, left) in [(ARABIC, ENGLISH, RIGHT - RULE), (ENGLISH, ARABIC, LEFT)] {
            let (archive, mut e) = typed(first);
            put_note(&mut e, kind, first);
            let (x, width) = line(e.undo.current(), kind);
            near(width, RULE, first);
            near(x, left, first);

            /* The next note does not move it. */
            apply(&mut e, Command::SplitParagraph { at: None });
            type_text(&mut e, second);
            put_note(&mut e, kind, second);
            near(line(e.undo.current(), kind).0, left, second);

            let saved = format_docx::write_docx(&archive, e.undo.current()).expect("write");
            let again = format_docx::read_docx(&saved).expect("read").document;
            near(line(&again, kind).0, left, "reopened");
            let there = pages(e.undo.current());
            let (one, other) = (band(&there[0], kind), &pages(&again)[0]);
            assert_eq!(one.separator, band(other, kind).separator);
            near(
                one.y,
                band(other, kind).y,
                "the notes stand where they stood",
            );
        }
    }
}

/// The side goes and comes with the note, in one step.
#[test]
fn the_side_is_undone_with_the_note() {
    let kind = engine::NoteKind::Footnote;
    let (_, mut e) = typed(ARABIC);
    let steps = e.undo.revision();
    apply(&mut e, Command::InsertFootnote { at: None });
    assert_ne!(e.undo.revision(), steps);
    let turned = |e: &Engine| e.undo.current().settings.separators(kind).on_the_right;
    assert!(turned(&e));
    apply(&mut e, Command::Undo);
    assert!(!turned(&e));
    apply(&mut e, Command::Redo);
    assert!(turned(&e));
}

/// A pasted note is a first note like any other.
#[test]
fn a_pasted_first_note_decides_as_well() {
    let kind = engine::NoteKind::Footnote;
    let (_, mut from) = typed(ARABIC);
    put_note(&mut from, kind, ARABIC);
    apply(&mut from, Command::SelectAll);
    let include_docx = Some(true);
    let copied = apply(&mut from, Command::GetSelectionAsClipboard { include_docx });
    let Event::ClipboardPayload { html, .. } = copied else {
        panic!("{copied:?}");
    };
    let (_, mut to) = typed("x");
    apply(&mut to, Command::SelectAll);
    apply(
        &mut to,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let doc = to.undo.current();
    assert_eq!(doc.note_references().len(), 1);
    near(line(doc, kind).0, RIGHT - RULE, "pasted");
}

/// One note under centred separators of 20 pt more: the settings name none of
/// them, both, or one.
#[test]
fn a_separator_without_a_name_is_words_own() {
    for kind in KINDS {
        let part = match kind {
            engine::NoteKind::Footnote => "footnote",
            engine::NoteKind::Endnote => "endnote",
        };
        let body = format!(
            "<w:p><w:r><w:t>text</w:t></w:r>{}</w:p>{SECT}",
            note_reference(part, 1)
        );
        let notes = note_separators(
            part,
            "<w:spacing w:before=\"400\"/><w:jc w:val=\"center\"/>",
        ) + &note_xml(part, 1, "", &"word ".repeat(900));
        let named = |ids: &[i32]| {
            let ids: String = ids
                .iter()
                .map(|id| format!("<w:{part} w:id=\"{id}\"/>"))
                .collect();
            format!("<w:{part}Pr>{ids}</w:{part}Pr>")
        };
        let centred = LEFT + (RIGHT - LEFT - RULE) / 2.0;
        for (ids, first, second) in [
            (&[][..], (LEFT, LINE), LINE),
            (&[-1, 0][..], (centred, LINE + 20.0), LINE + 20.0),
            (&[-1][..], (centred, LINE + 20.0), LINE),
            (&[0][..], (LEFT, LINE), LINE + 20.0),
        ] {
            let (footnotes, endnotes) = match kind {
                engine::NoteKind::Footnote => (&notes[..], ""),
                engine::NoteKind::Endnote => ("", &notes[..]),
            };
            let docx = unnamed_notes_docx(&body, footnotes, endnotes, "", &named(ids));
            let doc = format_docx::read_docx(&docx).expect("read").document;
            let pages = pages(&doc);
            let what = format!("{part} {ids:?}");
            let on = |page: usize| band(&pages[page], kind);
            let (x, ..) = on(0).separator_rule(&pages[0]).expect("a line");
            near(x, first.0, &what);
            near(on(0).separator.height, first.1, &what);
            assert!(on(1).continuation, "{what}");
            near(on(1).separator.height, second, &what);
        }
    }
}
