//! Issue #1352 — a copied "Text Wrapping" break is one where it is pasted, and
//! no other line break becomes one.

use super::review_record_tests::{A4, check, done, open, p, parts, save};
use super::story_tab_tests::apply;
use super::*;
use format_docx::test_fixtures as fixtures;

/// The break as Word writes it.
const ALL: &str = r#"<w:br w:type="textWrapping" w:clear="all"/>"#;

/// `beside`, a break that clears, `below`, a line break, `last`; a paragraph.
fn source() -> Vec<u8> {
    let t = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
    let body = format!(
        "<w:p>{}<w:r>{ALL}</w:r>{}<w:r><w:br/></w:r>{}</w:p>{}",
        t("beside"),
        t("below"),
        t("last"),
        p("Behind it")
    );
    fixtures::settings_docx(&body, A4, "", "")
}

const FIRST: ((u32, u32), (u32, u32)) = ((0, 0), (0, 21));

/// The copy of `from..to`: its HTML, and the document in its `.docx` flavour.
fn copied(e: &mut Engine, (from, to): ((u32, u32), (u32, u32))) -> (String, String) {
    let (start, end) = (bpos_top(from.0, from.1), bpos_top(to.0, to.1));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    done(apply(e, Command::SetSelection { range, caret }));
    let include_docx = Some(true);
    match apply(e, Command::GetSelectionAsClipboard { include_docx }) {
        Event::ClipboardPayload {
            html,
            docx_fragment,
            ..
        } => (html, parts(&docx_fragment)["word/document.xml"].clone()),
        other => panic!("{other:?}"),
    }
}

fn paste(e: &mut Engine, at: BridgeLogicalPos, html: &str) {
    let caret = at.clone();
    let range = BridgeLogicalRange {
        start: at.clone(),
        end: at,
    };
    done(apply(e, Command::SetSelection { range, caret }));
    done(apply(
        e,
        Command::PasteHtml {
            html: html.into(),
            media: Vec::new(),
        },
    ));
    #[cfg(feature = "fuzz-native")]
    e.check_invariants_for_fuzzing().expect("invariants");
}

/// How many breaks the saved document has: those that clear, the others.
fn breaks(e: &mut Engine) -> (usize, usize) {
    let body = &parts(&save(e))["word/document.xml"];
    (body.matches(ALL).count(), body.matches("<w:br/>").count())
}

#[test]
fn a_copied_text_wrapping_break_is_one_where_it_is_pasted() {
    for at in [bpos_top(1, 6), bpos_top(1, 0), bpos_top(0, 3)] {
        let mut e = open(&source());
        let (html, docx) = copied(&mut e, FIRST);
        let clearing = "<br clear=\"all\" style=\"mso-special-character:line-break\">";
        assert!(html.contains(&format!("{clearing}below<br>last")), "{html}");
        assert!(docx.contains(ALL), "{docx}");
        paste(&mut e, at.clone(), &html);
        assert_eq!(breaks(&mut e), (2, 2), "{at:?}");
        done(apply(&mut e, Command::Undo));
        assert_eq!(breaks(&mut e), (1, 1), "{at:?}");

        let mut other = open(&fixtures::settings_docx(&p("Another letter"), A4, "", ""));
        paste(&mut other, bpos_top(0, 7), &html);
        assert_eq!(breaks(&mut other), (1, 1));
        let mut again = open(&save(&mut other));
        assert_eq!(breaks(&mut again), (1, 1));
        let first = again.undo.current().blocks[0].as_paragraph().unwrap();
        let clears = [(13, engine::BreakClear::All)];
        assert_eq!(first.clearing_breaks(), clears);
    }
}

/// Of two paragraphs, and without the break itself.
#[test]
fn it_goes_with_its_own_character() {
    let mut e = open(&source());
    let (html, _) = copied(&mut e, ((0, 6), (1, 6)));
    paste(&mut e, bpos_top(1, 9), &html);
    assert_eq!(breaks(&mut e), (2, 2));

    let mut e = open(&source());
    let (html, docx) = copied(&mut e, ((0, 9), (0, 21)));
    assert!(!html.contains("clear") && !docx.contains(ALL), "{html}");
    paste(&mut e, bpos_top(1, 9), &html);
    assert_eq!(breaks(&mut e), (1, 2));
}

#[test]
fn review_mode_records_a_pasted_one_like_any_text() {
    check(&source(), &|e| {
        let (html, _) = copied(e, FIRST);
        paste(e, bpos_top(1, 6), &html);
    });
}
