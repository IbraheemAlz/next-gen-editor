//! Issue #1305 - an object that floats is put into the text: its mark (one
//! U+FFFC) at a place of a paragraph, the object beside it.

use crate::{
    BlockPath, DocumentTree, FloatAnchor, FloatOffset, HPosition, InlineObject, LogicalPos,
    VPosition, mutate_paragraph_in_top, splice_inline_object, walk_paragraphs,
};

/// How far a new object stands from one that was put in at the same place and
/// not moved since: a quarter of an inch, so that both can be seen.
const BESIDE_EMU: i64 = 228_600;

impl DocumentTree {
    /// Where a new object floats that is anchored in the paragraph `path`: in
    /// front of the text and of every other object of this story, at the
    /// paragraph's start or, where one stands there already, beside it.
    pub fn new_anchor_at(&self, path: &BlockPath) -> FloatAnchor {
        let place = |a: &FloatAnchor| match (a.position_h.offset, a.position_v.offset) {
            (FloatOffset::Emu(h), FloatOffset::Emu(v)) => Some((h, v)),
            _ => None,
        };
        let taken: Vec<(i64, i64)> = self
            .paragraph_at_path(path)
            .into_iter()
            .flat_map(|p| p.inline_objects.iter())
            .filter_map(|io| place(io.anchor.as_deref()?))
            .collect();
        let mut at = 0;
        while taken.contains(&(at, at)) {
            at += BESIDE_EMU;
        }
        let stock = FloatAnchor::default();
        FloatAnchor {
            relative_height: self.layer_in_front(),
            dist_left_emu: 114_300,
            dist_right_emu: 114_300,
            position_h: HPosition {
                offset: FloatOffset::Emu(at),
                ..stock.position_h
            },
            position_v: VPosition {
                offset: FloatOffset::Emu(at),
                ..stock.position_v
            },
            ..stock
        }
    }

    /// A number no drawing of this story has.
    pub fn next_drawing_id(&self) -> u32 {
        let mut last = 0;
        walk_paragraphs(&self.blocks, &mut |p| {
            let ids = p.inline_objects.iter().filter_map(InlineObject::drawing_id);
            last = last.max(ids.max().unwrap_or(0));
        });
        last.saturating_add(1).min(i32::MAX as u32)
    }

    /// `object` at `pos`, one U+FFFC of the paragraph there; the tree and the
    /// byte it stands at. `None` where no paragraph is.
    pub fn insert_object_at(&self, pos: &LogicalPos, object: InlineObject) -> Option<(Self, u32)> {
        let place = self.paragraph_at_path(&pos.path)?.snap_offset(pos.offset);
        let mut blocks = self.blocks.clone();
        let mut edit = None;
        let _ = mutate_paragraph_in_top(&mut blocks, &pos.path, |para| {
            edit = Some(splice_inline_object(para, place, object.kind.clone()));
            let new = para.inline_objects.iter_mut().find(|io| io.at == place);
            if let Some(io) = new {
                *io = InlineObject {
                    at: place,
                    ..object.clone()
                };
            }
        });
        let edit = edit?;
        let mut out = self.with_blocks(blocks);
        out.remap_text_edit_record(&pos.path, edit);
        Some((out, edit.at))
    }
}
