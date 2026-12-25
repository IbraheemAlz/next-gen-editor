//! Issue #967 — a tracked change of a section (`<w:sectPrChange>`, ECMA-376
//! §17.13.5.32): its properties as they were before a reviewer changed its
//! margins, orientation, columns, page borders, line numbers, …
//!
//! The record is part of the section it is about ([`SectionProps::change`]).
//! What it holds is what `CT_SectPrBase` holds: every property but the
//! references to headers and footers. Which header a section shows is no
//! change Word tracks, so accepting and rejecting leave the references as
//! they are now. Nor are the settings of the document a section is laid out
//! by (mirrored margins, different odd and even pages).
//!
//! Every command that changes sections goes through the ONE recorder,
//! [`DocumentTree::settle_section_changes`]. One section has one record, of
//! how it was at first, and it goes when the section is like that again, as
//! with a paragraph's `<w:pPrChange>` ([`crate::para_change`]).

use serde::{Deserialize, Serialize};

use crate::revision_refs::RevisionPick;
use crate::{
    Block, BlockPath, DocumentTree, HeaderFooterRefs, LogicalPos, Paragraph, PathStep, ReviewStamp,
    Revision, RevisionKind, SectionProps, SectionType, mutate_paragraph_in_top,
};

/// Every byte of the paragraph's text was put in under review.
pub(crate) fn all_inserted(p: &Paragraph) -> bool {
    let mut upto = 0;
    let mut stretches: Vec<(u32, u32)> = p
        .revisions
        .iter()
        .filter(|r| r.kind == RevisionKind::Insert)
        .map(|r| (r.start, r.end))
        .collect();
    stretches.sort_unstable();
    for (start, end) in stretches {
        if start > upto {
            break;
        }
        upto = upto.max(end);
    }
    upto as usize >= p.text.len()
}

/// One `<w:sectPrChange>` (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SectionChange {
    /// `w:author` / `w:date` / `w:id`, as a `FormatChange` revision
    /// (`start` / `end` unused).
    pub revision: Revision,
    /// The section as it was: no references, no change of its own.
    /// `source_xml` is the `<w:sectPr>` it was read from (for a record read
    /// from a file, the recorded one).
    #[serde(default)]
    pub before: SectionProps,
}

impl SectionProps {
    /// Whether a record would say the same of both: they differ in nothing
    /// but their references, their source and their records.
    fn is_like(&self, other: &Self) -> bool {
        let recorded = |s: &Self| Self {
            source_xml: None,
            ..s.clone().into_record()
        };
        recorded(self) == recorded(other)
    }

    /// What a record holds of these properties.
    fn into_record(self) -> Self {
        Self {
            header_refs: HeaderFooterRefs::default(),
            footer_refs: HeaderFooterRefs::default(),
            change: None,
            ..self
        }
    }

    /// Settle the record after a command made these properties of `was`.
    /// Returns whether it moved.
    fn settle_change(&mut self, was: &Self, review: Option<ReviewStamp<'_>>) -> bool {
        if self.is_like(was) {
            return false;
        }
        if let Some(change) = &self.change {
            let restored = self.is_like(&change.before);
            if restored {
                self.reject_change();
            }
            return restored;
        }
        self.change = review.map(|stamp| {
            Box::new(SectionChange {
                revision: stamp.format_change(),
                before: was.clone().into_record(),
            })
        });
        self.change.is_some()
    }

    /// The section is as it was before the change.
    fn reject_change(&mut self) {
        if let Some(change) = self.change.take() {
            *self = Self {
                header_refs: std::mem::take(&mut self.header_refs),
                footer_refs: std::mem::take(&mut self.footer_refs),
                ..change.before.into_record()
            };
        }
    }

    /// The section begins with a break of `kind`. It is not the section's own
    /// property but its break's: the change recorded of the section keeps it.
    pub(crate) fn begin_with(&mut self, kind: SectionType) {
        self.section_type = kind;
        if let Some(change) = &mut self.change {
            change.before.section_type = kind;
        }
    }
}

impl Paragraph {
    /// The change of the section the paragraph's mark ends, if there is one.
    pub fn section_change(&self) -> Option<&SectionChange> {
        self.section_end.as_deref()?.change.as_deref()
    }
}

impl DocumentTree {
    /// Issue #967 — the ONE recorder of changes to sections. `self` is what a
    /// command made of `before`: the same sections, some with other
    /// properties. With `review` each of those records what it was, unless a
    /// record is there already; a section that is as recorded again loses the
    /// record, whoever made it so.
    pub fn settle_section_changes(&self, before: &Self, review: Option<ReviewStamp<'_>>) -> Self {
        /* Mirrored margins move a binding gutter, and the columns with it,
        in sections nobody touched. */
        let mirrored = before.try_with_mirror_margins(self.settings.mirror_margins);
        let mut was = mirrored.as_ref().unwrap_or(before).section_props();
        let mut settled = |now: &SectionProps| {
            let was = was.next().filter(|was| *was != now)?;
            let mut next = now.clone();
            next.settle_change(was, review).then_some(next)
        };
        let mut out = self.clone();
        for (i, block) in self.blocks.iter().enumerate() {
            let props = block.as_paragraph().and_then(|p| p.section_end.as_deref());
            if let Some(next) = props.and_then(&mut settled) {
                let path = BlockPath::top(i as u32);
                let _ = mutate_paragraph_in_top(&mut out.blocks, &path, |p| {
                    p.section_end = Some(Box::new(next));
                });
            }
        }
        if let Some(next) = settled(&self.body_section) {
            out.body_section = next;
        }
        out
    }

    /// Let `complete` put into every section what its bytes say and the
    /// section does not hold: a document of a build that kept those bytes
    /// ([`SectionProps::source_xml`]) and did not know all of what they say.
    pub fn complete_sections(&mut self, complete: impl Fn(&mut SectionProps)) {
        let completed = |s: &SectionProps| {
            let mut next = s.clone();
            complete(&mut next);
            (next != *s).then_some(next)
        };
        let sections: Vec<_> = self
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| Some((i, completed(b.as_paragraph()?.section_end.as_deref()?)?)))
            .collect();
        for (i, section) in sections {
            if let Some(Block::Paragraph(p)) = self.blocks.get_mut(i) {
                p.section_end = Some(Box::new(section));
            }
        }
        if let Some(section) = completed(&self.body_section) {
            self.body_section = section;
        }
    }

    /// Accept or reject the changes of sections `pick` selects.
    pub(crate) fn resolve_section_changes(&mut self, accept: bool, pick: &RevisionPick) {
        let resolve = |s: &mut SectionProps| match accept {
            true => s.change = None,
            false => s.reject_change(),
        };
        let mut paths = Vec::new();
        crate::for_each_paragraph_nested(&self.blocks, &mut |path, p| {
            if p.section_change().is_some() && pick.section(&path) {
                paths.push(path);
            }
        });
        for path in paths {
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                if let Some(section) = p.section_end.as_deref_mut() {
                    resolve(section);
                }
            });
        }
        if self.body_section.change.is_some() && pick.body_section() {
            resolve(&mut self.body_section);
        }
    }

    /// Issue #488 — remove the mark of paragraph `i` of `container`, put in
    /// under review, as if it had never been there
    /// ([`Self::merge_paragraph_with_next`]). The mark that stays is the next
    /// paragraph's. Where all behind the one taken back is new, it stands
    /// where it stood and is as it was, without the look typing gave it there
    /// (issue #1158). Else it keeps its look where a change of that is pending,
    /// and where the text in front of the one taken back came with it (Enter at
    /// the start of a paragraph); else it looks as the one taken back did at
    /// first (Enter at the end gives the new paragraph the typing look). A
    /// section break also said how the text behind it begins; that is again
    /// how the whole section began.
    pub(crate) fn take_back_mark(&mut self, container: &[PathStep], i: u32) -> bool {
        let mut path = BlockPath {
            steps: container.to_vec(),
        };
        path.steps.push(PathStep::Block(i));
        let paragraph = |path: &BlockPath| self.block_at(path).and_then(Block::as_paragraph);
        let next = crate::bump_last_block_index(&path);
        let (Some(head), Some(tail)) = (paragraph(&path), paragraph(&next)) else {
            return false;
        };
        let began = head.section_end.as_ref().map(|s| s.section_type);
        let restyled = |r: &&Revision| r.kind == RevisionKind::FormatChange;
        let is_restyled = |p: &Paragraph| p.mark_revisions.iter().any(|r| restyled(&r));
        let first_look = |p: &Paragraph| {
            p.mark_revisions.iter().find(restyled).map(|change| {
                let mut mark = p.clone();
                mark.reject_mark_format_change(change);
                mark.mark_style
            })
        };
        let as_it_was =
            !head.text.is_empty() && !is_restyled(head) && is_restyled(tail) && all_inserted(tail);
        let look = if head.text.is_empty() {
            None
        } else if as_it_was {
            first_look(tail)
        } else if is_restyled(tail) || (all_inserted(head) && !all_inserted(tail)) {
            Some(tail.mark_style.clone())
        } else {
            first_look(head)
        };
        if !self.merge_paragraph_with_next(container, i) {
            return false;
        }
        if let Some(look) = look {
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                p.mark_style = look;
                if as_it_was {
                    p.mark_revisions.retain(|r| !restyled(&r));
                }
            });
        }
        if let Some(kind) = began.filter(|_| container.is_empty()) {
            self.change_section_at(i, |section| section.begin_with(kind));
            self.link_bands_again(i);
        }
        true
    }

    /// Issue #1110 — `stamp`'s author deletes the mark of paragraph `i` of
    /// `container`, an insertion of their own: it goes for good, and the
    /// joined paragraph ends as it does without review mode
    /// ([`Paragraph::concat`]), with the look given to the deleted mark since
    /// the Enter. The mark that stays has that recorded as a change of its
    /// look, against the one [`Self::take_back_mark`] leaves it: what a
    /// rejection gives back.
    pub(crate) fn delete_own_mark(
        &mut self,
        container: &[PathStep],
        i: u32,
        stamp: ReviewStamp<'_>,
    ) -> bool {
        let mut path = BlockPath {
            steps: container.to_vec(),
        };
        path.steps.push(PathStep::Block(i));
        let paragraph = |path: &BlockPath| self.block_at(path).and_then(Block::as_paragraph);
        let next = crate::bump_last_block_index(&path);
        let (Some(head), Some(tail)) = (paragraph(&path), paragraph(&next)) else {
            return false;
        };
        let restyled = |p: &Paragraph| {
            let mut kinds = p.mark_revisions.iter().map(|r| r.kind);
            kinds.any(|kind| kind == RevisionKind::FormatChange)
        };
        let look = (!head.text.is_empty() && (restyled(head) || restyled(tail)))
            .then(|| head.mark_style.clone());
        if !self.take_back_mark(container, i) {
            return false;
        }
        if let Some(look) = look {
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                p.give_mark_look(look, stamp);
            });
        }
        true
    }

    /// Change the section the top-level block `block` is in; one `f` leaves
    /// as it was keeps its source bytes.
    pub(crate) fn change_section_at(&mut self, block: u32, f: impl FnMut(&mut SectionProps)) {
        let at = LogicalPos::new(BlockPath::top(block), 0);
        if let Some(next) = self.try_update_sections_in(&at.into(), f) {
            *self = next;
        }
    }

    /// Where the section that ends in top-level block `block` ends: the last
    /// place in it a caret can stand.
    pub(crate) fn section_ends_at(&self, block: &BlockPath) -> Option<LogicalPos> {
        let last = match self.block_at(block)? {
            Block::Paragraph(_) => block.clone(),
            Block::Table(t) => {
                let row = t.rows.len().checked_sub(1)? as u32;
                crate::change_steps::row_bounds(self, block, row)?.1
            }
        };
        let end = self.paragraph_at_path(&last)?.text.len() as u32;
        Some(LogicalPos::new(last, end))
    }
}
