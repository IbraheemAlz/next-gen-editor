//! Issue #319 — one note, one number, in the order a reader meets the notes.

use crate::*;

const MARK: char = '\u{FFFC}';

/// `"<text><mark>"` per note, the marks being references to the notes `ids`.
fn line(text: &str, ids: &[(NoteKind, u32)]) -> Block {
    let mut p = Paragraph::default();
    for (kind, id) in ids {
        p.text.push_str(text);
        let kind = match kind {
            NoteKind::Footnote => InlineKind::FootnoteRef {
                id: *id,
                custom_mark_follows: *id >= 100,
            },
            NoteKind::Endnote => InlineKind::EndnoteRef {
                id: *id,
                custom_mark_follows: false,
            },
        };
        p.inline_objects.push(InlineObject {
            at: p.text.len() as u32,
            kind,
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        p.text.push(MARK);
    }
    Block::Paragraph(p)
}

const F: NoteKind = NoteKind::Footnote;
const E: NoteKind = NoteKind::Endnote;

fn note(kind: NoteKind, id: u32) -> NoteAnchor {
    NoteAnchor { kind, id }
}

/// The text `blocks`, a note for each id up to 9, and a default footer that
/// refers to `footer`.
fn document(blocks: Vec<Block>, footer: &[(NoteKind, u32)]) -> DocumentTree {
    let mut d = DocumentTree::new();
    d.blocks = blocks.into();
    for id in 1..10 {
        d = d.with_updated_note_story(F, id, vec![line("f", &[])]);
        d = d.with_updated_note_story(E, id, vec![line("e", &[])]);
    }
    if !footer.is_empty() {
        d.footers.insert("rF".into(), vec![line("foot", footer)]);
        d.body_section.footer_refs.default = Some("rF".into());
    }
    d
}

fn shown(d: &DocumentTree, order: &[NoteAnchor]) -> Vec<(NoteKind, u32, String)> {
    let notes = d.notes_in_order(d.hidden_text(), order);
    let marks = d.number_notes(&notes);
    let mark = |r: &NoteReference| marks[&r.anchor].clone();
    notes
        .iter()
        .map(|r| (r.anchor.kind, r.anchor.id, mark(r)))
        .collect()
}

fn says(kind: NoteKind, id: u32, mark: &str) -> (NoteKind, u32, String) {
    (kind, id, mark.to_string())
}

/// A second reference shows the number of the first and uses up none.
#[test]
fn a_repeated_reference_uses_no_number() {
    let d = document(
        vec![line("a", &[(F, 1), (F, 2), (F, 1)]), line("b", &[(F, 3)])],
        &[],
    );
    assert_eq!(
        shown(&d, &[]),
        [says(F, 1, "1"), says(F, 2, "2"), says(F, 3, "3")]
    );
    let again = d.notes_asked_for_again(d.hidden_text());
    assert_eq!(again.into_iter().collect::<Vec<_>>(), [note(F, 1)]);
}

/// The pages say where a footer's notes come: behind the text of the first
/// page that shows it. Notes on no page yet follow in document order.
#[test]
fn the_pages_say_where_the_notes_of_a_footer_count() {
    let d = document(
        vec![line("a", &[(F, 1), (E, 1)]), line("b", &[(F, 2), (E, 2)])],
        &[(F, 3), (E, 3)],
    );
    assert!(d.bands_refer_to_notes());
    /* Without pages: in front of the text of its section. */
    let order = [
        says(F, 3, "1"),
        says(E, 3, "i"),
        says(F, 1, "2"),
        says(E, 1, "ii"),
        says(F, 2, "3"),
        says(E, 2, "iii"),
    ];
    assert_eq!(shown(&d, &[]), order);
    let page = [note(F, 1), note(E, 1), note(F, 3), note(E, 3)];
    let order = [
        says(F, 1, "1"),
        says(E, 1, "i"),
        says(F, 3, "2"),
        says(E, 3, "ii"),
        says(F, 2, "3"),
        says(E, 2, "iii"),
    ];
    assert_eq!(shown(&d, &page), order);
    /* Everything a footer refers to is on more than one page. */
    let again = d.notes_asked_for_again(d.hidden_text());
    assert_eq!(again, [note(F, 3), note(E, 3)].into());
}

/// Numbered anew in every section, a page two sections share does not start
/// the first one again: its footer is read behind the text of the second.
#[test]
fn a_shared_page_goes_on_counting() {
    let Block::Paragraph(mut end) = line("a", &[(F, 1), (F, 2)]) else {
        unreachable!()
    };
    let mut d = document(vec![], &[(F, 4)]);
    let mut section = d.body_section.clone();
    let props = NoteProps {
        num_restart: Some(NoteNumRestart::EachSect),
        ..Default::default()
    };
    section.footnote_props = props.clone();
    d.body_section.footnote_props = props;
    end.section_end = Some(Box::new(section));
    d.blocks = vec![
        Block::Paragraph(end),
        line("b", &[(F, 3)]),
        line("c", &[(F, 5), (F, 101)]),
    ]
    .into();
    let page = [1, 2, 3, 4].map(|id| note(F, id));
    assert_eq!(
        shown(&d, &page),
        [
            says(F, 1, "1"),
            says(F, 2, "2"),
            says(F, 3, "1"),
            says(F, 4, "2"),
            says(F, 5, "3"),
            says(F, 101, "")
        ]
    );
}

#[test]
fn without_notes_in_a_footer_the_document_says_the_order() {
    let mut d = document(vec![line("a", &[(F, 1)])], &[]);
    assert!(!d.bands_refer_to_notes());
    d.headers.insert("rH".into(), vec![line("head", &[])]);
    assert!(!d.bands_refer_to_notes());
    assert!(d.notes_asked_for_again(d.hidden_text()).is_empty());
}
