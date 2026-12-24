//! Issue #787 — where a text box went when ONE history step swapped the
//! tree.
//!
//! A text box has no stable id: its address is its anchor, a byte of a body
//! paragraph, and every edit in front of it moves the paragraph, the byte or
//! both. A consumer that holds on to a box across an Undo / Redo (the open
//! text-box story) re-addresses it through [`text_box_after_history_step`],
//! as it does a section ([`crate::section_after_history_step`]), and across a
//! field update through [`text_box_after_update`].

use crate::{
    Block, BlockPath, DocumentTree, InlineKind, PathStep, TextBoxStory, for_each_paragraph_nested,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

struct TextBox<'a> {
    host: BlockPath,
    at: u32,
    story: &'a TextBoxStory,
    /// [`TextBoxStory::content_hash`].
    content: u64,
}

/// A block of the list the boxes are anchored in: what it reads, boxes
/// included, and those boxes in document order (table cells too).
struct Reading<'a> {
    hash: u64,
    boxes: Vec<TextBox<'a>>,
}

fn read<'a>(blocks: &[&'a Block]) -> Vec<Reading<'a>> {
    let mut out: Vec<(DefaultHasher, Vec<TextBox<'a>>)> = blocks
        .iter()
        .map(|b| {
            let mut hasher = DefaultHasher::new();
            matches!(b, Block::Table(_)).hash(&mut hasher);
            (hasher, Vec::new())
        })
        .collect();
    for_each_paragraph_nested(blocks.iter().copied(), &mut |host, p| {
        let Some(PathStep::Block(top)) = host.steps.first() else {
            return;
        };
        let (hasher, boxes) = &mut out[*top as usize];
        p.text.hash(hasher);
        let first = boxes.len();
        for io in &p.inline_objects {
            if let InlineKind::TextBox { story, .. } = &io.kind {
                let content = story.content_hash();
                content.hash(hasher);
                boxes.push(TextBox {
                    host: host.clone(),
                    at: io.at,
                    story,
                    content,
                });
            }
        }
        crate::sort::by_key(&mut boxes[first..], |b| b.at);
    });
    out.into_iter()
        .map(|(hasher, boxes)| Reading {
            hash: hasher.finish(),
            boxes,
        })
        .collect()
}

/// The address in `after` of the text box `before` has at `hops`, where the
/// two are ONE history step apart. `hops` is a [`crate::StoryRef::boxes`]:
/// the box's anchor, then the anchor of the box nested in its story. `None`
/// when the step took the box away, or left none that is surely the same.
///
/// The step is read as one change of the block list, between the blocks that
/// read the same from the start and those that do from the end. A box in
/// front of the change keeps its address, one behind it moves by the blocks
/// the change added or removed, and one inside it is found by [`same_box`].
pub fn text_box_after_history_step(
    before: &DocumentTree,
    after: &DocumentTree,
    hops: &[(BlockPath, u32)],
) -> Option<Vec<(BlockPath, u32)>> {
    follow(
        &before.blocks.iter().collect::<Vec<_>>(),
        &after.blocks.iter().collect::<Vec<_>>(),
        hops,
    )
}

fn follow(
    before: &[&Block],
    after: &[&Block],
    hops: &[(BlockPath, u32)],
) -> Option<Vec<(BlockPath, u32)>> {
    let Some(((host, at), nested)) = hops.split_first() else {
        return Some(Vec::new());
    };
    let Some(PathStep::Block(top)) = host.steps.first() else {
        return None;
    };
    let top = *top as usize;
    let (old, new) = (read(before), read(after));
    let shorter = old.len().min(new.len());
    let same = |(a, b): &(&Reading, &Reading)| a.hash == b.hash;
    let prefix = old.iter().zip(&new).take_while(same).count();
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(shorter - prefix)
        .take_while(same)
        .count();
    let (was, is) = if top < prefix {
        (top..top + 1, top..top + 1)
    } else if top >= old.len() - suffix {
        let to = top + new.len() - old.len();
        (top..top + 1, to..to + 1)
    } else {
        (prefix..old.len() - suffix, prefix..new.len() - suffix)
    };
    let was: Vec<&TextBox> = old.get(was)?.iter().flat_map(|r| &r.boxes).collect();
    let is: Vec<&TextBox> = new.get(is)?.iter().flat_map(|r| &r.boxes).collect();
    let idx = was.iter().position(|b| b.at == *at && b.host == *host)?;
    let (found, was) = (is[same_box(&was, &is, idx)?], was[idx]);
    let mut out = vec![(found.host.clone(), found.at)];
    out.extend(follow(
        &was.story.body.iter().collect::<Vec<_>>(),
        &found.story.body.iter().collect::<Vec<_>>(),
        nested,
    )?);
    Some(out)
}

/// [`text_box_after_history_step`], where `after` is `before` with its fields
/// updated: their results have other lengths, a table of contents has other
/// paragraphs and the boxes say other numbers, but each stays in its turn.
pub fn text_box_after_update(
    before: &DocumentTree,
    after: &DocumentTree,
    hops: &[(BlockPath, u32)],
) -> Option<Vec<(BlockPath, u32)>> {
    in_turn(
        &before.blocks.iter().collect::<Vec<_>>(),
        &after.blocks.iter().collect::<Vec<_>>(),
        hops,
    )
}

fn in_turn(
    before: &[&Block],
    after: &[&Block],
    hops: &[(BlockPath, u32)],
) -> Option<Vec<(BlockPath, u32)>> {
    let Some(((host, at), nested)) = hops.split_first() else {
        return Some(Vec::new());
    };
    let (old, new) = (read(before), read(after));
    let was: Vec<&TextBox> = old.iter().flat_map(|r| &r.boxes).collect();
    let is: Vec<&TextBox> = new.iter().flat_map(|r| &r.boxes).collect();
    if was.len() != is.len() {
        return None;
    }
    let idx = was.iter().position(|b| b.at == *at && b.host == *host)?;
    let mut out = vec![(is[idx].host.clone(), is[idx].at)];
    out.extend(in_turn(
        &was[idx].story.body.iter().collect::<Vec<_>>(),
        &is[idx].story.body.iter().collect::<Vec<_>>(),
        nested,
    )?);
    Some(out)
}

/// The index in `is` of box `idx` of `was`. No history step both adds a box
/// and removes one (a paste carries none), and none rewrites a box it moves:
///
/// - as many boxes with its content as before: the box keeps its place among
///   those, wherever they went (cells that merged change the order);
/// - else, as many boxes as before: the step changed what the box itself
///   says, and none came or went;
/// - else it is gone, or a box that reads the same came or went and nothing
///   tells the two apart.
fn same_box(was: &[&TextBox], is: &[&TextBox], idx: usize) -> Option<usize> {
    let twin = |b: &&&TextBox| b.content == was[idx].content;
    if was.iter().filter(twin).count() == is.iter().filter(twin).count() {
        let rank = was[..idx].iter().filter(twin).count();
        return (0..is.len()).filter(|i| twin(&&is[*i])).nth(rank);
    }
    (was.len() == is.len()).then_some(idx)
}
