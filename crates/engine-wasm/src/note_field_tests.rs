//! Issue #1151 — a page number in a footnote or an endnote is the number of
//! the page it stands on: on the page, in a PDF and behind F9.

use super::live_field_tests::painted_lines;
use super::shared_page_tests::{apply, at_scale_1};
use super::*;
use engine::NoteKind;
use format_docx::test_fixtures::{note_reference, note_separators, notes_docx};

const SECT: &str = "<w:sectPr><w:pgSz w:w=\"6000\" w:h=\"6000\"/><w:pgMar w:top=\"400\" \
     w:right=\"400\" w:bottom=\"400\" w:left=\"400\" w:header=\"100\" w:footer=\"100\" \
     w:gutter=\"0\"/></w:sectPr>";

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// Note `id` of `part`: `front`, a page number that is stored as `stored`, and
/// ` here`.
fn note(part: &str, id: u32, front: &str, stored: &str) -> String {
    format!(
        "<w:{part} w:id=\"{id}\"><w:p><w:r><w:{part}Ref/></w:r>{}\
         <w:fldSimple w:instr=\"PAGE\">{}</w:fldSimple>{}</w:p></w:{part}>",
        run(front),
        run(stored),
        run(" here")
    )
}

/// `pages` pages; the last one has the references `refers`.
fn body(pages: usize, refers: &str) -> String {
    let front = "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".repeat(pages - 1);
    format!("{front}<w:p>{}{refers}</w:p>{SECT}", run("text"))
}

/// A document of `pages` pages with a footnote and an endnote on the last.
fn noted(pages: usize, front: &str, stored: &str) -> Vec<u8> {
    let part = |part| note_separators(part, "") + &note(part, 1, front, stored);
    let refers = note_reference("footnote", 1) + &note_reference("endnote", 1);
    let (foot, end) = (part("footnote"), part("endnote"));
    notes_docx(&body(pages, &refers), &foot, &end, "", "")
}

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = at_scale_1(DocumentTree::from_text(""));
    apply(
        &mut e,
        Command::OpenDocument {
            bytes,
            format: DocFormat::Docx,
            name: Some("notes.docx".into()),
            defaults: None,
            limits: None,
            password: None,
        },
    );
    e
}

/// The lines of the notes on every page, as they are painted.
fn painted(e: &Engine) -> Vec<Vec<String>> {
    let doc = e.undo.current();
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let notes = |page: &PageBox| {
        let bands = [&page.footnotes, &page.endnotes];
        let entries = bands.into_iter().flat_map(|band| &band.entries);
        let lines = entries.flat_map(|entry| {
            let story = doc.note_stories(entry.kind).get(&(entry.id as i32));
            let source = &story.expect("the note").body[entry.first_block_index as usize..];
            let blocks = entry.blocks.iter().zip(source).collect::<Vec<_>>();
            blocks.into_iter().flat_map(|(block, source)| {
                let source = source.as_paragraph().expect("text");
                painted_lines(block.as_paragraph().expect("text"), source)
            })
        });
        lines.collect()
    };
    pages.iter().map(notes).collect()
}

/// The words of the notes without the mark they begin with.
fn words(lines: &[String]) -> Vec<&str> {
    let of = |line: &str| line.find("page");
    let words = lines.iter().filter_map(|line| Some(&line[of(line)?..]));
    words.collect()
}

/// What the notes of `kind` say in `doc`.
fn texts(doc: &DocumentTree, kind: NoteKind) -> Vec<String> {
    let text = |story: &engine::NoteStory| {
        let text = &story.body[0].as_paragraph().expect("text").text;
        Some(text[text.find("page")?..].to_owned())
    };
    doc.note_stories(kind).values().filter_map(text).collect()
}

fn stored(e: &Engine, kind: NoteKind) -> Vec<String> {
    texts(e.undo.stored(), kind)
}

/// The saved file, read again.
fn saved(e: &mut Engine) -> DocumentTree {
    let bytes = super::review_record_tests::save(e);
    format_docx::read_docx(&bytes).expect("a document").document
}

#[test]
fn a_note_says_the_page_it_stands_on() {
    let mut e = open(noted(3, " page ", "7"));
    let pages = painted(&e);
    assert_eq!(pages.len(), 3);
    assert_eq!(words(&pages[2]), ["page 3 here", "page 3 here"]);
    /* What the document holds waits for an update. */
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        assert_eq!(stored(&e, kind), ["page 7 here"]);
    }

    let Event::PdfExported { bytes, .. } = e.do_export_pdf(format_pdf::PdfProfile::A1b) else {
        panic!("exported");
    };
    let pdf = format_pdf::test_support::extracted_text(&bytes);
    let last = pdf.last().expect("a page").replace('\n', "");
    assert_eq!(last.matches("page 3 here").count(), 2, "{last}");

    apply(&mut e, Command::UpdateFields);
    let file = saved(&mut e);
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        assert_eq!(stored(&e, kind), ["page 3 here"]);
        assert_eq!(texts(&file, kind), ["page 3 here"]);
    }
    apply(&mut e, Command::Undo);
    assert_eq!(stored(&e, NoteKind::Footnote), ["page 7 here"]);
}

/// A note as the file has it is saved as the file has it, whatever page it
/// stands on; as a text box is.
#[test]
fn a_save_leaves_the_numbers_of_the_notes() {
    let mut e = open(noted(3, " page ", "7"));
    let file = saved(&mut e);
    assert_eq!(texts(&file, NoteKind::Footnote), ["page 7 here"]);
    assert_eq!(texts(&file, NoteKind::Endnote), ["page 7 here"]);
}

/// Issue #1425 — with the codes shown, End in a note is the end of its line and
/// what is typed there stands there, not behind the field.
#[test]
fn typing_at_the_end_of_a_note_that_shows_its_codes() {
    let mut e = open(noted(1, " page ", "7"));
    /* Behind the first mark, the one of the footnote. */
    crate::review_record_tests::caret(&mut e, 0, 7);
    apply(&mut e, Command::GoToNote);
    apply(&mut e, Command::SetFieldCodeView { enabled: true });
    let end = Command::MoveCaret {
        direction: bridge::MoveDirection::LineEnd,
        extend: false,
    };
    apply(&mut e, end);
    let text = "!".to_owned();
    apply(&mut e, Command::InsertText { at: None, text });
    assert_eq!(stored(&e, NoteKind::Footnote), ["page 7 here!"]);
    assert_eq!(stored(&e, NoteKind::Endnote), ["page 7 here"]);
}

/// The number of the page is longer than the stored one: the note has the
/// lines of one that says the number in plain text, and what stands above and
/// below it is where it is then.
#[test]
fn a_longer_number_takes_the_line_it_needs() {
    let laid = |bytes: Vec<u8>| {
        let e = open(bytes);
        let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
        assert!(info.degradations.is_empty(), "{:?}", info.degradations);
        let last = pages.last().expect("a page");
        let places = [&last.footnotes, &last.endnotes].map(|band| {
            let entry = &band.entries[0];
            (band.y, entry.content_height())
        });
        (painted(&e).pop().expect("a page"), places)
    };
    let plain = |front: &str, text: &str| {
        let whole = |part| {
            let field = "<w:fldSimple w:instr=\"PAGE\">";
            let note = note(part, 1, front, text).replace(field, "");
            note_separators(part, "") + &note.replace("</w:fldSimple>", "")
        };
        let refers = note_reference("footnote", 1) + &note_reference("endnote", 1);
        notes_docx(
            &body(12, &refers),
            &whole("footnote"),
            &whole("endnote"),
            "",
            "",
        )
    };
    let mut moved = 0;
    for narrow in (0..60).step_by(3) {
        let front = format!(
            " page {} word word word word word word ",
            "i".repeat(narrow)
        );
        let live = laid(noted(12, &front, "1"));
        assert_eq!(live, laid(plain(&front, "12")), "{narrow}");
        moved += usize::from(live.0.len() != laid(plain(&front, "1")).0.len());
    }
    assert!(
        moved > 0,
        "one of them wraps where the stored number did not"
    );
}

/// A page more in front: the notes of the pages behind it say so, those the
/// screen has already laid out too.
#[test]
fn a_page_more_counts_in_the_notes() {
    let mut e = open(noted(9, " page ", "9"));
    e.ensure_layout_snapshot(1.0, true, None).expect("layout");
    let at = bridge::LogicalPos {
        path: bridge::BlockPath::top(0),
        offset: 0,
    };
    let text = "\u{000C}".to_owned();
    apply(&mut e, Command::InsertText { at: Some(at), text });
    e.ensure_layout_snapshot(1.0, true, None).expect("layout");
    let snapshot = e.layout_snapshot.borrow();
    let pages = &snapshot.as_ref().expect("a snapshot").pages;
    assert_eq!(pages.len(), 10);
    let (full, ..) = e.build_pages(1.0, false, None).expect("in full");
    for (i, (a, b)) in pages.iter().zip(&full).enumerate() {
        assert!(incremental_layout::same_page(a, b), "page {i}");
    }
    assert_eq!(words(&painted(&e)[9]), ["page 10 here", "page 10 here"]);
}

/// A note over several pages: every number is that of the page its own line
/// is on, on the page and behind F9.
#[test]
fn a_note_that_goes_on_says_the_page_of_every_line() {
    let number = format!("<w:fldSimple w:instr=\"PAGE\">{}</w:fldSimple>", run("9"));
    let words = |n: usize| run(&format!("] {}[", "word ".repeat(n)));
    let long = [
        &run("["),
        &number,
        &words(260),
        &number,
        &words(20),
        &number,
        &run("]"),
    ];
    let long: String = long.map(String::as_str).concat();
    let foot = format!(
        "{}<w:footnote w:id=\"1\"><w:p>{long}</w:p></w:footnote>",
        note_separators("footnote", "")
    );
    let body = body(2, &note_reference("footnote", 1));
    let mut e = open(notes_docx(&body, &foot, "", "", ""));
    let pages = painted(&e);
    let numbers = |text: &str| -> Vec<String> {
        let starts = text.match_indices('[').map(|m| m.0 + 1);
        let all = starts.filter_map(|a| Some(&text[a..text[a..].find(']')? + a]));
        all.map(str::to_owned).collect()
    };
    let shown: Vec<Vec<String>> = pages.iter().map(|lines| numbers(&lines.concat())).collect();
    assert!(pages.len() > 2, "it goes on: {shown:?}");
    assert_eq!(shown.iter().flatten().count(), 3, "{shown:?}");
    for (page, shown) in (1..).zip(&shown) {
        assert!(shown.iter().all(|n| *n == page.to_string()), "{shown:?}");
    }
    apply(&mut e, Command::UpdateFields);
    let note = &e.undo.stored().note_stories(NoteKind::Footnote)[&1];
    let stored = &note.body[0].as_paragraph().expect("text").text;
    assert_eq!(numbers(stored), shown.concat());
}

/// Issue #1194 — where the pages are counted in their chapter, a note says the
/// number of the chapter too.
#[test]
fn a_note_says_the_chapter_of_its_page() {
    let refers = note_reference("footnote", 1) + &note_reference("endnote", 1);
    let part = |part| note_separators(part, "") + &note(part, 1, " page ", "7");
    let text = format!("<w:p>{}</w:p>{}", run("One"), body(3, &refers));
    let file = notes_docx(&text, &part("footnote"), &part("endnote"), "", "");
    let at = || engine::LogicalPos::new(EngineBlockPath::top(0), 0);
    let title = Some("Heading1".to_owned());
    let doc = open(file)
        .undo
        .current()
        .set_paragraph_style(at(), at(), title);
    let number = engine::numbering::ListSynthesisKind::Number;
    let (numbered, _) = doc.toggle_list_on_range_joining(at(), at(), number, None);
    let mut doc = numbered.expect("a numbered heading");
    doc.body_section.page_num.chapter = Some(engine::InChapter {
        level: 1,
        separator: engine::ChapterSeparator::Hyphen,
    });
    let mut e = at_scale_1(doc);
    let pages = painted(&e);
    assert_eq!(words(&pages[2]), ["page 1-3 here", "page 1-3 here"]);
    apply(&mut e, Command::UpdateFields);
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        assert_eq!(stored(&e, kind), ["page 1-3 here"]);
    }
}
