//! Issue #787 — [`text_box_after_history_step`]. Each case is one edit of
//! the body, followed both ways: forth is its Redo, back its Undo.

use super::*;

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

fn at(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn with_box(doc: &DocumentTree, pos: LogicalPos, says: &str) -> DocumentTree {
    let (doc, host, byte) = doc.insert_text_box_at(pos, 914_400, 914_400);
    doc.with_updated_text_box(&host, byte, vec![para(says)])
}

/// `alpha`, `beta`, then a paragraph per entry of `boxes`, each with a box
/// saying that at its start: a stale address names the next one's box.
fn boxes_after_two_paragraphs(boxes: &[&str]) -> DocumentTree {
    let blocks = ["alpha", "beta"]
        .into_iter()
        .chain(boxes.iter().map(|_| "host"));
    let mut doc = DocumentTree::from_blocks(blocks.map(para));
    for (i, says) in boxes.iter().enumerate() {
        doc = with_box(&doc, at(i as u32 + 2, 0), says);
    }
    doc
}

fn says(doc: &DocumentTree, host: &BlockPath, byte: u32) -> String {
    let story = doc.text_box_at(host, byte).expect("a box is there");
    let texts = story.body.iter().filter_map(Block::as_paragraph);
    texts.map(|p| p.text.replace('\u{FFFC}', "")).collect()
}

/// For every box of `before`, in document order: what the box it is followed
/// to in `after` says. `None`: it is gone.
fn followed(before: &DocumentTree, after: &DocumentTree) -> Vec<Option<String>> {
    let follow = |hop| {
        let hops = text_box_after_history_step(before, after, &[hop])?;
        let [(host, byte)] = hops.as_slice() else {
            panic!("one hop in, one out: {hops:?}");
        };
        Some(says(after, host, *byte))
    };
    before
        .text_box_addresses()
        .into_iter()
        .map(follow)
        .collect()
}

fn all(boxes: &[&str]) -> Vec<Option<String>> {
    boxes.iter().map(|b| Some(b.to_string())).collect()
}

#[test]
fn an_edit_in_front_moves_the_paragraph() {
    let doc = boxes_after_two_paragraphs(&["one", "two", "three"]);
    let merged = doc.delete_range(at(0, 5), at(1, 0));
    let split = doc.split_paragraph(at(0, 2));
    assert_eq!((merged.block_count(), split.block_count()), (4, 6));
    for other in [&merged, &split] {
        assert_eq!(followed(other, &doc), all(&["one", "two", "three"]));
        assert_eq!(followed(&doc, other), all(&["one", "two", "three"]));
    }
}

#[test]
fn an_edit_of_the_paragraph_moves_the_byte() {
    let doc = boxes_after_two_paragraphs(&["one", "two"]);
    let typed = doc.insert_text(at(2, 0), "abc");
    assert_eq!(typed.text_box_addresses()[0], (BlockPath::top(2), 3));
    /* `beta` and the first box's paragraph become one, or two. */
    let merged = doc.delete_range(at(1, 4), at(2, 0));
    assert_eq!(merged.text_box_addresses()[0], (BlockPath::top(1), 4));
    for other in [&typed, &merged] {
        assert_eq!(followed(other, &doc), all(&["one", "two"]));
        assert_eq!(followed(&doc, other), all(&["one", "two"]));
    }
}

/// What the box says is no part of its address: an Undo of typing in it, or
/// a step that touches every story, keeps it. Equal boxes are no exception.
#[test]
fn a_box_that_says_something_else_is_the_same_box() {
    let doc = boxes_after_two_paragraphs(&["x", "x", "x"]);
    let (host, byte) = doc.text_box_addresses()[1].clone();
    let typed = doc.with_updated_text_box(&host, byte, vec![para("xy")]);
    let want = |second: &str| all(&["x", second, "x"]);
    assert_eq!(followed(&doc, &typed), want("xy"));
    assert_eq!(followed(&typed, &doc), want("x"));
}

/// A box the step brought is gone without it, and the others are followed
/// past it — an empty one beside an empty one too.
#[test]
fn a_box_that_came_with_the_step_goes_with_it() {
    for texts in [["one", "two"], ["", ""]] {
        let doc = boxes_after_two_paragraphs(&texts);
        let more = with_box(&doc, at(1, 0), "");
        assert_eq!(followed(&doc, &more), all(&texts));
        let [one, two] = texts.map(|t| Some(t.to_string()));
        assert_eq!(followed(&more, &doc), [None, one, two]);
    }
    /* In one paragraph with a box that reads the same: the text does not
    say which of the two came, so neither is taken for the other. */
    let doc = boxes_after_two_paragraphs(&["", "two"]);
    let more = with_box(&doc, at(2, 0), "");
    assert_eq!(followed(&more, &doc), [None, None, Some("two".into())]);
}

/// One step can take boxes away at several places (all tracked changes
/// accepted), and its Undo bring them back.
#[test]
fn a_box_between_two_that_go_is_kept() {
    let doc = boxes_after_two_paragraphs(&["one", "two", "three", "four"]);
    let less = doc
        .delete_range(at(4, 0), at(5, 0))
        .delete_range(at(2, 0), at(3, 0));
    assert_eq!(less.text_box_addresses().len(), 2);
    assert_eq!(followed(&less, &doc), all(&["two", "four"]));
    let [two, four] = ["two", "four"].map(|t| Some(t.to_string()));
    assert_eq!(followed(&doc, &less), [None, two, None, four]);
}

/// Cells that merge put the boxes of their column behind each other: the
/// order in the document changes, the boxes do not.
#[test]
fn cells_that_merge_reorder_their_boxes() {
    let mut doc = DocumentTree::from_text("alpha").insert_table(BlockPath::top(1), 2, 2);
    for (i, says) in ["a", "b", "c", "d"].into_iter().enumerate() {
        let (row, col) = (i as u32 / 2, i as u32 % 2);
        let cell = BlockPath::top(1)
            .push(PathStep::Cell { row, col })
            .push(PathStep::Block(0));
        doc = with_box(&doc, LogicalPos::new(cell, 0), says);
    }
    let merged = doc.merge_cells(BlockPath::top(1), 0, 0, 1, 0);
    assert_eq!(followed(&merged, &merged), all(&["a", "c", "b", "d"]));
    assert_eq!(followed(&merged, &doc), all(&["a", "c", "b", "d"]));
    assert_eq!(followed(&doc, &merged), all(&["a", "b", "c", "d"]));
}

/// The box nested in a box's story moves with an edit of that story.
#[test]
fn a_nested_box_is_followed_inside_its_story() {
    let doc = boxes_after_two_paragraphs(&["one", "two"]);
    let nest = |story: &DocumentTree| with_box(story, at(0, 0), "nested");
    let outer = (BlockPath::top(2), 0);
    let doc = doc
        .with_text_box_story_edit(std::slice::from_ref(&outer), nest)
        .expect("the outer box");
    let typed = doc
        .with_text_box_story_edit(std::slice::from_ref(&outer), |story| {
            story.split_paragraph(at(0, 0)).insert_text(at(1, 0), "ab")
        })
        .expect("the outer box");
    let nested = |block, byte| vec![outer.clone(), (BlockPath::top(block), byte)];
    let follow = |a, b, hops: Vec<_>| text_box_after_history_step(a, b, &hops);
    assert_eq!(follow(&typed, &doc, nested(1, 2)), Some(nested(0, 0)));
    assert_eq!(follow(&doc, &typed, nested(0, 0)), Some(nested(1, 2)));
    /* No box there: nothing to follow. */
    assert_eq!(follow(&doc, &typed, nested(1, 2)), None);
    assert_eq!(text_box_after_history_step(&doc, &typed, &[]), Some(vec![]));
}
