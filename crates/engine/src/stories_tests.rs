//! Issue #368 — the document's stories and the revisions in them: which
//! stories there are and in what order, how a decision reaches each, and
//! what it leaves alone. (Recording in a story is the editor's:
//! `engine-wasm` `tracked_story_tests`.)

use super::*;
use crate::{
    LogicalPos, Paragraph, Revision, RevisionKind, RevisionSlot, SectionProps, TextBoxStory,
};

fn rev(start: u32, end: u32, kind: RevisionKind) -> Revision {
    Revision {
        start,
        end,
        ..crate::tracked::mark_change(kind, "Bob", "2026-12-24T00:00:00Z")
    }
}

/// `text` with bytes `[start, end)` changed by Bob.
fn changed(text: &str, start: u32, end: u32, kind: RevisionKind) -> Block {
    let mut p = Paragraph {
        text: text.to_string(),
        ..Default::default()
    };
    p.revisions = vec![rev(start, end, kind)];
    Block::Paragraph(p)
}

fn plain(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.to_string(),
        ..Default::default()
    })
}

/// `text` with an object of `kind` in front of it.
fn anchored(text: &str, kind: InlineKind) -> Block {
    let mut p = Paragraph {
        text: format!("\u{FFFC}{text}"),
        ..Default::default()
    };
    p.inline_objects = vec![InlineObject {
        at: 0,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    }];
    Block::Paragraph(p)
}

fn text_box(body: Vec<Block>) -> InlineKind {
    InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story: Box::new(TextBoxStory {
            body,
            ..Default::default()
        }),
    }
}

fn footnote_ref(id: u32) -> InlineKind {
    InlineKind::FootnoteRef {
        id,
        custom_mark_follows: false,
    }
}

fn inserted(text: &str) -> Block {
    changed(text, 0, text.len() as u32, RevisionKind::Insert)
}

/// Two sections; headers `h2` (the first section's) and `h1` (the last
/// one's) and `h0`, which nothing refers to; a footer; footnotes 7 then 3
/// in reference order and 5, whose reference is gone; a text box in the
/// body holding another, one in the footer. Every story is one inserted
/// word.
fn every_story() -> DocumentTree {
    let nested = anchored("outer", text_box(vec![inserted("inner")]));
    let mut first = anchored("one", footnote_ref(7));
    if let Block::Paragraph(p) = &mut first {
        let mut section = SectionProps::default();
        section.header_refs.default = Some("h2".into());
        p.section_end = Some(Box::new(section));
    }
    let mut doc = DocumentTree::from_blocks([
        first,
        anchored("two", footnote_ref(3)),
        anchored("three", text_box(vec![nested, inserted("beside")])),
        inserted("body"),
    ]);
    doc.body_section.header_refs.default = Some("h1".into());
    doc.body_section.footer_refs.default = Some("f1".into());
    for rid in ["h0", "h1", "h2"] {
        doc = doc.with_updated_header_part(rid, vec![inserted(rid)]);
    }
    let foot = anchored("foot", text_box(vec![inserted("boxed foot")]));
    doc = doc.with_updated_footer_part("f1", vec![foot]);
    for id in [3, 5, 7] {
        let note = vec![inserted(&format!("note {id}"))];
        doc = doc.with_updated_note_story(NoteKind::Footnote, id, note);
    }
    doc
}

fn covered(doc: &DocumentTree) -> Vec<String> {
    doc.revision_entries()
        .iter()
        .map(|e| {
            let (s, t) = (e.revision.start as usize, e.revision.end as usize);
            e.paragraph.expect("a paragraph").text[s..t].to_string()
        })
        .collect()
}

#[test]
fn stories_are_listed_body_first_then_in_reading_order() {
    let doc = every_story();
    assert_eq!(
        covered(&doc),
        [
            "body",
            "beside",
            "inner",
            "h2",
            "h1",
            "h0",
            "boxed foot",
            "note 7",
            "note 3",
        ],
        "an unreferenced note is painted nowhere and not saved: not listed"
    );
    let refs = doc.story_refs();
    assert!(refs[0].is_body());
    /* Every address reads its own story back. */
    for (at, blocks) in doc.stories() {
        let read = doc.story_blocks(&at).expect("the story");
        assert_eq!(read.len(), blocks.len(), "{at:?}");
    }
}

#[test]
fn accept_and_reject_all_reach_every_story() {
    let doc = every_story();
    for accept in [true, false] {
        let done = doc.resolve_all_revisions(accept);
        assert!(!done.has_revisions(), "accept = {accept}");
        for (at, blocks) in doc.stories() {
            let after = done.story_blocks(&at).expect("the story");
            for (was, now) in blocks.iter().zip(&after) {
                let (was, now) = (was.as_paragraph().unwrap(), now.as_paragraph().unwrap());
                let want = if accept || was.revisions.is_empty() {
                    was.text.as_str()
                } else {
                    ""
                };
                assert_eq!(now.text, want, "{at:?} accept = {accept}");
            }
        }
        /* The unreferenced note is not this document's any more. */
        assert!(
            !done.note_stories(NoteKind::Footnote)[&5].body[0]
                .as_paragraph()
                .unwrap()
                .revisions
                .is_empty()
        );
    }
}

/// One decision touches one story: the others keep their changes AND their
/// clean flags, so their parts are saved byte for byte.
#[test]
fn one_decision_leaves_the_other_stories_alone() {
    let mut doc = every_story();
    doc.hf_dirty = Default::default();
    doc.notes_dirty = Default::default();
    let entries = doc.revision_entries();
    let header = StoryRef::of(StoryRoot::Header("h1".into()));
    let entry = entries.iter().find(|e| e.at.story == header).expect("h1");
    let (id, at) = (entry.id, entry.at.clone());
    assert_eq!(doc.revision_by_id(id), Some(at.clone()));
    let done = doc.resolve_revision(&at, false).expect("resolved");
    assert_eq!(done.headers["h1"][0].as_paragraph().unwrap().text, "");
    assert_eq!(done.revision_entries().len(), entries.len() - 1);
    assert_eq!(done.hf_dirty.headers.iter().collect::<Vec<_>>(), ["h1"]);
    assert!(done.hf_dirty.footers.is_empty());
    assert_eq!(done.notes_dirty, Default::default());
    /* The other changes keep their ids. */
    for e in entries.iter().filter(|e| e.id != id) {
        assert_eq!(done.revision_by_id(e.id), Some(e.at.clone()));
    }
    assert!(done.resolve_revision(&at, false).is_none(), "gone");
}

/// The body's ids do not depend on what the other stories hold, and the
/// same change in two stories is two ids.
#[test]
fn ids_name_the_story() {
    let word = || vec![inserted("same")];
    let body = DocumentTree::from_blocks(word());
    let alone = body.revision_entries()[0].id;
    let doc = body
        .with_updated_header_part("h", word())
        .with_updated_footer_part("f", word());
    let ids: Vec<u32> = doc.revision_entries().iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(ids[0], alone);
    let without_header = body.with_updated_footer_part("f", word());
    assert_eq!(without_header.revision_entries()[1].id, ids[2]);
}

/// A text box in a paragraph whose own change moves the box's anchor: both
/// resolve, the box keeps its story.
#[test]
fn a_moved_anchor_keeps_its_story() {
    let mut host = anchored("host", text_box(vec![inserted("boxed")]));
    if let Block::Paragraph(p) = &mut host {
        p.text.insert_str(0, "gone ");
        p.inline_objects[0].at = 5;
        p.revisions = vec![rev(0, 5, RevisionKind::Delete)];
    }
    let done = DocumentTree::from_blocks([host]).resolve_all_revisions(true);
    let p = done.nth_paragraph(0).unwrap();
    assert_eq!(
        (p.text.as_str(), p.inline_objects[0].at),
        ("\u{FFFC}host", 0)
    );
    let boxed = done.text_box_at(&BlockPath::top(0), 0).expect("the box");
    assert_eq!(boxed.body[0].as_paragraph().unwrap().text, "boxed");
    assert!(!done.has_revisions());
}

/// The two halves of a tracked move in two stories resolve together.
#[test]
fn a_move_between_stories_resolves_whole() {
    let half = |kind| {
        let mut b = changed("moved", 0, 5, kind);
        if let Block::Paragraph(p) = &mut b {
            p.revisions[0].move_name = Some("move1".into());
        }
        b
    };
    let doc = DocumentTree::from_blocks([half(RevisionKind::MoveFrom)])
        .with_updated_header_part("h", vec![half(RevisionKind::MoveTo)]);
    let text = |d: &DocumentTree| {
        let head = d.headers["h"][0].as_paragraph().unwrap().text.clone();
        (d.paragraph_text(0).unwrap().to_string(), head)
    };
    for at in doc.revision_entries().iter().map(|e| &e.at) {
        let accepted = doc.resolve_revision(at, true).expect("accepted");
        assert_eq!(text(&accepted), (String::new(), "moved".into()));
        assert!(!accepted.has_revisions());
        let rejected = doc.resolve_revision(at, false).expect("rejected");
        assert_eq!(text(&rejected), ("moved".into(), String::new()));
    }
}

/// Writing a story back keeps what its paragraphs carry: the tracked mark
/// and the block-level envelope of a content control used to be stripped on
/// every edit of a header. Only a section marker has no place there.
#[test]
fn a_story_keeps_its_marks_and_envelopes() {
    let mut p = Paragraph {
        text: "in a control".into(),
        ..Default::default()
    };
    p.mark_revisions = vec![rev(0, 0, RevisionKind::Insert)];
    p.body_xml = Some(Box::default());
    p.section_end = Some(Box::default());
    let doc = DocumentTree::from_text("body")
        .with_updated_header_part("h", vec![Block::Paragraph(p), plain("next")]);
    let kept = doc.headers["h"][0].as_paragraph().unwrap();
    assert_eq!(kept.mark_revisions.len(), 1);
    assert!(kept.body_xml.is_some());
    assert!(kept.section_end.is_none());
    /* A copy ("Link to Previous" off) is new content, its pending changes
    included, and knows the part whose relationships its markup names. */
    let (copied, rid) = doc.with_copied_part(true, "h");
    let copy = copied.headers[&rid][0].as_paragraph().unwrap();
    assert_eq!(copy.mark_revisions.len(), 1);
    assert!(copy.body_xml.is_none());
    let (again, second) = copied.with_copied_part(true, &rid);
    let from: Vec<_> = again.copied_from(&second).collect();
    assert_eq!(from, [rid.as_str(), "h"]);
    /* And the mark resolves: the two paragraphs are one again. */
    let done = doc.resolve_all_revisions(false);
    assert_eq!(done.headers["h"].len(), 1);
}

/// A story is edited as a tree of its own: what the stories of a document
/// share is there, and comes back with what the edit added to it.
#[test]
fn a_story_edit_brings_back_what_it_added_to_the_document() {
    let grid = crate::builtin_table_styles::TABLE_GRID;
    let other = "ListTable3-Accent2";
    let doc = every_story().with_table_style(grid).expect("a built-in");
    for at in doc.story_refs().into_iter().skip(1) {
        let tree = doc.story_tree(&at).expect("the story");
        assert!(tree.table_styles.contains_key(grid), "{at:?}");
        let mut edited = tree.with_table_style(other).expect("a built-in");
        edited.numbering_mut().dirty = true;
        let out = doc.with_story_edit(&at, &edited).expect("written");
        assert!(out.table_styles.contains_key(grid), "{at:?}");
        assert!(out.table_styles.contains_key(other), "{at:?}");
        assert!(out.styles_dirty && out.numbering.dirty, "{at:?}");
        assert_eq!(out.story_refs(), doc.story_refs(), "{at:?}");
        /* An emptied story keeps a paragraph: the caret's home. */
        edited.blocks.clear();
        let out = doc.with_story_edit(&at, &edited).expect("written");
        assert_eq!(out.story_blocks(&at).expect("the story").len(), 1);
    }
}

/// Issue #809 — a table or a picture in a story has the room the story has:
/// the text area of the section that shows it (its columns are the body's and,
/// issue #1176, its notes'), or the width a text box leaves between its insets.
#[test]
fn a_story_is_as_wide_as_it_is_shown() {
    let mut doc = every_story();
    let page = |width: f32| PageGeometry {
        width,
        margin_left: 50.0,
        margin_right: 50.0,
        ..PageGeometry::a4()
    };
    if let Some(Block::Paragraph(p)) = doc.blocks.get_mut(0) {
        let first = p.section_end.as_deref_mut().expect("the first section");
        first.geometry = page(800.0);
        first.columns = crate::ColumnSpec::equal(2, 20.0);
    }
    doc.body_section.geometry = page(400.0);
    let room = |root: StoryRoot, boxes: &[u32]| {
        let at = StoryRef {
            root,
            boxes: boxes.iter().map(|&n| (BlockPath::top(n), 0)).collect(),
        };
        let tree = doc.story_tree_on_page(&at).expect("the story");
        tree.text_area_at(&BlockPath::top(0)).width_twips()
    };
    let header = |rid: &str| StoryRoot::Header(rid.into());
    let note = |id| StoryRoot::Note(NoteKind::Footnote, id);
    let foot = || StoryRoot::Footer("f1".into());
    assert_eq!(room(header("h2"), &[]), Some(14_000));
    assert_eq!(room(note(7), &[]), Some(6_800));
    for last in [header("h1"), header("h0"), foot(), note(3), note(5)] {
        assert_eq!(room(last, &[]), Some(6_000));
    }
    /* 72 pt less Word's 7.2 pt on either side. */
    for (root, boxes) in [
        (StoryRoot::Body, &[2][..]),
        (StoryRoot::Body, &[2, 0]),
        (foot(), &[0]),
    ] {
        assert_eq!(room(root, boxes), Some(1_152), "{boxes:?}");
    }
}

/// Issue #1176 — a footnote is as wide as one of the columns its section gives
/// its notes; an endnote as one of the text it stands behind, the document's
/// or its section's.
#[test]
fn a_note_is_as_wide_as_the_column_it_stands_in() {
    let page = PageGeometry {
        width: 500.0,
        margin_left: 50.0,
        margin_right: 50.0,
        ..PageGeometry::a4()
    };
    let mut first = anchored(
        "one",
        InlineKind::EndnoteRef {
            id: 7,
            custom_mark_follows: false,
        },
    );
    if let Block::Paragraph(p) = &mut first {
        p.section_end = Some(Box::new(SectionProps {
            geometry: page,
            columns: crate::ColumnSpec::equal(2, 20.0),
            ..Default::default()
        }));
    }
    let mut doc = DocumentTree::from_blocks([first, anchored("two", footnote_ref(3))])
        .with_updated_note_story(NoteKind::Footnote, 3, vec![plain("foot")])
        .with_updated_note_story(NoteKind::Endnote, 7, vec![plain("end")]);
    doc.body_section.geometry = page;
    doc.body_section.columns = crate::ColumnSpec::equal(3, 20.0);
    let width = |doc: &DocumentTree, kind, id| {
        let at = StoryRef::of(StoryRoot::Note(kind, id));
        let tree = doc.story_tree_on_page(&at).expect("the note");
        tree.text_area_at(&BlockPath::top(0)).width_twips()
    };
    for (own, twips) in [(0, 2_400), (2, 3_640), (1, 8_000)] {
        doc.body_section.note_columns = own;
        let footnote = width(&doc, NoteKind::Footnote, 3);
        assert_eq!(footnote, Some(twips), "{own}");
        assert_eq!(width(&doc, NoteKind::Endnote, 7), Some(2_400), "{own}");
    }
    doc.endnote_props.position = Some(NotePosition::SectEnd);
    assert_eq!(width(&doc, NoteKind::Endnote, 7), Some(3_800));
}

/// The recorders work on a story's tree as on the body.
#[test]
fn a_recorded_edit_of_a_story_is_listed_in_it() {
    let doc = DocumentTree::from_text("body").with_updated_header_part("h", vec![plain("head")]);
    let at = StoryRef::of(StoryRoot::Header("h".into()));
    let tree = doc.story_tree(&at).expect("the header");
    let top = |o| LogicalPos::new(BlockPath::top(0), o);
    let done = tree
        .try_tracked_delete_range(top(0), top(2), "Ann", "")
        .expect("recorded")
        .doc
        .tracked_split_paragraph(top(4), "Ann", "");
    let doc = doc
        .with_story_blocks(&at, done.blocks.into_iter().collect())
        .expect("written");
    let slots: Vec<(StoryRef, RevisionSlot)> = doc
        .revision_entries()
        .into_iter()
        .map(|e| (e.at.story, e.at.slot))
        .collect();
    assert_eq!(
        slots,
        [
            (at.clone(), RevisionSlot::Text(0)),
            (at.clone(), RevisionSlot::Mark(0)),
        ]
    );
    /* An address with nothing there writes nothing. */
    let no_box = StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(BlockPath::top(0), 0)],
    };
    assert!(doc.with_story_blocks(&no_box, vec![plain("x")]).is_none());
    assert!(doc.story_tree(&no_box).is_none());
}
