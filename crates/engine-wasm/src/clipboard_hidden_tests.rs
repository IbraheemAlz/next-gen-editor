//! Issue #914 — a cut takes hidden text out with the passage, and the paste
//! of that cut brings it back; nobody else is told of it.

use super::*;
use engine::{Block, Paragraph, StyleRun};

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    e.check_invariants_for_fuzzing().expect("invariants");
    evt
}

fn hidden() -> SpanStyle {
    SpanStyle {
        vanish: Some(true),
        ..SpanStyle::default()
    }
}

/// `text` with the bytes `lo..hi` hidden.
fn paragraph(text: &str, lo: u32, hi: u32) -> Paragraph {
    let spans = (lo < hi).then(|| StyleRun {
        start: lo,
        end: hi,
        style: hidden(),
    });
    Paragraph {
        text: text.into(),
        spans: spans.into_iter().collect(),
        ..Paragraph::default()
    }
}

fn engine(paragraphs: Vec<Paragraph>) -> Engine {
    let blocks: Vec<Block> = paragraphs.into_iter().map(Block::Paragraph).collect();
    Engine::new_headless(DocumentTree::from_blocks(blocks))
}

fn select(e: &mut Engine, from: (u32, u32), to: (u32, u32)) {
    let range = BridgeLogicalRange {
        start: bpos_top(from.0, from.1),
        end: bpos_top(to.0, to.1),
    };
    let caret = range.end.clone();
    ok(e, Command::SetSelection { range, caret });
}

/// What a copy says to everyone, and what it keeps for this editor.
fn copied(e: &mut Engine) -> (String, String, Option<String>) {
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(true),
    };
    match ok(e, copy) {
        Event::ClipboardPayload {
            plain,
            html,
            own_html,
            docx_fragment,
            ..
        } => {
            let docx = format_docx::read_docx(&docx_fragment).expect("a fragment");
            let everywhere = format!("{plain}{html}{:?}", docx.document.blocks);
            assert!(!everywhere.contains("SECRET"), "{everywhere}");
            (plain, html, own_html)
        }
        other => panic!("{other:?}"),
    }
}

/// The text of every paragraph, what is hidden of it in brackets, and `~`
/// for a hidden mark.
fn shape(e: &Engine) -> Vec<String> {
    let doc = e.undo.current();
    let rules = doc.hidden_text();
    let show = |p: &Paragraph| {
        let mut out = String::new();
        let mut at = 0;
        for (lo, hi) in rules.ranges(p) {
            out.push_str(&p.text[at..lo as usize]);
            out.push_str(&format!("[{}]", &p.text[lo as usize..hi as usize]));
            at = hi as usize;
        }
        out.push_str(&p.text[at..]);
        if rules.mark(p) {
            out.push('~');
        }
        out
    };
    doc.blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .map(show)
        .collect()
}

#[test]
fn a_cut_and_its_paste_keep_the_hidden_text() {
    let mut middle = paragraph("SECRET too", 0, 10);
    middle.mark_style = Some(Box::new(hidden()));
    let mut e = engine(vec![
        paragraph("one SECRET two", 4, 11),
        middle,
        paragraph("three", 0, 0),
        paragraph("end", 0, 0),
    ]);
    let before = shape(&e);
    assert_eq!(
        before,
        ["one [SECRET ]two", "[SECRET too]~", "three", "end"]
    );

    select(&mut e, (0, 0), (2, 5));
    let (plain, _, own) = copied(&mut e);
    assert_eq!(plain, "one two\nthree");
    let own = own.expect("something is hidden");
    let backspace = Command::DeleteAtCaret {
        forward: false,
        by_word: false,
    };
    ok(&mut e, backspace);
    assert_eq!(shape(&e), ["", "end"]);
    ok(
        &mut e,
        Command::PasteHtml {
            html: own,
            media: Vec::new(),
        },
    );
    assert_eq!(shape(&e), before);
    ok(&mut e, Command::Undo);
    assert_eq!(shape(&e), ["", "end"], "one step");
}

#[test]
fn a_copy_that_hides_nothing_keeps_nothing_back() {
    let mut e = engine(vec![paragraph("one SECRET two", 4, 11)]);
    select(&mut e, (0, 0), (0, 3));
    assert_eq!(copied(&mut e).2, None);
    /* Hidden text at an end of the selection is not in it, and a cut leaves
    it (#857). */
    select(&mut e, (0, 0), (0, 14));
    assert!(copied(&mut e).2.is_some());
}

/// Hidden by its paragraph style: the copy names the style.
#[test]
fn text_a_style_hides_comes_back_hidden() {
    let mut doc = DocumentTree::from_blocks(vec![
        Block::Paragraph(paragraph("one", 0, 0)),
        Block::Paragraph(Paragraph {
            style_id: Some("Quiet".into()),
            ..paragraph("SECRET", 0, 0)
        }),
        Block::Paragraph(paragraph("two", 0, 0)),
    ]);
    doc.styles.insert(
        "Quiet".into(),
        engine::ParagraphStyle {
            id: "Quiet".into(),
            name: "Quiet".into(),
            run: hidden(),
            ..Default::default()
        },
    );
    let mut e = Engine::new_headless(doc);
    let before = shape(&e);
    assert_eq!(before, ["one", "[SECRET]~", "two"]);
    select(&mut e, (0, 0), (2, 3));
    let own = copied(&mut e).2.expect("something is hidden");
    ok(
        &mut e,
        Command::PasteHtml {
            html: own,
            media: Vec::new(),
        },
    );
    assert_eq!(shape(&e), before);
}

/// Spacing, scale and raised text are what a copy keeps (issue #855), and
/// what Word's own markup says.
#[test]
fn spacing_scale_and_position_cross() {
    let look = SpanStyle {
        advanced: engine::CharAdvanced {
            spacing_twips: Some(60),
            scale_pct: Some(150),
            position_half_pt: Some(12),
        },
        ..SpanStyle::default()
    };
    let mut p = paragraph("wide", 0, 0);
    p.spans.push(StyleRun {
        start: 0,
        end: 4,
        style: look.clone(),
    });
    let mut e = engine(vec![p]);
    select(&mut e, (0, 0), (0, 4));
    let html = copied(&mut e).1;
    let word = "<p class=MsoNormal><span style='letter-spacing:3.0pt;position:relative;\
                top:-6.0pt;mso-text-raise:6.0pt;mso-font-width:150%'>wide</span></p>";
    for html in [html.as_str(), word] {
        let mut e = engine(vec![paragraph("", 0, 0)]);
        ok(
            &mut e,
            Command::PasteHtml {
                html: html.into(),
                media: Vec::new(),
            },
        );
        let doc = e.undo.current();
        let p = doc.blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.spans[0].style.advanced, look.advanced, "{html}");
    }
    /* Issue #1039 — a width out of range says nothing, as in a file. */
    for odd in ["0%", "601%", "NaN%"] {
        let mut e = engine(vec![paragraph("", 0, 0)]);
        let html = word.replace("150%", odd);
        ok(
            &mut e,
            Command::PasteHtml {
                html,
                media: Vec::new(),
            },
        );
        let doc = e.undo.current();
        let p = doc.blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.spans[0].style.advanced.scale_pct, None, "{odd}");
    }
}

/// Issue #1039 — text a file holds at half a point, which no tool sets, keeps
/// its size on the way through the clipboard.
#[test]
fn half_a_point_crosses() {
    let mut p = paragraph("tiny", 0, 0);
    p.spans.push(StyleRun {
        start: 0,
        end: 4,
        style: SpanStyle {
            font_size: Some(0.5),
            ..SpanStyle::default()
        },
    });
    let mut e = engine(vec![p]);
    select(&mut e, (0, 0), (0, 4));
    let html = copied(&mut e).1;
    let mut e = engine(vec![paragraph("", 0, 0)]);
    ok(
        &mut e,
        Command::PasteHtml {
            html: html.clone(),
            media: Vec::new(),
        },
    );
    let doc = e.undo.current();
    let p = doc.blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.style_at(0).font_size, Some(0.5), "{html}");
}
