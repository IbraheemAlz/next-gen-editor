//! What a paragraph loses or gains with Track Changes on: a Backspace that
//! takes its list number or its indent (issue #867), a list that starts
//! again, and every paragraph command inside a header or a footer.

use super::review_record_tests::{
    A4, assert_reads_the_same, assert_same_package, caret, check, done, open, p, parts, save, track,
};
use super::*;
use crate::story_tab_tests::apply;
use bridge::{HeaderFooterArea as Area, ListNumbering, SelectionFormat};
use engine::RevisionKind;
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

/// An indent key in the first item of a list moves all of it, and no record
/// says how a list was: under review it is a level of that item.
#[test]
fn an_indent_key_in_a_list_changes_nothing_unrecorded() {
    let source = fixtures::settings_docx(&(p("One.") + &p("Two.")), A4, "", "");
    let mut e = open(&source);
    let kind = bridge::ListKind::Number;
    let range = Some(BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(1, 4),
    });
    done(apply(&mut e, Command::ToggleList { range, kind }));
    let source = save(&mut e);
    let before = parts(&source);
    let indent = |op| Command::FormatSelection { op };
    for (key, level) in [
        (indent(SelectionFormat::IndentMore), 1),
        (indent(SelectionFormat::IndentLess), 0),
        (Command::TabKey { shift: false }, 1),
    ] {
        let mut e = open(&source);
        track(&mut e, true);
        caret(&mut e, 0, 0);
        let lists = e.undo.current().numbering.clone();
        done(apply(&mut e, key.clone()));
        let doc = e.undo.current();
        assert_eq!(doc.numbering, lists, "{key:?}");
        let item = doc.blocks[0].as_paragraph().and_then(|p| p.list_item);
        assert_eq!(item.map(|i| i.ilvl), Some(level), "{key:?}");
        track(&mut e, false);
        done(apply(&mut e, Command::RejectAllRevisions));
        assert_same_package(&before, &parts(&save(&mut e)), "rejected");
    }
}

/// Found by `review_random_tests`: the look of a mark that an Enter made, or
/// that an Enter copied, goes with it.
#[test]
fn a_rejected_enter_leaves_the_mark_as_it_looked() {
    let source = fixtures::settings_docx(&(p("One paragraph.") + &p("Next.")), A4, "", "");
    let before = parts(&save(&mut open(&source)));
    let bold = || Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Bold,
        underline_style: None,
    };
    let enter = |e: &mut Engine| {
        caret(e, 0, 4);
        done(apply(e, Command::SplitParagraph { at: None }));
    };
    let embolden_mark = |e: &mut Engine| {
        let range = BridgeLogicalRange {
            start: bpos_top(0, 1),
            end: bpos_top(1, 1),
        };
        let caret = range.end.clone();
        done(apply(e, Command::SetSelection { range, caret }));
        done(apply(e, bold()));
    };
    for enter_first in [true, false] {
        let mut e = open(&source);
        track(&mut e, true);
        if enter_first {
            enter(&mut e);
        }
        embolden_mark(&mut e);
        if !enter_first {
            enter(&mut e);
        }
        track(&mut e, false);
        done(apply(&mut e, Command::RejectAllRevisions));
        assert_same_package(&before, &parts(&save(&mut e)), "taken back");
    }
}

/// Arabic typed over the line an Enter has just made turns the line and its
/// mark (`<w:rtl/>`, issue #852): both go with the Enter.
#[test]
fn a_rejected_enter_takes_its_right_to_left_mark_along() {
    let source = fixtures::settings_docx(&(p("One paragraph.") + &p("Next.")), A4, "", "");
    let before = parts(&save(&mut open(&source)));
    let mut e = open(&source);
    track(&mut e, true);
    caret(&mut e, 0, 1);
    done(apply(&mut e, Command::SplitParagraph { at: None }));
    let (start, end) = (bpos_top(0, 0), bpos_top(0, 1));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    done(apply(&mut e, Command::SetSelection { range, caret }));
    let text = "\u{0643}\u{062A}\u{0628}".to_string();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let mark = e.undo.stored().nth_paragraph(0).unwrap().mark_style.clone();
    assert_eq!(mark.and_then(|m| m.rtl), Some(true), "the mark turned");
    track(&mut e, false);
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_same_package(&before, &parts(&save(&mut e)), "taken back");
}

/// Bold and bold again is no change, on text and on a mark: nothing is left
/// of it, not even an explicit "not bold".
#[test]
fn a_look_that_is_back_leaves_nothing_behind() {
    let bold_first = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r></w:p>";
    let source = fixtures::settings_docx(&(p("Plain.") + bold_first), A4, "", "");
    let before = parts(&save(&mut open(&source)));
    let toggle = |e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos| {
        let caret = end.clone();
        let range = BridgeLogicalRange { start, end };
        done(apply(e, Command::SetSelection { range, caret }));
        let attr = bridge::FormattingToggle::Bold;
        let cmd = Command::ToggleFormatting {
            attr,
            underline_style: None,
        };
        done(apply(e, cmd));
    };
    let mut e = open(&source);
    track(&mut e, true);
    for _ in 0..2 {
        toggle(&mut e, bpos_top(0, 1), bpos_top(1, 0));
    }
    assert!(e.undo.stored().revision_entries().is_empty());
    assert_reads_the_same(&before, &parts(&save(&mut e)), "bold and back");
    /* The selected text is bold, so the button takes bold away: of the
    letter, and of a mark that never was. */
    toggle(&mut e, bpos_top(0, 6), bpos_top(1, 1));
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_reads_the_same(&before, &parts(&save(&mut e)), "taken back");
}

/// Only the Enter is taken back: a bold that is pending on the paragraph's own
/// mark shows as before, and is still pending.
#[test]
fn rejecting_an_enter_alone_keeps_a_pending_bold_mark() {
    let source = fixtures::settings_docx(&(p("One paragraph.") + &p("Next.")), A4, "", "");
    let bold_mark_of = |e: &mut Engine, block: u32| {
        let range = BridgeLogicalRange {
            start: bpos_top(block, 1),
            end: bpos_top(block + 1, 1),
        };
        let caret = range.end.clone();
        done(apply(e, Command::SetSelection { range, caret }));
        let attr = bridge::FormattingToggle::Bold;
        let underline_style = None;
        done(apply(
            e,
            Command::ToggleFormatting {
                attr,
                underline_style,
            },
        ));
    };
    for enter_first in [true, false] {
        let mut e = open(&source);
        track(&mut e, true);
        if !enter_first {
            bold_mark_of(&mut e, 0);
        }
        caret(&mut e, 0, 4);
        done(apply(&mut e, Command::SplitParagraph { at: None }));
        if enter_first {
            bold_mark_of(&mut e, 1);
        }
        let enter = e
            .undo
            .stored()
            .revision_entries()
            .iter()
            .find(|r| r.revision.kind == RevisionKind::Insert)
            .map(|r| r.id);
        let cmd = Command::RejectRevision {
            block: 0,
            start: 0,
            end: 0,
            revision_id: enter,
        };
        done(apply(&mut e, cmd));
        let first = e.undo.stored().nth_paragraph(0).unwrap();
        assert_eq!(first.text, "One paragraph.");
        let bold = first.mark_style.as_ref().and_then(|m| m.bold);
        assert_eq!(bold, Some(true), "enter first: {enter_first}");
        let pending: Vec<_> = first.mark_revisions.iter().map(|r| r.kind).collect();
        assert_eq!(pending, [RevisionKind::FormatChange]);
    }
}

/// Arabic typed over a whole paragraph turns it right-to-left, as without
/// review mode: what is marked as deleted is no text it keeps.
#[test]
fn a_paragraph_typed_over_in_arabic_turns() {
    let source = fixtures::settings_docx(&(p("English") + &p("Next.")), A4, "", "");
    check(&source, &|e| {
        let range = BridgeLogicalRange {
            start: bpos_top(0, 0),
            end: bpos_top(0, 7),
        };
        let caret = range.end.clone();
        done(apply(e, Command::SetSelection { range, caret }));
        let text = "\u{0646}\u{0635}".to_string();
        done(apply(e, Command::InsertText { at: None, text }));
        let doc = e.undo.stored();
        let direction = doc.nth_paragraph(0).and_then(|p| p.props.direction);
        assert_eq!(direction, Some(engine::TextDirection::Rtl));
    });
}

/// The reviewer's own Enter at the start of a paragraph, typed at and deleted
/// again: the paragraph's mark is its own one, not the bold new one.
#[test]
fn a_deleted_enter_at_the_start_leaves_the_mark_alone() {
    let bold_first = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r></w:p>";
    let source = fixtures::settings_docx(&(bold_first.to_string() + &p("Next.")), A4, "", "");
    let before = parts(&save(&mut open(&source)));
    let mut e = open(&source);
    track(&mut e, true);
    caret(&mut e, 0, 0);
    done(apply(&mut e, Command::SplitParagraph { at: None }));
    caret(&mut e, 0, 0);
    let text = "x".to_string();
    done(apply(&mut e, Command::InsertText { at: None, text }));
    let range = BridgeLogicalRange {
        start: bpos_top(0, 1),
        end: bpos_top(1, 0),
    };
    let caret = range.end.clone();
    done(apply(&mut e, Command::SetSelection { range, caret }));
    done(apply(&mut e, BACKSPACE));
    assert_eq!(e.undo.stored().nth_paragraph(0).unwrap().text, "xBold");
    done(apply(&mut e, Command::RejectAllRevisions));
    assert_reads_the_same(&before, &parts(&save(&mut e)), "taken back");
}

/// Text marked as deleted is no text a paragraph keeps, however the deletions
/// lie: apart, over each other, in any order, any number of them.
#[test]
fn deleted_text_is_no_text_a_paragraph_keeps() {
    let deleted = |text: &str, stretches: &[(u32, u32)]| engine::Paragraph {
        text: text.into(),
        revisions: stretches
            .iter()
            .map(|&(start, end)| engine::Revision {
                start,
                end,
                kind: RevisionKind::Delete,
                author: "a".into(),
                date: String::new(),
                id: None,
                prev_attrs: None,
                move_name: None,
            })
            .collect(),
        ..Default::default()
    };
    type Stretches = &'static [(u32, u32)];
    let cases: [(Stretches, usize, bool); 8] = [
        (&[], 0, false),
        (&[(0, 8)], 0, true),
        (&[(0, 7)], 0, false),
        (&[(6, 8), (0, 2), (3, 5)], 0, true),
        (&[(0, 8), (1, 2)], 0, true),
        (&[(3, 4), (0, 2)], 0, false),
        (&[(6, 8)], 5, true),
        (&[(6, 8)], 4, false),
    ];
    for (stretches, from, none_left) in cases {
        let para = deleted("ab cd ef", stretches);
        assert_eq!(keeps_no_text(&para, from), none_left, "{stretches:?}");
    }
    let many: Vec<(u32, u32)> = (0..100_000).map(|i| (i, i + 1)).collect();
    let long = "a".repeat(many.len());
    assert!(keeps_no_text(&deleted(&long, &many), 0));
}

/// Issue #1204 — a change that is rejected after the file was opened again
/// leaves nothing of a style, or of the document's defaults, on the line as
/// its own: a later change of the style reaches it.
#[test]
fn a_change_rejected_after_a_reopen_leaves_nothing_of_the_style() {
    let styles = "<w:docDefaults><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"160\" w:line=\"278\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
         </w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
         <w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:before=\"360\" w:after=\"80\"/>\
         <w:ind w:left=\"720\"/></w:pPr></w:style>";
    let lines = [
        p("Plain."),
        styled("<w:pStyle w:val=\"Heading1\"/>", "A heading."),
        styled("<w:bidi/>", "\u{0646}\u{0635}"),
    ];
    let source = fixtures::docx_with_styles(&lines.concat(), styles);
    let gaps = |before_pt, after_pt| Command::SetParagraphSpacing {
        range: None,
        before_pt,
        after_pt,
    };
    let double = Command::SetLineSpacing {
        range: None,
        multiplier: 2.0,
    };
    let indent = Command::FormatSelection {
        op: SelectionFormat::IndentMore,
    };
    let everywhere = [double, gaps(None, Some(0.0)), indent];
    let every_line = (0..3).flat_map(|block| everywhere.iter().map(move |cmd| (block, cmd)));
    let above_the_heading = gaps(Some(0.0), None);
    for (block, cmd) in every_line.chain([(1, &above_the_heading)]) {
        check(&source, &|e| {
            caret(e, block, 1);
            done(apply(e, cmd.clone()));
        });
    }
}
