//! Issue #715 — Undo / Redo while a header / footer is open keep editing
//! the header of the SAME section.
//!
//! A step leads to its own place (issue #1354: one of the body closes the
//! header, `undo_place_tests.rs`), so the open header has to be found again only
//! where a step has none: a command given before anybody had clicked, or a
//! session from before the places were kept ([`forget_places`]). A review
//! decision goes the same way (`review_story.rs`).
//!
//! The open story remembered its section as a raw body block index (the
//! first block of the entered page). The undo stack is shared with the
//! body, so an Undo / Redo that reaches a body edit made before the entry
//! (a paragraph merge or split, a section break) moves the blocks under
//! that index: it then named a block of ANOTHER section, and the
//! post-history guard re-resolved — and silently switched to — that
//! section's part. The guard now re-addresses the section through the
//! history step (`engine::section_after_history_step`) and re-derives the
//! anchor page from the new layout (issue #717 item 3: the stored page
//! could name a page of another section, or one that no longer exists).
//!
//! Every test drives real `Command`s through `Engine::apply`. The real-UI
//! twin is `ts/e2e/hf-undo-section.spec.ts`.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::HeaderFooterArea;

fn para(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/// One `NextPage` section per entry of `sections` (its paragraphs), each
/// with its OWN default header part `hdr<i>` reading `Head <i>`.
fn sectioned(sections: &[&[&str]]) -> DocumentTree {
    let mut d = DocumentTree::from_text(sections[0][0]);
    d.blocks.clear();
    let mut starts = Vec::new();
    for (i, paras) in sections.iter().enumerate() {
        starts.push(d.blocks.len() as u32);
        for (j, text) in paras.iter().enumerate() {
            let mut block = para(text);
            if i + 1 < sections.len()
                && j + 1 == paras.len()
                && let engine::Block::Paragraph(p) = &mut block
            {
                p.section_end = Some(Box::new(engine::SectionProps::default()));
            }
            d.blocks.push_back(block);
        }
    }
    for (i, start) in starts.into_iter().enumerate() {
        let rid = format!("hdr{i}");
        d = d
            .with_updated_header_part(&rid, vec![para(&format!("Head {i}"))])
            .set_section_hf_ref_at(
                engine::LogicalPos::new(engine::BlockPath::top(start), 0),
                true,
                engine::HeaderFooterRole::Default,
                Some(&rid),
            );
    }
    d
}

fn header_text(e: &Engine, rid: &str) -> String {
    let doc = e.undo.current();
    let blocks = doc.headers.get(rid).expect("the header part exists");
    blocks
        .iter()
        .filter_map(engine::Block::as_paragraph)
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The open story as `SelectionChanged` reports it (rid, page, section).
fn story(evt: &Event) -> (String, u32, u32) {
    match evt {
        Event::SelectionChanged {
            editing_story: Some(s),
            ..
        } => {
            assert_eq!(s.area, HeaderFooterArea::Header);
            (s.rid.clone(), s.page, s.section_index)
        }
        other => panic!("expected a header story SelectionChanged, got {other:?}"),
    }
}

fn put_body_caret(e: &mut Engine, block: u32, offset: u32) {
    e.selection = Some(SelectionState {
        anchor: bpos_top(block, offset),
        caret: bpos_top(block, offset),
        ideal_x: None,
        kind: SelectionKind::Linear,
    });
}

/// The steps so far have no place of their own.
fn forget_places(e: &mut Engine) {
    e.undo_carets.clear();
}

fn type_text(e: &mut Engine, text: &str) -> Event {
    apply(
        e,
        Command::InsertText {
            at: None,
            text: text.into(),
        },
    )
}

/// The issue's reproduction: a merge in section 1 (block count -1), then
/// section 2's header is entered; undoing the merge adds the block back
/// in FRONT of the stored index, which used to name section 1's marker
/// paragraph and re-anchor the story to section 1's header.
#[test]
fn undo_of_a_merge_in_front_keeps_the_header_of_the_entered_section() {
    let mut e = engine_with(sectioned(&[&["alpha", "beta", "end one"], &["gamma"]]));
    put_body_caret(&mut e, 1, 0);
    apply(
        &mut e,
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
    );
    assert_eq!(e.undo.current().block_count(), 3, "beta merged into alpha");

    let entered = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 1,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert_eq!(story(&entered), ("hdr1".into(), 1, 1));
    type_text(&mut e, "X");
    assert_eq!(header_text(&e, "hdr1"), "XHead 1");

    /* Undo the typing, then the merge (the shared stack reaches the body
    edit made before the entry). */
    apply(&mut e, Command::Undo);
    forget_places(&mut e);
    let after = apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().block_count(), 4, "the merge is undone");
    assert_eq!(
        story(&after),
        ("hdr1".into(), 1, 1),
        "the story stays on section 2's header"
    );
    type_text(&mut e, "Y");
    assert_eq!(header_text(&e, "hdr1"), "YHead 1");
    assert_eq!(
        header_text(&e, "hdr0"),
        "Head 0",
        "section 1's header untouched"
    );

    /* Undo / Redo of the story's own edit keep it there too. */
    apply(&mut e, Command::Undo);
    let redone = apply(&mut e, Command::Redo);
    assert_eq!(story(&redone), ("hdr1".into(), 1, 1));
    type_text(&mut e, "Z");
    assert_eq!(header_text(&e, "hdr1"), "YZHead 1");
    assert_eq!(header_text(&e, "hdr0"), "Head 0");
}

/// The mirror case: a split in section 1 (block count +1), then the
/// single-paragraph section 2's header is entered; undoing the split
/// slides the stored index FORWARD onto section 3's first block.
#[test]
fn undo_of_a_split_in_front_does_not_slide_onto_the_next_section() {
    let mut e = engine_with(sectioned(&[&["alpha", "end one"], &["middle"], &["omega"]]));
    put_body_caret(&mut e, 0, 2);
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.current().block_count(), 5);

    let entered = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 1,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert_eq!(story(&entered), ("hdr1".into(), 1, 1));
    forget_places(&mut e);
    let after = apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().block_count(), 4, "the split is undone");
    assert_eq!(story(&after), ("hdr1".into(), 1, 1));
    type_text(&mut e, "M");
    assert_eq!(header_text(&e, "hdr1"), "MHead 1");
    assert_eq!(
        header_text(&e, "hdr2"),
        "Head 2",
        "section 3's header untouched"
    );
    assert_eq!(header_text(&e, "hdr0"), "Head 0");
}

/// A REDO that re-inserts a section break in front of the entered
/// section: one more section and one more block ahead of it. The story
/// follows its section to its new index and its new first page.
#[test]
fn redo_of_a_section_break_in_front_follows_the_section() {
    let mut e = engine_with(sectioned(&[&["alpha", "beta"], &["gamma", "delta"]]));
    apply(
        &mut e,
        Command::InsertSectionBreak {
            at: Some(bpos_top(0, 2)),
            kind: bridge::SectionBreakKind::NextPage,
        },
    );
    assert_eq!(e.undo.current().effective_sections().len(), 3);
    apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().effective_sections().len(), 2);

    let entered = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 1,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert_eq!(story(&entered), ("hdr1".into(), 1, 1));
    forget_places(&mut e);
    let redone = apply(&mut e, Command::Redo);
    assert_eq!(e.undo.current().effective_sections().len(), 3);
    assert_eq!(
        story(&redone),
        ("hdr1".into(), 2, 2),
        "same part; the section is now the third, on the third page"
    );
    type_text(&mut e, "R");
    assert_eq!(header_text(&e, "hdr1"), "RHead 1");
    assert_eq!(header_text(&e, "hdr0"), "Head 0");

    /* And back: undoing the typing and the break returns the story to
    the section's old index and page (issue #717 item 3 — page 2 no
    longer exists once the break is gone). */
    apply(&mut e, Command::Undo);
    let undone = apply(&mut e, Command::Undo);
    assert_eq!(e.undo.current().effective_sections().len(), 2);
    assert_eq!(story(&undone), ("hdr1".into(), 1, 1));
}

/// Issue #717 item 3 — the anchor page is re-derived after a history
/// step that moves the section to other pages, even when the section's
/// INDEX does not change: a page break undone in front of section 2
/// moves its first page up by one.
#[test]
fn the_anchor_page_follows_the_section_to_its_new_first_page() {
    let mut e = engine_with(sectioned(&[&["alpha", "end one"], &["gamma"]]));
    put_body_caret(&mut e, 0, 5);
    apply(
        &mut e,
        Command::InsertPageBreak {
            at: Some(bpos_top(0, 5)),
        },
    );
    let entered = apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 2,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    assert_eq!(story(&entered), ("hdr1".into(), 2, 1));
    forget_places(&mut e);
    let after = apply(&mut e, Command::Undo);
    assert_eq!(
        story(&after),
        ("hdr1".into(), 1, 1),
        "section 2 now opens on page 2 (index 1)"
    );
    /* The caret sits in the header band of that page (page top .. its
    body top), not on the page the story was entered on. */
    let Event::SelectionChanged { caret, .. } = &after else {
        unreachable!("checked by `story`");
    };
    let snap = e.layout_snapshot.borrow();
    let pages = &snap.as_ref().expect("a laid-out snapshot").pages;
    assert_eq!(pages.len(), 2, "the page break is undone");
    let gap = render::scene::PAGE_GAP_PT * e.scale();
    let top = pages[0].size.height + gap;
    assert!(
        caret.h > 0.0 && caret.y >= top && caret.y + caret.h <= top + pages[1].margins.top + 0.01,
        "caret {caret:?} is not in page 2's header band (from {top})"
    );
}
