//! Issue #1076 — Word's "This point forward" and "Selected text" in Page
//! Setup: a part of the document becomes sections of its own before its pages
//! change. It gets the breaks Layout > Breaks > Next Page puts in, each only
//! where no section begins already and the pages on both sides come out
//! different; [`SectionScope`] then says which sections the change is for, as
//! for every other page setup.
//!
//! A part that begins or ends inside a paragraph splits it. In front of or
//! behind a whole one the break is an empty paragraph of its own, plain as the
//! one of a page break (`page_breaks`): split at its start, a numbered heading
//! would number the break. A table goes along whole: no section begins in one.

use crate::content_control::ControlRefusal;
use crate::section_scope::Stand;
use crate::{
    Block, BlockPath, DocumentTree, HeaderFooterRefs, LogicalPos, NoTextArea, PageSetupChange,
    PathStep, ReviewStamp, RevisionKind, SectionProps, SectionScope, SectionType,
    mutate_paragraph_in_top,
};

/// The part of the document a page setup is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PagePart {
    /// From this position to the end of the document, the sections that
    /// follow included.
    From(LogicalPos),
    /// The text between two positions, and the paragraph mark behind it
    /// (`with_end_mark`, as in [`SectionScope::Range`]).
    Text {
        from: LogicalPos,
        to: LogicalPos,
        with_end_mark: bool,
    },
}

/// A place a section can begin at: behind `offset` bytes of a top-level
/// block, 0 = in front of all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Seam {
    block: u32,
    offset: u32,
}

impl Seam {
    fn before(block: u32) -> Self {
        Self { block, offset: 0 }
    }

    /// Where `pos` is once a break stands here. `ends`: a selection ends
    /// there, so it stays with the text in front of it.
    fn moved(self, pos: &LogicalPos, ends: bool) -> LogicalPos {
        let mut out = pos.clone();
        let Some(PathStep::Block(block)) = out.path.steps.first_mut() else {
            return out;
        };
        if *block < self.block {
            return out;
        }
        if self.offset > 0 && *block == self.block {
            if pos.offset < self.offset || (ends && pos.offset == self.offset) {
                return out;
            }
            out.offset -= self.offset;
        }
        *block += 1;
        out
    }
}

/// Why a part of the document got no pages of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartRefusal {
    /// There is nothing in it.
    Nothing,
    /// It begins in a cell, where no section can.
    InTable,
    /// The new pages leave no room for text.
    NoTextArea(NoTextArea),
    /// A break would go into a content control that takes none.
    Control(ControlRefusal),
}

/// A document after the page setup of a [`PagePart`].
#[derive(Debug, Clone)]
pub struct PartPages {
    pub doc: DocumentTree,
    /// The breaks put in for it, the later one first.
    breaks: Vec<Seam>,
}

impl PartPages {
    /// How many section breaks were put in.
    pub fn break_count(&self) -> usize {
        self.breaks.len()
    }

    /// Where a position of the document before is now; `ends`: a selection
    /// ends there.
    pub fn moved(&self, pos: &LogicalPos, ends: bool) -> LogicalPos {
        let breaks = self.breaks.iter();
        breaks.fold(pos.clone(), |pos, seam| seam.moved(&pos, ends))
    }
}

impl DocumentTree {
    /// Issue #1076 — make every part of `change` in the pages of `part`, whole
    /// sections by then (module docs). With `review` the breaks are recorded
    /// as inserted and the sections as changed. A section that is like that
    /// already is not cut; `Ok(None)`: all of them are.
    pub fn try_set_page_setup_of(
        &self,
        part: &PagePart,
        change: &PageSetupChange,
        review: Option<ReviewStamp<'_>>,
    ) -> Result<Option<PartPages>, PartRefusal> {
        let (start, end) = self.seams_of(part)?;
        /* Mirrored margins are the document's own: no break is for them. */
        let of_sections = PageSetupChange {
            mirror_margins: None,
            ..*change
        };
        let cuts = |seam: &Seam| {
            let section = LogicalPos::new(BlockPath::top(seam.block), 0).into();
            (seam.offset > 0 || !self.begins_section(seam.block))
                && self.with_page_setup_at(&section, &of_sections).is_some()
        };
        /* The later one first: the other one stays where it is. */
        let breaks: Vec<Seam> = [end, start].into_iter().filter(cuts).collect();
        let mut parted = self.clone();
        for &seam in &breaks {
            let (from, to) = self.around(seam);
            if let Some(why) = self.control_refusal(&from, &to, true) {
                return Err(PartRefusal::Control(why));
            }
            parted = parted.with_section_beginning_at(seam, review);
        }
        let shift = u32::from(breaks.contains(&start));
        let last = end.block - u32::from(end.offset == 0);
        let block = |n: u32| LogicalPos::new(BlockPath::top(n + shift), 0);
        let scope = SectionScope::Range {
            from: block(start.block),
            to: block(last),
            with_end_mark: true,
        };
        let changed = parted
            .try_set_page_setup_at(scope, change)
            .map_err(PartRefusal::NoTextArea)?;
        Ok(changed.map(|doc| PartPages {
            doc: doc.settle_section_changes(&parted, review),
            breaks,
        }))
    }

    /// Where `part` begins and ends.
    fn seams_of(&self, part: &PagePart) -> Result<(Seam, Seam), PartRefusal> {
        let blocks = self.blocks.len() as u32;
        let (start, end) = match part {
            PagePart::From(pos) => {
                let start = match self.stand_of(pos) {
                    (_, Stand::Table) => return Err(PartRefusal::InTable),
                    (block, Stand::Start) => Seam::before(block),
                    /* The next section begins there. */
                    (block, Stand::End(_))
                        if block + 1 < blocks && self.begins_section(block + 1) =>
                    {
                        Seam::before(block + 1)
                    }
                    (block, Stand::Inside(offset) | Stand::End(offset)) => Seam { block, offset },
                };
                (start, Seam::before(blocks))
            }
            /* A caret selects nothing, in a cell neither. */
            PagePart::Text {
                from,
                to,
                with_end_mark: false,
            } if from == to => return Err(PartRefusal::Nothing),
            PagePart::Text {
                from,
                to,
                with_end_mark,
            } => {
                let start = match self.stand_of(from) {
                    (block, Stand::Inside(offset)) => Seam { block, offset },
                    /* Nothing a reader sees of that paragraph is selected. */
                    (block, Stand::End(_)) => Seam::before(block + 1),
                    (block, Stand::Start | Stand::Table) => Seam::before(block),
                };
                let end = match self.stand_of(to) {
                    (block, Stand::Inside(offset)) if !with_end_mark => Seam { block, offset },
                    /* Nor of this one (issue #901). */
                    (block, Stand::Start) if !with_end_mark => Seam::before(block),
                    (block, _) => Seam::before(block + 1),
                };
                (start, end)
            }
        };
        match start < end {
            true => Ok((start, end)),
            false => Err(PartRefusal::Nothing),
        }
    }

    /// The two places a break at `seam` goes between: one place inside a
    /// paragraph.
    fn around(&self, seam: Seam) -> (LogicalPos, LogicalPos) {
        let block = BlockPath::top(seam.block);
        if seam.offset > 0 {
            let at = LogicalPos::new(block, seam.offset);
            return (at.clone(), at);
        }
        let start = self.first_position_in(&block);
        let start = start.unwrap_or_else(|| LogicalPos::new(block, 0));
        let before = seam.block.checked_sub(1).map(BlockPath::top);
        let end = before.and_then(|block| self.last_position_in(&block));
        (end.unwrap_or_else(|| start.clone()), start)
    }

    /// A section ends in front of the top-level block `block`, or there is
    /// no text on one side of that place.
    pub(crate) fn begins_section(&self, block: u32) -> bool {
        let Some(before) = block.checked_sub(1) else {
            return true;
        };
        let before = self.blocks.get(before as usize);
        block as usize >= self.blocks.len()
            || before.is_some_and(|b| b.as_paragraph().is_some_and(|p| p.section_end.is_some()))
    }

    /// A "Next page" break at `seam`.
    fn with_section_beginning_at(&self, seam: Seam, review: Option<ReviewStamp<'_>>) -> Self {
        const KIND: SectionType = SectionType::NextPage;
        let block = BlockPath::top(seam.block);
        if seam.offset > 0 {
            let at = LogicalPos::new(block, seam.offset);
            return match review {
                Some(r) => self.tracked_insert_section_break_at(at, KIND, r.author, r.date),
                None => self.insert_section_break_at(at, KIND),
            };
        }
        let mut line = self.new_paragraph();
        line.dirty = true;
        if let Some(r) = review {
            let inserted = crate::tracked::mark_change(RevisionKind::Insert, r.author, r.date);
            line.mark_revisions = vec![inserted];
        }
        let minted = line.clone();
        let covering = SectionProps::from(&self.section_for_block(seam.block));
        let mut blocks = self.blocks.clone();
        blocks.insert(seam.block as usize, Block::Paragraph(line));
        let mut out = self.with_blocks(blocks);
        out.remap_block_splice(&[], seam.block, 0, 1);
        out.end_section_on(seam.block, covering, KIND);
        out.with_minted_list_markers(Some(&minted))
    }

    /// The paragraph at `block` ends a section with the properties
    /// `covering`, those of the section it was in the middle of: that one
    /// begins behind it now, with a break of `kind`. `<w:type>` says how the
    /// section it belongs to BEGINS, so `kind` goes where that section's own
    /// properties are, at the next section end or in the body's.
    ///
    /// Issue #70 — the second half is born LINKED: its references to headers
    /// and footers are cleared (absence = inherit, §17.10.3), as Word writes
    /// a fresh break ("Same as Previous" on). The first half owns them, so
    /// nothing looks different; when the break is deleted they come back
    /// (`backfill_hf_refs_from_dropped_markers`).
    pub(crate) fn end_section_on(&mut self, block: u32, covering: SectionProps, kind: SectionType) {
        let _ = mutate_paragraph_in_top(&mut self.blocks, &BlockPath::top(block), |p| {
            p.section_end = Some(Box::new(covering));
        });
        let begin = |props: &mut SectionProps| {
            props.begin_with(kind);
            props.header_refs = HeaderFooterRefs::default();
            props.footer_refs = HeaderFooterRefs::default();
        };
        let behind = self.blocks.iter().enumerate().skip(block as usize + 1);
        let next = behind
            .filter(|(_, b)| b.as_paragraph().is_some_and(|p| p.section_end.is_some()))
            .map(|(i, _)| i as u32)
            .next();
        match next {
            Some(next) => {
                let _ = mutate_paragraph_in_top(&mut self.blocks, &BlockPath::top(next), |p| {
                    if let Some(props) = &mut p.section_end {
                        begin(props);
                    }
                });
            }
            None => begin(&mut self.body_section),
        }
    }
}
