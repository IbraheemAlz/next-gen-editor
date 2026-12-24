//! Issues #1216 / #1219 — a paragraph put in under review and the mark that
//! was there before it: which of the two a rejection takes away, and what is
//! recorded of the old one when the new paragraph runs on in it.

use crate::*;

const ME: ReviewStamp<'static> = ReviewStamp {
    author: "Reviewer",
    date: "2026-12-24T09:00:00Z",
};

fn top(block: u32) -> BlockPath {
    BlockPath::top(block)
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(top(block), offset)
}

fn doc(texts: &[&str]) -> DocumentTree {
    DocumentTree::from_paragraphs(texts.iter().map(|t| (*t).to_owned()))
}

fn with(doc: &DocumentTree, block: u32, f: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let mut out = doc.clone();
    mutate_paragraph_in_top(&mut out.blocks, &top(block), f).expect("a paragraph");
    out
}

fn para(doc: &DocumentTree, block: u32) -> &Paragraph {
    doc.paragraph_at_path(&top(block)).expect("a paragraph")
}

fn change(kind: RevisionKind, author: &str, range: (u32, u32)) -> Revision {
    Revision {
        start: range.0,
        end: range.1,
        ..tracked::mark_change(kind, author, ME.date)
    }
}

/// Every block as the reader of the page has it, and where a section ends.
fn page(doc: &DocumentTree) -> Vec<String> {
    let block = |b: &Block| match b {
        Block::Table(t) => format!("table of {}", t.rows.len()),
        Block::Paragraph(p) => format!(
            "{:?} {:?} {:?} ends {:?}",
            p.text,
            p.style_id,
            p.direct_overrides.alignment,
            p.section_end.as_ref().map(|s| s.columns.count),
        ),
    };
    doc.blocks.iter().map(block).collect()
}

/// Ends a section of two columns.
fn end_section(p: &mut Paragraph) {
    p.section_end = Some(Box::new(SectionProps {
        columns: ColumnSpec::equal(2, 18.0),
        ..SectionProps::default()
    }));
}

fn figure() -> Caption {
    Caption {
        label: "Figure".into(),
        text: "new".into(),
        format: PageNumFormat::Decimal,
        above: false,
        without_label: false,
        chapter: None,
    }
}

#[test]
fn a_rejected_caption_leaves_the_section_break_in_front_of_it() {
    let plain = with(&doc(&["wide", "next section"]), 0, end_section);
    let ann = |p: &mut Paragraph| {
        p.mark_revisions = vec![change(RevisionKind::Delete, "Ann", (0, 0))];
    };
    let pending = with(&plain, 0, ann);
    for before in [&plain, &pending] {
        let (out, _) = before
            .insert_caption(&top(0), &figure(), false, Some(ME))
            .expect("a caption");
        assert!(para(&out, 1).section_end.is_some(), "behind the caption");
        /* What Ann wants is still to be decided, of the mark she meant. */
        let theirs = &para(before, 0).mark_revisions;
        assert_eq!(&para(&out, 1).mark_revisions, theirs);
        let mine = |doc: &DocumentTree| {
            let entries = doc.revision_entries();
            let mine = entries.iter().find(|e| e.revision.author == ME.author);
            mine.map(|e| e.at.clone())
        };
        let mut back = out;
        for _ in 0..9 {
            let Some(change) = mine(&back) else { break };
            back = back.resolve_revision(&change, false).expect("decided");
        }
        assert_eq!(mine(&back), None);
        assert_eq!(page(&back), page(before), "taken back");
        assert_eq!(&para(&back, 0).mark_revisions, theirs);
    }
    let (out, _) = plain
        .insert_caption(&top(0), &figure(), false, Some(ME))
        .expect("a caption");
    assert_eq!(page(&out.resolve_all_revisions(false)), page(&plain));
    let kept = out.resolve_all_revisions(true);
    let made = plain.insert_caption(&top(0), &figure(), false, None);
    assert_eq!(page(&kept), page(&made.expect("a caption").0), "kept");
}

/// A list of contents behind a paragraph that a table follows: nothing it
/// could join, so the mark in front counts as the new one, unless that ends a
/// section: then the list stands in front of the break (issue #1381).
#[test]
fn a_rejected_list_of_contents_leaves_the_mark_in_front_of_it() {
    let table = doc(&["wide", "after"]).insert_table(top(1), 1, 1);
    let pending = with(&table, 0, |p| {
        p.mark_revisions = vec![change(RevisionKind::Delete, "Ann", (0, 0))];
    });
    let section = with(&table, 0, end_section);
    for before in [&table, &pending, &section] {
        let (stub, first) = before
            .insert_toc_at(&at(0, 4), &TocSwitches::default())
            .expect("a place");
        let (built, _) = stub.regenerate_tocs(&|_| Some("1".to_string()));
        let split = stub.blocks.len() > before.blocks.len() + 1;
        let out = built.toc_recorded(&first, split, ME);
        let theirs = para(before, 0).mark_revisions.len();
        let hers = |doc: &DocumentTree| {
            let entries = doc.revision_entries();
            entries
                .iter()
                .filter(|e| e.revision.author == "Ann")
                .count()
        };
        assert_eq!(hers(&out), theirs, "what she wants is still there");
        if theirs == 0 {
            let back = out.resolve_all_revisions(false);
            assert_eq!(page(&back), page(before), "taken back");
            assert!(!back.has_toc());
        }
        let kept = out.resolve_all_revisions(true);
        assert!(kept.has_toc());
        let sections = |d: &DocumentTree| d.section_props().count();
        assert_eq!(sections(&kept), sections(before));
    }
}

/// A new line in front of a centred heading, its mark too.
fn new_line_in_front(heading: impl FnOnce(&mut Paragraph)) -> DocumentTree {
    let doc = with(&doc(&["new", "Heading", "end"]), 0, |p| {
        p.style_id = Some("Caption".into());
        p.revisions = vec![change(RevisionKind::Insert, ME.author, (0, 3))];
        p.mark_revisions = vec![change(RevisionKind::Insert, ME.author, (0, 0))];
    });
    with(&doc, 1, |p| {
        p.style_id = Some("Heading1".into());
        p.direct_overrides.alignment = Some(Alignment::Center);
        p.props.alignment = Some(Alignment::Center);
        heading(p);
    })
}

fn joined(doc: &DocumentTree, end: u32) -> DocumentTree {
    doc.try_tracked_delete_range(at(0, end), at(1, 0), ME.author, ME.date)
        .expect("recorded")
        .doc
}

#[test]
fn a_new_line_that_runs_on_in_an_old_one_records_how_that_was_set() {
    let before = with(&doc(&["Heading", "end"]), 0, |p| {
        p.style_id = Some("Heading1".into());
        p.direct_overrides.alignment = Some(Alignment::Center);
    });
    let out = joined(&new_line_in_front(|_| {}), 3);
    let p = para(&out, 0);
    assert_eq!(p.text, "newHeading");
    assert_eq!(p.style_id.as_deref(), Some("Caption"), "as without review");
    let record = p.props_change().expect("recorded");
    assert_eq!(record.style_id.as_deref(), Some("Heading1"));
    assert_eq!(record.revision.author, ME.author);
    assert_eq!(page(&out.resolve_all_revisions(false)), page(&before));
    let kept = out.resolve_all_revisions(true);
    assert_eq!(para(&kept, 0).style_id.as_deref(), Some("Caption"));

    /* What was recorded of the line that is gone says nothing, and what was
    recorded of the one that stays is still how it was at first. */
    let first = ParaPropsChange {
        revision: change(RevisionKind::FormatChange, "Ann", (0, 0)),
        style_id: Some("Quote".into()),
        props: ParaProperties::default(),
        list_item: None,
    };
    let recorded = |p: &mut Paragraph| {
        p.direct_overrides.change = Some(Box::new(first.clone()));
        p.props.change = p.direct_overrides.change.clone();
    };
    let restyled = with(&new_line_in_front(|_| {}), 0, recorded);
    let out = joined(&restyled, 3);
    let record = para(&out, 0).props_change().expect("recorded");
    assert_eq!(record.style_id.as_deref(), Some("Heading1"));
    let out = joined(&new_line_in_front(recorded), 3);
    assert_eq!(para(&out, 0).props_change(), Some(&first));
}

#[test]
fn a_line_that_goes_whole_or_was_parted_records_nothing() {
    /* All of the new line goes: the heading stays as it is. */
    let out = joined(&new_line_in_front(|_| {}), 0);
    assert_eq!(para(&out, 0).style_id.as_deref(), Some("Heading1"));
    assert!(!out.has_revisions());
    /* Enter, Backspace. */
    let whole = with(&doc(&["Heading", "end"]), 0, |p| {
        p.style_id = Some("Heading1".into());
        p.direct_overrides.alignment = Some(Alignment::Center);
    });
    let parted = whole.split_paragraph(at(0, 4));
    let parted = with(&parted, 0, |p| {
        p.mark_revisions = vec![change(RevisionKind::Insert, ME.author, (0, 0))];
    });
    let out = joined(&parted, 4);
    assert_eq!(page(&out), page(&whole));
    assert!(!out.has_revisions());
}

/// A mark that was made for a list of contents goes when a rejection leaves
/// nothing that names it. One a link still names stays, and so does one the
/// file came with.
#[test]
fn a_rejection_takes_along_the_marks_that_only_the_list_named() {
    let marked = |doc: &DocumentTree, block: u32, name: &str, id| {
        with(doc, block, |p| {
            let name = name.to_owned();
            p.bookmarks.push(Bookmark { name, id });
        })
    };
    let before = doc(&["First", "Second", "Third", "see", "new"]);
    let before = marked(&before, 0, "_Toc1", None);
    let before = marked(&before, 1, "_Toc2", None);
    let before = marked(&before, 2, "_Toc3", Some(7));
    let before = with(&before, 3, |p| {
        p.hyperlinks.push(Hyperlink {
            start: 0,
            end: 3,
            target: "#_Toc2".to_owned(),
            ..Hyperlink::default()
        });
    });
    let before = with(&before, 4, |p| {
        p.revisions
            .push(change(RevisionKind::Insert, ME.author, (0, 3)));
    });
    let left = |accept: bool| {
        let doc = before.resolve_revisions(accept, &RevisionPick::All);
        [0, 1, 2].map(|b| para(&doc, b).bookmarks.len())
    };
    assert_eq!(left(false), [0, 1, 1]);
    assert_eq!(left(true), [1, 1, 1], "as without review mode");
}
