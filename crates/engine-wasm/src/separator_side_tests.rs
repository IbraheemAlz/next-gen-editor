//! Issue #1263 — a separator of the file that its settings do not name is not
//! shown.

use super::shared_page_tests::at_scale_1;
use super::*;
use format_docx::test_fixtures::{note_reference, note_separators, note_xml, unnamed_notes_docx};

/// Arial 10: a line, in points.
const LINE: f32 = 11.5;
/// 400 x 250 pt, margins of 30 pt.
const SECT: &str = "<w:sectPr><w:pgSz w:w=\"8000\" w:h=\"5000\"/><w:pgMar w:top=\"600\" \
    w:right=\"600\" w:bottom=\"600\" w:left=\"600\" w:header=\"250\" w:footer=\"250\" \
    w:gutter=\"0\"/></w:sectPr>";
const LEFT: f32 = 30.0;
const RIGHT: f32 = 370.0;
const RULE: f32 = 144.0;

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

#[track_caller]
fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.02, "{what}: {got}, not {want}");
}

const KINDS: [engine::NoteKind; 2] = [engine::NoteKind::Footnote, engine::NoteKind::Endnote];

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
