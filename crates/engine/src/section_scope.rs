//! Issue #998 — the sections a page-setup command is for: the one a position
//! is in, every one the selection touches, or all of them. ONE reading for
//! margins, orientation, paper, columns, direction, line numbers and the page
//! borders of "this section" alike, and one change of the document whatever
//! their number.

use crate::{BlockPath, DocumentTree, LogicalPos, PathStep, SectionProps, mutate_paragraph_in_top};

/// Which sections a page-setup command is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionScope {
    /// The one this position is in.
    At(LogicalPos),
    /// Every one the range `from..to` touches. A section that only starts
    /// where the range ends is not touched, unless the selection has the
    /// paragraph mark it ends before too (`with_end_mark`: Select All).
    Range {
        from: LogicalPos,
        to: LogicalPos,
        with_end_mark: bool,
    },
    /// All of them.
    Document,
}

impl From<LogicalPos> for SectionScope {
    fn from(pos: LogicalPos) -> Self {
        Self::At(pos)
    }
}

impl From<&LogicalPos> for SectionScope {
    fn from(pos: &LogicalPos) -> Self {
        Self::At(pos.clone())
    }
}

/// The section [`DocumentTree::try_update_sections`] is at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SectionAt {
    /// 0-based, in document order.
    pub index: usize,
    /// The command's scope holds it.
    pub selected: bool,
}

/// Where in its top-level block a position stands: hidden text beside it does
/// not count, a reader sees none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stand {
    /// In a cell.
    Table,
    /// At the start of a paragraph, of an empty one too.
    Start,
    /// Behind these bytes of a paragraph.
    Inside(u32),
    /// At the end of a paragraph, behind these bytes of it.
    End(u32),
}

/// The top-level block a position is in.
fn top_block(pos: &LogicalPos) -> u32 {
    match pos.path.steps.first() {
        Some(PathStep::Block(n)) => *n,
        _ => 0,
    }
}

impl DocumentTree {
    /// The first and the last top-level block of `scope`: its sections are
    /// the ones with a block in between.
    pub fn blocks_of_scope(&self, scope: &SectionScope) -> (u32, u32) {
        match scope {
            SectionScope::At(pos) => (top_block(pos), top_block(pos)),
            SectionScope::Document => (0, u32::MAX),
            SectionScope::Range {
                from,
                to,
                with_end_mark,
            } => {
                let (first, last) = (top_block(from), top_block(to));
                let only_reaches = !with_end_mark
                    && last > first
                    && matches!(self.stand_of(to), (block, Stand::Start) if self.begins_section(block));
                (first, if only_reaches { last - 1 } else { last })
            }
        }
    }

    /// The top-level block `pos` is in, and where in it.
    pub(crate) fn stand_of(&self, pos: &LogicalPos) -> (u32, Stand) {
        let block = top_block(pos);
        let of_the_body = pos.path == BlockPath::top(block);
        let p = of_the_body.then(|| self.paragraph_at_path(&pos.path));
        let Some(p) = p.flatten() else {
            return (block, Stand::Table);
        };
        let seen = self.hidden_on_screen().visible_at(self, &pos.path, p);
        let offset = p.snap_offset(pos.offset);
        let stand = if seen.at_start(offset) {
            Stand::Start
        } else if seen.past_hidden_tail(offset) as usize == p.text.len() {
            Stand::End(offset)
        } else {
            Stand::Inside(offset)
        };
        (block, stand)
    }

    /// Every section's properties, in document order.
    pub fn section_props(&self) -> impl Iterator<Item = &SectionProps> {
        self.blocks
            .iter()
            .filter_map(|b| b.as_paragraph()?.section_end.as_deref())
            .chain(std::iter::once(&self.body_section))
    }

    /// Phase 3 (#40) — THE mutation of sections: `f` runs on the properties
    /// of every section of the document, in order, and only the ones it
    /// changed are written back where they are stored: on the paragraph that
    /// ends the section (it goes dirty, so the writer regenerates its
    /// `<w:pPr>`), or in the body's own. The others keep their source bytes.
    ///
    /// Issue #812 — `None` when it changed none, and the caller answers
    /// without an undo step ([`crate::UndoStack::push_if_changed`]).
    pub(crate) fn try_update_sections(
        &self,
        scope: &SectionScope,
        mut f: impl FnMut(SectionAt, &mut SectionProps),
    ) -> Option<Self> {
        let (first, last) = self.blocks_of_scope(scope);
        let mut next: Option<Self> = None;
        let (mut index, mut start) = (0, 0);
        for (i, block) in self.blocks.iter().enumerate() {
            let i = i as u32;
            let Some(current) = block.as_paragraph().and_then(|p| p.section_end.as_deref()) else {
                continue;
            };
            let mut props = current.clone();
            let selected = start <= last && i >= first;
            f(SectionAt { index, selected }, &mut props);
            (index, start) = (index + 1, i + 1);
            if props != *current {
                let next = next.get_or_insert_with(|| self.clone());
                mutate_paragraph_in_top(&mut next.blocks, &BlockPath::top(i), |para| {
                    para.section_end = Some(Box::new(props));
                });
            }
        }
        let mut props = self.body_section.clone();
        let selected = start <= last;
        f(SectionAt { index, selected }, &mut props);
        if props != self.body_section {
            next.get_or_insert_with(|| self.clone()).body_section = props;
        }
        next
    }

    /// [`Self::try_update_sections`] of the ones in `scope`.
    pub(crate) fn try_update_sections_in(
        &self,
        scope: &SectionScope,
        mut f: impl FnMut(&mut SectionProps),
    ) -> Option<Self> {
        self.try_update_sections(scope, |section, props| {
            if section.selected {
                f(props);
            }
        })
    }
}
