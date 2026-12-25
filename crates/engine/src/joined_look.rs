//! Issue #1110 — how the paragraph looks that several lines will be.
//!
//! In review mode a struck paragraph mark stays where it is: what is one
//! paragraph once every change is accepted stands on the page as several
//! ([`Joined`]). Which look that one has, the join says
//! ([`Paragraph::concat`]): the look of the first of them with text that
//! stays, else of the last one. Without review mode the same keys make the one
//! paragraph at once, out of what was there at that moment, and everything
//! behind goes by its look: text put in, the second half of an Enter, the
//! direction of a typed word.
//!
//! Both ways end alike when whoever comes to decide the look takes over the
//! one the paragraph has: new text in front of a struck heading is set like
//! the line it runs on in. That is a change of a paragraph's properties like
//! any other, recorded, and a rejection takes it back. The resolver could not
//! tell afterwards: a heading typed over and then joined with the next line
//! reads the same, and stays a heading.

use crate::control_split::{self, ControlCut};
use crate::hidden_text::HiddenText;
use crate::revisions::{holds_only_new_text, resolve_text_revisions};
use crate::section_change::all_inserted;
use crate::tracked_format::{Look, Looks};
use crate::{
    BlockPath, DocumentTree, LogicalPos, Paragraph, ParagraphRun, PathStep, ReviewStamp, Revision,
    RevisionKind, SpanStyle, bump_last_block_index, envelope, mutate_paragraph_in_top, words,
};

/// The blocks `first..=last` of one list: one paragraph once every change is
/// accepted.
#[derive(Debug, Clone, PartialEq)]
struct Joined {
    container: Vec<PathStep>,
    first: u32,
    last: u32,
}

impl Joined {
    fn at(&self, k: u32) -> BlockPath {
        let mut steps = self.container.clone();
        steps.push(PathStep::Block(k));
        BlockPath { steps }
    }

    fn is_one(&self) -> bool {
        self.first == self.last
    }
}

/// `p` has text (an object is text) in its bytes `[from, to)` that stays.
fn stays(p: &Paragraph, from: u32, to: u32) -> bool {
    from < to && p.live_ranges(from, to).iter().any(|(a, b)| a < b)
}

fn text_stays(p: &Paragraph) -> bool {
    stays(p, 0, p.text.len() as u32)
}

impl Paragraph {
    /// Be set as `like` is: its properties, its list, the formatting of its
    /// mark. What is recorded of this paragraph stays, what it had before is
    /// recorded with it. A new one of the author never looked otherwise.
    fn be_set_like(&mut self, like: &Paragraph, stamp: ReviewStamp<'_>, look: &Look<'_>) {
        let was = self.clone();
        let own = |r: &Revision| r.kind == RevisionKind::Insert && r.author == stamp.author;
        let new = self.mark_revisions.iter().any(own) && holds_only_new_text(self);
        self.style_id = like.style_id.clone();
        self.direct_overrides = like.direct_overrides.clone();
        self.props = like.props.clone();
        self.list_item = like.list_item;
        self.resolved_marker = like.resolved_marker.clone();
        self.resolved_list_indent = like.resolved_list_indent;
        self.keep_attachments_of(&was);
        self.settle_props_change(&was, (!new).then_some(stamp));
        if self.mark_look() != like.mark_look() {
            if !new {
                self.record_mark_format_change(stamp.author, stamp.date);
            }
            self.set_mark_look(like.mark_look());
            self.drop_restored_mark_change(look);
        }
        self.dirty = true;
    }

    /// `other` is set as this paragraph is.
    fn is_set_like(&self, other: &Paragraph) -> bool {
        self.mark_look() == other.mark_look() && self.props_state() == other.props_state()
    }
}

impl DocumentTree {
    /// `run` on a page that shows every change as accepted (#1409): all of the
    /// lines its paragraphs stand in there. One whose mark is struck runs on in
    /// the next, and what moves or sorts lines takes both.
    pub fn whole_lines(&self, run: ParagraphRun) -> ParagraphRun {
        let mut run = ParagraphRun {
            accepted: true,
            ..run
        };
        while run.from > 0 && self.one_line(&run, run.from - 1) {
            run.from -= 1;
        }
        while self.one_line(&run, run.to) {
            run.to += 1;
        }
        run
    }

    /// The block `n` of the container of `run` is one line with the next.
    pub(crate) fn one_line(&self, run: &ParagraphRun, n: u32) -> bool {
        run.accepted && self.runs_on(&run.path(n))
    }

    /// `self` is `before` with the blocks of `run` in another order: the page
    /// shows the lines it showed, none torn and none joined.
    pub(crate) fn keeps_lines(&self, before: &Self, run: &ParagraphRun) -> bool {
        let joined = |doc: &Self| {
            let blocks = run.from.saturating_sub(1)..=run.to;
            blocks.filter(|n| doc.one_line(run, *n)).count()
        };
        joined(self) == joined(before)
    }

    /// The paragraph at `path` runs on in the next block once every change is
    /// accepted: its mark is struck, and the resolver can take it out
    /// (`merge_paragraph`).
    fn runs_on(&self, path: &BlockPath) -> bool {
        let next = bump_last_block_index(path);
        let (Some(head), Some(tail)) =
            (self.paragraph_at_path(path), self.paragraph_at_path(&next))
        else {
            return false;
        };
        if !head
            .mark_revisions
            .iter()
            .any(|r| r.kind.removes_on_accept())
        {
            return false;
        }
        if head.body_xml.is_none() && tail.body_xml.is_none() {
            return true;
        }
        let keeps_text = text_stays(head);
        let cut = envelope::Cut {
            keeps_first: keeps_text,
            from_the_start: !keeps_text && !head.text.is_empty(),
            ..Default::default()
        };
        let Some((siblings, k)) = self.blocks_around(path) else {
            return false;
        };
        let seam = envelope::seam(siblings, k, k + 1, cut);
        !matches!(seam, Some(envelope::Seam::Two { .. }))
    }

    /// The paragraphs the one at `path` will be one with.
    fn joined(&self, path: &BlockPath) -> Option<(Joined, u32)> {
        self.paragraph_at_path(path)?;
        let (PathStep::Block(at), container) = path.steps.split_last()? else {
            return None;
        };
        let mut joined = Joined {
            container: container.to_vec(),
            first: *at,
            last: *at,
        };
        while joined.first > 0 && self.runs_on(&joined.at(joined.first - 1)) {
            joined.first -= 1;
        }
        while self.runs_on(&joined.at(joined.last)) {
            joined.last += 1;
        }
        Some((joined, *at))
    }

    /// The one of `joined` whose look they have together.
    fn decides(&self, joined: &Joined) -> BlockPath {
        (joined.first..joined.last)
            .map(|k| joined.at(k))
            .find(|path| self.paragraph_at_path(path).is_some_and(text_stays))
            .unwrap_or_else(|| joined.at(joined.last))
    }

    /// The paragraph `joined` will be, and where the byte `offset` of block
    /// `at` is in it.
    fn accepted_paragraph(
        &self,
        joined: &Joined,
        (at, offset): (u32, u32),
    ) -> Option<(Paragraph, u32)> {
        let mut out: Option<Paragraph> = None;
        let mut place = 0;
        for k in joined.first..=joined.last {
            let mut p = self.paragraph_at_path(&joined.at(k))?.clone();
            let mut to = p.snap_offset(offset);
            for cut in resolve_text_revisions(&mut p, true, |_| true) {
                to -= to.saturating_sub(cut.at).min(cut.removed);
            }
            let in_front = out.as_ref().map_or(0, |p| p.text.len() as u32);
            if k == at {
                place = in_front + to;
            }
            /* An empty one adds nothing in front of the last. */
            out = match out {
                Some(front) if p.text.is_empty() && k < joined.last => Some(front),
                Some(front) => Some(front.concat(&p)),
                None => Some(p),
            };
        }
        Some((out?, place))
    }

    /// What the paragraph `at` stands in is once every change is accepted,
    /// and where `at` is in it. `None`: nothing in it is struck, it is as it
    /// stands here.
    pub fn paragraph_when_accepted(&self, at: &LogicalPos) -> Option<(Paragraph, u32)> {
        let (joined, k) = self.joined(&at.path)?;
        let struck = |p: &Paragraph| p.revisions.iter().any(|r| r.kind.removes_on_accept());
        if joined.is_one() && !self.paragraph_at_path(&at.path).is_some_and(struck) {
            return None;
        }
        self.accepted_paragraph(&joined, (k, at.offset))
    }

    /// The paragraphs that are one with the one at `path` once every change is
    /// accepted, that one among them: a command about that paragraph is about
    /// all of them.
    pub fn lines_when_accepted(&self, path: &BlockPath) -> Vec<BlockPath> {
        let joined = self.joined(path).map(|(joined, _)| joined);
        joined.map_or_else(Vec::new, |j| (j.first..=j.last).map(|k| j.at(k)).collect())
    }

    /// How text put in at `at` looks on a page that shows nothing of what is
    /// struck: it goes on the text beside it there. `None`: as it looks here.
    pub fn typing_style_when_accepted(&self, at: &LogicalPos) -> Option<SpanStyle> {
        let (p, offset) = self.paragraph_when_accepted(at)?;
        let there = p.typing_style_beside_links(offset, &self.char_styles);
        (there != self.typing_style_at(at)).then_some(there)
    }

    /// Where text typed over `[start, end)` stops replacing on a page that
    /// shows nothing of what is struck: the next word is the one a reader sees
    /// ([`words::typing_replace_end`]). `None`: as it is here.
    pub fn typing_replace_end_when_accepted(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
        typed: &str,
    ) -> Option<LogicalPos> {
        let (joined, last) = self.joined(&end.path)?;
        let (_, first) = self.joined(&start.path).filter(|(j, _)| *j == joined)?;
        let (_, lo) = self.accepted_paragraph(&joined, (first, start.offset))?;
        let (p, hi) = self.accepted_paragraph(&joined, (last, end.offset))?;
        let stays =
            hi as usize - words::typing_replace_end(&p.text, lo as usize, hi as usize, typed);
        /* So many bytes in front of `end` stay. */
        let here = self.paragraph_at_path(&end.path)?;
        let in_front = here
            .kept_chars()
            .take_while(|(i, _)| *i < end.offset as usize);
        let in_front: Vec<(usize, char)> = in_front.collect();
        let mut counted = 0;
        let from = in_front.iter().rev().take_while(|(_, c)| {
            let more = counted < stays;
            counted += c.len_utf8();
            more
        });
        let offset = from.last().map_or(end.offset, |(i, _)| *i as u32);
        Some(LogicalPos::new(end.path.clone(), offset))
    }

    /// This tree with the paragraph at `path` set as `like` is, on the
    /// record; `None` when it is.
    fn with_paragraph_set_like(
        &self,
        path: &BlockPath,
        like: &Paragraph,
        stamp: ReviewStamp<'_>,
    ) -> Option<Self> {
        if self.paragraph_at_path(path)?.is_set_like(like) {
            return None;
        }
        let cascade = self.style_cascade();
        let mut looks = Looks::of(self);
        let look = looks.at(path, like.style_id.as_deref());
        let mut blocks = self.blocks.clone();
        mutate_paragraph_in_top(&mut blocks, path, |p| {
            p.be_set_like(like, stamp, &look);
            /* What its new style says is nothing the paragraph says (#841). */
            cascade.recompute_recorded(p, &self.style_defaults);
        })?;
        Some(self.with_blocks(blocks).with_list_markers_refreshed())
    }

    /// This tree, ready for something the author of `stamp` puts in at `at`:
    /// where that will be the first text of a joined paragraph, the line it
    /// goes into takes over the look that paragraph has.
    pub fn ready_for_insertion(&self, at: &LogicalPos, stamp: ReviewStamp<'_>) -> Self {
        self.set_for_insertion(at, stamp)
            .unwrap_or_else(|| self.clone())
    }

    fn set_for_insertion(&self, at: &LogicalPos, stamp: ReviewStamp<'_>) -> Option<Self> {
        let p = self.paragraph_at_path(&at.path)?;
        if !self.runs_on(&at.path) || stays(p, 0, p.snap_offset(at.offset)) {
            return None;
        }
        let (joined, k) = self.joined(&at.path)?;
        let decides = self.decides(&joined);
        if decides.last_block_index().is_some_and(|d| d <= k) {
            return None;
        }
        let like = self.paragraph_at_path(&decides)?.clone();
        self.with_paragraph_set_like(&at.path, &like, stamp)
    }

    /// The look of what is left when the range between `start` and `end`
    /// (ordered) goes: of the text in front of it, else of the paragraph the
    /// range ends in. `None`: the look of what is in front, which no deletion
    /// behind it changes.
    pub(crate) fn look_behind_deletion(
        &self,
        start: &LogicalPos,
        end: &LogicalPos,
    ) -> Option<Paragraph> {
        if start.path.parent() != end.path.parent() {
            return None;
        }
        let (from, k) = self.joined(&start.path)?;
        let to = match start.path == end.path {
            true if from.is_one() => return None,
            true => from.clone(),
            false => self.joined(&end.path)?.0,
        };
        let head = self.paragraph_at_path(&start.path)?;
        let in_front = stays(head, 0, head.snap_offset(start.offset))
            || (from.first..k).any(|j| self.paragraph_at_path(&from.at(j)).is_some_and(text_stays));
        if in_front {
            return None;
        }
        self.paragraph_at_path(&self.decides(&to)).cloned()
    }

    /// ... and this tree, what a deletion under review made of that one, with
    /// that look on what is left at `at`.
    pub(crate) fn with_look_behind_deletion(
        self,
        at: &LogicalPos,
        like: Option<Paragraph>,
        stamp: ReviewStamp<'_>,
    ) -> Self {
        let set = like.and_then(|like| {
            let (joined, _) = self.joined(&at.path)?;
            self.with_paragraph_set_like(&self.decides(&joined), &like, stamp)
        });
        set.unwrap_or(self)
    }

    /// The two halves Enter at `at` makes of the paragraph that one stands in
    /// once every change is accepted; `None` when nothing in it is struck.
    pub(crate) fn halves_when_accepted(&self, at: &LogicalPos) -> Option<(Paragraph, Paragraph)> {
        let (p, offset) = self.paragraph_when_accepted(at)?;
        let layer = self.table_layer_at(&at.path);
        let hidden = self.hidden_on_screen();
        let hidden = hidden.in_table_cell(layer.as_ref());
        Some(self.enter_halves(&p, offset, &hidden, false).0)
    }

    /// What Enter at byte `offset` makes of `p`, and where it cuts. Issue
    /// #857 — hidden text that ends the paragraph stays in it, and the new one
    /// takes the formatting of the text that shows. Issue #277 — Word's "next
    /// style" rule: Enter at the very END of a paragraph begins the new one in
    /// its style's `<w:next>` (Heading 1 → Normal), without the formatting of
    /// the old one (issue #294, `next_style`); a split anywhere else keeps the
    /// style on both halves (`split_at`). Issue #273 — the content controls of
    /// the line it goes through are in both or stand around both
    /// (`control_split`). `recorded`: the caller records it, so nothing goes
    /// that no record could bring back.
    pub(crate) fn enter_halves(
        &self,
        p: &Paragraph,
        offset: u32,
        hidden: &HiddenText<'_>,
        recorded: bool,
    ) -> ((Paragraph, Paragraph), u32) {
        let typed = hidden.typing_style(p, offset, &self.char_styles);
        let seen = hidden.visible(p);
        let offset = seen.past_hidden_tail(offset);
        let next = self.next_style_in(p, &seen, offset);
        let ready = control_split::ready_for_enter(p, p.snap_offset(offset));
        let (p, lifted) = match &ready {
            Some((p, lifted)) => (p, Some(lifted)),
            None => (p, None),
        };
        let (mut left, mut right) = p.split_typing(offset, typed, ControlCut::Enter);
        self.name_halves(&left, &mut right);
        if let Some(lifted) = lifted {
            lifted.stand_around(&mut left, &mut right);
        }
        if let Some(next) = next {
            /* Of an empty paragraph, and of one that is all new, a rejection
            leaves this mark alone. */
            let unmodeled = !(recorded && all_inserted(p));
            let cascade = self.style_cascade();
            right.begin_in_style(next, &cascade, &self.style_defaults, unmodeled);
        }
        hidden.untick_without_text(&mut left);
        hidden.untick_without_text(&mut right);
        ((left, right), offset)
    }

    /// This tree, where Enter or a paste under review made several blocks of
    /// the paragraph at `first`, with the looks of `like` on the paragraphs
    /// that will be there, one for each of them (`None`: no paragraph).
    pub(crate) fn with_parts_set_like<'a>(
        self,
        first: &BlockPath,
        like: impl IntoIterator<Item = Option<&'a Paragraph>>,
        stamp: ReviewStamp<'_>,
    ) -> Self {
        let mut out = self;
        let mut path = first.clone();
        for like in like {
            let set = like.and_then(|like| {
                let (joined, _) = out.joined(&path)?;
                out.with_paragraph_set_like(&out.decides(&joined), like, stamp)
            });
            out = set.unwrap_or(out);
            path = bump_last_block_index(&path);
        }
        out
    }
}
