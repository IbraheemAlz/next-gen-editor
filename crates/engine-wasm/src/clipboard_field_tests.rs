//! Issue #1002 — a copied or moved field is a field where it lands, through
//! the commands of the shell: F9 brings both up to date, and the saved file
//! has both.

use super::*;
use engine::{Block, Field, Paragraph};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn paragraphs(e: &Engine) -> Vec<Paragraph> {
    let blocks = &e.undo.current().blocks;
    blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .cloned()
        .collect()
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

fn copied(e: &mut Engine) -> String {
    match ok(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(false),
        },
    ) {
        Event::ClipboardPayload { html, .. } => html,
        other => panic!("{other:?}"),
    }
}

fn reopened(e: &mut Engine) -> Engine {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("not saved");
    };
    let archive = format_docx::read_docx(&bytes).expect("a document");
    Engine::new_headless(archive.document)
}

/// What a field is: its place, its code.
fn fields(p: &Paragraph) -> Vec<(u32, u32, String)> {
    let field = |f: &Field| (f.start, f.end, f.instruction.trim().to_owned());
    p.fields.iter().map(field).collect()
}

/// "Figure 3 on 2, 5" with a sequence number, a page and a reference.
fn numbered() -> Engine {
    let mut p = Paragraph {
        text: "Figure 3 on 2, 5".into(),
        ..Paragraph::default()
    };
    for (start, end, code) in [
        (7, 8, "SEQ Figure \\* ARABIC"),
        (12, 13, "NUMPAGES"),
        (15, 16, "DATE \\@ \"yyyy\""),
    ] {
        p.fields.push(Field {
            start,
            end,
            instruction: code.into(),
            span: None,
            source: None,
        });
    }
    let last = Paragraph {
        text: "end".into(),
        ..Paragraph::default()
    };
    let blocks = vec![Block::Paragraph(p), Block::Paragraph(last)];
    Engine::new_headless(DocumentTree::from_blocks(blocks))
}

#[test]
fn a_copy_of_a_field_is_brought_up_to_date_with_it() {
    let mut e = numbered();
    let own = fields(&paragraphs(&e)[0]);
    select(&mut e, (0, 0), (0, 16));
    let html = copied(&mut e);
    select(&mut e, (1, 3), (1, 3));
    ok(&mut e, Command::SplitParagraph { at: None });
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let p = paragraphs(&e);
    /* As on the page (issue #854): the document has one page, not the two it
    had when the field was brought up to date last. */
    assert_eq!(p[2].text, "Figure 3 on 1, 5");
    assert_eq!(fields(&p[2]), own);

    ok(
        &mut e,
        Command::SetRenderDate {
            year: 2027,
            month: 3,
            day: 4,
            hour: Some(5),
            minute: Some(6),
            second: None,
            utc_offset: None,
        },
    );
    ok(&mut e, Command::SelectAll);
    ok(&mut e, Command::UpdateFields);
    let p = paragraphs(&e);
    assert!(
        p[0].text.starts_with("Figure 1 on 1, 2027"),
        "{}",
        p[0].text
    );
    assert!(
        p[2].text.starts_with("Figure 2 on 1, 2027"),
        "{}",
        p[2].text
    );

    let again = reopened(&mut e);
    let after = paragraphs(&again);
    assert_eq!(fields(&after[0]), fields(&p[0]));
    assert_eq!(fields(&after[2]), fields(&p[2]));
}

/// Cut and pasted, a table of contents goes on being one, and leaves none
/// behind.
#[test]
fn a_moved_table_of_contents_is_one() {
    let texts = ["start", "Alpha", "Beta", "end"].map(String::from);
    let mut e = Engine::new_headless(DocumentTree::from_paragraphs(texts));
    for block in [1, 2] {
        ok(
            &mut e,
            Command::ApplyStyle {
                range: Some(BridgeLogicalRange {
                    start: bpos_top(block, 0),
                    end: bpos_top(block, 0),
                }),
                style_id: Some("Heading1".into()),
            },
        );
    }
    ok(
        &mut e,
        Command::InsertToc {
            at: Some(bpos_top(0, 5)),
            switches: Default::default(),
        },
    );
    let regions = |e: &Engine| {
        let regions = e.undo.current().toc_regions();
        regions
            .iter()
            .map(|r| (r.first, r.last))
            .collect::<Vec<_>>()
    };
    let texts = |e: &Engine| -> Vec<String> { paragraphs(e).into_iter().map(|p| p.text).collect() };
    assert_eq!(regions(&e), [(1, 2)], "{:?}", texts(&e));

    let end = texts(&e)[2].len() as u32;
    select(&mut e, (1, 0), (2, end));
    let html = copied(&mut e);
    let backspace = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(&mut e, backspace);
    assert_eq!(regions(&e), [], "{:?}", texts(&e));
    assert_eq!(texts(&e), ["start", "", "Alpha", "Beta", "end"]);

    select(&mut e, (4, 3), (4, 3));
    ok(&mut e, Command::SplitParagraph { at: None });
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(regions(&e), [(5, 6)], "{:?}", texts(&e));

    /* Another heading: the moved one learns of it. */
    select(&mut e, (3, 4), (3, 4));
    ok(&mut e, Command::SplitParagraph { at: None });
    ok(
        &mut e,
        Command::ApplyStyle {
            range: None,
            style_id: Some("Heading1".into()),
        },
    );
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "Gamma".into(),
        },
    );
    ok(&mut e, Command::UpdateFields);
    assert_eq!(regions(&e), [(6, 8)], "{:?}", texts(&e));
    assert!(texts(&e)[8].starts_with("Gamma\t"), "{:?}", texts(&e));
    assert_eq!(regions(&reopened(&mut e)), [(6, 8)]);
}
