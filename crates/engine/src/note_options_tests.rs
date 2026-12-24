//! Issue #1339 — how notes are numbered, chosen for a section or for the whole
//! document.

use crate::*;

const F: NoteKind = NoteKind::Footnote;

fn numbering(format: PageNumFormat, start: u32, restart: NoteNumRestart) -> NoteNumbering {
    NoteNumbering {
        format,
        pattern: None,
        start,
        restart,
    }
}

fn arabic_digits() -> NoteNumbering {
    NoteNumbering {
        pattern: Some(ARABIC_DIGITS.into()),
        ..NoteNumbering::usual(F)
    }
}

/// `sections` sections of one paragraph with two footnotes each.
fn document(sections: u32) -> DocumentTree {
    let mut d = DocumentTree::new();
    let line = |s: u32| {
        let mut p = Paragraph::default();
        for n in 1..=2 {
            p.text.push('a');
            p.inline_objects.push(InlineObject {
                at: p.text.len() as u32,
                kind: InlineKind::FootnoteRef {
                    id: s * 2 + n,
                    custom_mark_follows: false,
                },
                anchor: None,
                source_xml: None,
                drawing: None,
                look: None,
            });
            p.text.push('\u{FFFC}');
        }
        if s + 1 < sections {
            p.section_end = Some(Box::new(SectionProps::default()));
        }
        Block::Paragraph(p)
    };
    d.blocks = (0..sections).map(line).collect();
    d
}

fn marks(d: &DocumentTree) -> Vec<String> {
    let notes = d.notes_in_order(d.hidden_text(), &[]);
    let marks = d.number_notes(&notes);
    notes.iter().map(|r| marks[&r.anchor].clone()).collect()
}

fn at(block: u32) -> SectionScope {
    LogicalPos::new(BlockPath::top(block), 0).into()
}

fn set(d: &DocumentTree, scope: SectionScope, wanted: &NoteNumbering) -> DocumentTree {
    let next = d.try_set_note_numbering(&scope, F, wanted, false);
    let next = next.expect("a change");
    let again = next.try_set_note_numbering(&scope, F, wanted, false);
    assert!(again.is_none(), "it is so already");
    next
}

#[test]
fn one_section_is_numbered_apart() {
    let d = document(3);
    assert_eq!(marks(&d), ["1", "2", "3", "4", "5", "6"]);
    let wanted = numbering(PageNumFormat::UpperRoman, 1, NoteNumRestart::EachSect);
    let next = set(&d, at(1), &wanted);
    assert_eq!(marks(&next)[2..4], ["I", "II"]);
    assert!(next.footnote_props.is_empty());
    let sections = next.effective_sections();
    let says: Vec<bool> = sections
        .iter()
        .map(|s| !s.footnote_props.is_empty())
        .collect();
    assert_eq!(says, [false, true, false]);
    /* What Word does anyway stays unsaid. */
    let usual = NoteNumbering::usual(F);
    let same = d.try_set_note_numbering(&at(1), F, &usual, false);
    assert!(same.is_none());
}

/// Both places a file has for it say the same.
#[test]
fn the_whole_document_says_it_in_every_section_and_for_all() {
    let mut d = document(2);
    d.body_section.footnote_props = NoteProps {
        position: Some(NotePosition::BeneathText),
        num_format: Some(PageNumFormat::LowerLetter),
        ..NoteProps::default()
    };
    let next = set(&d, SectionScope::Document, &arabic_digits());
    assert_eq!(marks(&next), ["١", "٢", "٣", "٤"]);
    let digits = NoteProps {
        num_format: Some(PageNumFormat::Decimal),
        num_pattern: Some(ARABIC_DIGITS.into()),
        ..NoteProps::default()
    };
    assert_eq!(next.footnote_props, digits);
    let sections = next.effective_sections();
    assert_eq!(sections[0].footnote_props, digits);
    let beneath = NoteProps {
        position: Some(NotePosition::BeneathText),
        ..digits
    };
    assert_eq!(sections[1].footnote_props, beneath);
    assert_eq!(next.endnote_props, d.endnote_props);
    /* A format of a section's own stands in front of the document's pattern. */
    let latin = numbering(PageNumFormat::Decimal, 1, NoteNumRestart::Continuous);
    assert_eq!(marks(&set(&next, at(1), &latin)), ["١", "٢", "3", "4"]);
}

/// Only a section has a record to be rejected by.
#[test]
fn a_reviewed_choice_is_the_sections_alone() {
    let d = document(2);
    let wanted = numbering(PageNumFormat::Decimal, 5, NoteNumRestart::Continuous);
    let next = d.try_set_note_numbering(&SectionScope::Document, F, &wanted, true);
    let next = next.expect("a change");
    assert_eq!(marks(&next), ["5", "6", "7", "8"]);
    assert!(next.footnote_props.is_empty());
    let review = ReviewStamp {
        author: "Ada",
        date: "2026-12-24T09:00:00Z",
    };
    let recorded = next.settle_section_changes(&d, Some(review));
    let rejected = recorded.resolve_all_revisions(false);
    assert_eq!(marks(&rejected), ["1", "2", "3", "4"]);
    assert_eq!(rejected.effective_sections(), d.effective_sections());
}
