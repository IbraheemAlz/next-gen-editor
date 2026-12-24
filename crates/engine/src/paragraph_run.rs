//! Paragraphs next to each other as a list of records: Word's Sort (issue
//! #921) and its conversions between text and tables (issue #920) take whole
//! paragraphs of ONE container, and read each as fields with a character
//! between them.

use crate::content_control::find;
use crate::{
    Block, BlockPath, DocumentTree, FieldSpan, LogicalPos, Paragraph, PathStep,
    mutate_cell_blocks_in_top, order_positions,
};

/// What stands between the fields of a line of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSeparator {
    /// Nothing: every paragraph is one field.
    #[default]
    Paragraph,
    Tab,
    Comma,
    Other(char),
}

impl TextSeparator {
    pub fn as_char(self) -> Option<char> {
        match self {
            Self::Paragraph => None,
            Self::Tab => Some('\t'),
            Self::Comma => Some(','),
            Self::Other(c) => Some(c),
        }
    }
}

/// The paragraphs `from ..= to` of one container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParagraphRun {
    /// The steps to the cell they are in; empty for the body or a story.
    pub container: Vec<PathStep>,
    pub from: u32,
    pub to: u32,
    /// The page shows every change as accepted: a paragraph whose mark is
    /// struck is one line with the next ([`DocumentTree::whole_lines`]).
    pub accepted: bool,
}

impl ParagraphRun {
    pub fn path(&self, block: u32) -> BlockPath {
        let mut steps = self.container.clone();
        steps.push(PathStep::Block(block));
        BlockPath { steps }
    }

    /// The first and the last position of the run in `doc`.
    pub fn bounds(&self, doc: &DocumentTree) -> (LogicalPos, LogicalPos) {
        let first = LogicalPos::new(self.path(self.from), 0);
        (first, doc.end_position_of(&self.path(self.to)))
    }
}

/// Why paragraphs cannot be taken as records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunRefusal {
    /// A table stands among them.
    Table,
    /// One of them ends a section.
    SectionBreak,
    /// A field, a table of contents for example, begins in one paragraph and
    /// ends in another.
    Field,
    /// No key, more than three, or a separator that is no text.
    BadKeys,
    /// A paragraph whose mark is struck would come in front of text it is not
    /// in front of now, and be one line with that.
    StruckMark,
}

/// The fields of `p`: the bytes between the separators. One that is tracked
/// as deleted, or stands in the result of a field, separates nothing.
pub fn text_fields(p: &Paragraph, separator: TextSeparator) -> Vec<(u32, u32)> {
    let len = p.text.len() as u32;
    let mut out = Vec::new();
    let mut from = 0;
    if let Some(sep) = separator.as_char() {
        for (lo, hi) in p.live_ranges(0, len) {
            let text = p.text.get(lo as usize..hi as usize).unwrap_or("");
            for (at, _) in text.char_indices().filter(|(_, c)| *c == sep) {
                let at = lo + at as u32;
                if p.fields.iter().any(|f| f.start <= at && at < f.end) {
                    continue;
                }
                out.push((from, at));
                from = at + sep.len_utf8() as u32;
            }
        }
    }
    out.push((from, len));
    out
}

/// What bytes `lo .. hi` of `p` say, without what is tracked as deleted.
pub(crate) fn live_text(p: &Paragraph, lo: u32, hi: u32) -> String {
    p.live_ranges(lo, hi)
        .into_iter()
        .filter_map(|(lo, hi)| p.text.get(lo as usize..hi as usize))
        .collect()
}

/// How many fields that begin in front of `p` end in it, and how many begin
/// in it that end behind it.
pub(crate) fn fields_across(p: &Paragraph) -> (usize, usize) {
    let count = |xml: &[u8], what: &[u8]| {
        let mut at = 0;
        std::iter::from_fn(|| {
            let found = find(xml, at, what)?;
            at = found + what.len();
            Some(())
        })
        .count()
    };
    let (mut ended, mut open) = (0, 0);
    let mut meet = |begins: usize, ends: usize| {
        open += begins;
        ended += ends.saturating_sub(open);
        open = open.saturating_sub(ends);
    };
    for m in p.source_markup.iter().flat_map(|m| &m.markers) {
        meet(
            count(&m.xml, b"fldCharType=\"begin\""),
            count(&m.xml, b"fldCharType=\"end\""),
        );
    }
    for f in &p.fields {
        match f.span {
            Some(FieldSpan::Head) => meet(1, 0),
            Some(FieldSpan::Tail) => meet(0, 1),
            None => {}
        }
    }
    (ended, open)
}

impl DocumentTree {
    /// The paragraphs a selection from `a` to `b` reaches, in the container
    /// both ends are in; one that ends at the very start of a paragraph does
    /// not reach it (issue #901).
    pub fn paragraph_run(&self, a: &LogicalPos, b: &LogicalPos) -> Option<ParagraphRun> {
        let (start, end) = order_positions(a.clone(), b.clone());
        let (s, e) = (&start.path.steps, &end.path.steps);
        let same = s.iter().zip(e).take_while(|(x, y)| x == y).count();
        /* The last step of both that says a block. */
        let d = (0..=same).rev().find(|&d| {
            matches!(
                (s.get(d), e.get(d)),
                (Some(PathStep::Block(_)), Some(PathStep::Block(_)))
            )
        })?;
        let (Some(PathStep::Block(from)), Some(PathStep::Block(to))) = (s.get(d), e.get(d)) else {
            return None;
        };
        let unreached = end.offset == 0 && e.len() == d + 1 && to > from;
        let run = ParagraphRun {
            container: s[..d].to_vec(),
            from: *from,
            to: to - u32::from(unreached),
            accepted: false,
        };
        self.block_at(&run.path(run.to)).is_some().then_some(run)
    }

    /// The paragraphs of `run`, in order.
    pub(crate) fn run_paragraphs(&self, run: &ParagraphRun) -> Result<Vec<&Paragraph>, RunRefusal> {
        let paragraphs: Vec<&Paragraph> = (run.from..=run.to)
            .map(|n| self.block_at(&run.path(n)).and_then(Block::as_paragraph))
            .collect::<Option<_>>()
            .ok_or(RunRefusal::Table)?;
        if paragraphs.iter().any(|p| p.section_end.is_some()) {
            return Err(RunRefusal::SectionBreak);
        }
        if paragraphs.iter().any(|p| fields_across(p) != (0, 0)) {
            return Err(RunRefusal::Field);
        }
        Ok(paragraphs)
    }

    /// How many fields the paragraphs of `run` have at most.
    pub fn most_fields(&self, run: &ParagraphRun, separator: TextSeparator) -> u32 {
        let paragraphs = (run.from..=run.to)
            .filter_map(|n| self.block_at(&run.path(n)).and_then(Block::as_paragraph));
        paragraphs
            .map(|p| text_fields(p, separator).len() as u32)
            .max()
            .unwrap_or(0)
    }

    /// The blocks of the container of `run`.
    pub(crate) fn run_container(&self, run: &ParagraphRun) -> Option<Vec<&Block>> {
        let Some((PathStep::Cell { row, col }, table)) = run.container.split_last() else {
            return Some(self.blocks.iter().collect());
        };
        let table = self.table_at_path(&BlockPath {
            steps: table.to_vec(),
        })?;
        let cell = table.rows.get(*row as usize)?.cells.get(*col as usize)?;
        Some(cell.blocks.iter().collect())
    }

    /// Put `blocks` where those of `run` stand, one for one; what is the same
    /// block stays untouched.
    pub(crate) fn put_in_run(&mut self, run: &ParagraphRun, blocks: Vec<(u32, Block)>) {
        if run.container.is_empty() {
            for (at, block) in blocks {
                self.blocks.set(at as usize, block);
            }
            return;
        }
        let _ = mutate_cell_blocks_in_top(&mut self.blocks, &run.container, |cell| {
            for (at, block) in blocks {
                if let Some(slot) = cell.get_mut(at as usize) {
                    *slot = block;
                }
            }
        });
    }
}
