//! What a paragraph loses or gains with Track Changes on: a Backspace that
//! takes its list number or its indent (issue #867), a list that starts
//! again, and every paragraph command inside a header or a footer.

use super::review_record_tests::{A4, caret, check, done, open, p, save};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{HeaderFooterArea as Area, ListNumbering, SelectionFormat};
use format_docx::test_fixtures as fixtures;

const BACKSPACE: Command = Command::DeleteAtCaret {
    forward: false,
    by_word: false,
};

/// A paragraph with these properties.
fn styled(ppr: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// Backspace at the start of top-level paragraph `block`.
fn backspace(block: u32) -> impl Fn(&mut Engine) {
    move |e| {
        caret(e, block, 0);
        done(apply(e, BACKSPACE));
    }
}

#[test]
fn a_backspace_that_takes_a_number_is_recorded() {
    /* The first, a middle and the last item: the items below count anew. */
    for block in [0, 1, 4] {
        check(&fixtures::shared_abstract_docx(), &backspace(block));
        check(&fixtures::rich_numbering_docx(), &backspace(block));
    }
}

#[test]
fn a_backspace_that_takes_an_indent_is_recorded() {
    let body = [
        p("Before."),
        styled("<w:ind w:left=\"1440\"/>", "Two stops in."),
        styled("<w:ind w:left=\"300\" w:right=\"200\"/>", "A little."),
        p("After."),
    ];
    let source = fixtures::settings_docx(&body.concat(), A4, "", "");
    for block in [1, 2] {
        check(&source, &backspace(block));
    }
}

#[test]
fn a_list_that_starts_again_or_goes_on_is_recorded() {
    let source = fixtures::shared_abstract_docx();
    let number = |block: u32, mode: ListNumbering| {
        move |e: &mut Engine| {
            let at = caret(e, block, 0);
            let at = Some(at);
            done(apply(e, Command::SetListNumbering { at, mode }));
        }
    };
    check(&source, &number(1, ListNumbering::Restart));
    check(&source, &number(4, ListNumbering::Continue));
}

/// Enter in an empty item leaves the list instead of making another.
#[test]
fn enter_that_leaves_a_list_is_recorded() {
    let item = |text: &str| {
        let list = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>";
        styled(list, text)
    };
    let body = item("One") + &item("").replace("<w:r><w:t></w:t></w:r>", "") + &p("After.");
    let numbering = fixtures::SHARED_ABSTRACT_NUMBERING_XML;
    check(&fixtures::list_document(&body, numbering), &|e| {
        caret(e, 1, 0);
        done(apply(e, Command::SplitParagraph { at: None }));
    });
}

/// "Tracked changes only": what Backspace takes away can be given back.
#[test]
fn a_protected_document_records_the_backspace() {
    let body = styled("<w:ind w:left=\"720\"/>", "Indented.") + &p("Plain.");
    let edit = "<w:documentProtection w:edit=\"trackedChanges\" w:enforcement=\"1\"/>";
    let mut e = open(&fixtures::protected_docx(&body, edit));
    backspace(0)(&mut e);
    let indent = |e: &Engine| {
        let doc = e.undo.stored();
        let para = doc.nth_paragraph(0).expect("a paragraph");
        (para.props.indent.start_twips, para.props_change().is_some())
    };
    assert_eq!(indent(&e), (0, true));
    let mut again = open(&save(&mut e));
    assert_eq!(indent(&again), (0, true), "saved and read back");
    /* Protected: the change can be listed, not decided. */
    let evt = apply(&mut again, Command::RejectAllRevisions);
    assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// A header records its paragraphs as the body does.
#[test]
fn a_headers_paragraphs_are_recorded() {
    let source = fixtures::page_margins_docx(1440, 1440, 2, 2);
    let commands = [
        Command::SetParagraphAlign {
            range: None,
            align: bridge::Alignment::End,
        },
        Command::SetLineSpacing {
            range: None,
            multiplier: 2.0,
        },
        Command::SetParagraphIndent {
            range: None,
            start_pt: Some(36.0),
            end_pt: Some(0.0),
            first_line_pt: Some(0.0),
        },
        Command::ToggleList {
            range: None,
            kind: bridge::ListKind::Bullet,
        },
        Command::FormatSelection {
            op: SelectionFormat::IndentMore,
        },
    ];
    /* Arabic pasted as a paragraph of its own turns it right-to-left. */
    let text = " and\n\u{0646}\u{0635} \u{0639}\u{0631}\u{0628}\u{064A}".to_string();
    let commands = commands.into_iter().chain([Command::PastePlain { text }]);
    for cmd in commands {
        for area in [Area::Header, Area::Footer] {
            check(&source, &|e| {
                let (page, slot) = (0, None);
                done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
                caret(e, 1, 3);
                done(apply(e, cmd.clone()));
            });
        }
    }
}
