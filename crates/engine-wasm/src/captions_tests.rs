//! Issue #866 — Insert Caption through the real dispatcher.

use super::super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::Command;
use engine::DocumentTree;

fn insert(label: &str, text: &str, above: bool) -> Command {
    Command::InsertCaption {
        label: label.into(),
        text: text.into(),
        number: CaptionNumber::Arabic,
        above,
        without_label: false,
        picture: None,
        chapter: None,
    }
}

fn texts(e: &Engine) -> Vec<String> {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(e.undo.current().blocks.iter(), &mut |_, p| {
        out.push(p.text.clone());
    });
    out
}

fn caret_at(e: &mut Engine, path: BridgeBlockPath, offset: u32) {
    let at = BridgeLogicalPos { path, offset };
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
}

fn context(e: &mut Engine) -> (CaptionSubject, bool, Vec<(String, String)>) {
    let ask = Command::GetCaptionContext {
        picture: None,
        chapter: None,
    };
    let evt = apply(e, ask);
    let Event::CaptionContext {
        subject,
        rtl,
        labels,
        chapter: None,
    } = evt
    else {
        panic!("{evt:?}")
    };
    let labels = labels
        .into_iter()
        .map(|l| (l.label, format!("{}, {}", l.above.join(" "), l.below[0])))
        .collect();
    (subject, rtl, labels)
}

#[test]
fn a_caption_is_one_undo_step_with_the_renumbering_of_the_others() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    caret_at(&mut e, BridgeBlockPath::top(1), 1);
    apply(&mut e, insert("Figure", "second", false));
    caret_at(&mut e, BridgeBlockPath::top(0), 0);
    assert_eq!(
        context(&mut e),
        (
            CaptionSubject::Text,
            false,
            vec![("Figure".into(), "1 a A i I أ أ, 1".into())]
        )
    );
    let steps = e.undo.depth();
    apply(&mut e, insert("Figure", "first", false));
    assert_eq!(texts(&e), ["a", "Figure 1 first", "b", "Figure 2 second"]);
    let caret = e.selection.as_ref().map(|s| s.caret.clone());
    assert_eq!(
        caret,
        Some(BridgeLogicalPos {
            path: BridgeBlockPath::top(1),
            offset: 14
        })
    );
    assert_eq!(e.undo.depth(), steps + 1);
    assert_eq!(context(&mut e).2[0].1, "1 a A i I أ أ, 2");
    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e), ["a", "b", "Figure 1 second"]);
}

#[test]
fn a_table_is_captioned_from_inside_and_an_arabic_label_reads_right_to_left() {
    let mut e = engine_with(
        DocumentTree::from_paragraphs(["a".into(), "b".into()]).insert_table(
            EngineBlockPath::top(1),
            1,
            1,
        ),
    );
    let cell = BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row: 0, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    };
    caret_at(&mut e, cell, 0);
    assert_eq!(context(&mut e).0, CaptionSubject::Table);
    apply(&mut e, insert("جدول", "المجموع", true));
    assert_eq!(texts(&e), ["a", "جدول 1 المجموع", "", "b"]);
    assert_eq!(
        e.paragraph_direction_at(&BridgeBlockPath::top(1)),
        ShapingDirection::Rtl
    );
    caret_at(&mut e, BridgeBlockPath::top(1), 0);
    assert!(context(&mut e).1, "the Arabic labels fit there");
}

#[test]
fn review_mode_records_a_caption() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_at(&mut e, BridgeBlockPath::top(0), 1);
    apply(&mut e, insert("Figure", "", false));
    assert_eq!(texts(&e), ["a", "Figure 1", "b"]);
    assert!(e.undo.current().has_revisions());
    let back = e.undo.current().resolve_all_revisions(false);
    assert_eq!(back.blocks.len(), 2, "rejected, it is gone");
}

#[test]
fn what_cannot_be_captioned_is_refused_and_changes_nothing() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into()]));
    caret_at(&mut e, BridgeBlockPath::top(0), 0);
    let refused = |e: &mut Engine, cmd| match apply(e, cmd) {
        Event::Error { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refused(&mut e, insert(" ", "x", false)),
        Some(ErrorKind::InvalidArgument)
    );
    let nowhere = Some(BridgeLogicalPos {
        path: BridgeBlockPath::top(0),
        offset: 0,
    });
    assert_eq!(
        refused(
            &mut e,
            Command::GetCaptionContext {
                picture: nowhere,
                chapter: None
            }
        ),
        Some(ErrorKind::OutOfRange)
    );
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let steps = e.undo.depth();
    let kind = refused(&mut e, insert("Figure", "x", false));
    assert_eq!(kind, Some(ErrorKind::InStory));
    assert_eq!(texts(&e), ["a"]);
    assert_eq!(e.undo.depth(), steps);
}

#[test]
fn a_field_update_numbers_the_captions_again() {
    let mut e = engine_with(DocumentTree::from_paragraphs(["a".into(), "b".into()]));
    for block in [1, 0] {
        caret_at(&mut e, BridgeBlockPath::top(block), 1);
        apply(&mut e, insert("Figure", "x", false));
    }
    assert_eq!(texts(&e), ["a", "Figure 1 x", "b", "Figure 2 x"]);
    apply(
        &mut e,
        Command::DeleteRange {
            range: BridgeLogicalRange {
                start: BridgeLogicalPos {
                    path: BridgeBlockPath::top(0),
                    offset: 1,
                },
                end: BridgeLogicalPos {
                    path: BridgeBlockPath::top(1),
                    offset: 10,
                },
            },
        },
    );
    assert_eq!(texts(&e), ["a", "b", "Figure 2 x"]);
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(texts(&e), ["a", "b", "Figure 1 x"]);
    assert_eq!(e.undo.depth(), steps + 1);
    apply(&mut e, Command::UpdateFields);
    assert_eq!(e.undo.depth(), steps + 1, "current fields are no edit");
}

fn figures(label: &str) -> Command {
    Command::InsertTableOfFigures {
        label: label.into(),
        with_number: true,
    }
}

fn cell(row: u32) -> BridgeBlockPath {
    BridgeBlockPath {
        steps: vec![
            BridgePathStep::Block { idx: 1 },
            BridgePathStep::Cell { row, col: 0 },
            BridgePathStep::Block { idx: 0 },
        ],
    }
}

/// `top`, a table over two pages (its second row starts the second page),
/// captioned in both rows.
fn captioned_table() -> Engine {
    let mut e = engine_with(
        DocumentTree::from_paragraphs(["top".into(), "end".into()]).insert_table(
            EngineBlockPath::top(1),
            2,
            1,
        ),
    );
    for row in [0, 1] {
        caret_at(&mut e, cell(row), 0);
        let tall = "tall\n".repeat(if row == 0 { 25 } else { 20 });
        apply(&mut e, Command::PastePlain { text: tall });
        let caret = e.selection.as_ref().expect("a caret").caret.path.clone();
        let at = BridgeLogicalPos {
            path: caret,
            offset: 0,
        };
        let doc = e.undo.current();
        let caption = Caption {
            label: "Figure".into(),
            text: format!("row {row}"),
            format: PageNumFormat::Decimal,
            above: false,
            without_label: false,
            chapter: None,
        };
        let (doc, _) = doc
            .insert_caption(&to_engine_pos(at).path, &caption, false, None)
            .expect("in the cell");
        e.undo.push(doc);
    }
    e
}

#[test]
fn a_table_of_figures_prints_the_page_of_the_row_its_caption_is_in() {
    let mut e = captioned_table();
    caret_at(&mut e, BridgeBlockPath::top(0), 3);
    let steps = e.undo.depth();
    apply(&mut e, figures("Figure"));
    let shown = texts(&e);
    assert_eq!(shown[1..3], ["Figure 1 row 0\t1", "Figure 2 row 1\t2"]);
    assert_eq!(e.undo.depth(), steps + 1);
    let caret = e.selection.as_ref().expect("a caret").caret.path.clone();
    let mut behind = cell(0);
    behind.steps[0] = BridgePathStep::Block { idx: 3 };
    assert_eq!(caret, behind, "what follows it: the table");

    /* A caption renamed and one more: the field update brings both in. */
    caret_at(&mut e, BridgeBlockPath::top(0), 3);
    apply(&mut e, insert("Figure", "first", false));
    apply(&mut e, Command::UpdateFields);
    let shown = texts(&e);
    assert_eq!(
        shown[2..5],
        [
            "Figure 1 first\t1",
            "Figure 2 row 0\t1",
            "Figure 3 row 1\t2"
        ]
    );
}

#[test]
fn a_table_of_figures_is_recorded_in_review_mode_and_goes_into_a_cell() {
    let mut e = captioned_table();
    let before = texts(&e);
    /* Issue #1147 — it stands where the caret is, in a cell too. */
    caret_at(&mut e, cell(0), 0);
    let steps = e.undo.depth();
    let answer = apply(&mut e, figures("Figure"));
    assert!(!matches!(answer, Event::Error { .. }), "{answer:?}");
    assert_eq!(e.undo.current().toc_regions().len(), 1);
    assert_eq!(e.undo.depth(), steps + 1);
    apply(&mut e, Command::Undo);
    assert_eq!(texts(&e), before);

    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    caret_at(&mut e, BridgeBlockPath::top(0), 1);
    apply(&mut e, figures("Figure"));
    assert!(texts(&e).len() > before.len());
    let back = e.undo.current().resolve_all_revisions(false);
    e.undo.push(back);
    assert_eq!(texts(&e), before);
}

/// Issue #1035 — "Figure 2-1": counted in the chapter it stands in, saved as
/// Word writes it, and brought up to date by F9.
#[test]
fn a_caption_counts_in_its_chapter() {
    let paragraphs = ["One", "Two", "text"].map(String::from);
    let mut e = engine_with(DocumentTree::from_paragraphs(paragraphs));
    let in_chapter = |level, separator| {
        let mut cmd = insert("Figure", "", false);
        let Command::InsertCaption { chapter, .. } = &mut cmd else {
            unreachable!()
        };
        *chapter = Some(bridge::CaptionChapter { level, separator });
        cmd
    };
    let numbers = |e: &mut Engine, level: u8| {
        let ask = Command::GetCaptionContext {
            picture: None,
            chapter: Some(level),
        };
        match apply(e, ask) {
            Event::CaptionContext { chapter, .. } => chapter.map(|c| (c.above, c.below)),
            other => panic!("{other:?}"),
        }
    };
    caret_at(&mut e, BridgeBlockPath::top(2), 0);
    assert_eq!(numbers(&mut e, 1), None);
    let steps = e.undo.depth();
    for level in [1, 0, 10, 255] {
        let refused = apply(&mut e, in_chapter(level, bridge::ChapterSeparator::Hyphen));
        let Event::Error { kind, .. } = refused else {
            panic!("a chapter of level {level}: {refused:?}")
        };
        assert_eq!(kind, Some(ErrorKind::UnsupportedHere));
    }
    assert_eq!(e.undo.depth(), steps);

    let at = |block, offset| BridgeLogicalPos {
        path: BridgeBlockPath::top(block),
        offset,
    };
    let headings = BridgeLogicalRange {
        start: at(0, 0),
        end: at(1, 3),
    };
    let style = Command::ApplyStyle {
        range: Some(headings.clone()),
        style_id: Some("Heading1".into()),
    };
    assert!(!matches!(apply(&mut e, style), Event::Error { .. }));
    caret_at(&mut e, BridgeBlockPath::top(2), 0);
    let unnumbered = ("0".to_owned(), "0".to_owned());
    assert_eq!(numbers(&mut e, 1), Some(unnumbered), "headings alone");
    let list = Command::ToggleList {
        range: Some(headings),
        kind: bridge::ListKind::Number,
    };
    assert!(!matches!(apply(&mut e, list), Event::Error { .. }));
    caret_at(&mut e, BridgeBlockPath::top(2), 0);
    assert_eq!(numbers(&mut e, 1), Some(("2".into(), "2".into())));

    use bridge::ChapterSeparator::{EnDash, Hyphen};
    for (block, separator) in [(2, Hyphen), (2, Hyphen), (0, EnDash)] {
        caret_at(&mut e, BridgeBlockPath::top(block), 0);
        let steps = e.undo.depth();
        let evt = apply(&mut e, in_chapter(1, separator));
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        assert_eq!(e.undo.depth(), steps + 1);
    }
    let all = [
        "One",
        "Figure 1–1 ",
        "Two",
        "text",
        "Figure 2-1 ",
        "Figure 2-2 ",
    ];
    let trimmed = |e: &Engine| -> Vec<String> {
        let texts = texts(e).into_iter();
        texts.map(|t| t.trim_end().to_owned()).collect()
    };
    let all = all.map(str::trim_end);
    assert_eq!(trimmed(&e), all);

    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("not saved")
    };
    let read = format_docx::read_docx(&bytes).expect("a document");
    let mut e = engine_with(read.document);
    assert_eq!(trimmed(&e), all);
    let steps = e.undo.depth();
    apply(&mut e, Command::UpdateFields);
    assert_eq!(trimmed(&e), all);
    assert_eq!(e.undo.depth(), steps, "nothing to bring up to date");
    /* The first heading is none any more: its figure has no chapter in front
    of it, the others are in the first one. */
    let first = || {
        Some(BridgeLogicalRange {
            start: at(0, 0),
            end: at(0, 1),
        })
    };
    let plain = Command::ApplyStyle {
        range: first(),
        style_id: Some("Normal".into()),
    };
    apply(&mut e, plain);
    let off = Command::ToggleList {
        range: first(),
        kind: bridge::ListKind::Off,
    };
    apply(&mut e, off);
    apply(&mut e, Command::UpdateFields);
    assert_eq!(trimmed(&e)[4..], ["Figure 1-1", "Figure 1-2"]);
}
