//! Issue #1102 — what a copy or an export takes along reads like the document
//! once every change is accepted: struck text is on no flavour, in no story.
//! In Original it reads like that view.

use super::floating_delete_tests::with_a_text_box;
use super::floating_steps_tests::press;
use super::review_record_tests::{A4, done, open, p, track};
use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::{HeaderFooterArea, MarkupView};
use format_docx::test_fixtures as fixtures;

const BY: &str = "w:id=\"7\" w:author=\"A\" w:date=\"2026-01-01T00:00:00Z\"";

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn del(text: &str) -> String {
    format!("<w:del {BY}><w:r><w:delText xml:space=\"preserve\">{text}</w:delText></w:r></w:del>")
}

fn ins(text: &str) -> String {
    format!("<w:ins {BY}>{}</w:ins>", run(text))
}

/// A paragraph whose mark is one that was put in (`ins`) or taken out (`del`).
fn marked(mark: &str, props: &str, inner: &str) -> String {
    format!("<w:p><w:pPr>{props}<w:rPr><w:{mark} {BY}/></w:rPr></w:pPr>{inner}</w:p>")
}

fn para(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

/// A row of a table, `change` in its properties.
fn row(change: &str, cells: &[&str]) -> String {
    let cells: String = cells
        .iter()
        .map(|c| format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{c}</w:tc>"))
        .collect();
    format!("<w:tr><w:trPr>{change}</w:trPr>{cells}</w:tr>")
}

fn table(rows: &[String]) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>{}</w:tbl>",
        rows.concat()
    )
}

#[derive(Debug, PartialEq, Eq)]
struct Copy {
    plain: String,
    html: String,
    own: Option<String>,
    docx: Vec<u8>,
}

fn copied(e: &mut Engine) -> Copy {
    let include_docx = Some(true);
    match apply(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            plain,
            html,
            own_html,
            docx_fragment,
            ..
        } => Copy {
            plain,
            html,
            own: own_html,
            docx: docx_fragment,
        },
        other => panic!("{other:?}"),
    }
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
}

fn view(e: &mut Engine, view: MarkupView) {
    done(apply(e, Command::SetMarkupView { view }));
}

/// What a copy of all of a story says in each view: the text of the document
/// as that view shows it. Returns the one of All Markup.
#[track_caller]
fn check(source: &[u8], go: &dyn Fn(&mut Engine)) -> Copy {
    let take = |shown: Option<MarkupView>, decide: Option<Command>| {
        let mut e = open(source);
        /* A copy made before is not taken for the next one. */
        done(apply(&mut e, Command::SelectAll));
        copied(&mut e);
        if let Some(decide) = decide {
            done(apply(&mut e, decide));
            assert!(!e.has_changes(), "nothing is left to decide");
        }
        if let Some(shown) = shown {
            view(&mut e, shown);
        }
        go(&mut e);
        done(apply(&mut e, Command::SelectAll));
        copied(&mut e)
    };
    let accepted = take(None, Some(Command::AcceptAllRevisions));
    let all_markup = take(None, None);
    assert_eq!(all_markup, accepted, "All Markup");
    for quiet in [MarkupView::NoMarkup, MarkupView::SimpleMarkup] {
        assert_eq!(take(Some(quiet), None), accepted, "{quiet:?}");
    }
    let rejected = take(None, Some(Command::RejectAllRevisions));
    assert_eq!(take(Some(MarkupView::Original), None), rejected, "Original");
    all_markup
}

fn body(blocks: &[String]) -> Vec<u8> {
    fixtures::settings_docx(&blocks.concat(), A4, "", "")
}

#[test]
fn struck_words_marks_moves_and_rows_stay_behind() {
    let copy = check(
        &body(&[
            para(
                &[
                    run("The price is "),
                    del("900"),
                    ins("800"),
                    run(" riyals."),
                ]
                .concat(),
            ),
            marked("del", "<w:jc w:val=\"center\"/>", &run("One line ")),
            p("and its end."),
            marked("del", "", &del("A clause that is gone.")),
            marked("ins", "", &ins("A new clause.")),
            para(&format!(
                "<w:moveFrom {BY}><w:r><w:delText>moved </w:delText></w:r></w:moveFrom>{}",
                run("stays")
            )),
            para(&format!("<w:moveTo {BY}>{}</w:moveTo>", run("moved "))),
            p("السعر النهائي"),
            para(
                &[
                    run("المبلغ "),
                    del("تسعمائة"),
                    ins("ثمانمائة"),
                    run(" ريال"),
                ]
                .concat(),
            ),
        ]),
        &|_| {},
    );
    assert_eq!(
        copy.plain,
        "The price is 800 riyals.\nOne line and its end.\nA new clause.\nstays\nmoved \n\
         السعر النهائي\nالمبلغ ثمانمائة ريال"
    );
    assert!(!copy.html.contains("900"), "{}", copy.html);
    assert!(!copy.html.contains("gone"), "{}", copy.html);
    let read = format_docx::read_docx(&copy.docx).expect("a fragment");
    assert!(!read.document.has_revisions(), "no change goes along");
    assert_eq!(read.document.to_plain_text(), copy.plain);
}

#[test]
fn struck_rows_and_the_struck_text_of_cells_stay_behind() {
    let gone = format!("<w:del {BY}/>");
    let new = format!("<w:ins {BY}/>");
    let a = para(&[run("a"), del("x")].concat());
    let nested = table(&[
        row(&gone, &[&p("inner gone"), &p("too")]),
        row("", &[&p("inner"), &p("kept")]),
    ]);
    let copy = check(
        &body(&[
            p("before"),
            table(&[
                row("", &[&a, &p("b")]),
                row(&gone, &[&para(&del("c")), &para(&del("d"))]),
                row(&new, &[&para(&ins("e")), &para(&ins("f"))]),
                row("", &[&format!("{nested}{}", p("g")), &p("h")]),
            ]),
            table(&[row(&gone, &[&p("a whole"), &p("table")])]),
            p("after"),
        ]),
        &|_| {},
    );
    assert!(copy.plain.contains("a\tb\ne\tf\n"), "{:?}", copy.plain);
    for struck in ["x", "c\td", "inner gone", "a whole"] {
        assert!(!copy.plain.contains(struck), "{struck}: {:?}", copy.plain);
    }
    assert_eq!(copy.html.matches("<table").count(), 2, "{}", copy.html);
    assert_eq!(copy.html.matches("<tr").count(), 4, "{}", copy.html);
}

#[test]
fn a_struck_note_stays_behind_and_a_note_without_its_struck_text_goes_along() {
    let reference = fixtures::note_reference("footnote", 2);
    let struck = fixtures::note_reference("footnote", 3);
    let notes = [
        fixtures::note_separators("footnote", ""),
        fixtures::note_xml("footnote", 2, "", "kept note").replace(
            "</w:p></w:footnote>",
            &format!("{}</w:p></w:footnote>", del(" struck words")),
        ),
        fixtures::note_xml("footnote", 3, "", "the note of nobody"),
    ];
    let text = [
        &run("One"),
        &format!("<w:del {BY}>{struck}</w:del>"),
        &run(" two"),
        &reference,
        &run("."),
    ];
    let text = text.map(String::as_str).concat();
    let source = fixtures::notes_docx(
        &format!("{}{A4}", para(&text)),
        &notes.concat(),
        &fixtures::note_separators("endnote", ""),
        "",
        "",
    );
    let copy = check(&source, &|_| {});
    assert!(copy.html.contains("kept note"), "{}", copy.html);
    for gone in ["struck words", "the note of nobody"] {
        assert!(!copy.html.contains(gone), "{gone}: {}", copy.html);
        let docx = String::from_utf8_lossy(&copy.docx).into_owned();
        assert!(!docx.contains(gone));
    }
    /* Inside the note too. */
    let inside = check(&source, &|e| {
        let doc = e.undo.stored().clone();
        let text = doc.blocks[0].as_paragraph().expect("the text");
        let refers = |o: &&engine::InlineObject| matches!(o.kind, engine::InlineKind::FootnoteRef { id, .. } if id == 2);
        let at = text.inline_objects.iter().find(refers);
        let at = bpos_top(0, at.expect("its reference").at);
        select(e, at.clone(), at);
        done(apply(e, Command::GoToNote));
        assert!(e.story_active(), "in the note");
    });
    assert_eq!(inside.plain.trim(), "kept note");
}

#[test]
fn a_header_and_a_text_box_leave_their_struck_words_behind() {
    let mut e = engine_with(DocumentTree::from_text("body text"));
    done(apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    ));
    let text = "Draft of the year".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    track(&mut e, true);
    select(&mut e, bpos_top(0, 0), bpos_top(0, 9));
    let text = "Report ".to_owned();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    done(apply(&mut e, Command::SelectAll));
    let copy = copied(&mut e);
    assert_eq!(copy.plain, "Report the year");
    assert!(!copy.html.contains("Draft"), "{}", copy.html);
    done(apply(&mut e, Command::ExitHeaderFooter));

    let boxed = fixtures::alternate_content_text_box("wps").replace(
        "<w:t>choice story</w:t></w:r>",
        &format!("<w:t>a box </w:t></w:r>{}{}", del("struck"), ins("new")),
    );
    let host = para(&[run("Host "), format!("<w:r>{boxed}</w:r>")].concat());
    let copy = check(&body(&[host]), &|_| {});
    assert!(copy.html.contains("a box new"), "{}", copy.html);
    assert!(!copy.html.contains("struck"), "{}", copy.html);
    /* Neither does what it carries for a paste here. */
    let mut target = engine_with(DocumentTree::from_text(""));
    let html = copy.html;
    done(apply(
        &mut target,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ));
    let doc = target.undo.stored();
    assert!(!doc.has_revisions());
    let host = doc.nth_paragraph(0).expect("the pasted line");
    let words: Vec<String> = host
        .inline_objects
        .iter()
        .flat_map(|o| o.stories())
        .flat_map(|s| s.body.iter().filter_map(|b| b.as_paragraph()))
        .map(|p| p.text.clone())
        .collect();
    assert_eq!(words, ["a box new"]);
}

#[test]
fn a_part_of_a_struck_line_and_nothing_but_struck_text() {
    let source = body(&[
        para(&[run("one "), del("two "), run("three")].concat()),
        marked("del", "", &del("gone")),
        p("last"),
    ]);
    let mut e = open(&source);
    let mut take = |from: (u32, u32), to: (u32, u32)| {
        select(&mut e, bpos_top(from.0, from.1), bpos_top(to.0, to.1));
        copied(&mut e)
    };
    assert_eq!(take((0, 2), (0, 10)).plain, "e th");
    assert_eq!(take((0, 9), (2, 2)).plain, "hree\nla");
    /* Nothing to read, nothing to copy: the clipboard keeps what it has. */
    let empty = Copy {
        plain: String::new(),
        html: String::new(),
        own: None,
        docx: Vec::new(),
    };
    for (from, to) in [((0, 4), (0, 8)), ((1, 0), (1, 4)), ((1, 1), (2, 0))] {
        assert_eq!(take(from, to), empty, "{from:?}..{to:?}");
    }
    /* Neither is there behind the last letter of a line. */
    assert_eq!(take((0, 13), (1, 2)), empty);
}

#[test]
fn a_rectangle_of_cells_has_the_rows_that_stay() {
    let gone = format!("<w:del {BY}/>");
    let mut e = open(&body(&[
        table(&[
            row("", &[&p("a"), &p("b")]),
            row(&gone, &[&p("c"), &p("d")]),
            row("", &[&para(&[run("e"), del("!")].concat()), &p("f")]),
        ]),
        p("end"),
    ]));
    let cell = |row, col| {
        let mut at = bpos_top(0, 0);
        at.path.steps.push(BridgePathStep::Cell { row, col });
        at.path.steps.push(BridgePathStep::Block { idx: 0 });
        at
    };
    let rows = |e: &mut Engine, from: (u32, u32), to: (u32, u32)| {
        select(e, cell(from.0, from.1), cell(to.0, to.1));
        let kind = &e.selection.as_ref().expect("a selection").kind;
        assert!(matches!(kind, SelectionKind::TableCells { .. }), "{kind:?}");
        copied(e).plain
    };
    assert_eq!(rows(&mut e, (0, 0), (2, 0)), "a\ne");
    assert_eq!(rows(&mut e, (1, 0), (2, 1)), "e\tf");
    assert_eq!(rows(&mut e, (1, 0), (1, 1)), "");
}

#[test]
fn a_cut_brings_back_what_was_there_to_read() {
    let mut e = open(&body(&[
        para(&[run("one "), del("two "), run("three")].concat()),
        p("target: "),
    ]));
    track(&mut e, true);
    select(&mut e, bpos_top(0, 0), bpos_top(0, 13));
    let cut = copied(&mut e);
    done(apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    ));
    select(&mut e, bpos_top(1, 8), bpos_top(1, 8));
    let html = cut.own.unwrap_or(cut.html);
    done(apply(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ));
    done(apply(&mut e, Command::AcceptAllRevisions));
    assert_eq!(e.undo.stored().to_plain_text(), "\ntarget: one three");
}

#[test]
fn hidden_text_goes_with_a_cut_and_struck_hidden_text_does_not() {
    let hidden = |tag: &str, text: &str| {
        format!("<w:r><w:rPr><w:vanish/></w:rPr><w:{tag}>{text}</w:{tag}></w:r>")
    };
    let struck = format!("<w:del {BY}>{}</w:del>", hidden("delText", "struck"));
    let source = body(&[para(
        &[run("seen "), hidden("t", "unseen"), struck, run("end")].concat(),
    )]);
    let copy = check(&source, &|_| {});
    assert!(!copy.html.contains("unseen"), "{}", copy.html);
    let own = copy.own.expect("this editor's own copy says more");
    assert!(own.contains("unseen") && !own.contains("struck"), "{own}");
}

#[test]
fn a_page_or_a_text_made_of_the_document_has_no_struck_text() {
    let reference = |id| fixtures::note_reference("footnote", id);
    let text = [
        run("Paid "),
        del("never"),
        ins("always"),
        format!("<w:del {BY}>{}</w:del>", reference(2)),
        reference(3),
        run("."),
    ];
    let notes = [
        fixtures::note_separators("footnote", ""),
        fixtures::note_xml("footnote", 2, "", "a struck note"),
        fixtures::note_xml("footnote", 3, "", "a note"),
    ];
    let source = fixtures::notes_docx(
        &format!("{}{A4}", para(&text.concat())),
        &notes.concat(),
        &fixtures::note_separators("endnote", ""),
        "",
        "",
    );
    let file = |e: &mut Engine, format: DocFormat| match apply(e, Command::SaveDocument { format })
    {
        Event::DocumentSaved { bytes, .. } => String::from_utf8(bytes).expect("text"),
        other => panic!("{other:?}"),
    };
    let both = |e: &mut Engine| [file(e, DocFormat::Html), file(e, DocFormat::PlainText)];
    let made = |decide: Command| {
        let mut e = open(&source);
        done(apply(&mut e, decide));
        both(&mut e)
    };
    let mut e = open(&source);
    let [html, plain] = both(&mut e);
    assert_eq!(
        [html.clone(), plain.clone()],
        made(Command::AcceptAllRevisions)
    );
    assert!(plain.contains("Paid always"), "{plain}");
    for text in [&html, &plain] {
        assert!(
            !text.contains("never") && !text.contains("struck"),
            "{text}"
        );
    }
    view(&mut e, MarkupView::Original);
    assert_eq!(both(&mut e), made(Command::RejectAllRevisions));
}

/// A floating object between the letters stays (issue #1105) and their struck
/// text with it; the next copy has all of the paragraph.
#[test]
fn letters_around_a_floating_object_leave_it_and_their_struck_text() {
    let copies = |accept: bool| {
        let mut e = open(&with_a_text_box());
        track(&mut e, true);
        select(&mut e, bpos_top(1, 0), bpos_top(1, 4));
        press(&mut e, true, false);
        if accept {
            done(apply(&mut e, Command::AcceptAllRevisions));
        }
        let end = if accept { 11 } else { 15 };
        select(&mut e, bpos_top(1, 0), bpos_top(1, end));
        let letters = copied(&mut e);
        select(&mut e, bpos_top(0, 0), bpos_top(2, 5));
        [letters, copied(&mut e)]
    };
    let [letters, whole] = copies(false);
    assert_eq!(letters.plain, "Head two");
    assert_eq!(whole.plain, "Before\nHead two\nAfter");
    assert_eq!([letters, whole], copies(true));
}
