//! Issue #1050 — Insert > Page Numbers through the real dispatcher: which
//! headers get the number, what every page shows then, the caret of a header
//! being edited, review mode, and a crash recovery. Issue #1051 — the numbers
//! of a file that stores no text for them.

use super::*;
use bridge::{ErrorKind, HeaderFooterArea, LogicalRange, PageNumberPlace};

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut fut = Box::pin(e.apply(cmd));
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// `n` sections of two pages each: "1a", a page break, "1b".
pub(super) fn two_page_sections(n: u32) -> DocumentTree {
    let texts = (1..=n).map(|i| format!("{i}a\u{000C}{i}b"));
    let mut doc = DocumentTree::from_paragraphs(texts);
    for i in 0..n - 1 {
        let mut p = doc.nth_paragraph(i).expect("a paragraph").clone();
        p.section_end = Some(Box::default());
        doc.blocks.set(i as usize, engine::Block::Paragraph(p));
    }
    doc
}

const HEADER: HeaderFooterArea = HeaderFooterArea::Header;
const FOOTER: HeaderFooterArea = HeaderFooterArea::Footer;

fn number(area: HeaderFooterArea, place: PageNumberPlace, with_count: bool) -> Command {
    Command::InsertPageNumbers {
        area,
        place,
        with_count,
        role: None,
    }
}

fn put_caret(e: &mut Engine, at: BridgeLogicalPos) {
    let range = LogicalRange {
        start: at.clone(),
        end: at.clone(),
    };
    let _ = apply(e, Command::SetSelection { range, caret: at });
}

/// What the header (or footer) of every page shows, laid out.
fn shown(e: &Engine, area: HeaderFooterArea) -> Vec<String> {
    shown_with(e, area, false)
}

/// [`shown`], with the live composition or without it.
pub(super) fn shown_with(e: &Engine, area: HeaderFooterArea, composing: bool) -> Vec<String> {
    let font = &e.fonts["test-latin"];
    let letter = |id: u16| (' '..='~').find(|c| font.glyph_id(*c) == Some(id));
    let (pages, ..) = e.build_pages(1.0, composing, None).expect("layout");
    let band = |page: &PageBox| {
        let mut lines = Vec::new();
        let band = if area == HEADER {
            &page.header
        } else {
            &page.footer
        };
        if let Some(band) = band {
            band.for_each_paragraph(&mut |p| {
                let glyphs = p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs);
                lines.push(glyphs.filter_map(|g| letter(g.id)).collect::<String>());
            });
        }
        lines.join("|")
    };
    pages.iter().map(band).collect()
}

fn saved(e: &Engine) -> Engine {
    let bytes = format_docx::save_docx(e.undo.current()).expect("save");
    let doc = format_docx::read_docx(&bytes).expect("reopen").document;
    tests::test_engine_with_doc(doc)
}

fn has_numbers(e: &Engine) -> bool {
    e.page_marks_state().is_some_and(|m| m.page_numbers)
}

#[test]
fn every_page_shows_its_number_and_the_count() {
    let mut e = tests::test_engine_with_doc(two_page_sections(2));
    assert!(!has_numbers(&e));
    let depth = e.undo.depth();
    let counted = number(FOOTER, PageNumberPlace::Center, true);
    let evt = apply(&mut e, counted.clone());
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let pages = ["1 of 4", "2 of 4", "3 of 4", "4 of 4"];
    assert_eq!(shown(&e, FOOTER), pages);
    assert_eq!(shown(&e, HEADER), [""; 4]);
    assert!(has_numbers(&e));
    assert_eq!(shown(&saved(&e), FOOTER), pages, "saved and opened again");
    assert_eq!(e.undo.depth(), depth + 1);
    apply(&mut e, counted);
    assert_eq!(e.undo.depth(), depth + 1, "the same again is no step");
    apply(&mut e, Command::Undo);
    assert_eq!(shown(&e, FOOTER), [""; 4]);
    apply(&mut e, Command::Redo);
    apply(&mut e, Command::RemovePageNumbers);
    assert!(!has_numbers(&e));
    assert_eq!(shown(&e, FOOTER), [""; 4]);
}

#[test]
fn a_number_goes_to_the_kind_of_page_the_caret_is_on() {
    let first_and_even = |block, offset| {
        let mut e = tests::test_engine_with_doc(two_page_sections(2));
        put_caret(&mut e, bpos_top(1, 0));
        apply(
            &mut e,
            Command::SetTitlePage {
                enabled: true,
                slot: None,
            },
        );
        apply(
            &mut e,
            Command::SetEvenOddHeaders {
                enabled: true,
                slot: None,
            },
        );
        put_caret(&mut e, bpos_top(block, offset));
        apply(&mut e, number(HEADER, PageNumberPlace::Right, false));
        shown(&e, HEADER)
    };
    assert_eq!(first_and_even(0, 0), ["1", "", "", ""], "odd pages");
    assert_eq!(first_and_even(0, 4), ["", "2", "", "4"], "even pages");
    assert_eq!(first_and_even(1, 0), ["", "", "3", ""], "first pages");
}

#[test]
fn the_caret_of_the_edited_header_goes_behind_the_number() {
    let mut e = tests::test_engine_with_doc(two_page_sections(1));
    let enter = Command::EnterHeaderFooter {
        page: 0,
        area: HEADER,
        slot: None,
    };
    apply(&mut e, enter);
    let text = |text: &str| Command::InsertText {
        text: text.into(),
        at: None,
    };
    apply(&mut e, text("Report"));
    apply(&mut e, number(HEADER, PageNumberPlace::Left, false));
    assert_eq!(shown(&e, HEADER), ["1|Report", "2|Report"]);
    apply(&mut e, text(" Draf"));
    assert_eq!(shown(&e, HEADER), ["1 Draf|Report", "2 Draf|Report"]);
    /* The footer's number leaves it where it is. */
    apply(&mut e, number(FOOTER, PageNumberPlace::Left, false));
    apply(&mut e, text("t"));
    assert_eq!(shown(&e, HEADER), ["1 Draft|Report", "2 Draft|Report"]);
    apply(&mut e, Command::RemovePageNumbers);
    apply(&mut e, text("."));
    assert_eq!(shown(&e, HEADER), ["Draft.|Report"; 2]);
    apply(&mut e, Command::ExitHeaderFooter);
    assert!(matches!(e.active_story, StoryTarget::Body));
}

#[test]
fn an_arabic_document_counts_in_arabic() {
    let mut doc = DocumentTree::from_text("نص");
    let mut p = doc.nth_paragraph(0).expect("a paragraph").clone();
    p.props.direction = Some(engine::TextDirection::Rtl);
    p.direct_overrides.direction = p.props.direction;
    doc.blocks.set(0, engine::Block::Paragraph(p));
    let mut e = tests::test_engine_with_doc(doc);
    apply(&mut e, number(HEADER, PageNumberPlace::Left, true));
    let doc = e.undo.current();
    let line = doc.headers.values().next().expect("a header")[0].as_paragraph();
    let line = line.expect("a line");
    assert_eq!(line.text, "1 من 1");
    assert_eq!(line.props.direction, Some(engine::TextDirection::Rtl));
    /* The left of the page is where such a line ends. */
    assert_eq!(line.props.alignment, Some(EngineAlignment::End));
}

#[test]
fn review_mode_refuses_what_it_cannot_record() {
    let mut e = tests::test_engine_with_doc(two_page_sections(1));
    apply(&mut e, number(HEADER, PageNumberPlace::Left, false));
    e.tracking_changes = true;
    let depth = e.undo.depth();
    let refused = |evt: Event| matches!(evt, Event::Error { kind, .. } if kind == Some(ErrorKind::CannotTrackChange));
    let right = number(HEADER, PageNumberPlace::Right, false);
    for cmd in [right, Command::RemovePageNumbers] {
        let evt = apply(&mut e, cmd);
        assert!(refused(evt.clone()), "{evt:?}");
    }
    assert_eq!(e.undo.depth(), depth);
    /* What changes nothing needs no record. */
    let evt = apply(&mut e, number(HEADER, PageNumberPlace::Left, false));
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    /* How the pages count is the section's, which has its record (#967). */
    let numbering = Command::SetPageNumbering {
        format: "lowerRoman".into(),
        start_at: None,
    };
    let evt = apply(&mut e, numbering);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    assert_eq!(e.undo.current().revision_entries().len(), 1);
}

/// The section the caret stands in, in a table cell too.
#[test]
fn a_section_counts_the_way_that_was_chosen() {
    let mut doc = two_page_sections(2);
    let cell = engine::TableCell {
        blocks: vec![engine::Block::Paragraph(engine::Paragraph::default())],
        ..Default::default()
    };
    let table = engine::Table {
        grid: vec![4000],
        rows: vec![engine::TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    doc.blocks.insert(1, engine::Block::Table(table));
    let mut e = tests::test_engine_with_doc(doc);
    apply(&mut e, number(FOOTER, PageNumberPlace::Left, false));
    let mut in_cell = bpos_top(1, 0);
    in_cell.path.steps.extend([
        BridgePathStep::Cell { row: 0, col: 0 },
        BridgePathStep::Block { idx: 0 },
    ]);
    put_caret(&mut e, in_cell.clone());
    let numbering = |format: &str, start_at| Command::SetPageNumbering {
        format: format.into(),
        start_at,
    };
    let counted = |e: &Engine| {
        let g = e
            .section_geometry_for_caret(&in_cell.path)
            .expect("a section");
        (g.section_index, g.page_number_format, g.page_number_start)
    };
    assert_eq!(counted(&e), (1, "decimal".into(), None));
    apply(&mut e, numbering("lowerRoman", Some(7)));
    assert_eq!(counted(&e), (1, "lowerRoman".into(), Some(7)));
    assert_eq!(shown(&e, FOOTER), ["1", "2", "vii", "viii"]);
    let depth = e.undo.depth();
    apply(&mut e, numbering("lowerRoman", Some(7)));
    let evt = apply(&mut e, numbering("no such format", None));
    let kind = match evt {
        Event::Error { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(kind, Some(ErrorKind::InvalidArgument));
    assert_eq!(e.undo.depth(), depth);
    apply(&mut e, numbering("numberInDash", None));
    assert_eq!(shown(&e, FOOTER), ["1", "2", "- 3 -", "- 4 -"]);

    /* Its first page is its own as well. */
    apply(
        &mut e,
        Command::SetTitlePage {
            enabled: true,
            slot: None,
        },
    );
    let own_first_page = |e: &Engine| -> Vec<bool> {
        let sections = e.undo.current().effective_sections();
        sections.iter().map(|s| s.title_pg).collect()
    };
    assert_eq!(own_first_page(&e), [false, true]);
}

#[test]
fn only_a_header_or_a_footer_takes_a_number() {
    let mut e = tests::test_engine_with_doc(two_page_sections(1));
    let note = number(HeaderFooterArea::Footnote, PageNumberPlace::Left, false);
    let evt = apply(&mut e, note);
    assert!(
        matches!(&evt, Event::Error { kind, .. } if *kind == Some(ErrorKind::InvalidArgument)),
        "{evt:?}"
    );
}

/// Issue #1051 — Word for the web stores no text for a page number it
/// inserts: every page shows its own all the same.
#[test]
fn numbers_a_file_stores_no_text_for_are_shown() {
    let field = |code: &str| {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>{code}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )
    };
    let body = format!(
        r#"<w:p>{}<w:r><w:t xml:space="preserve"> of </w:t></w:r>{}</w:p><w:p><w:r><w:br w:type="page"/></w:r></w:p><w:p><w:fldSimple w:instr="PAGE"/></w:p>"#,
        field("PAGE"),
        field("NUMPAGES")
    );
    let bytes = format_docx::test_fixtures::package_with_body(&body, None);
    let doc = format_docx::read_docx(&bytes).expect("read").document;
    let e = tests::test_engine_with_doc(doc);
    let font = &e.fonts["test-latin"];
    let letter = |id: u16| (' '..='~').find(|c| font.glyph_id(*c) == Some(id));
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let says = |page: &PageBox| -> String {
        let blocks = page.blocks.iter().filter_map(|b| match b {
            LayoutBlock::Paragraph(p) => Some(p),
            LayoutBlock::Table(_) => None,
        });
        let runs = blocks.flat_map(|p| &p.lines).flat_map(|l| &l.runs);
        runs.flat_map(|r| &r.glyphs)
            .filter_map(|g| letter(g.id))
            .collect()
    };
    let says: Vec<String> = pages.iter().map(says).collect();
    assert_eq!(says, ["1 of 2", "2"]);
}
