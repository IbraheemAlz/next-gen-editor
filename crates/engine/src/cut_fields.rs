//! Issue #1133 — a paragraph mark in the result of a field.
//!
//! Enter, a page break or a pasted line break inside a date cuts its result:
//! the field goes on over both paragraphs, as Word writes one, with its two
//! ends for overlays ([`FieldSpan`]). When the mark goes again (Backspace, a
//! rejected change) the field is within one paragraph again, with the code and
//! the markup it had. A table of contents keeps its two ends wherever they
//! stand: it is brought up to date as a stretch of paragraphs.
//!
//! Issue #1351 — so does an update, which writes the whole result anew: it
//! takes the marks out first ([`DocumentTree::with_whole_results`]).

use crate::{
    Block, BlockPath, DocumentTree, Field, FieldSource, FieldSpan, LogicalPos, Paragraph, PathStep,
};

impl FieldSource {
    /// A `<w:fldSimple>`, which holds its result: it cannot reach out of its
    /// paragraph.
    pub fn is_element(&self) -> bool {
        self.open.starts_with(b"<w:fldSimple")
    }
}

impl Field {
    /// This local field with its result cut at the byte `at`: its beginning,
    /// for the paragraph that ends there, and its end, for the one behind.
    pub(crate) fn cut_at(&self, at: u32) -> (Field, Field) {
        let close = |s: &FieldSource| {
            let close = Some(&s.close).filter(|c| !c.is_empty() && !s.is_element());
            close.map(|close| FieldSource {
                close: close.clone(),
                ..FieldSource::default()
            })
        };
        let head = Field {
            end: at,
            span: Some(FieldSpan::Head),
            ..self.clone()
        };
        let tail = Field {
            start: 0,
            end: self.end - at,
            instruction: String::new(),
            span: Some(FieldSpan::Tail),
            source: self.source.as_deref().and_then(close).map(Box::new),
        };
        (head, tail)
    }

    /// The field that begins with `self` and ends with `tail`, both in one
    /// paragraph.
    fn whole_with(&self, tail: &Field) -> Field {
        let mut whole = Field {
            end: tail.end,
            span: None,
            ..self.clone()
        };
        if let (Some(own), Some(end)) = (whole.source.as_deref_mut(), &tail.source)
            && own.close.is_empty()
        {
            own.close.clone_from(&end.close);
        }
        /* What was typed around the mark stays, too. */
        whole.note_by_hand();
        whole
    }
}

/// The fields of a paragraph joined from two, the first `front` of them from
/// the first one: one cut by the mark between them is whole again.
pub(crate) fn join_cut_fields(fields: &mut Vec<Field>, front: usize) {
    if fields[..front].iter().all(Field::is_local) {
        return;
    }
    let ends = Paragraph {
        fields: std::mem::take(fields),
        ..Paragraph::default()
    };
    let order = ends.field_ends();
    *fields = ends.fields;
    let mut open = Vec::new();
    let mut gone = Vec::new();
    for (_, i) in order {
        if fields[i].span == Some(FieldSpan::Head) {
            open.push(i);
        } else if let Some(head) = open.pop()
            && head < front
            && front <= i
            && fields[head].keyword() != "TOC"
        {
            fields[head] = fields[head].whole_with(&fields[i]);
            gone.push(i);
        }
    }
    let mut index = 0;
    fields.retain(|f| {
        let ended = gone.contains(&index);
        index += 1;
        !ended && (!f.is_local() || f.start < f.end)
    });
}

/// The paragraphs a result was cut into, which are one now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinedResult {
    /// The one its field begins in, and the length that had.
    first: LogicalPos,
    /// The index of the one its field ends in.
    last: u32,
}

impl JoinedResult {
    /// Move `at`, a place in the document before, to where it is now.
    pub fn follow(&self, at: &mut LogicalPos) {
        let depth = self.first.path.steps.len() - 1;
        let (list, own) = self.first.path.steps.split_at(depth);
        let (&[PathStep::Block(first)], Some(&PathStep::Block(b))) =
            (own, at.path.steps.get(depth))
        else {
            return;
        };
        if at.path.steps[..depth] != *list || b <= first {
            return;
        }
        if b > self.last {
            at.path.steps[depth] = PathStep::Block(b - (self.last - first));
            return;
        }
        let behind = if b == self.last { at.offset } else { 0 };
        *at = LogicalPos::new(self.first.path.clone(), self.first.offset + behind);
    }
}

/// The results in one list of blocks that paragraph marks cut, `(first, last)`
/// the paragraphs a field that `writes` begins and ends in. Not one with a
/// table in it, the end of a section or a tracked change, and none a field
/// around it is cut with: the outermost is the one that is written.
fn cut_results(
    blocks: &[&Block],
    writes: &impl Fn(&Paragraph, &Field) -> bool,
) -> Vec<(usize, usize)> {
    let clean = |first: usize, last: usize, head: &Field, tail: &Field| {
        (first..=last).all(|b| {
            let Some(p) = blocks[b].as_paragraph() else {
                return false;
            };
            let from = if b == first { head.start } else { 0 };
            let to = if b == last { tail.end } else { u32::MAX };
            let mark = b == last || (p.section_end.is_none() && p.mark_revisions.is_empty());
            mark && !p.revisions.iter().any(|r| r.start < to && from < r.end)
        })
    };
    let mut open: Vec<(usize, &Field)> = Vec::new();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (b, block) in blocks.iter().enumerate() {
        let Some(p) = block.as_paragraph() else {
            continue;
        };
        for (_, i) in p.field_ends() {
            let field = &p.fields[i];
            if field.span == Some(FieldSpan::Head) {
                open.push((b, field));
            } else if let Some((first, head)) = open.pop()
                && first < b
                && !head.is_locked()
                && let Some(from) = blocks[first].as_paragraph()
                && writes(from, head)
                && clean(first, b, head, field)
            {
                found.retain(|&(inner, _)| inner < first);
                found.push((first, b));
            }
        }
    }
    found
}

impl DocumentTree {
    /// With every result in one paragraph again that Enter cut into several,
    /// of the fields that `writes` says an update writes anew. What stood in
    /// paragraphs between goes. `None`: there is none.
    pub fn with_whole_results(
        &self,
        writes: impl Fn(&Paragraph, &Field) -> bool,
    ) -> Option<(Self, Vec<JoinedResult>)> {
        fn visit(
            blocks: &[&Block],
            list: &BlockPath,
            writes: &impl Fn(&Paragraph, &Field) -> bool,
            out: &mut Vec<(BlockPath, usize, usize)>,
        ) {
            let cut = cut_results(blocks, writes);
            out.extend(cut.into_iter().map(|(a, b)| (list.clone(), a, b)));
            for (b, block) in (0u32..).zip(blocks) {
                let Block::Table(table) = block else { continue };
                for (row, r) in (0u32..).zip(&table.rows) {
                    for (col, cell) in (0u32..).zip(&r.cells) {
                        let cell_at = list.clone().push(PathStep::Block(b));
                        let cell_at = cell_at.push(PathStep::Cell { row, col });
                        let blocks: Vec<&Block> = cell.blocks.iter().collect();
                        visit(&blocks, &cell_at, writes, out);
                    }
                }
            }
        }
        let mut found = Vec::new();
        let top = BlockPath { steps: Vec::new() };
        let blocks: Vec<&Block> = self.blocks.iter().collect();
        visit(&blocks, &top, &writes, &mut found);
        let mut out: Option<(Self, Vec<JoinedResult>)> = None;
        /* The last first, a cell ahead of the list its table stands in: what is
        joined moves only what stands behind it. */
        for (list, a, b) in found.into_iter().rev() {
            let at = |b: usize| list.clone().push(PathStep::Block(b as u32));
            let doc = out.as_ref().map_or(self, |(doc, _)| doc);
            let end = doc.paragraph_at_path(&at(a))?.text.len() as u32;
            let first = LogicalPos::new(at(a), end);
            let doc = doc.delete_range(first.clone(), LogicalPos::new(at(b), 0));
            let joined = JoinedResult {
                first,
                last: b as u32,
            };
            let mut all = out.map_or_else(Vec::new, |(_, all)| all);
            all.push(joined);
            out = Some((doc, all));
        }
        out
    }
}

#[cfg(test)]
#[path = "cut_fields_tests.rs"]
mod tests;
