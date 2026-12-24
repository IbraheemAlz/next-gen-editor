//! Issue #1171 — F9, typing and the caret in a document whose list of figures
//! begins in the paragraph the table of contents ends in.

use super::shared_page_tests::{INCH, LETTER, apply, at_scale_1, block_on, sect};
use super::*;
use format_docx::test_fixtures::settings_docx;

fn mark(kind: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>")
}

fn begin(code: &str) -> String {
    let code = format!("<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>");
    [mark("begin"), code, mark("separate")].concat()
}

fn text(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

fn paragraph(style: &str, content: &str) -> String {
    let style = match style {
        "" => String::new(),
        s => format!("<w:pPr><w:pStyle w:val=\"{s}\"/></w:pPr>"),
    };
    format!("<w:p>{style}{content}</w:p>")
}

/// `between` stands between the end of the contents and the begin of the list.
fn thesis(between: &str) -> Vec<u8> {
    let number = [begin("SEQ Figure \\* ARABIC"), text("1"), mark("end")].concat();
    let between = match between {
        "" => String::new(),
        t => text(t),
    };
    let list = [
        mark("end"),
        between,
        begin("TOC \\h \\c \"Figure\""),
        text("Old 7"),
    ]
    .concat();
    let body = [
        paragraph("", &[begin("TOC \\o \"1-3\" \\h"), text("Old 7")].concat()),
        paragraph("", &list),
        paragraph("", &mark("end")),
        paragraph("Heading1", &text("One")),
        paragraph("Heading1", &text("Two")),
        paragraph(
            "Caption",
            &[text("Figure "), number, text(" A map")].concat(),
        ),
    ]
    .concat();
    settings_docx(&body, &sect("", LETTER, INCH, ""), "", "")
}

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    let open = Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: Some("thesis.docx".into()),
        defaults: None,
        limits: None,
        password: None,
    };
    apply(&mut e, open);
    e
}

/// The paragraphs up to the first heading, `⟨` and `⟩` around each list.
fn lists(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let mut lines: Vec<String> = (0..doc.blocks.len() as u32)
        .filter_map(|b| Some(doc.nth_paragraph(b)?.text.clone()))
        .collect();
    let end = lines.iter().rposition(|l| l == "One").expect("a heading");
    for r in doc.toc_regions().iter().rev() {
        assert!(r.closed);
        lines[r.last as usize].insert(r.tail_end as usize, '⟩');
        lines[r.first as usize].insert(r.head_start as usize, '⟨');
    }
    lines.truncate(end);
    lines
}

fn caret_at(e: &mut Engine, block: u32, offset: u32) {
    let pos = BridgeLogicalPos {
        path: BridgeBlockPath::top(block),
        offset,
    };
    let range = BridgeLogicalRange {
        start: pos.clone(),
        end: pos.clone(),
    };
    apply(e, Command::SetSelection { range, caret: pos });
}

fn caret(e: &Engine) -> (u32, u32) {
    let caret = &e.selection.as_ref().expect("a caret").caret;
    let Some(bridge::PathStep::Block { idx }) = caret.path.steps.first() else {
        panic!("not in the body: {caret:?}")
    };
    (*idx, caret.offset)
}

#[test]
fn f9_updates_both_and_the_caret_stays_in_its_text() {
    /* Where the caret is, and where the update leaves it. */
    for (between, block, offset, want) in [
        ("", 0, 3, (0, 0)),
        ("", 1, 0, (2, 0)),
        ("", 1, 3, (2, 0)),
        ("", 3, 2, (4, 2)),
        ("Figures: ", 1, 0, (2, 0)),
        ("Figures: ", 1, 4, (2, 4)),
        ("Figures: ", 1, 12, (2, 9)),
        ("Figures: ", 4, 1, (5, 1)),
    ] {
        let mut e = open(thesis(between));
        assert_eq!(lists(&e), ["⟨Old 7", &format!("⟩{between}⟨Old 7"), "⟩"]);
        caret_at(&mut e, block, offset);
        let steps = e.undo.depth();
        apply(&mut e, Command::UpdateFields);
        let want_list = format!("⟩{between}⟨Figure 1 A map\t1");
        let want_lists = ["⟨One\t1", "Two\t1", &want_list, "⟩"];
        assert_eq!(lists(&e), want_lists);
        assert_eq!(e.undo.depth(), steps + 1);
        assert_eq!(caret(&e), want, "{between:?} {block} {offset}");
        apply(&mut e, Command::UpdateFields);
        assert_eq!(e.undo.depth(), steps + 1, "nothing left to update");

        /* What is saved is what is shown. */
        let Event::DocumentSaved { bytes, .. } = apply(
            &mut e,
            Command::SaveDocument {
                format: DocFormat::Docx,
            },
        ) else {
            panic!("saved")
        };
        assert_eq!(lists(&open(bytes)), want_lists);
        apply(&mut e, Command::Undo);
        assert_eq!(lists(&e), ["⟨Old 7", &format!("⟩{between}⟨Old 7"), "⟩"]);
    }
}

#[test]
fn typing_enter_and_backspace_between_the_two_keep_both() {
    let mut e = open(thesis(""));
    caret_at(&mut e, 1, 0);
    let insert = |e: &mut Engine, text: &str| {
        let text = text.into();
        apply(e, Command::InsertText { text, at: None });
    };
    insert(&mut e, "ab");
    assert_eq!(lists(&e), ["⟨Old 7", "⟩ab⟨Old 7", "⟩"]);
    for _ in 0..2 {
        let back = Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        };
        apply(&mut e, back);
    }
    assert_eq!(lists(&e), ["⟨Old 7", "⟩⟨Old 7", "⟩"]);
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(lists(&e), ["⟨Old 7", "⟩", "⟨Old 7", "⟩"]);
}

/// A list of figures goes in right behind the contents, whose own lines the
/// same command brings up to date.
#[test]
fn a_list_of_figures_is_inserted_below_the_contents() {
    let figures = || Command::InsertTableOfFigures {
        label: "Figure".into(),
        with_number: true,
    };
    for tracked in [false, true] {
        let mut e = open(thesis(""));
        /* Without the list of the file. */
        let doc = e.undo.current().delete_range(
            to_engine_pos(BridgeLogicalPos {
                path: BridgeBlockPath::top(1),
                offset: 0,
            }),
            to_engine_pos(BridgeLogicalPos {
                path: BridgeBlockPath::top(2),
                offset: 0,
            }),
        );
        e.undo.push(doc);
        assert_eq!(lists(&e), ["⟨Old 7", "⟩"]);
        if tracked {
            apply(&mut e, Command::ToggleTrackChanges { enabled: true });
        }
        caret_at(&mut e, 0, 2);
        let Event::Error { kind, .. } = block_on(e.apply(figures())) else {
            panic!("a list among the entries of another")
        };
        assert_eq!(kind, Some(bridge::ErrorKind::UnsupportedHere));
        caret_at(&mut e, 1, 0);
        apply(&mut e, figures());
        assert_eq!(lists(&e), ["⟨One\t1", "Two\t1", "⟩", "⟨Figure 1 A map\t1⟩"]);
        assert_eq!(caret(&e), (4, 0), "the text behind it");
        if tracked {
            let doc = e.undo.current();
            let marked = |b: u32| !doc.nth_paragraph(b).expect("a line").revisions.is_empty();
            assert_eq!([0, 1, 3].map(marked), [false, false, true]);
            e.undo.push(doc.resolve_all_revisions(false));
            assert_eq!(lists(&e), ["⟨One\t1", "Two\t1", "⟩"]);
        }
    }
}
