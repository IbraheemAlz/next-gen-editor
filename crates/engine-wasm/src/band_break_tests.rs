//! Issue #1302 — with a header or footer open a page and a column break go into
//! it, as Word for the web offers them there (24 December 2026). They start no
//! page: the text behind them goes on in the next line (#930).

use super::*;
use bridge::{ErrorKind, HeaderFooterArea as Area, SectionBreakKind};

const PAGE: (Command, &str, &str) = (
    Command::InsertPageBreak { at: None },
    "a\u{c}b",
    "<w:br w:type=\"page\"/>",
);
const COLUMN: (Command, &str, &str) = (
    Command::InsertColumnBreak,
    "a\u{e}b",
    "<w:br w:type=\"column\"/>",
);

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(e.apply(cmd));
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(evt) => evt,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn run(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn enter(e: &mut Engine, area: Area) {
    let slot = None;
    run(
        e,
        Command::EnterHeaderFooter {
            page: 0,
            area,
            slot,
        },
    );
}

fn caret_to(e: &mut Engine, offset: u32) -> Event {
    let caret = bpos_top(0, offset);
    let range = BridgeLogicalRange {
        start: caret.clone(),
        end: caret.clone(),
    };
    run(e, Command::SetSelection { range, caret })
}

/// "body" with "ab" in the `area` that is open, the caret between the letters.
fn between_two_letters(area: Area) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text("body"));
    enter(&mut e, area);
    let text = "ab".to_owned();
    run(&mut e, Command::InsertText { at: None, text });
    caret_to(&mut e, 1);
    e
}

/// The texts of the paragraphs of the story that is open.
fn story_texts(e: &Engine) -> Vec<String> {
    let text = |b: &engine::Block| match b {
        engine::Block::Paragraph(p) => p.text.clone(),
        engine::Block::Table(_) => "a table".to_owned(),
    };
    let doc = e.story_doc().expect("an open story");
    doc.blocks.iter().map(text).collect()
}

fn top_of_caret(evt: &Event) -> f32 {
    let Event::SelectionChanged { caret, .. } = evt else {
        panic!("{evt:?}")
    };
    caret.y
}

fn pages_of(e: &Engine) -> usize {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    pages.len()
}

fn save(e: &mut Engine) -> Vec<u8> {
    let Event::DocumentSaved { bytes, .. } = apply(e, Command::SaveDocx) else {
        panic!("not saved")
    };
    bytes
}

fn part(package: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).expect("zip");
    let entry = zip.by_name(name).expect("the part");
    std::io::read_to_string(entry).expect("utf-8")
}

#[test]
fn a_break_in_a_band_starts_a_line_there() {
    for (area, name) in [
        (Area::Header, "word/header1.xml"),
        (Area::Footer, "word/footer1.xml"),
    ] {
        for (cmd, text, br) in [PAGE, COLUMN] {
            let mut e = between_two_letters(area);
            let pages = pages_of(&e);
            let depth = e.undo.depth();
            let below = top_of_caret(&run(&mut e, cmd));
            assert_eq!(pages_of(&e), pages);
            assert_eq!(story_texts(&e), [text]);
            assert_eq!(e.selection.as_ref().unwrap().caret, bpos_top(0, 2));
            assert_eq!(e.undo.depth(), depth + 1);
            /* A footer grows upwards: the line above is where it is now. */
            let above = top_of_caret(&caret_to(&mut e, 1));
            assert!(below > above + 5.0, "{text:?}: {above} to {below}");

            /* The file says it, and opened again it looks the same. */
            let package = save(&mut e);
            assert_eq!(part(&package, name).matches(br).count(), 1);
            assert_eq!(part(&package, "word/document.xml").matches(br).count(), 0);
            let mut again = tests::test_engine_with_doc(DocumentTree::from_text(""));
            let format = DocFormat::Docx;
            let open = Command::OpenDocument {
                bytes: package,
                format,
                name: None,
                defaults: None,
                limits: None,
                password: None,
            };
            run(&mut again, open);
            enter(&mut again, area);
            assert_eq!(story_texts(&again), [text]);
            assert_eq!(top_of_caret(&caret_to(&mut again, 2)), below);

            run(&mut e, Command::Undo);
            assert_eq!(story_texts(&e), ["ab"], "one step");
        }
    }
}

/// Review mode records it like a letter.
#[test]
fn it_is_recorded_and_rejected() {
    for (cmd, text, _) in [PAGE, COLUMN] {
        let mut e = between_two_letters(Area::Header);
        run(&mut e, Command::ToggleTrackChanges { enabled: true });
        run(&mut e, cmd);
        assert_eq!(story_texts(&e), [text]);
        run(&mut e, Command::RejectAllRevisions);
        assert_eq!(story_texts(&e), ["ab"]);
    }
}

fn refused(e: &mut Engine, cmd: Command) -> Option<ErrorKind> {
    let depth = e.undo.depth();
    let Event::Error { kind, .. } = apply(e, cmd) else {
        panic!("not refused")
    };
    assert_eq!(e.undo.depth(), depth);
    kind
}

/// No section begins in a header, and a table there takes no page break.
#[test]
fn a_section_break_and_a_table_refuse() {
    let mut e = between_two_letters(Area::Header);
    let kind = SectionBreakKind::NextPage;
    let section = Command::InsertSectionBreak { at: None, kind };
    assert_eq!(refused(&mut e, section), Some(ErrorKind::InStory));
    run(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
    assert_eq!(refused(&mut e, PAGE.0), Some(ErrorKind::InTableCell));
}

/// What Word offers in a note was not measured: closed, as in a text box.
#[test]
fn a_note_and_a_text_box_refuse() {
    let at = Some(bpos_top(0, 4));
    let (width_emu, height_emu) = (1_828_800, 914_400);
    let text_box = Command::InsertTextBox {
        at: at.clone(),
        width_emu,
        height_emu,
    };
    for story in [Command::InsertFootnote { at }, text_box] {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_text("body"));
        run(&mut e, story);
        assert!(e.story_active());
        for (cmd, ..) in [PAGE, COLUMN] {
            assert_eq!(refused(&mut e, cmd), Some(ErrorKind::InStory));
        }
    }
}
