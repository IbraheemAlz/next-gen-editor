//! Issue #1054 — page numbers put in and taken out with review mode on. The
//! number that goes is deleted with the words that belong to it, and so is the
//! mark of a line that has nothing else; the line of a new number is inserted.
//! Where the command sets the line in the place of an empty one, that one gets
//! the text and the look of the line, both recorded. What the reviewer put in
//! under review is taken out again, as if it had never been there.

use super::*;
use crate::RevisionKind;
use crate::para_change;
use crate::tracked::mark_change;

/// Whether nothing is left of `block` once its changes are accepted.
fn goes_whole(block: &Block) -> bool {
    let deleted =
        |kind: &RevisionKind| matches!(kind, RevisionKind::Delete | RevisionKind::MoveFrom);
    match block {
        Block::Paragraph(p) => {
            p.mark_revisions.iter().any(|r| deleted(&r.kind))
                && p.live_ranges(0, p.text.len() as u32).is_empty()
        }
        Block::Table(t) => {
            let mut rows = t.rows.iter();
            rows.all(|r| r.props.revisions.iter().any(|r| deleted(&r.kind)))
        }
    }
}

impl DocumentTree {
    /// Whether the pages that show `blocks` have exactly the number `line`
    /// already, once the changes in them are `accepted`.
    pub(super) fn shows_this_line(
        &self,
        blocks: &[Block],
        line: &Paragraph,
        accepted: bool,
    ) -> bool {
        let shows = |blocks: &[Block]| {
            let first = blocks.first().and_then(Block::as_paragraph);
            first.is_some_and(|p| same_line(p, line)) && !holds_number(&blocks[1..])
        };
        if !accepted {
            return shows(blocks);
        }
        let tree = self.rooted_in(blocks.to_vec()).resolve_all_revisions(true);
        shows(&tree.blocks.iter().cloned().collect::<Vec<Block>>())
    }

    /// Whether nothing of `block` would be seen on the page once its changes
    /// are accepted.
    fn will_show_nothing(&self, block: &Block) -> bool {
        let tree = self
            .rooted_in(vec![block.clone()])
            .resolve_all_revisions(true);
        tree.blocks.iter().all(|b| self.shows_nothing(b))
    }

    /// `blocks`, the content of a header, a footer or a text box in one, with
    /// its page numbers recorded as deleted. `None` when it has none.
    pub(super) fn with_numbers_deleted(
        &self,
        blocks: &[Block],
        carets: &mut [LogicalPos],
        review: ReviewStamp<'_>,
    ) -> Option<Vec<Block>> {
        let mut paths = Vec::new();
        for_each_paragraph_nested(blocks, &mut |path, p| {
            if has_number(p) {
                paths.push(path);
            }
        });
        let mut band = self.rooted_in(blocks.to_vec());
        let mut changed = false;
        /* From the end: the places in front of a change stay right. */
        for path in paths.iter().rev() {
            let Some(p) = band.paragraph_at_path(path) else {
                continue;
            };
            let (pieces, boxes) = self.number_pieces(p);
            for at in boxes {
                let inside = |story: &DocumentTree| {
                    let body: Vec<Block> = story.blocks.iter().cloned().collect();
                    let left = self.with_numbers_deleted(&body, &mut [], review);
                    DocumentTree::from_blocks(left.unwrap_or(body))
                };
                if let Some(next) = band.with_text_box_story_edit(&[(path.clone(), at)], inside) {
                    band = next;
                    changed = true;
                }
            }
            for &(s, e) in pieces.iter().rev() {
                for gone in band.tracked_delete_text(path, s, e, review.author, review.date) {
                    follow_text(carets, path, (gone.at, gone.at + gone.removed));
                }
                changed = true;
            }
            if !pieces.is_empty() {
                band.record_emptied(path.clone(), carets, review);
            }
        }
        for c in carets.iter_mut() {
            *c = settled(&band.blocks, c);
        }
        changed.then(|| band.blocks.into_iter().collect())
    }

    /// [`Self::drop_emptied`], recorded: the mark of the paragraph at `path`
    /// is deleted when it has nothing else, and so are the rows of the table
    /// around it that has nothing else. A line this reviewer made of an empty
    /// one is the empty one again.
    fn record_emptied(
        &mut self,
        mut path: BlockPath,
        carets: &mut [LogicalPos],
        review: ReviewStamp<'_>,
    ) {
        while let Some(block) = block_in(&self.blocks, &path)
            && self.will_show_nothing(block)
        {
            let can_go = can_go_at(&self.blocks, &path);
            match block {
                Block::Paragraph(p) => {
                    let own = |r: &crate::Revision| r.author == review.author;
                    let inserted = |r: &crate::Revision| r.kind == RevisionKind::Insert && own(r);
                    let new = p.mark_revisions.iter().any(inserted);
                    if p.props_change().is_some_and(|c| own(&c.revision)) {
                        let was = self.clone();
                        let cascade = was.style_cascade();
                        let blank = p.text.trim().is_empty();
                        mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                            para_change::reject(p, &cascade, &was.style_defaults);
                            let kept =
                                |r: &crate::Revision| r.kind != RevisionKind::Delete || !own(r);
                            p.revisions.retain(|r| !blank || kept(r));
                        });
                        if blank {
                            return;
                        }
                    }
                    let Some((PathStep::Block(n), container)) = path.steps.split_last() else {
                        return;
                    };
                    let last =
                        block_in(&self.blocks, &crate::bump_last_block_index(&path)).is_none();
                    /* The last mark of a text stays: the one in front goes. */
                    let mark = n - u32::from(last && *n > 0);
                    if can_go
                        && ((new && self.remove_emptied_before_table(container, mark, false))
                            || self.delete_mark(container, mark, review.author, review.date))
                    {
                        follow_block(carets, &path);
                    }
                }
                Block::Table(t) if can_go => {
                    let rows = t.rows.len() as u32;
                    let (author, date) = (review.author, review.date);
                    if self.mark_rows_deleted(&path, 0, rows.saturating_sub(1), author, date) {
                        follow_block(carets, &path);
                    }
                }
                Block::Table(_) => {}
            }
            let Some(outside) = path.steps.len().checked_sub(2).filter(|n| *n > 0) else {
                return;
            };
            path.steps.truncate(outside);
        }
    }

    /// `blocks`, the content of a header or footer, with `line` in the place
    /// of the numbers it had, all of it recorded, and the place behind the new
    /// number.
    pub(super) fn with_line_recorded(
        &self,
        blocks: Vec<Block>,
        line: &Paragraph,
        review: ReviewStamp<'_>,
    ) -> (Vec<Block>, LogicalPos) {
        let (author, date) = (review.author, review.date);
        let left = self.with_numbers_deleted(&blocks, &mut [], review);
        let mut band = self.rooted_in(left.unwrap_or(blocks));
        let top = BlockPath::top(0);
        if band.blocks.len() > 1
            && let Some(Block::Table(t)) = band.blocks.get(0)
            && self.is_words_scaffold(t)
        {
            let last = t.rows.len() as u32 - 1;
            band.mark_rows_deleted(&top, 0, last, author, date);
        }
        let first = band.blocks.iter().position(|b| !goes_whole(b));
        let first = first.map(|i| BlockPath::top(i as u32));
        let empty = first.filter(|path| {
            let block = block_in(&band.blocks, path);
            block.is_some_and(|b| b.as_paragraph().is_some() && self.will_show_nothing(b))
        });
        let (path, behind) = if let Some(path) = empty {
            let blank = band.paragraph_at_path(&path);
            let blank = blank.map_or(0, |p| p.text.len() as u32);
            band.tracked_delete_text(&path, 0, blank, author, date);
            let mut behind = 0;
            mutate_paragraph_in_top(&mut band.blocks, &path, |p| {
                *p = p.reads_as_line(line, Some(review));
                behind = p.text.len() as u32;
            });
            (path, behind)
        } else {
            let mut new = stamp_inserted(&Block::Paragraph(line.clone()), author, date);
            if let Block::Paragraph(p) = &mut new {
                p.mark_revisions = vec![mark_change(RevisionKind::Insert, author, date)];
            }
            band.blocks.insert(0, new);
            (top, line.text.len() as u32)
        };
        (
            band.blocks.into_iter().collect(),
            LogicalPos::new(path, behind),
        )
    }
}

impl Paragraph {
    /// This paragraph, of which nothing shows, as the `line` of a number: its
    /// text, behind what is deleted here, and its look. With `review` both
    /// are recorded.
    pub(super) fn reads_as_line(&self, line: &Paragraph, review: Option<ReviewStamp<'_>>) -> Self {
        let at = self.text.len() as u32;
        let mut p = self.concat(line);
        if let Some(r) = review {
            p.revisions.push(crate::Revision {
                start: at,
                end: p.text.len() as u32,
                ..mark_change(RevisionKind::Insert, r.author, r.date)
            });
        }
        p.style_id = line.style_id.clone();
        p.props = line.props.clone();
        p.direct_overrides = line.direct_overrides.clone();
        p.list_item = line.list_item;
        p.resolved_marker = None;
        p.keep_attachments_of(self);
        p.keep_source_of(self, true);
        p.mark_revisions = self.mark_revisions.clone();
        p.body_xml = self.body_xml.clone();
        p.settle_props_change(self, review);
        p.dirty = true;
        p
    }
}
